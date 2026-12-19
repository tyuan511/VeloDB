mod decode;
mod schema;
#[cfg(test)]
mod tests;

use crate::*;
use decode::{column_decoders, parse_explain_node, pg_row_values, query_error, query_rows};
use deadpool_postgres::{Config as PoolConfig, ManagerConfig, Pool, RecyclingMethod, Runtime};
use futures_util::TryStreamExt;
use native_tls::TlsConnector;
use postgres_native_tls::MakeTlsConnector;
use std::time::Instant;
use tokio_postgres::types::{ToSql, Type};
use tokio_postgres::{error::SqlState, NoTls, RowStream};
use velodb_core::sql_dialect::{
    is_postgres_read_only_sql as is_read_only_sql, postgres_quote_ident as quote_ident,
    staged_statement_for_driver,
};

pub use velodb_core::sql_dialect::{
    export_rows, export_rows_for_driver, format_sql, generate_staged_sql,
    is_explainable_read_only_sql, postgres_quote_ident as quote_ident_pub,
    postgres_sql_literal as sql_literal,
};

pub struct PostgresAdapter {
    config: ConnectionConfig,
    pool: Pool,
    active_cancels: Arc<std::sync::Mutex<Vec<(u64, tokio_postgres::CancelToken)>>>,
    next_cancel_id: std::sync::atomic::AtomicU64,
    fallback_key_cache: std::sync::Mutex<std::collections::HashMap<(String, String), Vec<String>>>,
    server_version_num: std::sync::OnceLock<u32>,
}

struct PgCancelGuard {
    id: u64,
    list: Arc<std::sync::Mutex<Vec<(u64, tokio_postgres::CancelToken)>>>,
}

impl Drop for PgCancelGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.list.lock() {
            guard.retain(|(id, _)| *id != self.id);
        }
    }
}

impl PostgresAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let mut pg_cfg = PoolConfig::new();
        pg_cfg.host = Some(config.host.clone());
        pg_cfg.port = Some(config.port);
        pg_cfg.dbname = Some(if config.database.trim().is_empty() {
            "postgres".to_string()
        } else {
            config.database.clone()
        });
        pg_cfg.user = Some(config.username.clone());
        if !config.password.is_empty() {
            pg_cfg.password = Some(config.password.clone());
        }
        pg_cfg.manager = Some(ManagerConfig {
            recycling_method: RecyclingMethod::Fast,
        });
        // Cap pool size for desktop usage (instead of deadpool's default `logical_cpus * 2`).
        pg_cfg.pool = Some(deadpool_postgres::PoolConfig::new(6));

        pg_cfg.ssl_mode = Some(match config.ssl_mode {
            SslMode::Disable => deadpool_postgres::SslMode::Disable,
            SslMode::Prefer => deadpool_postgres::SslMode::Prefer,
            SslMode::Require | SslMode::VerifyFull => deadpool_postgres::SslMode::Require,
        });
        let pool = match config.ssl_mode {
            SslMode::Disable => pg_cfg.create_pool(Some(Runtime::Tokio1), NoTls),
            SslMode::Prefer | SslMode::Require => {
                let tls = TlsConnector::builder()
                    .danger_accept_invalid_certs(true)
                    .build()
                    .map_err(|e| AdapterError::Connection(format!("TLS init failed: {e}")))?;
                pg_cfg.create_pool(Some(Runtime::Tokio1), MakeTlsConnector::new(tls))
            }
            SslMode::VerifyFull => {
                let tls = TlsConnector::builder()
                    .build()
                    .map_err(|e| AdapterError::Connection(format!("TLS init failed: {e}")))?;
                pg_cfg.create_pool(Some(Runtime::Tokio1), MakeTlsConnector::new(tls))
            }
        }
        .map_err(|e| AdapterError::Connection(format!("Failed to create pool: {e}")))?;

        Ok(Self {
            config,
            pool,
            active_cancels: Arc::new(std::sync::Mutex::new(Vec::new())),
            next_cancel_id: std::sync::atomic::AtomicU64::new(1),
            fallback_key_cache: std::sync::Mutex::new(std::collections::HashMap::new()),
            server_version_num: std::sync::OnceLock::new(),
        })
    }

    async fn resolve_fallback_order_keys(
        &self,
        client: &tokio_postgres::Client,
        schema: &str,
        table: &str,
        columns: &[ColumnDef],
    ) -> Vec<String> {
        let cache_eligible = schema != "pg_temp";
        if cache_eligible {
            if let Ok(cache) = self.fallback_key_cache.lock() {
                if let Some(cached) = cache.get(&(schema.to_string(), table.to_string())) {
                    return cached.clone();
                }
            }
        }

        let unique_cols: Option<Vec<String>> = client
            .query_opt(
                "SELECT array_agg(a.attname ORDER BY k.ord)::text[]
                 FROM pg_class c
                 JOIN pg_namespace n ON n.oid = c.relnamespace
                 JOIN pg_index ix ON ix.indrelid = c.oid
                 JOIN unnest(ix.indkey) WITH ORDINALITY AS k(attnum, ord) ON true
                 JOIN pg_attribute a ON a.attrelid = c.oid AND a.attnum = k.attnum
                 WHERE (($1 = 'pg_temp' AND n.oid = pg_my_temp_schema()) OR n.nspname = $1)
                   AND c.relname = $2
                   AND ix.indisunique
                   AND ix.indisvalid
                   AND ix.indpred IS NULL
                   AND NOT EXISTS (
                       SELECT 1
                       FROM unnest(ix.indkey) AS u(attnum)
                       LEFT JOIN pg_attribute pa ON pa.attrelid = c.oid AND pa.attnum = u.attnum
                       WHERE u.attnum <= 0 OR pa.attnotnull IS NOT TRUE
                   )
                 GROUP BY ix.indexrelid
                 ORDER BY count(*) ASC, ix.indexrelid ASC
                 LIMIT 1",
                &[&schema, &table],
            )
            .await
            .ok()
            .flatten()
            .and_then(|r| r.get::<_, Option<Vec<String>>>(0));

        let keys = if let Some(cols) = unique_cols.filter(|c| !c.is_empty()) {
            cols
        } else {
            let relkind: Option<String> = client
                .query_opt(
                    "SELECT c.relkind::text
                     FROM pg_class c
                     JOIN pg_namespace n ON n.oid = c.relnamespace
                     WHERE (($1 = 'pg_temp' AND n.oid = pg_my_temp_schema()) OR n.nspname = $1)
                       AND c.relname = $2",
                    &[&schema, &table],
                )
                .await
                .ok()
                .flatten()
                .map(|r| r.get::<_, String>(0));
            let has_col = |name: &str| columns.iter().any(|c| c.name == name);
            match relkind.as_deref() {
                Some("r" | "m") if self.config.driver == DbDriver::Cockroachdb => {
                    if has_col("rowid") {
                        Vec::new()
                    } else {
                        vec!["rowid".to_string()]
                    }
                }
                Some("r" | "m") if !has_col("ctid") => vec!["ctid".to_string()],
                Some("p") if !has_col("tableoid") && !has_col("ctid") => {
                    vec!["tableoid".to_string(), "ctid".to_string()]
                }
                _ => Vec::new(),
            }
        };

        if cache_eligible {
            if let Ok(mut cache) = self.fallback_key_cache.lock() {
                if cache.len() >= 256 {
                    cache.clear();
                }
                cache.insert((schema.to_string(), table.to_string()), keys.clone());
            }
        }
        keys
    }

    async fn get_client(&self) -> AdapterResult<deadpool_postgres::Object> {
        self.pool
            .get()
            .await
            .map_err(|e| AdapterError::Connection(e.to_string()))
    }

    /// Numeric server version (`120007` for 12.7), fetched once per adapter.
    /// PostgreSQL-compatible forks expose the same `SHOW` setting; when it cannot be
    /// read we assume a modern catalog.
    pub(super) async fn server_version_num(&self, client: &deadpool_postgres::Client) -> u32 {
        if let Some(v) = self.server_version_num.get() {
            return *v;
        }
        let parsed = client
            .query_one("SHOW server_version_num", &[])
            .await
            .ok()
            .and_then(|row| row.try_get::<_, String>(0).ok())
            .and_then(|s| s.trim().parse::<u32>().ok());
        match parsed {
            Some(v) => {
                let _ = self.server_version_num.set(v);
                v
            }
            None => u32::MAX,
        }
    }

    /// Resolve result types before requesting any rows. A one-shot typed query
    /// can block fetching an unknown type behind its own pending data.
    async fn page_stream(
        client: &deadpool_postgres::Object,
        mut sql: String,
        query: &TableDataQuery,
    ) -> AdapterResult<RowStream> {
        let limit = query.limit.saturating_add(1);
        // Keep user-written predicates independent of our pagination parameters.
        // In particular, a literal or reference containing `$1` keeps its meaning.
        if query
            .where_clause
            .as_deref()
            .is_some_and(|w| w.contains('$'))
        {
            sql.push_str(&format!(" LIMIT {limit} OFFSET {}", query.offset));
            return client
                .query_raw(&sql, std::iter::empty::<&(dyn ToSql + Sync)>())
                .await
                .map_err(query_error);
        }

        let limit =
            i64::try_from(limit).map_err(|_| AdapterError::Query("LIMIT exceeds bigint".into()))?;
        let offset = i64::try_from(query.offset)
            .map_err(|_| AdapterError::Query("OFFSET exceeds bigint".into()))?;
        sql.push_str(" LIMIT $1 OFFSET $2");
        let params: [&(dyn ToSql + Sync); 2] = [&limit, &offset];
        let types = [Type::INT8, Type::INT8];
        // Bound the number of distinct browse statements retained per connection.
        if client.statement_cache.size() >= 32 {
            client.statement_cache.clear();
        }
        let stmt = client
            .prepare_typed_cached(&sql, &types)
            .await
            .map_err(query_error)?;
        match client.query_raw(&stmt, params).await {
            // The server can invalidate a prepared result shape after ALTER TABLE,
            // or forget a statement after DEALLOCATE. A bind failure precedes execution.
            Err(e)
                if matches!(
                    e.code(),
                    Some(&SqlState::FEATURE_NOT_SUPPORTED | &SqlState::INVALID_SQL_STATEMENT_NAME)
                ) =>
            {
                client.statement_cache.remove(&sql, &types);
                let stmt = client
                    .prepare_typed_cached(&sql, &types)
                    .await
                    .map_err(query_error)?;
                client.query_raw(&stmt, params).await.map_err(query_error)
            }
            result => result.map_err(query_error),
        }
    }
}

/// Columns worth scanning when a bare term is typed into the WHERE bar. Binary and geometric
/// values cast to opaque text (hex, coordinate pairs) that only produces false matches while
/// still costing a per-row cast.
fn is_text_searchable_type(data_type: &str) -> bool {
    !matches!(
        data_type.trim().to_ascii_lowercase().as_str(),
        "bytea"
            | "bytea[]"
            | "_bytea"
            | "oid"
            | "oid[]"
            | "_oid"
            | "oidvector"
            | "point"
            | "point[]"
            | "_point"
            | "lseg"
            | "_lseg"
            | "box"
            | "_box"
            | "path"
            | "_path"
            | "polygon"
            | "_polygon"
            | "circle"
            | "_circle"
    )
}

#[async_trait]
impl DatabaseAdapter for PostgresAdapter {
    fn driver(&self) -> DbDriver {
        self.config.driver
    }

    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        let client = self.get_client().await?;
        let row = client
            .query_typed_one("SELECT version()", &[])
            .await
            .map_err(query_error)?;
        let rtt_ms = start.elapsed().as_millis() as u64;
        let full: String = row.get(0);
        let short = full
            .split(" on ")
            .next()
            .unwrap_or(&full)
            .split(',')
            .next()
            .unwrap_or(&full)
            .to_string();
        Ok(ConnectionTestInfo {
            server_version: short,
            rtt_ms,
        })
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        self.list_databases_impl().await
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        self.list_schemas_impl().await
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
        let start = Instant::now();
        let client = self.get_client().await?;
        let fq = format!("{}.{}", quote_ident(&query.schema), quote_ident(&query.table));

        let projection = if columns.is_empty() {
            "*".to_owned()
        } else {
            columns.iter().map(|c| quote_ident(&c.name)).collect::<Vec<_>>().join(", ")
        };
        let mut sql = format!("SELECT {projection} FROM {fq}");
        if let Some(w) = &query.where_clause {
            let trimmed = w.trim();
            if !trimmed.is_empty() {
                let upper = trimmed.to_uppercase();
                let is_sql_expr = trimmed.contains('=')
                    || trimmed.contains('>')
                    || trimmed.contains('<')
                    || upper.contains(" LIKE ")
                    || upper.contains(" ILIKE ")
                    || upper.contains(" IS ")
                    || upper.contains(" IN ")
                    || upper.contains(" AND ")
                    || upper.contains(" OR ");
                if is_sql_expr {
                    sql.push_str(&format!(" WHERE {trimmed}"));
                } else {
                    let esc = trimmed.replace('\'', "''");
                    let preds: Vec<String> = columns
                        .iter()
                        .filter(|c| is_text_searchable_type(&c.data_type))
                        .map(|c| format!("{}::text ILIKE '%{esc}%'", quote_ident(&c.name)))
                        .collect();
                    if !preds.is_empty() {
                        sql.push_str(&format!(" WHERE ({})", preds.join(" OR ")));
                    }
                }
            }
        }

        let fallback_keys = if columns.iter().any(|c| c.is_pk) {
            Vec::new()
        } else {
            self.resolve_fallback_order_keys(&client, &query.schema, &query.table, columns)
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

        let params: &[(&(dyn ToSql + Sync), Type)] = &[
            (&query.schema, Type::NAME),
            (&query.table, Type::NAME),
        ];
        // Consume the row stream while the estimate is in flight on the same connection.
        let read_page = async {
            let stream = Self::page_stream(&client, sql, query).await?;
            let mut stream = std::pin::pin!(stream);
            let mut rows = RowStore::with_capacity(query.limit.min(2048), columns.len().max(4), 4096);
            let mut decoders = None;
            let mut has_more = false;
            while let Some(row) = stream.try_next().await.map_err(query_error)? {
                if rows.len() < query.limit {
                    let decoders = decoders.get_or_insert_with(|| column_decoders(row.columns()));
                    rows.push_row(pg_row_values(&row, decoders));
                } else {
                    has_more = true;
                }
            }
            Ok::<_, AdapterError>((rows, has_more))
        };
        let where_empty = query
            .where_clause
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty();
        let (page, estimate) = if where_empty {
            let (p, est) = tokio::join!(
                read_page,
                client.query_typed_opt(
                    "SELECT GREATEST(c.reltuples, 0)::bigint
                     FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace
                     WHERE n.nspname = $1 AND c.relname = $2",
                    params,
                ),
            );
            (p, est.ok().flatten())
        } else {
            (read_page.await, None)
        };
        let (rows, has_more) = page?;
        let total_estimate = if !has_more {
            (query.offset + rows.len()) as i64
        } else if where_empty {
            estimate
                .map(|r| r.get::<_, i64>(0))
                .filter(|&n| n > 0)
                .unwrap_or(0)
        } else {
            0
        };

        Ok(TablePage {
            rows,
            has_more,
            total_estimate,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }

    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        let enforce_ro = self.config.read_only || read_only_override;
        if enforce_ro && !is_read_only_sql(sql) {
            return Err(AdapterError::ReadOnlyViolation);
        }

        let start = Instant::now();
        let mut client = self.get_client().await?;
        let cancel_id = self
            .next_cancel_id
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Ok(mut list) = self.active_cancels.lock() {
            list.push((cancel_id, client.cancel_token()));
        }
        let _cancel_guard = PgCancelGuard {
            id: cancel_id,
            list: Arc::clone(&self.active_cancels),
        };
        let trimmed = sql.trim();

        if is_read_only_sql(trimmed) {
            if enforce_ro {
                let tx = client.build_transaction().read_only(true).start().await.map_err(query_error)?;
                let result = query_rows(tx.client(), trimmed, start).await?;
                tx.rollback().await.map_err(query_error)?;
                return Ok(result);
            }
            query_rows(&client, trimmed, start).await
        } else {
            let affected = client
                .execute(trimmed, &[])
                .await
                .map_err(query_error)?;
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            Ok(QueryResult {
                columns: Vec::new(),
                column_types: Vec::new(),
                rows: RowStore::new(),
                affected_rows: affected,
                elapsed_ms,
                message: format!("✓ Statement executed ({affected} rows affected) in {elapsed_ms:.1} ms."),
            })
        }
    }

    async fn open_sql_session(&self) -> AdapterResult<Arc<dyn SqlSession>> {
        let client = self.get_client().await?;
        Ok(Arc::new(PgSqlSession {
            config: self.config.clone(),
            client: tokio::sync::Mutex::new(Some(client)),
            in_tx: std::sync::atomic::AtomicBool::new(false),
            active_cancel: Arc::new(std::sync::Mutex::new(None)),
        }))
    }

    async fn explain_sql(&self, sql: &str) -> AdapterResult<ExplainPlan> {
        let mut client = self.get_client().await?;
        let clean = sql.trim().trim_end_matches(';');
        if self.config.driver == DbDriver::Cockroachdb {
            let start = Instant::now();
            let explain_stmt = if clean.to_uppercase().starts_with("EXPLAIN") {
                clean.to_string()
            } else {
                format!("EXPLAIN {clean}")
            };
            let rows = client.query(&explain_stmt, &[]).await.map_err(query_error)?;
            let lines: Vec<String> = rows
                .into_iter()
                .filter_map(|r| r.try_get::<_, String>(0).ok())
                .collect();
            let raw_json = lines.join("\n");
            let nodes = lines
                .into_iter()
                .filter(|l| !l.trim().is_empty())
                .map(|line| {
                    let indent = line.len() - line.trim_start().len();
                    let trimmed = line.trim();
                    let (op, detail) = trimmed.split_once(' ').unwrap_or((trimmed, ""));
                    ExplainNode {
                        depth: indent / 2,
                        operation: op.to_string(),
                        detail: detail.to_string(),
                        actual_rows: "-".to_string(),
                        time_pct: 0.0,
                        time_ms: "-".to_string(),
                        is_warn: false,
                    }
                })
                .collect();
            return Ok(ExplainPlan {
                total_time_ms: start.elapsed().as_secs_f64() * 1000.0,
                planning_time_ms: 0.0,
                shared_hit_blocks: 0,
                warnings: 0,
                nodes,
                raw_json,
            });
        }
        let inner = velodb_core::strip_explain_prefix(clean);
        // Only run `ANALYZE` for pure read-only queries on writable connections;
        // for DML / data-modifying CTEs or read-only connections, plan without executing side effects.
        let use_analyze = !self.config.read_only && is_explainable_read_only_sql(inner);
        let explain_stmt = if use_analyze {
            format!("EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) {inner}")
        } else {
            format!("EXPLAIN (FORMAT JSON) {inner}")
        };

        let mut transaction = client.build_transaction();
        if self.config.read_only {
            transaction = transaction.read_only(true);
        }
        let tx = transaction.start().await.map_err(query_error)?;
        let row = tx
            .query_one(&explain_stmt, &[])
            .await
            .map_err(query_error)?;
        let _ = tx.rollback().await;

        let json_val: serde_json::Value = row.try_get(0).map_err(query_error)?;
        let raw_json = serde_json::to_string_pretty(&json_val).unwrap_or_default();
        let top = json_val
            .as_array()
            .and_then(|a| a.first())
            .ok_or_else(|| AdapterError::Query("Unexpected EXPLAIN JSON format".into()))?;

        let total_time_ms = top
            .get("Execution Time")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let planning_time_ms = top
            .get("Planning Time")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let shared_hit_blocks = top
            .get("Plan")
            .and_then(|p| p.get("Shared Hit Blocks"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0);

        let mut nodes = Vec::new();
        let mut warnings = 0;
        if let Some(plan) = top.get("Plan") {
            parse_explain_node(plan, 0, total_time_ms.max(0.01), &mut nodes, &mut warnings);
        }

        Ok(ExplainPlan {
            total_time_ms,
            planning_time_ms,
            shared_hit_blocks,
            warnings,
            nodes,
            raw_json,
        })
    }

    async fn commit_staged_changes(&self, changes: &[StagedChange]) -> AdapterResult<u64> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        if changes.is_empty() {
            return Ok(0);
        }
        let mut client = self.get_client().await?;
        let tx = client
            .transaction()
            .await
            .map_err(query_error)?;

        let mut affected = 0u64;
        for ch in changes {
            let stmt = staged_statement_for_driver(DbDriver::Postgres, ch);
            let n = tx
                .execute(&stmt, &[])
                .await
                .map_err(|e| AdapterError::Query(format!("Commit failed on `{stmt}`: {e}")))?;
            affected += n;
        }
        tx.commit()
            .await
            .map_err(query_error)?;
        Ok(affected)
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        let client = self.get_client().await?;

        // Pipeline all 4 catalog/stat queries concurrently over the same PG connection
        // using query_typed to avoid sequential round-trips (8 RTTs -> 1 pipelined round).
        let (conn_res, db_res, sess_res, storage_res) = tokio::join!(
            client.query_typed_one(
                "SELECT
                    COUNT(*)::bigint AS total,
                    COUNT(*) FILTER (WHERE state = 'active')::bigint AS active,
                    COUNT(*) FILTER (WHERE state = 'idle')::bigint AS idle,
                    COUNT(*) FILTER (WHERE wait_event IS NOT NULL AND state = 'active')::bigint AS waiting,
                    (SELECT setting::bigint FROM pg_settings WHERE name = 'max_connections') AS max_conn
                 FROM pg_stat_activity",
                &[],
            ),
            client.query_typed_one(
                "SELECT
                    CASE WHEN (blks_hit + blks_read) = 0 THEN 100.0
                         ELSE ROUND((blks_hit::numeric / (blks_hit + blks_read)) * 100.0, 2)::float8
                    END AS hit_ratio,
                    pg_size_pretty(pg_database_size(current_database())) AS db_size,
                    (xact_commit + xact_rollback)::bigint AS xacts
                 FROM pg_stat_database
                 WHERE datname = current_database()",
                &[],
            ),
            client.query_typed(
                "SELECT
                    pid,
                    COALESCE(usename, 'system') AS usename,
                    COALESCE(state, 'unknown') AS state,
                    COALESCE(ROUND(EXTRACT(EPOCH FROM (now() - query_start))::numeric, 1)::text || 's', '0.0s') AS dur,
                    COALESCE(LEFT(query, 240), '') AS query
                 FROM pg_stat_activity
                 WHERE pid <> pg_backend_pid()
                 ORDER BY query_start DESC NULLS LAST
                 LIMIT 30",
                &[],
            ),
            client.query_typed(
                "SELECT
                    schemaname,
                    relname,
                    pg_size_pretty(pg_total_relation_size(relid)) AS total_size,
                    pg_size_pretty(pg_relation_size(relid)) AS data_size,
                    pg_size_pretty(pg_indexes_size(relid)) AS idx_size
                 FROM pg_stat_user_tables
                 ORDER BY pg_total_relation_size(relid) DESC
                 LIMIT 10",
                &[],
            ),
        );

        let conn_row = conn_res.map_err(query_error)?;
        let db_row = db_res.map_err(query_error)?;
        let sess_rows = sess_res.unwrap_or_default();

        let sessions = sess_rows
            .into_iter()
            .map(|r| SessionInfo {
                pid: r.get(0),
                username: r.get(1),
                state: r.get(2),
                duration: r.get(3),
                query: r.get(4),
            })
            .collect();

        let storage_rows = storage_res.unwrap_or_default();

        let top_tables = storage_rows
            .into_iter()
            .map(|r| TableStorageInfo {
                schema: r.get(0),
                name: r.get(1),
                total_size: r.get(2),
                data_size: r.get(3),
                index_size: r.get(4),
            })
            .collect();

        Ok(ServerMetrics {
            active_connections: conn_row.get(0),
            active_count: conn_row.get(1),
            idle_count: conn_row.get(2),
            waiting_count: conn_row.get(3),
            max_connections: conn_row.get(4),
            cache_hit_ratio: db_row.get(0),
            db_size: db_row.get(1),
            data_size: "-".to_string(),
            index_size: "-".to_string(),
            tps: db_row.get::<_, i64>(2).min(99999),
            avg_latency_ms: 4.2,
            sessions,
            top_tables,
        })
    }

    async fn cancel_session(&self, pid: i32, terminate: bool) -> AdapterResult<bool> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        let client = self.get_client().await?;
        let fn_name = if terminate {
            "pg_terminate_backend"
        } else {
            "pg_cancel_backend"
        };
        let row = client
            .query_one(&format!("SELECT {fn_name}($1)"), &[&pid])
            .await
            .map_err(query_error)?;
        Ok(row.get(0))
    }

    async fn cancel_active_queries(&self) -> AdapterResult<usize> {
        let tokens: Vec<tokio_postgres::CancelToken> = self
            .active_cancels
            .lock()
            .map(|list| list.iter().map(|(_, t)| t.clone()).collect())
            .unwrap_or_default();
        let mut count = 0usize;
        for token in tokens {
            let res = match self.config.ssl_mode {
                SslMode::Disable => token.cancel_query(NoTls).await,
                SslMode::Prefer | SslMode::Require => {
                    if let Ok(tls) = TlsConnector::builder()
                        .danger_accept_invalid_certs(true)
                        .build()
                    {
                        token.cancel_query(MakeTlsConnector::new(tls)).await
                    } else {
                        token.cancel_query(NoTls).await
                    }
                }
                SslMode::VerifyFull => {
                    if let Ok(tls) = TlsConnector::builder().build() {
                        token.cancel_query(MakeTlsConnector::new(tls)).await
                    } else {
                        token.cancel_query(NoTls).await
                    }
                }
            };
            if res.is_ok() {
                count += 1;
            }
        }
        Ok(count)
    }

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        crate::switch_database_via_factory(self, database)
    }
}

struct PgSessionCancelClear(Arc<std::sync::Mutex<Option<tokio_postgres::CancelToken>>>);

impl Drop for PgSessionCancelClear {
    fn drop(&mut self) {
        if let Ok(mut g) = self.0.lock() {
            *g = None;
        }
    }
}

pub struct PgSqlSession {
    config: ConnectionConfig,
    client: tokio::sync::Mutex<Option<deadpool_postgres::Object>>,
    in_tx: std::sync::atomic::AtomicBool,
    active_cancel: Arc<std::sync::Mutex<Option<tokio_postgres::CancelToken>>>,
}

impl Drop for PgSqlSession {
    fn drop(&mut self) {
        // Never return a connection with an open transaction back to the pool.
        if self.in_tx.load(std::sync::atomic::Ordering::Acquire) {
            if let Ok(mut guard) = self.client.try_lock() {
                if let Some(obj) = guard.take() {
                    let _ = deadpool_postgres::Object::take(obj);
                }
            }
        }
    }
}

#[async_trait]
impl SqlSession for PgSqlSession {
    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        let trimmed = sql.trim();
        let tx_kind = velodb_core::classify_tx_statement(trimmed);
        let enforce_ro = self.config.read_only || read_only_override;
        let is_ro_stmt = is_read_only_sql(trimmed);
        let allow_ro_rollback = matches!(tx_kind, Some(velodb_core::TxStatementKind::Rollback))
            && self.in_tx.load(std::sync::atomic::Ordering::Acquire);
        if enforce_ro && !is_ro_stmt && !allow_ro_rollback {
            return Err(AdapterError::ReadOnlyViolation);
        }

        let start = Instant::now();
        let mut guard = self.client.lock().await;
        let client = guard
            .as_mut()
            .ok_or_else(|| AdapterError::Connection("SQL session is closed".into()))?;
        if let Ok(mut c) = self.active_cancel.lock() {
            *c = Some(client.cancel_token());
        }
        let _clear = PgSessionCancelClear(Arc::clone(&self.active_cancel));

        if let Some(kind) = tx_kind {
            client.batch_execute(trimmed).await.map_err(query_error)?;
            match kind {
                velodb_core::TxStatementKind::Begin => {
                    self.in_tx.store(true, std::sync::atomic::Ordering::Release);
                }
                velodb_core::TxStatementKind::Commit | velodb_core::TxStatementKind::Rollback => {
                    self.in_tx.store(false, std::sync::atomic::Ordering::Release);
                }
            }
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            return Ok(QueryResult {
                columns: Vec::new(),
                column_types: Vec::new(),
                rows: RowStore::new(),
                affected_rows: 0,
                elapsed_ms,
                message: format!("✓ {trimmed} ({elapsed_ms:.1} ms)"),
            });
        }

        if is_ro_stmt {
            if enforce_ro && !self.in_tx.load(std::sync::atomic::Ordering::Acquire) {
                let tx = client
                    .build_transaction()
                    .read_only(true)
                    .start()
                    .await
                    .map_err(query_error)?;
                let result = query_rows(tx.client(), trimmed, start).await?;
                tx.rollback().await.map_err(query_error)?;
                return Ok(result);
            }
            query_rows(client, trimmed, start).await
        } else {
            let affected = client.execute(trimmed, &[]).await.map_err(query_error)?;
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            Ok(QueryResult {
                columns: Vec::new(),
                column_types: Vec::new(),
                rows: RowStore::new(),
                affected_rows: affected,
                elapsed_ms,
                message: format!(
                    "✓ Statement executed ({affected} rows affected) in {elapsed_ms:.1} ms."
                ),
            })
        }
    }

    async fn begin_tx(&self) -> AdapterResult<()> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        let mut guard = self.client.lock().await;
        let client = guard
            .as_mut()
            .ok_or_else(|| AdapterError::Connection("SQL session is closed".into()))?;
        client.batch_execute("BEGIN").await.map_err(query_error)?;
        self.in_tx.store(true, std::sync::atomic::Ordering::Release);
        Ok(())
    }

    async fn commit_tx(&self) -> AdapterResult<()> {
        let mut guard = self.client.lock().await;
        let client = guard
            .as_mut()
            .ok_or_else(|| AdapterError::Connection("SQL session is closed".into()))?;
        client.batch_execute("COMMIT").await.map_err(query_error)?;
        self.in_tx.store(false, std::sync::atomic::Ordering::Release);
        Ok(())
    }

    async fn rollback_tx(&self) -> AdapterResult<()> {
        let mut guard = self.client.lock().await;
        let client = guard
            .as_mut()
            .ok_or_else(|| AdapterError::Connection("SQL session is closed".into()))?;
        client.batch_execute("ROLLBACK").await.map_err(query_error)?;
        self.in_tx.store(false, std::sync::atomic::Ordering::Release);
        Ok(())
    }

    async fn cancel_active(&self) -> AdapterResult<bool> {
        let token = self.active_cancel.lock().ok().and_then(|g| g.clone());
        let Some(token) = token else {
            return Ok(false);
        };
        let res = match self.config.ssl_mode {
            SslMode::Disable => token.cancel_query(NoTls).await,
            SslMode::Prefer | SslMode::Require => {
                if let Ok(tls) = TlsConnector::builder()
                    .danger_accept_invalid_certs(true)
                    .build()
                {
                    token.cancel_query(MakeTlsConnector::new(tls)).await
                } else {
                    token.cancel_query(NoTls).await
                }
            }
            SslMode::VerifyFull => {
                if let Ok(tls) = TlsConnector::builder().build() {
                    token.cancel_query(MakeTlsConnector::new(tls)).await
                } else {
                    token.cancel_query(NoTls).await
                }
            }
        };
        Ok(res.is_ok())
    }

    fn in_transaction(&self) -> bool {
        self.in_tx.load(std::sync::atomic::Ordering::Acquire)
    }
}
