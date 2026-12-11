use crate::doc_common::{
    build_doc_page, build_doc_query_result, json_document_structure, parse_doc_query_spec,
    parse_where_json, require_driver_uri, single_group_objects,
};
use crate::*;
use velodeck_core::i18n::tr;
use velodeck_core::tf;
use scylla::client::session::Session;
use scylla::client::session_builder::SessionBuilder;
use scylla::client::PoolSize;
use scylla::value::CqlValue;
use serde_json::{Map, Value};
use std::num::NonZeroUsize;
use std::time::{Duration, Instant};
use tokio::sync::OnceCell;

/// Native pure-Rust CQL adapter for Apache Cassandra & ScyllaDB.
pub struct CassandraAdapter {
    config: ConnectionConfig,
    contact_point: String,
    username: Option<String>,
    password: String,
    keyspace: String,
    session: Arc<OnceCell<Session>>,
}

impl CassandraAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let raw_uri = require_driver_uri(&config)?;
        let parsed = url::Url::parse(raw_uri).map_err(|e| {
            AdapterError::InvalidConfig(tf!(
                "无效 Cassandra URI: {e}",
                "Invalid Cassandra URI: {e}"
            ))
        })?;
        let host = parsed.host_str().ok_or_else(|| {
            AdapterError::InvalidConfig(
                tr(
                    "Cassandra URI 缺少主机地址",
                    "Cassandra URI is missing a host",
                )
                .into(),
            )
        })?;
        let port = parsed.port().unwrap_or(9042);
        let contact_point = format!("{host}:{port}");
        let username = (!config.username.is_empty()).then(|| config.username.clone());
        let password = config.password.clone();
        let keyspace = if config.database.is_empty() {
            "system".to_string()
        } else {
            config.database.clone()
        };
        Ok(Self {
            config,
            contact_point,
            username,
            password,
            keyspace,
            session: Arc::new(OnceCell::new()),
        })
    }

    async fn get_session(&self) -> AdapterResult<&Session> {
        self.session
            .get_or_try_init(|| async {
                let mut builder = SessionBuilder::new()
                    .known_node(&self.contact_point)
                    .connection_timeout(Duration::from_secs(15))
                    .pool_size(PoolSize::PerHost(NonZeroUsize::new(2).unwrap()));
                if let Some(user) = &self.username {
                    builder = builder.user(user, &self.password);
                }
                builder.build().await.map_err(|e| {
                    AdapterError::Connection(tf!(
                        "连接 Cassandra 失败: {e}",
                        "Failed to connect to Cassandra: {e}"
                    ))
                })
            })
            .await
    }

    async fn fetch_rows_json(
        &self,
        table: &str,
        where_map: Map<String, Value>,
        sort: Option<&str>,
        asc: bool,
        offset: usize,
        limit: usize,
    ) -> AdapterResult<Vec<String>> {
        let session = self.get_session().await?;
        let mut cql = format!(
            "SELECT JSON * FROM {}.{}",
            quote_cql_ident(&self.keyspace),
            quote_cql_ident(table)
        );
        if !where_map.is_empty() {
            let conds: Vec<String> = where_map
                .iter()
                .map(|(k, v)| format!("{} = {}", quote_cql_ident(k), cql_literal(v)))
                .collect();
            cql.push_str(" WHERE ");
            cql.push_str(&conds.join(" AND "));
            cql.push_str(" ALLOW FILTERING");
        }
        if let Some(sort_col) = sort {
            cql.push_str(&format!(
                " ORDER BY {} {}",
                quote_cql_ident(sort_col),
                if asc { "ASC" } else { "DESC" }
            ));
        }
        let fetch = offset.saturating_add(limit);
        cql.push_str(&format!(" LIMIT {fetch}"));

        let result = session
            .query_unpaged(cql, &[])
            .await
            .map_err(|e| AdapterError::Query(tf!("CQL 查询失败: {e}", "CQL query failed: {e}")))?
            .into_rows_result()
            .map_err(|e| {
                AdapterError::Query(tf!(
                    "解析 CQL 结果失败: {e}",
                    "Failed to parse CQL result: {e}"
                ))
            })?;

        let mut docs = Vec::new();
        for row in result.rows::<(String,)>().map_err(|e| {
            AdapterError::Query(tf!(
                "读取 JSON 行失败: {e}",
                "Failed to read JSON row: {e}"
            ))
        })? {
            let (json_str,) = row.map_err(|e| AdapterError::Query(e.to_string()))?;
            docs.push(json_str);
        }
        Ok(docs.into_iter().skip(offset).take(limit).collect())
    }
}

fn quote_cql_ident(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

fn cql_literal(v: &Value) -> String {
    match v {
        Value::Null => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        other => format!("'{}'", other.to_string().replace('\'', "''")),
    }
}

fn format_cql_value(v: &CqlValue) -> String {
    match v {
        CqlValue::Ascii(s) | CqlValue::Text(s) => s.clone(),
        CqlValue::Boolean(b) => b.to_string(),
        CqlValue::TinyInt(n) => n.to_string(),
        CqlValue::SmallInt(n) => n.to_string(),
        CqlValue::Int(n) => n.to_string(),
        CqlValue::BigInt(n) => n.to_string(),
        CqlValue::Float(n) => n.to_string(),
        CqlValue::Double(n) => n.to_string(),
        CqlValue::Uuid(u) => u.to_string(),
        CqlValue::Timeuuid(u) => u.to_string(),
        CqlValue::Inet(ip) => ip.to_string(),
        CqlValue::Blob(bytes) => format!("0x{}", hex::encode(bytes)),
        CqlValue::Counter(c) => c.0.to_string(),
        CqlValue::List(items) | CqlValue::Set(items) => {
            let parts: Vec<String> = items.iter().map(format_cql_value).collect();
            format!("[{}]", parts.join(", "))
        }
        CqlValue::Map(pairs) => {
            let parts: Vec<String> = pairs
                .iter()
                .map(|(k, v)| format!("{}: {}", format_cql_value(k), format_cql_value(v)))
                .collect();
            format!("{{{}}}", parts.join(", "))
        }
        other => format!("{other:?}"),
    }
}

pub(crate) fn is_cql_write_query(cql: &str) -> bool {
    // Allowlist-based readonly guard across semicolon-separated statements (ignoring string literals).
    let mut statements = Vec::new();
    let mut cur = String::new();
    let mut in_single = false;
    let mut chars = cql.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_single {
            if ch == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                } else {
                    in_single = false;
                }
            }
            cur.push(' ');
        } else if ch == '\'' {
            in_single = true;
            cur.push(' ');
        } else if ch == ';' {
            if !cur.trim().is_empty() {
                statements.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        statements.push(cur);
    }
    if statements.is_empty() {
        return false;
    }
    for stmt in statements {
        let trimmed = strip_sql_leading_comments(&stmt).trim();
        if trimmed.is_empty() {
            continue;
        }
        let first = trimmed
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .find(|t| !t.is_empty())
            .unwrap_or("")
            .to_ascii_uppercase();
        if !matches!(first.as_str(), "SELECT" | "DESCRIBE" | "DESC" | "LIST" | "EXPLAIN") {
            return true;
        }
    }
    false
}

#[async_trait]
impl DatabaseAdapter for CassandraAdapter {
    fn driver(&self) -> DbDriver {
        DbDriver::Cassandra
    }

    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        let session = self.get_session().await?;
        let res = session
            .query_unpaged("SELECT release_version FROM system.local", &[])
            .await
            .map_err(|e| {
                AdapterError::Connection(tf!(
                    "Cassandra 连接测试失败: {e}",
                    "Cassandra connection test failed: {e}"
                ))
            })?
            .into_rows_result()
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let rtt_ms = start.elapsed().as_millis() as u64;
        let ver = res
            .first_row::<(String,)>()
            .ok()
            .map(|(v,)| format!("Cassandra {v}"))
            .unwrap_or_else(|| "Cassandra".to_string());
        Ok(ConnectionTestInfo {
            server_version: ver,
            rtt_ms,
        })
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        let session = self.get_session().await?;
        let res = session
            .query_unpaged("SELECT keyspace_name FROM system_schema.keyspaces", &[])
            .await
            .map_err(|e| {
                AdapterError::Query(tf!(
                    "读取 Keyspace 失败: {e}",
                    "Failed to list keyspaces: {e}"
                ))
            })?
            .into_rows_result()
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let mut ks: Vec<String> = res
            .rows::<(String,)>()
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .filter_map(|r| r.ok().map(|(name,)| name))
            .collect();
        ks.sort();
        if let Some(pos) = ks.iter().position(|k| k == &self.keyspace) {
            let active = ks.remove(pos);
            ks.insert(0, active);
        }
        Ok(ks)
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        Ok(vec![self.keyspace.clone()])
    }

    async fn list_schema_objects(&self, _schema: &str) -> AdapterResult<SchemaObjects> {
        let session = self.get_session().await?;
        let res = session
            .query_unpaged(
                "SELECT table_name FROM system_schema.tables WHERE keyspace_name = ?",
                (&self.keyspace,),
            )
            .await
            .map_err(|e| {
                AdapterError::Query(tf!(
                    "读取数据表失败: {e}",
                    "Failed to list tables: {e}"
                ))
            })?
            .into_rows_result()
            .map_err(|e| AdapterError::Query(e.to_string()))?;
        let mut items: Vec<(String, String)> = res
            .rows::<(String,)>()
            .map_err(|e| AdapterError::Query(e.to_string()))?
            .filter_map(|r| r.ok().map(|(t,)| (t, "宽列表".to_string())))
            .collect();
        items.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(single_group_objects(&self.keyspace, "数据表", items))
    }

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        let keyspace = if database.trim().is_empty() {
            "system".to_string()
        } else {
            database.trim().to_string()
        };
        let mut new_cfg = self.config.clone();
        new_cfg.database = keyspace.clone();
        Ok(Arc::new(Self {
            config: new_cfg,
            contact_point: self.contact_point.clone(),
            username: self.username.clone(),
            password: self.password.clone(),
            keyspace,
            session: Arc::clone(&self.session),
        }))
    }

    async fn get_table_structure(&self, schema: &str, table: &str) -> AdapterResult<TableStructure> {
        let keyspace = if schema.trim().is_empty() {
            self.keyspace.as_str()
        } else {
            schema
        };
        let session = self.get_session().await?;
        let query_res = session
            .query_unpaged(
                "SELECT column_name, type, kind, position FROM system_schema.columns WHERE keyspace_name = ? AND table_name = ?",
                (keyspace, table),
            )
            .await;

        let Ok(raw_res) = query_res else {
            return Ok(json_document_structure(keyspace, table));
        };
        let Ok(rows_res) = raw_res.into_rows_result() else {
            return Ok(json_document_structure(keyspace, table));
        };
        let Ok(iter) = rows_res.rows::<(String, String, String, i32)>() else {
            return Ok(json_document_structure(keyspace, table));
        };

        let mut parsed: Vec<(String, String, String, i32)> =
            iter.filter_map(|r| r.ok()).collect();
        if parsed.is_empty() {
            return Ok(json_document_structure(keyspace, table));
        }
        let kind_rank = |k: &str| match k {
            "partition_key" => 0,
            "clustering" => 1,
            "static" => 2,
            _ => 3,
        };
        parsed.sort_by(|a, b| {
            kind_rank(&a.2)
                .cmp(&kind_rank(&b.2))
                .then_with(|| a.3.cmp(&b.3))
                .then_with(|| a.0.cmp(&b.0))
        });

        let mut partition_keys = Vec::new();
        let mut clustering_keys = Vec::new();
        let mut columns = Vec::with_capacity(parsed.len());
        let mut ddl_lines = Vec::with_capacity(parsed.len() + 1);

        for (col_name, col_type, kind, pos) in parsed {
            let is_pk = matches!(kind.as_str(), "partition_key" | "clustering");
            let comment = match kind.as_str() {
                "partition_key" => {
                    partition_keys.push(quote_cql_ident(&col_name));
                    Some(format!("Partition Key (#{pos})"))
                }
                "clustering" => {
                    clustering_keys.push(quote_cql_ident(&col_name));
                    Some(format!("Clustering Key (#{pos})"))
                }
                "static" => Some("Static Column".to_string()),
                _ => None,
            };
            ddl_lines.push(format!("    {} {}", quote_cql_ident(&col_name), col_type));
            columns.push(ColumnDef {
                name: col_name,
                data_type: col_type,
                is_pk,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: !is_pk,
                default_expr: None,
                comment,
                enum_values: Vec::new(),
            });
        }

        if !partition_keys.is_empty() {
            let pk_expr = if partition_keys.len() > 1 {
                format!("({})", partition_keys.join(", "))
            } else {
                partition_keys[0].clone()
            };
            let full_pk = if clustering_keys.is_empty() {
                pk_expr
            } else {
                format!("{pk_expr}, {}", clustering_keys.join(", "))
            };
            ddl_lines.push(format!("    PRIMARY KEY ({full_pk})"));
        }
        let ddl = format!(
            "CREATE TABLE {}.{} (\n{}\n);",
            quote_cql_ident(keyspace),
            quote_cql_ident(table),
            ddl_lines.join(",\n")
        );

        Ok(TableStructure {
            schema: keyspace.to_string(),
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
        _: &[ColumnDef],
    ) -> AdapterResult<TablePage> {
        let start = Instant::now();
        let where_map = parse_where_json(query.where_clause.as_deref())?;
        if query.sort_col.as_deref() == Some("document") {
            return Err(AdapterError::Query(
                tr(
                    "请在 JSON 查询中指定具体排序字段",
                    "Please specify a concrete sort field in the JSON query",
                )
                .into(),
            ));
        }
        let docs = self
            .fetch_rows_json(
                &query.table,
                where_map,
                query.sort_col.as_deref(),
                query.sort_asc,
                query.offset,
                query.limit.saturating_add(1),
            )
            .await?;
        Ok(build_doc_page(
            docs,
            query.limit,
            query.offset,
            start.elapsed().as_secs_f64() * 1000.0,
        ))
    }

    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        let start = Instant::now();
        let trimmed = strip_sql_leading_comments(sql).trim();
        if trimmed.is_empty() {
            return Err(AdapterError::Query(
                tr("请输入 CQL 或 JSON 查询", "Please enter a CQL or JSON query").into(),
            ));
        }
        if trimmed.starts_with('{') {
            let spec = parse_doc_query_spec(sql)?;
            let docs = self
                .fetch_rows_json(
                    &spec.collection,
                    spec.filter,
                    spec.sort_col.as_deref(),
                    spec.sort_asc,
                    spec.offset,
                    spec.limit,
                )
                .await?;
            return Ok(build_doc_query_result(
                docs,
                start.elapsed().as_secs_f64() * 1000.0,
            ));
        }

        if (self.config.read_only || read_only_override) && is_cql_write_query(trimmed) {
            return Err(AdapterError::ReadOnlyViolation);
        }

        let session = self.get_session().await?;
        let raw_res = session
            .query_unpaged(trimmed, &[])
            .await
            .map_err(|e| {
                AdapterError::Query(tf!("CQL 执行失败: {e}", "CQL execution failed: {e}"))
            })?;

        let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
        if let Ok(rows_res) = raw_res.into_rows_result() {
            let columns: Vec<String> = rows_res
                .column_specs()
                .iter()
                .map(|s| s.name().to_string())
                .collect();
            let column_types: Vec<String> = rows_res
                .column_specs()
                .iter()
                .map(|s| format!("{:?}", s.typ()))
                .collect();
            let mut rows = RowStore::new();
            for row in rows_res.rows::<scylla::value::Row>().map_err(|e| {
                AdapterError::Query(tf!(
                    "解析 CQL 行失败: {e}",
                    "Failed to parse CQL row: {e}"
                ))
            })? {
                let row = row.map_err(|e| AdapterError::Query(e.to_string()))?;
                rows.push_row_iter(
                    row.columns
                        .iter()
                        .map(|cell| cell.as_ref().map(format_cql_value)),
                );
            }
            let message = tf!(
                "CQL 执行成功，返回 {} 行 ({elapsed_ms:.1} ms)",
                "CQL executed, returned {} rows ({elapsed_ms:.1} ms)",
                rows.len()
            );
            return Ok(QueryResult {
                columns,
                column_types,
                rows,
                affected_rows: 0,
                elapsed_ms,
                message,
            });
        }

        Ok(QueryResult {
            columns: Vec::new(),
            column_types: Vec::new(),
            rows: RowStore::new(),
            affected_rows: 0,
            elapsed_ms,
            message: tf!(
                "CQL 语句执行成功 ({elapsed_ms:.1} ms)",
                "CQL statement executed ({elapsed_ms:.1} ms)"
            ),
        })
    }

    async fn explain_sql(&self, _: &str) -> AdapterResult<ExplainPlan> {
        Err(AdapterError::Query(
            tr(
                "Cassandra 不支持 SQL EXPLAIN",
                "Cassandra does not support SQL EXPLAIN",
            )
            .into(),
        ))
    }

    async fn commit_staged_changes(&self, _: &[StagedChange]) -> AdapterResult<u64> {
        Err(AdapterError::Query(
            tr("此驱动的网格为只读", "Data grid is read-only for this driver").into(),
        ))
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        Err(AdapterError::Query(
            tr(
                "此驱动未提供会话监控",
                "Session monitoring is not available for this driver",
            )
            .into(),
        ))
    }

    async fn cancel_session(&self, _: i32, _: bool) -> AdapterResult<bool> {
        Err(AdapterError::Query(
            tr(
                "此驱动未提供会话管理",
                "Session management is not available for this driver",
            )
            .into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cql_readonly_guard_and_value_formatting() {
        assert!(!is_cql_write_query("-- comment\nSELECT * FROM system.local"));
        assert!(!is_cql_write_query("SELECT ';' FROM system.local;"));
        assert!(is_cql_write_query("SELECT * FROM system.local; DROP TABLE ks.tbl"));
        assert!(is_cql_write_query("USE system"));
        assert!(is_cql_write_query("INSERT INTO ks.tbl (id) VALUES (1)"));
        assert!(is_cql_write_query("UPDATE ks.tbl SET v = 1 WHERE id = 1"));
        assert!(is_cql_write_query("DELETE FROM ks.tbl WHERE id = 1"));
        assert!(is_cql_write_query("TRUNCATE ks.tbl"));
        assert_eq!(format_cql_value(&CqlValue::Text("hello".into())), "hello");
        assert_eq!(format_cql_value(&CqlValue::Int(42)), "42");
        assert_eq!(format_cql_value(&CqlValue::Boolean(true)), "true");
    }
}
