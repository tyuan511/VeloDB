mod decode;
mod schema;
#[cfg(test)]
mod tests;

use crate::*;
use decode::{
    collect_query_result, format_bytes, into_cells, mysql_query_error, parse_mysql_explain_json, row_i64, row_str,
};
use mysql_async::prelude::*;
use mysql_async::{OptsBuilder, Pool, PoolConstraints, PoolOpts, Row, SslOpts, TxOpts};
use std::collections::HashMap;
use std::time::{Duration, Instant};
use velodb_core::i18n::tr;
use velodb_core::sql_dialect::{
    is_mysql_read_only_sql as is_read_only_sql, mysql_quote_ident as quote_ident,
};

pub use velodb_core::sql_dialect::{
    generate_mysql_staged_sql, mysql_quote_ident as quote_ident_pub,
    mysql_sql_literal as sql_literal_pub,
};
pub struct MySqlAdapter {
    config: ConnectionConfig,
    pool: Pool,
    active_conn_ids: Arc<std::sync::Mutex<Vec<u32>>>,
    fallback_key_cache: std::sync::Mutex<HashMap<(String, String), Vec<String>>>,
}

struct MySqlCancelGuard {
    conn_id: u32,
    list: Arc<std::sync::Mutex<Vec<u32>>>,
}

impl Drop for MySqlCancelGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.list.lock() {
            if let Some(pos) = guard.iter().position(|&id| id == self.conn_id) {
                guard.remove(pos);
            }
        }
    }
}

impl MySqlAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let mut builder = OptsBuilder::default()
            // Pool resets restore server defaults. Use the same utf8mb4 version
            // threshold as the driver's handshake when restoring the client encoding.
            .setup(vec!["/*!50503 SET NAMES utf8mb4 */"])
            .ip_or_hostname(config.host.clone())
            .tcp_port(config.port)
            .user(if config.username.is_empty() {
                None
            } else {
                Some(config.username.clone())
            })
            .pass(if config.password.is_empty() {
                None
            } else {
                Some(config.password.clone())
            })
            .db_name(if config.database.is_empty() {
                None
            } else {
                Some(config.database.clone())
            });

        builder = match config.ssl_mode {
            SslMode::Disable => builder.ssl_opts(None::<SslOpts>),
            SslMode::Prefer | SslMode::Require => builder.ssl_opts(Some(
                SslOpts::default()
                    .with_danger_accept_invalid_certs(true)
                    .with_danger_skip_domain_validation(true),
            )),
            SslMode::VerifyFull => builder.ssl_opts(Some(SslOpts::default())),
        };

        // Desktop pool: keep at most 1 warm idle connection and cap at 6 concurrent
        // connections (instead of mysql_async's server default of min=10, max=100).
        if let Some(constraints) = PoolConstraints::new(1, 6) {
            let pool_opts = PoolOpts::new()
                .with_constraints(constraints)
                .with_inactive_connection_ttl(Duration::from_secs(60));
            builder = builder.pool_opts(pool_opts);
        }

        let pool = Pool::new(builder);
        Ok(Self {
            config,
            pool,
            active_conn_ids: Arc::new(std::sync::Mutex::new(Vec::new())),
            fallback_key_cache: std::sync::Mutex::new(HashMap::new()),
        })
    }

    async fn resolve_fallback_order_keys(
        &self,
        conn: &mut mysql_async::Conn,
        schema: &str,
        table: &str,
    ) -> Vec<String> {
        let key = (schema.to_string(), table.to_string());
        if let Ok(cache) = self.fallback_key_cache.lock() {
            if let Some(cached) = cache.get(&key) {
                return cached.clone();
            }
        }
        let rows: Vec<Row> = conn
            .exec(
                "SELECT s.COLUMN_NAME \
                 FROM information_schema.STATISTICS s \
                 JOIN ( \
                     SELECT s2.INDEX_NAME \
                     FROM information_schema.STATISTICS s2 \
                     JOIN information_schema.COLUMNS c2 \
                       ON c2.TABLE_SCHEMA = s2.TABLE_SCHEMA \
                      AND c2.TABLE_NAME = s2.TABLE_NAME \
                      AND c2.COLUMN_NAME = s2.COLUMN_NAME \
                     WHERE s2.TABLE_SCHEMA = ? AND s2.TABLE_NAME = ? AND s2.NON_UNIQUE = 0 \
                     GROUP BY s2.INDEX_NAME \
                     HAVING SUM(CASE WHEN c2.IS_NULLABLE = 'YES' THEN 1 ELSE 0 END) = 0 \
                     ORDER BY COUNT(*) ASC, s2.INDEX_NAME ASC \
                     LIMIT 1 \
                 ) best ON best.INDEX_NAME = s.INDEX_NAME \
                 WHERE s.TABLE_SCHEMA = ? AND s.TABLE_NAME = ? AND s.NON_UNIQUE = 0 \
                 ORDER BY s.SEQ_IN_INDEX",
                (schema, table, schema, table),
            )
            .await
            .unwrap_or_default();
        let cols: Vec<String> = rows.iter().filter_map(|r| row_str(r, 0)).collect();
        if let Ok(mut cache) = self.fallback_key_cache.lock() {
            if cache.len() >= 256 {
                cache.clear();
            }
            cache.insert(key, cols.clone());
        }
        cols
    }

    async fn read_schemas(&self, conn: &mut mysql_async::Conn) -> AdapterResult<Vec<String>> {
        let rows: Vec<Row> = conn
            .query(
                "SELECT SCHEMA_NAME \
                 FROM information_schema.SCHEMATA \
                 WHERE SCHEMA_NAME NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys') \
                 ORDER BY SCHEMA_NAME",
            )
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;

        let mut schemas: Vec<String> = rows.iter().filter_map(|r| row_str(r, 0)).collect();
        if !self.config.database.is_empty() {
            if let Some(pos) = schemas.iter().position(|s| s == &self.config.database) {
                let active = schemas.remove(pos);
                schemas.insert(0, active);
            } else {
                schemas.insert(0, self.config.database.clone());
            }
        }
        Ok(schemas)
    }

    async fn get_conn(&self) -> AdapterResult<mysql_async::Conn> {
        self.pool
            .get_conn()
            .await
            .map_err(|e| AdapterError::Connection(e.to_string()))
    }
}

#[async_trait]
impl DatabaseAdapter for MySqlAdapter {
    fn driver(&self) -> DbDriver {
        self.config.driver
    }

    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let started = Instant::now();
        let mut conn = self.get_conn().await?;
        let conn_id = conn.id();
        if let Ok(mut list) = self.active_conn_ids.lock() {
            list.push(conn_id);
        }
        let _cancel_guard = MySqlCancelGuard {
            conn_id,
            list: Arc::clone(&self.active_conn_ids),
        };
        let ver: Option<String> = conn
            .query_first("SELECT VERSION()")
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let rtt_ms = started.elapsed().as_millis() as u64;
        let server_version = match ver {
            Some(v) => format!("{} {v}", self.driver().display_name()),
            None => self.driver().display_name().into(),
        };
        Ok(ConnectionTestInfo {
            server_version,
            rtt_ms,
        })
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        self.list_schemas().await
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        let mut conn = self.get_conn().await?;
        self.read_schemas(&mut conn).await
    }

    async fn list_schema_objects(&self, schema: &str) -> AdapterResult<SchemaObjects> {
        self.list_schema_objects_impl(schema).await
    }

    async fn get_table_structure(&self, schema: &str, table: &str) -> AdapterResult<TableStructure> {
        self.get_table_structure_impl(schema, table).await
    }

    async fn query_table_page(
        &self,
        query: &TableDataQuery,
        columns: &[ColumnDef],
    ) -> AdapterResult<TablePage> {
        let started = Instant::now();
        let mut conn = self.get_conn().await?;
        let conn_id = conn.id();
        if let Ok(mut list) = self.active_conn_ids.lock() {
            list.push(conn_id);
        }
        let _cancel_guard = MySqlCancelGuard {
            conn_id,
            list: Arc::clone(&self.active_conn_ids),
        };

        let fq = format!(
            "{}.{}",
            quote_ident(&query.schema),
            quote_ident(&query.table)
        );
        let col_list = if columns.is_empty() {
            "*".to_string()
        } else {
            columns
                .iter()
                .map(|c| quote_ident(&c.name))
                .collect::<Vec<_>>()
                .join(", ")
        };

        let mut sql = format!("SELECT {col_list} FROM {fq}");
        if let Some(ref w) = query.where_clause {
            let wt = w.trim();
            if !wt.is_empty() {
                sql.push_str(&format!(" WHERE {wt}"));
            }
        }
        let fallback_keys = if columns.iter().any(|c| c.is_pk) {
            Vec::new()
        } else {
            self.resolve_fallback_order_keys(&mut conn, &query.schema, &query.table)
                .await
        };
        let order_terms = build_stable_order_terms(
            self.config.driver,
            query.sort_col.as_deref(),
            query.sort_asc,
            columns,
            &fallback_keys,
        );
        if !order_terms.is_empty() {
            sql.push_str(&format!(" ORDER BY {}", order_terms.join(", ")));
        }
        sql.push_str(&format!(
            " LIMIT {} OFFSET {}",
            query.limit.saturating_add(1),
            query.offset
        ));

        let mut has_more = false;
        let rows = conn
            .query_fold(
                &sql,
                RowStore::with_capacity(query.limit.min(2048), columns.len().max(4), 4096),
                |mut rows, row| {
                    if rows.len() < query.limit {
                        rows.push_row(into_cells(row));
                    } else {
                        has_more = true;
                    }
                    rows
                },
            )
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;

        let where_empty = query
            .where_clause
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty();
        let total_estimate = if !has_more {
            (query.offset + rows.len()) as i64
        } else if where_empty {
            let est: Option<Row> = conn
                .exec_first(
                    "SELECT COALESCE(TABLE_ROWS, 0) FROM information_schema.TABLES \
                     WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
                    (&query.schema, &query.table),
                )
                .await
                .ok()
                .flatten();
            est.map(|r| row_i64(&r, 0)).filter(|&n| n > 0).unwrap_or(0)
        } else {
            0
        };

        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        Ok(TablePage {
            rows,
            has_more,
            total_estimate,
            elapsed_ms,
        })
    }

    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        let enforce_ro = self.config.read_only || read_only_override;
        if enforce_ro && !is_read_only_sql(sql) {
            return Err(AdapterError::ReadOnlyViolation);
        }

        let started = Instant::now();
        let mut conn = self.get_conn().await?;
        let conn_id = conn.id();
        if let Ok(mut list) = self.active_conn_ids.lock() {
            list.push(conn_id);
        }
        let _cancel_guard = MySqlCancelGuard {
            conn_id,
            list: Arc::clone(&self.active_conn_ids),
        };

        if enforce_ro {
            let mut opts = TxOpts::default();
            opts.with_readonly(true);
            let mut tx = conn.start_transaction(opts).await.map_err(mysql_query_error)?;
            let result = tx.exec_iter(sql, ()).await.map_err(mysql_query_error)?;
            let rows = collect_query_result(result, started).await?;
            tx.rollback().await.map_err(mysql_query_error)?;
            return Ok(rows);
        }
        let result = conn.query_iter(sql).await.map_err(mysql_query_error)?;
        collect_query_result(result, started).await
    }

    async fn open_sql_session(&self) -> AdapterResult<Arc<dyn SqlSession>> {
        let conn = self.get_conn().await?;
        let id = conn.id();
        Ok(Arc::new(MySqlSession {
            config: self.config.clone(),
            pool: self.pool.clone(),
            conn: tokio::sync::Mutex::new(Some(conn)),
            conn_id: Arc::new(std::sync::atomic::AtomicU32::new(id)),
            in_tx: std::sync::atomic::AtomicBool::new(false),
        }))
    }

    async fn explain_sql(&self, sql: &str) -> AdapterResult<ExplainPlan> {
        let mut conn = self.get_conn().await?;
        let trimmed = velodb_core::strip_explain_prefix(sql);
        let explain_q = format!("EXPLAIN FORMAT=JSON {trimmed}");
        let row: Option<Row> = if self.config.read_only {
            let mut opts = TxOpts::default();
            opts.with_readonly(true);
            let mut tx = conn.start_transaction(opts).await.map_err(mysql_query_error)?;
            let row = tx.exec_first(&explain_q, ()).await.map_err(mysql_query_error)?;
            tx.rollback().await.map_err(mysql_query_error)?;
            row
        } else {
            conn.exec_first(&explain_q, ()).await.map_err(mysql_query_error)?
        };

        let raw = row
            .and_then(|r| row_str(&r, 0))
            .unwrap_or_else(|| "{}".to_string());
        Ok(parse_mysql_explain_json(&raw, self.driver()))
    }

    async fn commit_staged_changes(&self, changes: &[StagedChange]) -> AdapterResult<u64> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        if changes.is_empty() {
            return Ok(0);
        }

        let mut conn = self.get_conn().await?;
        let mut tx = conn
            .start_transaction(TxOpts::default())
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;

        let mut affected = 0u64;
        for ch in changes {
            if matches!(ch.kind, StagedChangeKind::Update { .. } | StagedChangeKind::Delete) {
                let pairs = ch.pk_pairs();
                if pairs.is_empty() || pairs.iter().any(|(_, v)| v.is_none()) {
                    let op = if matches!(ch.kind, StagedChangeKind::Delete) { "DELETE" } else { "UPDATE" };
                    return Err(AdapterError::Query(format!("Missing primary key for {op}")));
                }
            }
            let stmt = velodb_core::sql_dialect::staged_statement_for_driver(DbDriver::Mysql, ch);

            tx.query_drop(&stmt)
                .await
                .map_err(|e| AdapterError::Query(e.to_string()))?;
            affected += tx.affected_rows().max(1);
        }

        tx.commit()
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        Ok(affected)
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        let mut conn = self.get_conn().await?;

        // max_connections
        let max_conn_row: Option<Row> = conn
            .query_first("SHOW GLOBAL VARIABLES LIKE 'max_connections'")
            .await
            .ok()
            .flatten();
        let max_connections = max_conn_row
            .and_then(|r| row_str(&r, 1))
            .and_then(|s| s.parse::<i64>().ok())
            .unwrap_or(151);

        // Processlist / Sessions
        let proc_rows: Vec<Row> = conn
            .query("SHOW FULL PROCESSLIST")
            .await
            .unwrap_or_default();
        let mut active_count = 0i64;
        let mut idle_count = 0i64;
        let mut waiting_count = 0i64;
        let mut sessions = Vec::new();
        for r in &proc_rows {
            let pid = row_i64(r, 0) as i32;
            let username = row_str(r, 1).unwrap_or_default();
            let command = row_str(r, 4).unwrap_or_default();
            let time_s = row_i64(r, 5);
            let state_raw = row_str(r, 6).unwrap_or_default();
            let info = row_str(r, 7).unwrap_or_default();

            if command.eq_ignore_ascii_case("Sleep") {
                idle_count += 1;
            } else if state_raw.to_lowercase().contains("lock")
                || state_raw.to_lowercase().contains("wait")
            {
                waiting_count += 1;
            } else {
                active_count += 1;
            }

            sessions.push(SessionInfo {
                pid,
                username,
                state: if state_raw.is_empty() {
                    command
                } else {
                    state_raw
                },
                duration: format!("{time_s}s"),
                query: if info.is_empty() {
                    "<idle>".to_string()
                } else {
                    info
                },
            });
        }
        let active_connections = proc_rows.len() as i64;

        // Buffer pool cache hit ratio + QPS/TPS estimate
        let status_rows: Vec<Row> = conn
            .query(
                "SHOW GLOBAL STATUS WHERE Variable_name IN (\
                 'Innodb_buffer_pool_read_requests', 'Innodb_buffer_pool_reads', \
                 'Questions', 'Uptime')",
            )
            .await
            .unwrap_or_default();
        let mut status_map: HashMap<String, f64> = HashMap::new();
        for r in &status_rows {
            if let (Some(k), Some(v)) = (row_str(r, 0), row_str(r, 1)) {
                if let Ok(n) = v.parse::<f64>() {
                    status_map.insert(k, n);
                }
            }
        }
        let read_reqs = *status_map
            .get("Innodb_buffer_pool_read_requests")
            .unwrap_or(&0.0);
        let reads = *status_map.get("Innodb_buffer_pool_reads").unwrap_or(&0.0);
        let cache_hit_ratio = if read_reqs > 0.0 {
            ((read_reqs - reads).max(0.0) / read_reqs * 100.0).min(100.0)
        } else {
            100.0
        };
        let questions = *status_map.get("Questions").unwrap_or(&0.0);
        let uptime = (*status_map.get("Uptime").unwrap_or(&1.0)).max(1.0);
        let tps = (questions / uptime).round() as i64;

        // Storage & top tables
        let size_rows: Vec<Row> = conn
            .query(
                "SELECT TABLE_SCHEMA, TABLE_NAME, \
                        COALESCE(DATA_LENGTH, 0), COALESCE(INDEX_LENGTH, 0) \
                 FROM information_schema.TABLES \
                 WHERE TABLE_SCHEMA NOT IN ('information_schema', 'mysql', 'performance_schema', 'sys') \
                 ORDER BY (COALESCE(DATA_LENGTH, 0) + COALESCE(INDEX_LENGTH, 0)) DESC \
                 LIMIT 10",
            )
            .await
            .unwrap_or_default();

        let mut total_data = 0i64;
        let mut total_index = 0i64;
        let mut top_tables = Vec::new();
        for r in &size_rows {
            let sch = row_str(r, 0).unwrap_or_default();
            let name = row_str(r, 1).unwrap_or_default();
            let d = row_i64(r, 2);
            let ix = row_i64(r, 3);
            total_data += d;
            total_index += ix;
            top_tables.push(TableStorageInfo {
                schema: sch,
                name,
                total_size: format_bytes(d + ix),
                data_size: format_bytes(d),
                index_size: format_bytes(ix),
            });
        }

        Ok(ServerMetrics {
            active_connections,
            max_connections,
            active_count,
            idle_count,
            waiting_count,
            cache_hit_ratio,
            db_size: format_bytes(total_data + total_index),
            data_size: format_bytes(total_data),
            index_size: format_bytes(total_index),
            tps,
            avg_latency_ms: 0.0,
            sessions,
            top_tables,
        })
    }

    async fn cancel_session(&self, pid: i32, terminate: bool) -> AdapterResult<bool> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        let pid_u64 = u64::from(pid as u32);
        if pid_u64 == 0 {
            return Err(AdapterError::Query(
                tr("无效的 MySQL 会话 ID", "Invalid MySQL session ID").into(),
            ));
        }
        self.kill_session_unchecked(pid_u64, terminate).await
    }

    async fn cancel_active_queries(&self) -> AdapterResult<usize> {
        let ids: Vec<u32> = self
            .active_conn_ids
            .lock()
            .map(|list| list.clone())
            .unwrap_or_default();
        let mut count = 0usize;
        for id in ids {
            if self.kill_session_unchecked(u64::from(id), false).await.is_ok() {
                count += 1;
            }
        }
        Ok(count)
    }

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        crate::switch_database_via_factory(self, database)
    }
}

impl MySqlAdapter {
    async fn kill_session_unchecked(&self, pid: u64, terminate: bool) -> AdapterResult<bool> {
        let mut conn = self.get_conn().await?;
        let stmt = if terminate {
            format!("KILL {pid}")
        } else {
            format!("KILL QUERY {pid}")
        };
        conn.query_drop(&stmt)
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        Ok(true)
    }
}

pub struct MySqlSession {
    config: ConnectionConfig,
    pool: mysql_async::Pool,
    conn: tokio::sync::Mutex<Option<mysql_async::Conn>>,
    conn_id: Arc<std::sync::atomic::AtomicU32>,
    in_tx: std::sync::atomic::AtomicBool,
}

impl Drop for MySqlSession {
    fn drop(&mut self) {
        if self.in_tx.load(std::sync::atomic::Ordering::Acquire) {
            if let Ok(mut guard) = self.conn.try_lock() {
                if let Some(mut conn) = guard.take() {
                    if let Ok(handle) = tokio::runtime::Handle::try_current() {
                        handle.spawn(async move {
                            let _ = conn.query_drop("ROLLBACK").await;
                            let _ = conn.disconnect().await;
                        });
                    }
                }
            }
        }
    }
}

#[async_trait]
impl SqlSession for MySqlSession {
    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        let trimmed = sql.trim();
        let tx_kind = velodb_core::classify_tx_statement(trimmed);
        let enforce_ro = self.config.read_only || read_only_override;
        let allow_ro_rollback = matches!(tx_kind, Some(velodb_core::TxStatementKind::Rollback))
            && self.in_tx.load(std::sync::atomic::Ordering::Acquire);
        if enforce_ro && !is_read_only_sql(trimmed) && !allow_ro_rollback {
            return Err(AdapterError::ReadOnlyViolation);
        }

        let started = Instant::now();
        let mut guard = self.conn.lock().await;
        let conn = guard
            .as_mut()
            .ok_or_else(|| AdapterError::Connection("SQL session is closed".into()))?;
        self.conn_id
            .store(conn.id(), std::sync::atomic::Ordering::Release);

        if let Some(kind) = tx_kind {
            conn.query_drop(trimmed).await.map_err(mysql_query_error)?;
            match kind {
                velodb_core::TxStatementKind::Begin => {
                    self.in_tx.store(true, std::sync::atomic::Ordering::Release);
                }
                velodb_core::TxStatementKind::Commit | velodb_core::TxStatementKind::Rollback => {
                    self.in_tx.store(false, std::sync::atomic::Ordering::Release);
                }
            }
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            return Ok(QueryResult {
                columns: Vec::new(),
                column_types: Vec::new(),
                rows: RowStore::new(),
                affected_rows: 0,
                elapsed_ms,
                message: format!("✓ {trimmed} ({elapsed_ms:.1} ms)"),
            });
        }

        if enforce_ro && !self.in_tx.load(std::sync::atomic::Ordering::Acquire) {
            let mut opts = TxOpts::default();
            opts.with_readonly(true);
            let mut tx = conn.start_transaction(opts).await.map_err(mysql_query_error)?;
            let result = tx.exec_iter(trimmed, ()).await.map_err(mysql_query_error)?;
            let rows = collect_query_result(result, started).await?;
            tx.rollback().await.map_err(mysql_query_error)?;
            return Ok(rows);
        }

        let result = conn.query_iter(trimmed).await.map_err(mysql_query_error)?;
        collect_query_result(result, started).await
    }

    async fn begin_tx(&self) -> AdapterResult<()> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        let mut guard = self.conn.lock().await;
        let conn = guard
            .as_mut()
            .ok_or_else(|| AdapterError::Connection("SQL session is closed".into()))?;
        conn.query_drop("START TRANSACTION")
            .await
            .map_err(mysql_query_error)?;
        self.in_tx.store(true, std::sync::atomic::Ordering::Release);
        Ok(())
    }

    async fn commit_tx(&self) -> AdapterResult<()> {
        let mut guard = self.conn.lock().await;
        let conn = guard
            .as_mut()
            .ok_or_else(|| AdapterError::Connection("SQL session is closed".into()))?;
        conn.query_drop("COMMIT").await.map_err(mysql_query_error)?;
        self.in_tx.store(false, std::sync::atomic::Ordering::Release);
        Ok(())
    }

    async fn rollback_tx(&self) -> AdapterResult<()> {
        let mut guard = self.conn.lock().await;
        let conn = guard
            .as_mut()
            .ok_or_else(|| AdapterError::Connection("SQL session is closed".into()))?;
        conn.query_drop("ROLLBACK")
            .await
            .map_err(mysql_query_error)?;
        self.in_tx.store(false, std::sync::atomic::Ordering::Release);
        Ok(())
    }

    async fn cancel_active(&self) -> AdapterResult<bool> {
        let id = self.conn_id.load(std::sync::atomic::Ordering::Acquire);
        if id == 0 {
            return Ok(false);
        }
        let mut killer = self
            .pool
            .get_conn()
            .await
            .map_err(|e| AdapterError::Connection(e.to_string()))?;
        let stmt = format!("KILL QUERY {id}");
        Ok(killer.query_drop(&stmt).await.is_ok())
    }

    fn in_transaction(&self) -> bool {
        self.in_tx.load(std::sync::atomic::Ordering::Acquire)
    }
}
