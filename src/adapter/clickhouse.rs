use super::doc_common::{
    ensure_read_only_sql, is_select_like_sql, json_value_to_cell, require_driver_uri,
};
use super::*;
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
}

impl ClickHouseAdapter {
    pub fn new(config: ConnectionConfig) -> AdapterResult<Self> {
        let raw_uri = require_driver_uri(&config)?;
        let parsed = url::Url::parse(raw_uri)
            .map_err(|e| AdapterError::InvalidConfig(format!("无效 ClickHouse URI: {e}")))?;
        let http_scheme = match parsed.scheme().to_ascii_lowercase().as_str() {
            "clickhouse+https" | "https" => "https",
            _ => "http",
        };
        let host = parsed
            .host_str()
            .ok_or_else(|| AdapterError::InvalidConfig("ClickHouse URI 缺少主机地址".into()))?;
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
            .build()
            .map_err(|e| AdapterError::Connection(format!("HTTP 客户端初始化失败: {e}")))?;

        Ok(Self {
            config,
            client,
            base_url,
            username,
            password,
            database,
        })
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
        let resp = req
            .send()
            .await
            .map_err(|e| AdapterError::Connection(format!("ClickHouse 连接失败: {e}")))?;
        let status = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| AdapterError::Query(format!("读取响应失败: {e}")))?;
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
        let trimmed = sql.trim().trim_end_matches(';');
        let body = format!("{trimmed}\nFORMAT JSON");
        let text = self.send_query(&body, database, read_only).await?;
        let parsed: Value = serde_json::from_str(&text)
            .map_err(|e| AdapterError::Query(format!("解析 ClickHouse JSON 失败: {e}")))?;
        let meta = parsed
            .get("meta")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let columns: Vec<String> = meta
            .iter()
            .map(|m| {
                m.get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            })
            .collect();
        let column_types: Vec<String> = meta
            .iter()
            .map(|m| {
                m.get("type")
                    .and_then(Value::as_str)
                    .unwrap_or("String")
                    .to_string()
            })
            .collect();
        let data = parsed
            .get("data")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let rows: Vec<Vec<Option<String>>> = data
            .iter()
            .map(|row| {
                columns
                    .iter()
                    .map(|col| row.get(col).and_then(json_value_to_cell))
                    .collect()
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
        if let Some(sort_col) = &query.sort_col {
            sql.push_str(&format!(
                " ORDER BY {} {}",
                quote_ch_ident(sort_col),
                if query.sort_asc { "ASC" } else { "DESC" }
            ));
        }
        let fetch = query.limit.saturating_add(1);
        sql.push_str(&format!(" LIMIT {fetch} OFFSET {}", query.offset));
        let (_, _, mut rows) = self.query_json(&sql, Some(db), true).await?;
        let has_more = rows.len() > query.limit;
        rows.truncate(query.limit);
        let total_estimate = (query.offset + rows.len() + usize::from(has_more)) as i64;
        Ok(TablePage {
            rows,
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
        ensure_read_only_sql(sql, read_only)?;
        let trimmed = sql.trim();
        if is_select_like_sql(trimmed) && !trimmed.to_ascii_uppercase().contains(" FORMAT ") {
            let (columns, column_types, rows) = self.query_json(trimmed, None, read_only).await?;
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            let count = rows.len() as u64;
            Ok(QueryResult {
                columns,
                column_types,
                rows,
                affected_rows: count,
                elapsed_ms,
                message: format!("✓ 返回 {count} 行 ({elapsed_ms:.1} ms)"),
            })
        } else {
            let text = self.send_query(trimmed, None, read_only).await?;
            let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;
            let trimmed_out = text.trim();
            if trimmed_out.is_empty() {
                Ok(QueryResult {
                    columns: Vec::new(),
                    column_types: Vec::new(),
                    rows: Vec::new(),
                    affected_rows: 0,
                    elapsed_ms,
                    message: format!("✓ 执行成功 ({elapsed_ms:.1} ms)"),
                })
            } else {
                Ok(QueryResult {
                    columns: vec!["output".to_string()],
                    column_types: vec!["String".to_string()],
                    rows: vec![vec![Some(trimmed_out.to_string())]],
                    affected_rows: 1,
                    elapsed_ms,
                    message: format!("✓ 执行成功 ({elapsed_ms:.1} ms)"),
                })
            }
        }
    }

    async fn explain_sql(&self, sql: &str) -> AdapterResult<ExplainPlan> {
        let start = Instant::now();
        let clean = sql.trim().trim_end_matches(';');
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
        Err(AdapterError::Query("ClickHouse 网格暂为只读".into()))
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        Err(AdapterError::Query("ClickHouse 暂未提供会话监控".into()))
    }

    async fn cancel_session(&self, _: i32, _: bool) -> AdapterResult<bool> {
        Err(AdapterError::Query("ClickHouse 暂未提供会话管理".into()))
    }
}
