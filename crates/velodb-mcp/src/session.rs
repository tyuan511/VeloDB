use crate::RpcError;
use anyhow::{ensure, Context as _};
use serde::Deserialize;
use serde_json::{json, Value};
use std::sync::Arc;
use velodb_config::{append_execution_log, load_connections, now_execution_timestamp, ExecutionLogEntry, ExecutionLogSource};
use velodb_core::{ConnectionConfig, DatabaseAdapter, DbDriver, TableDataQuery};
use velodb_drivers::create_adapter_async;

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Tool {
    ListConnections,
    ListDatabases,
    ConnectDatabase,
    ListSchemas,
    SearchObjects,
    DescribeTable,
    SampleTableRows,
    GetServerHealth,
    RunReadQuery,
    ExplainQuery,
}

fn is_sensitive_col_name(col: &str) -> Option<&'static str> {
    let lower = col.to_ascii_lowercase();
    if [
        "password",
        "passwd",
        "pwd",
        "secret",
        "token",
        "api_key",
        "apikey",
        "access_key",
        "private_key",
        "id_card",
        "ssn",
        "credit_card",
        "bank_card",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        return Some("secret");
    }
    if lower.contains("phone") || lower.contains("mobile") || lower.contains("tel") {
        return Some("phone");
    }
    if lower.contains("email") {
        return Some("email");
    }
    None
}

fn mask_sensitive_value(kind: &str, raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match kind {
        "phone" => {
            let chars: Vec<char> = trimmed.chars().collect();
            if chars.len() >= 7 {
                let prefix: String = chars[..3].iter().collect();
                let suffix: String = chars[chars.len() - 4..].iter().collect();
                format!("{prefix}****{suffix}")
            } else {
                "[REDACTED]".into()
            }
        }
        "email" => {
            if let Some((local, domain)) = trimmed.split_once('@') {
                let first = local.chars().next().map(|c| c.to_string()).unwrap_or_default();
                format!("{first}***@{domain}")
            } else {
                "[REDACTED]".into()
            }
        }
        _ => "[REDACTED]".into(),
    }
}

fn truncate_cell_for_mcp(raw: &str, max_chars: usize) -> (String, bool) {
    let char_count = raw.chars().count();
    if char_count <= max_chars {
        return (raw.to_string(), false);
    }
    let kept: String = raw.chars().take(max_chars).collect();
    (
        format!("{kept}… [truncated, {} bytes total]", raw.len()),
        true,
    )
}

pub(crate) struct McpSession {
    pub(crate) active: Option<Arc<dyn DatabaseAdapter>>,
    pub(crate) pinned: bool,
    pub(crate) read_only: bool,
}

pub(crate) fn filter_mcp_connections(conns: Vec<ConnectionConfig>) -> Vec<ConnectionConfig> {
    conns
        .into_iter()
        .filter(|c| c.driver.is_supported() && c.mcp_allowed)
        .collect()
}

impl McpSession {
    fn connections(&self) -> Vec<ConnectionConfig> {
        if self.pinned {
            return self.active.iter().map(|a| a.config().clone()).collect();
        }
        filter_mcp_connections(load_connections())
    }

    fn connection(&self, args: &Value) -> anyhow::Result<ConnectionConfig> {
        let id = required_string(args, "connection_id")?;
        self.connections()
            .into_iter()
            .find(|c| c.id == id)
            .context("Unknown connection_id. Call list_connections to see the available IDs.")
    }

    fn selected(&self) -> anyhow::Result<&dyn DatabaseAdapter> {
        self.active
            .as_deref()
            .context("No database selected. Call list_connections, then connect_database first.")
    }

    pub(crate) async fn invoke(&mut self, name: &str, args: &Value) -> Result<Value, RpcError> {
        let tool = Tool::deserialize(Value::String(name.to_owned()))
            .map_err(|_| RpcError::new(-32601, format!("Unknown tool: {name}")))?;
        Ok(match self.call(tool, args).await {
            Ok(value) => json!({
                "content": [{"type": "text", "text": serde_json::to_string_pretty(&value).expect("JSON value")}],
                "isError": false
            }),
            Err(err) => json!({
                "content": [{"type": "text", "text": err.to_string()}],
                "isError": true
            }),
        })
    }

    pub(crate) async fn call(&mut self, tool: Tool, args: &Value) -> anyhow::Result<Value> {
        match tool {
            Tool::ListConnections => {
                let connections = self
                    .connections()
                    .into_iter()
                    .map(|c| {
                        json!({
                            "connection_id": c.id, "name": c.name, "driver": c.driver,
                            "database": c.database, "read_only": c.read_only || self.read_only
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(json!(connections))
            }
            Tool::ListDatabases => {
                let mut config = self.connection(args)?;
                config.read_only |= self.read_only;
                if self.pinned {
                    return Ok(json!([config.database]));
                }
                Ok(json!(create_adapter_async(config).await?.list_databases().await?))
            }
            Tool::ConnectDatabase => {
                let mut config = self.connection(args)?;
                if args.get("database").is_some() {
                    let database = required_string(args, "database")?;
                    ensure!(
                        config.driver.can_switch_database() || database == config.database,
                        "This connection uses its saved database"
                    );
                    ensure!(
                        !self.pinned || config.database == database,
                        "This --connection configuration is pinned to its original database"
                    );
                    config.database = database.to_owned();
                }
                let result = json!({"connection_id": config.id, "database": config.database,
                                    "read_only": self.read_only || config.read_only});
                config.read_only |= self.read_only;
                let next = create_adapter_async(config).await?;
                next.test_connection().await?;
                self.active = Some(next);
                Ok(result)
            }
            Tool::ListSchemas => match args.get("schema") {
                Some(_) => Ok(json!(
                    self.selected()?
                        .list_schema_objects(required_string(args, "schema")?)
                        .await?
                )),
                None => Ok(json!(self.selected()?.list_schemas().await?)),
            },
            Tool::SearchObjects => {
                let adapter = self.selected()?;
                let query = required_string(args, "query")?.trim().to_ascii_lowercase();
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(1, 200) as usize)
                    .unwrap_or(50);
                let explicit_schema = args.get("schema").is_some();
                let target_schemas: Vec<String> = match args.get("schema") {
                    Some(_) => vec![required_string(args, "schema")?.to_string()],
                    None => adapter
                        .list_schemas()
                        .await?
                        .into_iter()
                        .take(20)
                        .collect(),
                };
                let mut matches = Vec::new();
                for sch in target_schemas {
                    let objs = match adapter.list_schema_objects(&sch).await {
                        Ok(o) => o,
                        Err(e) if explicit_schema => return Err(e.into()),
                        Err(_) => continue,
                    };
                    for group_objs in objs.groups.values() {
                        for obj in group_objs {
                            if obj.name.to_ascii_lowercase().contains(&query) {
                                matches.push(json!({
                                    "schema": obj.schema,
                                    "name": obj.name,
                                    "type": obj.object_type,
                                    "meta": obj.meta,
                                }));
                                if matches.len() >= limit {
                                    return Ok(json!(matches));
                                }
                            }
                        }
                    }
                }
                Ok(json!(matches))
            }
            Tool::DescribeTable => {
                let adapter = self.selected()?;
                let schema = match args.get("schema") {
                    Some(_) => required_string(args, "schema")?,
                    None if adapter.driver().uses_uri_form() => "",
                    None if adapter.driver() == DbDriver::Sqlite => "main",
                    None if adapter.driver().is_mysql_family() => &adapter.config().database,
                    None => "public",
                };
                Ok(json!(
                    adapter
                        .get_table_structure(schema, required_string(args, "table")?)
                        .await?
                ))
            }
            Tool::SampleTableRows => {
                let adapter = self.selected()?;
                let table = required_string(args, "table")?;
                let schema = match args.get("schema") {
                    Some(_) => required_string(args, "schema")?.to_string(),
                    None if adapter.driver().uses_uri_form() => String::new(),
                    None if adapter.driver() == DbDriver::Sqlite => "main".to_string(),
                    None if adapter.driver().is_mysql_family() => adapter.config().database.clone(),
                    None => "public".to_string(),
                };
                let limit = args
                    .get("limit")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(1, 100) as usize)
                    .unwrap_or(10);
                let max_cell_chars = args
                    .get("max_cell_chars")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(20, 2000) as usize)
                    .unwrap_or(200);
                let mask_sensitive = args
                    .get("mask_sensitive")
                    .and_then(Value::as_bool)
                    .unwrap_or(true);

                let data = adapter
                    .query_table_data(&TableDataQuery {
                        schema: schema.clone(),
                        table: table.to_string(),
                        where_clause: None,
                        sort_col: None,
                        sort_asc: true,
                        limit,
                        offset: 0,
                    })
                    .await?;

                let col_names: Vec<String> = data.columns.iter().map(|c| c.name.clone()).collect();
                let mut masked_columns = Vec::new();
                let col_mask_kinds: Vec<Option<&'static str>> = col_names
                    .iter()
                    .map(|c| {
                        let kind = if mask_sensitive {
                            is_sensitive_col_name(c)
                        } else {
                            None
                        };
                        if kind.is_some() {
                            masked_columns.push(c.clone());
                        }
                        kind
                    })
                    .collect();

                let mut truncated_cells = 0usize;
                let sanitized_rows: Vec<Vec<Option<String>>> = data
                    .rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .enumerate()
                            .map(|(idx, cell)| {
                                cell.as_ref().map(|raw| {
                                    if let Some(Some(kind)) = col_mask_kinds.get(idx) {
                                        return mask_sensitive_value(kind, raw);
                                    }
                                    let (out, was_trunc) =
                                        truncate_cell_for_mcp(raw, max_cell_chars);
                                    if was_trunc {
                                        truncated_cells += 1;
                                    }
                                    out
                                })
                            })
                            .collect()
                    })
                    .collect();

                Ok(json!({
                    "schema": schema,
                    "table": table,
                    "columns": col_names,
                    "rows": sanitized_rows,
                    "sampled_rows": sanitized_rows.len(),
                    "total_rows_estimate": data.total_estimate,
                    "masked_columns": masked_columns,
                    "truncated_cells": truncated_cells,
                }))
            }
            Tool::GetServerHealth => {
                let adapter = self.selected()?;
                Ok(json!(adapter.get_server_metrics().await?))
            }
            Tool::RunReadQuery => {
                let adapter = self.selected()?;
                let sql = required_string(args, "sql")?;
                velodb_core::crash::record_sql(Some(adapter.driver()), sql);
                let started = std::time::Instant::now();
                let res = adapter.execute_sql(sql, self.read_only).await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let cfg = adapter.config();
                let entry = ExecutionLogEntry {
                    timestamp: now_execution_timestamp(),
                    elapsed_ms: format!("{elapsed_ms:.1} ms"),
                    sql: std::sync::Arc::from(sql),
                    source: ExecutionLogSource::Mcp,
                    conn_id: Some(cfg.id.clone()),
                    conn_name: Some(cfg.name.clone()),
                    driver: Some(adapter.driver().display_name().to_string()),
                    database: (!cfg.database.is_empty()).then(|| cfg.database.clone()),
                    affected_rows: res.as_ref().ok().and_then(|r| (r.affected_rows > 0).then_some(r.affected_rows)),
                    row_count: res.as_ref().ok().map(|r| r.rows.len()),
                    is_error: res.is_err(),
                    error_message: res.as_ref().err().map(|e| e.to_string()),
                };
                let _ = append_execution_log(entry);
                Ok(json!(res?))
            }
            Tool::ExplainQuery => {
                let adapter = self.selected()?;
                let sql = required_string(args, "sql")?;
                velodb_core::crash::record_sql(Some(adapter.driver()), sql);
                let started = std::time::Instant::now();
                let res = adapter.explain_sql(sql).await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let cfg = adapter.config();
                let entry = ExecutionLogEntry {
                    timestamp: now_execution_timestamp(),
                    elapsed_ms: format!("{elapsed_ms:.1} ms"),
                    sql: std::sync::Arc::from(format!("EXPLAIN {sql}")),
                    source: ExecutionLogSource::Mcp,
                    conn_id: Some(cfg.id.clone()),
                    conn_name: Some(cfg.name.clone()),
                    driver: Some(adapter.driver().display_name().to_string()),
                    database: (!cfg.database.is_empty()).then(|| cfg.database.clone()),
                    affected_rows: None,
                    row_count: None,
                    is_error: res.is_err(),
                    error_message: res.as_ref().err().map(|e| e.to_string()),
                };
                let _ = append_execution_log(entry);
                Ok(json!(res?))
            }
        }
    }
}

pub(crate) fn required_string<'a>(args: &'a Value, key: &str) -> anyhow::Result<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("Expected a nonempty string for {key}"))
}

// Existing callers supplying an adapter keep their original single-database scope.
