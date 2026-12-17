use crate::doc_common::{
    ensure_read_only_sql, is_select_like_sql, json_value_to_cell, require_driver_uri,
};
use crate::*;
use velodb_core::i18n::tr;
use velodb_core::tf;
use reqwest::Client;
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

pub struct ClickHouseAdapter {
    config: ConnectionConfig,
    client: Client,
    base_url: String,
    username: String,
    password: String,
    database: String,
    active_query_ids: std::sync::Mutex<std::collections::HashMap<i32, String>>,
    sorting_key_cache: std::sync::Mutex<std::collections::HashMap<(String, String), Vec<String>>>,
}

impl ClickHouseAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let raw_uri = require_driver_uri(&config)?;
        let parsed = url::Url::parse(raw_uri).map_err(|e| {
            AdapterError::InvalidConfig(tf!(
                "无效 ClickHouse URI: {e}",
                "Invalid ClickHouse URI: {e}"
            ))
        })?;
        let http_scheme = match parsed.scheme().to_ascii_lowercase().as_str() {
            "clickhouse+https" | "https" => "https",
            _ => "http",
        };
        let host = parsed.host_str().ok_or_else(|| {
            AdapterError::InvalidConfig(
                tr(
                    "ClickHouse URI 缺少主机地址",
                    "ClickHouse URI is missing a host",
                )
                .into(),
            )
        })?;
        let port = parsed.port().unwrap_or(if http_scheme == "https" { 8443 } else { 8123 });
        let base_url = format!("{http_scheme}://{host}:{port}/");
        let username = if !config.username.is_empty() {
            config.username.clone()
        } else {
            "default".to_string()
        };
        let password = config.password.clone();
        let database = if !config.database.is_empty() {
            config.database.clone()
        } else {
            "default".to_string()
        };
        let client = Client::builder()
            .timeout(Duration::from_secs(60))
            .pool_max_idle_per_host(4)
            .pool_idle_timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| {
                AdapterError::Connection(tf!(
                    "HTTP 客户端初始化失败: {e}",
                    "Failed to initialize HTTP client: {e}"
                ))
            })?;

        Ok(Self {
            config,
            client,
            base_url,
            username,
            password,
            database,
            active_query_ids: std::sync::Mutex::new(std::collections::HashMap::new()),
            sorting_key_cache: std::sync::Mutex::new(std::collections::HashMap::new()),
        })
    }

    async fn resolve_sorting_keys(&self, db: &str, table: &str) -> Vec<String> {
        let key = (db.to_string(), table.to_string());
        if let Ok(cache) = self.sorting_key_cache.lock() {
            if let Some(cached) = cache.get(&key) {
                return cached.clone();
            }
        }
        let sql = format!(
            "SELECT name FROM system.columns \
             WHERE database = '{}' AND table = '{}' AND is_in_sorting_key = 1 \
             ORDER BY position",
            escape_ch_str(db),
            escape_ch_str(table)
        );
        let cols: Vec<String> = self
            .query_json(&sql, Some(db), true)
            .await
            .ok()
            .map(|(_, _, rows)| {
                rows.into_iter()
                    .filter_map(|mut r| r.pop().flatten())
                    .collect()
            })
            .unwrap_or_default();
        if let Ok(mut cache) = self.sorting_key_cache.lock() {
            if cache.len() >= 256 {
                cache.clear();
            }
            cache.insert(key, cols.clone());
        }
        cols
    }

    async fn send_query(
        &self,
        sql: &str,
        database: Option<&str>,
        read_only: bool,
    ) -> AdapterResult<String> {
        let mut req = self.client.post(&self.base_url).body(sql.to_string());
        if !self.username.is_empty() {
            req = req.basic_auth(&self.username, Some(&self.password));
        }
        let mut query_params: Vec<(&str, String)> = Vec::new();
        let db = database.unwrap_or(&self.database);
        if !db.is_empty() {
            query_params.push(("database", db.to_string()));
        }
        if read_only {
            query_params.push(("readonly", "1".to_string()));
        }
        if !query_params.is_empty() {
            req = req.query(&query_params);
        }
        let resp = req.send().await.map_err(|e| {
            AdapterError::Connection(tf!(
                "ClickHouse 连接失败: {e}",
                "Failed to connect to ClickHouse: {e}"
            ))
        })?;
        let status = resp.status();
        let text = resp.text().await.map_err(|e| {
            AdapterError::Query(tf!("读取响应失败: {e}", "Failed to read response: {e}"))
        })?;
        if !status.is_success() {
            return Err(AdapterError::Query(text.trim().to_string()));
        }
        Ok(text)
    }

    async fn query_json(
        &self,
        sql: &str,
        database: Option<&str>,
        read_only: bool,
    ) -> AdapterResult<(Vec<String>, Vec<String>, Vec<Vec<Option<String>>>)> {
        #[derive(serde::Deserialize)]
        struct ChMeta {
            name: String,
            #[serde(rename = "type", default = "default_ch_type")]
            ty: String,
        }
        fn default_ch_type() -> String {
            "String".to_string()
        }
        #[derive(serde::Deserialize)]
        struct ChCompactResp {
            #[serde(default)]
            meta: Vec<ChMeta>,
            #[serde(default)]
            data: Vec<Vec<Value>>,
        }

        let trimmed = sql.trim().trim_end_matches(';');
        let body = format!("{trimmed}\nFORMAT JSONCompact");
        let text = self.send_query(&body, database, read_only).await?;
        let parsed: ChCompactResp = serde_json::from_str(&text).map_err(|e| {
            AdapterError::Query(tf!(
                "解析 ClickHouse JSON 失败: {e}",
                "Failed to parse ClickHouse JSON: {e}"
            ))
        })?;
        let col_count = parsed.meta.len();
        let mut columns = Vec::with_capacity(col_count);
        let mut column_types = Vec::with_capacity(col_count);
        for m in parsed.meta {
            columns.push(m.name);
            column_types.push(m.ty);
        }
        let rows: Vec<Vec<Option<String>>> = parsed
            .data
            .into_iter()
            .map(|row| {
                let mut out = Vec::with_capacity(col_count);
                for ci in 0..col_count {
                    out.push(row.get(ci).and_then(json_value_to_cell));
                }
                out
            })
            .collect();
        Ok((columns, column_types, rows))
    }
}

fn quote_ch_ident(ident: &str) -> String {
    format!("`{}`", ident.replace('`', "``"))
}

fn escape_ch_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('\'', "\\'")
}

#[async_trait]
impl DatabaseAdapter for ClickHouseAdapter {
    fn driver(&self) -> DbDriver {
        DbDriver::Clickhouse
    }

    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        let mut config = self.config.clone();
        config.database = database.to_string();
        let next_db = if database.is_empty() {
            "default".to_string()
        } else {
            database.to_string()
        };
        Ok(Arc::new(Self {
            config,
            client: self.client.clone(),
            base_url: self.base_url.clone(),
            username: self.username.clone(),
            password: self.password.clone(),
            database: next_db,
            active_query_ids: std::sync::Mutex::new(std::collections::HashMap::new()),
            sorting_key_cache: std::sync::Mutex::new(std::collections::HashMap::new()),
        }))
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        let (_, _, rows) = self.query_json("SELECT version()", None, true).await?;
        let rtt_ms = start.elapsed().as_millis() as u64;
        let ver = rows
            .first()
            .and_then(|r| r.first())
            .and_then(|c| c.clone())
            .unwrap_or_else(|| "ClickHouse".to_string());
        Ok(ConnectionTestInfo {
            server_version: format!("ClickHouse {ver}"),
            rtt_ms,
        })
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        let (_, _, rows) = self
            .query_json("SELECT name FROM system.databases ORDER BY name", None, true)
            .await?;
        let mut dbs: Vec<String> = rows
            .into_iter()
            .filter_map(|mut r| r.pop().flatten())
            .collect();
        if !self.database.is_empty() {
            if let Some(pos) = dbs.iter().position(|d| d == &self.database) {
                let active = dbs.remove(pos);
                dbs.insert(0, active);
            }
        }
        Ok(dbs)
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        let dbs = self.list_databases().await?;
        let internal = ["system", "INFORMATION_SCHEMA", "information_schema"];
        let filtered: Vec<String> = dbs
            .into_iter()
            .filter(|d| !internal.contains(&d.as_str()))
            .collect();
        Ok(if filtered.is_empty() {
            vec![self.database.clone()]
        } else {
            filtered
        })
    }

    async fn list_schema_objects(&self, schema: &str) -> AdapterResult<SchemaObjects> {
        let schemas = self.list_schemas().await?;
        let active_schema = if schema.is_empty() {
            schemas
                .first()
                .map(String::as_str)
                .unwrap_or(&self.database)
        } else {
            schema
        };
        let sql = format!(
            "SELECT name, engine, total_rows, total_bytes \
             FROM system.tables \
             WHERE database = '{}' \
             ORDER BY name",
            escape_ch_str(active_schema)
        );
        let (_, _, rows) = self.query_json(&sql, Some(active_schema), true).await?;
        let mut tables = Vec::new();
        let mut views = Vec::new();
        for row in rows {
            let name = row.first().and_then(|v| v.clone()).unwrap_or_default();
            let engine = row.get(1).and_then(|v| v.clone()).unwrap_or_default();
            let total_rows = row.get(2).and_then(|v| v.clone());
            if engine.contains("View") {
                views.push(SchemaObject {
                    object_type: if engine == "MaterializedView" {
                        SchemaObjectType::MaterializedView
                    } else {
                        SchemaObjectType::View
                    },
                    name,
                    meta: engine,
                    schema: active_schema.to_string(),
                });
            } else {
                let meta = match total_rows {
                    Some(r) => format!("{engine} · {r} 行"),
                    None => engine,
                };
                tables.push(SchemaObject {
                    object_type: SchemaObjectType::Table,
                    name,
                    meta,
                    schema: active_schema.to_string(),
                });
            }
        }
        let mut groups = BTreeMap::new();
        if !tables.is_empty() {
            groups.insert("数据表".to_string(), tables);
        }
        if !views.is_empty() {
            groups.insert("视图".to_string(), views);
        }
        Ok(SchemaObjects { schemas, groups })
    }

    async fn get_table_structure(&self, schema: &str, table: &str) -> AdapterResult<TableStructure> {
        let db = if schema.is_empty() {
            &self.database
        } else {
            schema
        };
        let col_sql = format!(
            "SELECT name, type, default_expression, comment, is_in_primary_key \
             FROM system.columns \
             WHERE database = '{}' AND table = '{}' \
             ORDER BY position",
            escape_ch_str(db),
            escape_ch_str(table)
        );
        let (_, _, rows) = self.query_json(&col_sql, Some(db), true).await?;
        let columns: Vec<ColumnDef> = rows
            .into_iter()
            .map(|row| {
                let name = row.first().and_then(|v| v.clone()).unwrap_or_default();
                let data_type = row
                    .get(1)
                    .and_then(|v| v.clone())
                    .unwrap_or_else(|| "String".to_string());
                let nullable = data_type.starts_with("Nullable(");
                let default_expr = row
                    .get(2)
                    .and_then(|v| v.clone())
                    .filter(|s| !s.is_empty());
                let comment = row
                    .get(3)
                    .and_then(|v| v.clone())
                    .filter(|s| !s.is_empty());
                let is_pk = row
                    .get(4)
                    .and_then(|v| v.as_deref())
                    .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
                ColumnDef {
                    name,
                    data_type,
                    is_pk,
                    is_auto_increment: false,
                    fk_table: None,
                    fk_column: None,
                    nullable,
                    default_expr,
                    comment,
                    enum_values: Vec::new(),
                }
            })
            .collect();

        let ddl_sql = format!(
            "SHOW CREATE TABLE {}.{}",
            quote_ch_ident(db),
            quote_ch_ident(table)
        );
        let ddl = self
            .query_json(&ddl_sql, Some(db), true)
            .await
            .ok()
            .and_then(|(_, _, r)| r.into_iter().next().and_then(|mut x| x.pop().flatten()))
            .unwrap_or_default();

        Ok(TableStructure {
            schema: db.to_string(),
            table: table.to_string(),
            columns: columns.into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl,
        })
    }

    async fn query_table_page(
        &self,
        query: &TableDataQuery,
        columns: &[ColumnDef],
    ) -> AdapterResult<TablePage> {
        let start = Instant::now();
        let db = if query.schema.is_empty() {
            &self.database
        } else {
            &query.schema
        };
        let projection = if columns.is_empty() {
            "*".to_string()
        } else {
            columns
                .iter()
                .map(|c| quote_ch_ident(&c.name))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let mut sql = format!(
            "SELECT {projection} FROM {}.{}",
            quote_ch_ident(db),
            quote_ch_ident(&query.table)
        );
        if let Some(w) = query
            .where_clause
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            sql.push_str(" WHERE ");
            sql.push_str(w);
        }
        let fallback_keys = if columns.iter().any(|c| c.is_pk) {
            Vec::new()
        } else {
            self.resolve_sorting_keys(db, &query.table).await
        };
        let order_terms = build_stable_order_terms(
            DbDriver::Clickhouse,
            query.sort_col.as_deref(),
            query.sort_asc,
            columns,
            &fallback_keys,
        );
        if !order_terms.is_empty() {
            sql.push_str(&format!(" ORDER BY {}", order_terms.join(", ")));
        }
        let fetch = query.limit.saturating_add(1);
        sql.push_str(&format!(" LIMIT {fetch} OFFSET {}", query.offset));
        let (_, _, mut rows) = self.query_json(&sql, Some(db), true).await?;
        let has_more = rows.len() > query.limit;
        rows.truncate(query.limit);
        let where_empty = query
            .where_clause
            .as_deref()
            .unwrap_or("")
            .trim()
            .is_empty();
        let total_estimate = if !has_more {
            (query.offset + rows.len()) as i64
        } else if where_empty {
            let est_sql = format!(
                "SELECT total_rows FROM system.tables WHERE database = '{}' AND name = '{}'",
                escape_ch_str(db),
                escape_ch_str(&query.table)
            );
            self.query_json(&est_sql, Some(db), true)
                .await
                .ok()
                .and_then(|(_, _, est_rows)| {
                    est_rows
                        .into_iter()
                        .next()
                        .and_then(|mut r| r.pop().flatten())
                        .and_then(|s| s.parse::<i64>().ok())
                })
                .filter(|&n| n > 0)
                .unwrap_or(0)
        } else {
            0
        };
        Ok(TablePage {
            rows: rows.into(),
            has_more,
            total_estimate,
            elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
        })
    }

    async fn execute_sql(
        &self,
        sql: &str,
        read_only_override: bool,
    ) -> AdapterResult<QueryResult> {
        let start = Instant::now();
        let read_only = read_only_override || self.config.read_only;
        ensure_read_only_sql(sql, read_only, velodb_core::SqlReadDialect::Clickhouse)?;
        let trimmed = sql.trim();
        if is_select_like_sql(trimmed) && !trimmed.to_ascii_uppercase().contains(" FORMAT ") {
            let (columns, column_types, rows) = self.query_json(trimmed, None, read_only).await?;
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            let count = rows.len() as u64;
            Ok(QueryResult {
                columns,
                column_types,
                rows: rows.into(),
                affected_rows: count,
                elapsed_ms,
                message: tf!(
                    "✓ 返回 {count} 行 ({elapsed_ms:.1} ms)",
                    "✓ Returned {count} rows ({elapsed_ms:.1} ms)"
                ),
            })
        } else {
            let text = self.send_query(trimmed, None, read_only).await?;
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            let trimmed_out = text.trim();
            if trimmed_out.is_empty() {
                Ok(QueryResult {
                    columns: Vec::new(),
                    column_types: Vec::new(),
                    rows: RowStore::new(),
                    affected_rows: 0,
                    elapsed_ms,
                    message: tf!(
                        "✓ 执行成功 ({elapsed_ms:.1} ms)",
                        "✓ Executed ({elapsed_ms:.1} ms)"
                    ),
                })
            } else {
                let mut rows = RowStore::new();
                rows.push_row_iter([Some(trimmed_out)]);
                Ok(QueryResult {
                    columns: vec!["output".to_string()],
                    column_types: vec!["String".to_string()],
                    rows,
                    affected_rows: 1,
                    elapsed_ms,
                    message: tf!(
                        "✓ 执行成功 ({elapsed_ms:.1} ms)",
                        "✓ Executed ({elapsed_ms:.1} ms)"
                    ),
                })
            }
        }
    }

    async fn explain_sql(&self, sql: &str) -> AdapterResult<ExplainPlan> {
        let start = Instant::now();
        let clean = velodb_core::strip_explain_prefix(sql);
        let text = self
            .send_query(&format!("EXPLAIN {clean}"), None, true)
            .await?;
        let nodes: Vec<ExplainNode> = text
            .lines()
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
        Ok(ExplainPlan {
            total_time_ms: start.elapsed().as_secs_f64() * 1000.0,
            planning_time_ms: 0.0,
            shared_hit_blocks: 0,
            warnings: 0,
            nodes,
            raw_json: text,
        })
    }

    async fn commit_staged_changes(&self, _: &[StagedChange]) -> AdapterResult<u64> {
        Err(AdapterError::Query(
            tr(
                "ClickHouse 网格暂为只读",
                "ClickHouse data grid is currently read-only",
            )
            .into(),
        ))
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        let start = Instant::now();
        let (_, _, metric_rows) = self
            .query_json(
                "SELECT metric, toInt64(value) AS val FROM system.metrics WHERE metric IN ('Query', 'TCPConnection', 'HTTPConnection')",
                Some("system"),
                true,
            )
            .await?;
        let rtt_ms = start.elapsed().as_secs_f64() * 1000.0;

        let mut active_queries = 0_i64;
        let mut tcp_conns = 0_i64;
        let mut http_conns = 0_i64;
        for row in metric_rows {
            let name = row.first().and_then(|v| v.as_deref()).unwrap_or("");
            let val = row
                .get(1)
                .and_then(|v| v.as_deref())
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            match name {
                "Query" => active_queries = val,
                "TCPConnection" => tcp_conns = val,
                "HTTPConnection" => http_conns = val,
                _ => {}
            }
        }

        let (_, _, event_rows) = self
            .query_json(
                "SELECT event, toInt64(value) AS val FROM system.events WHERE event IN ('Query', 'MarkCacheHits', 'MarkCacheMisses')",
                Some("system"),
                true,
            )
            .await
            .unwrap_or_default();
        let mut total_queries = 0_i64;
        let mut mark_hits = 0_i64;
        let mut mark_misses = 0_i64;
        for row in event_rows {
            let name = row.first().and_then(|v| v.as_deref()).unwrap_or("");
            let val = row
                .get(1)
                .and_then(|v| v.as_deref())
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            match name {
                "Query" => total_queries = val,
                "MarkCacheHits" => mark_hits = val,
                "MarkCacheMisses" => mark_misses = val,
                _ => {}
            }
        }
        let cache_hit_ratio = if mark_hits + mark_misses > 0 {
            (mark_hits as f64 / (mark_hits + mark_misses) as f64) * 100.0
        } else {
            100.0
        };

        let (_, _, proc_rows) = self
            .query_json(
                "SELECT query_id, user, toString(round(elapsed, 2)) AS dur, query FROM system.processes WHERE query_id != queryID() ORDER BY elapsed DESC LIMIT 50",
                Some("system"),
                true,
            )
            .await
            .unwrap_or_default();
        let mut sessions = Vec::with_capacity(proc_rows.len());
        let mut id_map = std::collections::HashMap::new();
        for row in proc_rows {
            let qid = row.first().and_then(|v| v.clone()).unwrap_or_default();
            let user = row.get(1).and_then(|v| v.clone()).unwrap_or_else(|| "default".into());
            let dur = row.get(2).and_then(|v| v.clone()).unwrap_or_else(|| "0".into());
            let query = row.get(3).and_then(|v| v.clone()).unwrap_or_default();
            let mut hash: u32 = 2166136261;
            for b in qid.as_bytes() {
                hash ^= *b as u32;
                hash = hash.wrapping_mul(16777619);
            }
            let mut pid = ((hash & 0x7fff_ffff) as i32).max(1);
            while id_map.contains_key(&pid) {
                pid = pid.wrapping_add(1).max(1);
            }
            id_map.insert(pid, qid);
            sessions.push(SessionInfo {
                pid,
                username: user,
                state: "active".to_string(),
                duration: format!("{dur}s"),
                query,
            });
        }
        if let Ok(mut guard) = self.active_query_ids.lock() {
            *guard = id_map;
        }

        let (_, _, part_rows) = self
            .query_json(
                "SELECT database, table, formatReadableSize(sum(bytes_on_disk)) AS total_size, formatReadableSize(sum(data_compressed_bytes)) AS data_size, formatReadableSize(sum(primary_key_bytes_in_memory)) AS index_size FROM system.parts WHERE active = 1 GROUP BY database, table ORDER BY sum(bytes_on_disk) DESC LIMIT 10",
                Some("system"),
                true,
            )
            .await
            .unwrap_or_default();
        let top_tables: Vec<TableStorageInfo> = part_rows
            .into_iter()
            .map(|row| TableStorageInfo {
                schema: row.first().and_then(|v| v.clone()).unwrap_or_default(),
                name: row.get(1).and_then(|v| v.clone()).unwrap_or_default(),
                total_size: row.get(2).and_then(|v| v.clone()).unwrap_or_else(|| "-".into()),
                data_size: row.get(3).and_then(|v| v.clone()).unwrap_or_else(|| "-".into()),
                index_size: row.get(4).and_then(|v| v.clone()).unwrap_or_else(|| "-".into()),
            })
            .collect();

        let (_, _, size_rows) = self
            .query_json(
                "SELECT formatReadableSize(sum(bytes_on_disk)) AS total_disk, formatReadableSize(sum(data_compressed_bytes)) AS total_data, formatReadableSize(sum(primary_key_bytes_in_memory)) AS total_pk FROM system.parts WHERE active = 1",
                Some("system"),
                true,
            )
            .await
            .unwrap_or_default();
        let (db_size, data_size, index_size) = size_rows
            .first()
            .map(|r| {
                (
                    r.first().and_then(|v| v.clone()).unwrap_or_else(|| "-".into()),
                    r.get(1).and_then(|v| v.clone()).unwrap_or_else(|| "-".into()),
                    r.get(2).and_then(|v| v.clone()).unwrap_or_else(|| "-".into()),
                )
            })
            .unwrap_or_else(|| ("-".into(), "-".into(), "-".into()));

        let total_conns = (tcp_conns + http_conns).max(sessions.len() as i64);
        Ok(ServerMetrics {
            active_connections: total_conns,
            max_connections: 4096,
            active_count: active_queries.max(sessions.len() as i64),
            idle_count: (total_conns - active_queries).max(0),
            waiting_count: 0,
            cache_hit_ratio,
            db_size,
            data_size,
            index_size,
            tps: total_queries,
            avg_latency_ms: rtt_ms,
            sessions,
            top_tables,
        })
    }

    async fn cancel_session(&self, pid: i32, _terminate: bool) -> AdapterResult<bool> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        let query_id = self
            .active_query_ids
            .lock()
            .ok()
            .and_then(|m| m.get(&pid).cloned())
            .ok_or_else(|| {
                AdapterError::Query(
                    tr(
                        "未找到对应的活跃查询 ID，请刷新监控列表",
                        "Matching active query ID not found; please refresh the monitor list",
                    )
                    .into(),
                )
            })?;
        let escaped = query_id.replace('\'', "''");
        let sql = format!("KILL QUERY WHERE query_id = '{escaped}' SYNC");
        self.send_query(&sql, Some("system"), false).await?;
        Ok(true)
    }
}
