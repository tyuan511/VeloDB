use crate::adapter::{
    create_adapter_async, ConnectionConfig, DatabaseAdapter, DbDriver, TableDataQuery,
};
use crate::config::{load_connections, load_settings};
use anyhow::{ensure, Context as _};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    #[allow(dead_code)]
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: String,
    params: Option<Value>,
}

#[derive(Debug, Serialize)]
struct JsonRpcResponse {
    jsonrpc: &'static str,
    id: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<Value>,
}

/// A JSON-RPC error that can be attached to a response.
#[derive(Debug, Serialize)]
struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    fn into_value(self) -> Value {
        serde_json::to_value(self).expect("serializable error")
    }
}

/// Shared stdio entry point for the app bundle and the standalone MCP binary.
#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
pub async fn stdio_main() -> anyhow::Result<()> {
    ensure!(
        load_settings().mcp_enabled,
        "MCP access is disabled in VeloDB preferences"
    );
    let mut args = std::env::args().skip(1);
    let mut target = None;
    let mut read_only = false;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--connection" => target = Some(args.next().context("Missing connection name or ID")?),
            "--read-only" => read_only = true,
            _ => {}
        }
    }
    if let Some(key) = target {
        let saved = load_connections();
        let config = saved
            .iter()
            .find(|c| c.id == key)
            .or_else(|| saved.iter().find(|c| c.name == key))
            .context("Connection not found in VeloDB")?;
        ensure!(
            config.mcp_allowed,
            "MCP access is disabled for connection '{}'",
            config.name
        );
        let mut config = config.clone();
        config.read_only |= read_only;
        run_stdio_mcp(create_adapter_async(config).await?, read_only).await?;
    } else {
        run_session(McpSession {
            active: None,
            pinned: false,
            read_only,
        })
        .await?;
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Tool {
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

struct McpSession {
    active: Option<Arc<dyn DatabaseAdapter>>,
    pinned: bool,
    read_only: bool,
}

fn filter_mcp_connections(conns: Vec<ConnectionConfig>) -> Vec<ConnectionConfig> {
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

    async fn invoke(&mut self, name: &str, args: &Value) -> Result<Value, RpcError> {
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

    async fn call(&mut self, tool: Tool, args: &Value) -> anyhow::Result<Value> {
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
                crate::crash::record_sql(Some(adapter.driver()), sql);
                let started = std::time::Instant::now();
                let res = adapter.execute_sql(sql, self.read_only).await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let cfg = adapter.config();
                let entry = crate::config::ExecutionLogEntry {
                    timestamp: crate::config::now_execution_timestamp(),
                    elapsed_ms: format!("{elapsed_ms:.1} ms"),
                    sql: std::sync::Arc::from(sql),
                    source: crate::config::ExecutionLogSource::Mcp,
                    conn_id: Some(cfg.id.clone()),
                    conn_name: Some(cfg.name.clone()),
                    driver: Some(adapter.driver().display_name().to_string()),
                    database: (!cfg.database.is_empty()).then(|| cfg.database.clone()),
                    affected_rows: res.as_ref().ok().and_then(|r| (r.affected_rows > 0).then_some(r.affected_rows)),
                    row_count: res.as_ref().ok().map(|r| r.rows.len()),
                    is_error: res.is_err(),
                    error_message: res.as_ref().err().map(|e| e.to_string()),
                };
                let _ = crate::config::append_execution_log(entry);
                Ok(json!(res?))
            }
            Tool::ExplainQuery => {
                let adapter = self.selected()?;
                let sql = required_string(args, "sql")?;
                crate::crash::record_sql(Some(adapter.driver()), sql);
                let started = std::time::Instant::now();
                let res = adapter.explain_sql(sql).await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let cfg = adapter.config();
                let entry = crate::config::ExecutionLogEntry {
                    timestamp: crate::config::now_execution_timestamp(),
                    elapsed_ms: format!("{elapsed_ms:.1} ms"),
                    sql: std::sync::Arc::from(format!("EXPLAIN {sql}")),
                    source: crate::config::ExecutionLogSource::Mcp,
                    conn_id: Some(cfg.id.clone()),
                    conn_name: Some(cfg.name.clone()),
                    driver: Some(adapter.driver().display_name().to_string()),
                    database: (!cfg.database.is_empty()).then(|| cfg.database.clone()),
                    affected_rows: None,
                    row_count: None,
                    is_error: res.is_err(),
                    error_message: res.as_ref().err().map(|e| e.to_string()),
                };
                let _ = crate::config::append_execution_log(entry);
                Ok(json!(res?))
            }
        }
    }
}

fn required_string<'a>(args: &'a Value, key: &str) -> anyhow::Result<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("Expected a nonempty string for {key}"))
}

// Existing callers supplying an adapter keep their original single-database scope.
pub async fn run_stdio_mcp(
    adapter: Arc<dyn DatabaseAdapter>,
    read_only: bool,
) -> std::io::Result<()> {
    run_session(McpSession {
        active: Some(adapter),
        pinned: true,
        read_only,
    })
    .await
}

async fn run_session(mut session: McpSession) -> std::io::Result<()> {
    let stdin = tokio::io::stdin();
    let mut stdout = tokio::io::stdout();
    let mut lines = BufReader::new(stdin).lines();

    while let Some(line) = lines.next_line().await? {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: JsonRpcRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(e) => {
                let resp = JsonRpcResponse {
                    jsonrpc: "2.0",
                    id: Value::Null,
                    result: None,
                    error: Some(json!({ "code": -32700, "message": format!("Parse error: {e}") })),
                };
                let out = serde_json::to_string(&resp).unwrap_or_default() + "\n";
                stdout.write_all(out.as_bytes()).await?;
                stdout.flush().await?;
                continue;
            }
        };

        let Some(id) = req.id.clone() else {
            // Notification (e.g. notifications/initialized), no response required
            continue;
        };

        let resp = handle_request(&mut session, id, &req.method, req.params).await;
        let out = serde_json::to_string(&resp).unwrap_or_default() + "\n";
        stdout.write_all(out.as_bytes()).await?;
        stdout.flush().await?;
    }

    Ok(())
}

fn tool_catalog() -> Value {
    json!({
        "tools": [
            {
                "name": "list_connections",
                "description": "List supported saved database connections and their IDs. No database is contacted.",
                "inputSchema": { "type": "object", "properties": {} }
            },
            {
                "name": "list_databases",
                "description": "List databases visible through a saved connection without changing the current selection.",
                "inputSchema": { "type": "object", "properties": {
                    "connection_id": { "type": "string", "description": "ID from list_connections" }
                }, "required": ["connection_id"] }
            },
            {
                "name": "connect_database",
                "description": "Connect this MCP session to a saved connection and optional database. Subsequent schema, table and query tools use this selection.",
                "inputSchema": { "type": "object", "properties": {
                    "connection_id": { "type": "string", "description": "ID from list_connections" },
                    "database": { "type": "string", "description": "Database name, defaults to the saved database" }
                }, "required": ["connection_id"] }
            },
            {
                "name": "list_schemas",
                "description": "List all user schemas and database objects in the connected database",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "schema": { "type": "string", "description": "Optional schema name to list objects for" }
                    }
                }
            },
            {
                "name": "search_objects",
                "description": "Search tables, views, functions, and other objects by name across schemas",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Case-insensitive substring to match object names" },
                        "schema": { "type": "string", "description": "Optional schema name to restrict search" },
                        "limit": { "type": "integer", "description": "Max results (default 50, max 200)" }
                    },
                    "required": ["query"]
                }
            },
            {
                "name": "describe_table",
                "description": "Get columns, indexes, constraints, and DDL for a table",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "schema": { "type": "string", "description": "Defaults to the driver’s default schema or selected database" },
                        "table": { "type": "string" }
                    },
                    "required": ["table"]
                }
            },
            {
                "name": "sample_table_rows",
                "description": "Safely sample rows from a table with automatic long-cell truncation and sensitive column masking (password, token, secret, phone, email, etc.).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "schema": { "type": "string", "description": "Optional schema name" },
                        "table": { "type": "string", "description": "Table or collection name" },
                        "limit": { "type": "integer", "description": "Max rows to sample (default 10, max 100)" },
                        "max_cell_chars": { "type": "integer", "description": "Max characters per cell before truncation (default 200, max 2000)" },
                        "mask_sensitive": { "type": "boolean", "description": "Mask sensitive columns such as passwords/tokens/phones/emails (default true)" }
                    },
                    "required": ["table"]
                }
            },
            {
                "name": "get_server_health",
                "description": "Return live server health metrics including active/slow queries, connection stats, cache hit ratio, and largest tables.",
                "inputSchema": {
                    "type": "object",
                    "properties": {}
                }
            },
            {
                "name": "run_read_query",
                "description": "Execute SQL, or a serialized JSON query for document, key-value, search, graph and wide-column drivers. JSON supports collection, filter, limit and offset.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sql": { "type": "string" }
                    },
                    "required": ["sql"]
                }
            },
            {
                "name": "explain_query",
                "description": "Return the database-specific execution plan for a SQL query",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sql": { "type": "string" }
                    },
                    "required": ["sql"]
                }
            }
        ]
    })
}

async fn handle_request(
    session: &mut McpSession,
    id: Value,
    method: &str,
    params: Option<Value>,
) -> JsonRpcResponse {
    match method {
        "initialize" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({
                "protocolVersion": "2024-11-05",
                "capabilities": { "tools": {} },
                "serverInfo": {
                    "name": "velodb-mcp",
                    "version": env!("CARGO_PKG_VERSION")
                }
            })),
            error: None,
        },
        "tools/list" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(tool_catalog()),
            error: None,
        },
        "tools/call" => {
            let params = params.unwrap_or(Value::Null);
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let args = params.get("arguments").unwrap_or(&Value::Null);
            let (result, error) = match session.invoke(name, args).await {
                Ok(value) => (Some(value), None),
                Err(err) => (None, Some(err.into_value())),
            };
            JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result,
                error,
            }
        }
        _ => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(
                RpcError::new(-32601, format!("Method not found: {method}")).into_value(),
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::create_adapter;

    #[tokio::test]
    async fn pinned_clients_only_discover_the_original_database_without_credentials() {
        let mut config = ConnectionConfig::from_uri("postgres://reader@localhost/example").unwrap();
        config.id = "saved".into();
        config.password = "fixture".into();
        let mut session = McpSession {
            active: Some(create_adapter(config).unwrap()),
            pinned: true,
            read_only: true,
        };
        let listed = session
            .call(Tool::ListConnections, &json!({}))
            .await
            .unwrap();
        assert_eq!(
            listed,
            json!([{"connection_id":"saved", "name":"example@localhost",
            "driver":"postgres","database":"example","read_only":true}])
        );
        assert_eq!(
            session
                .call(Tool::ListDatabases, &json!({"connection_id":"saved"}))
                .await
                .unwrap(),
            json!(["example"])
        );
        for args in [
            json!({"connection_id":"other"}),
            json!({"connection_id":"saved","database":"other"}),
        ] {
            assert!(session.call(Tool::ConnectDatabase, &args).await.is_err());
        }
    }

    #[tokio::test]
    async fn sqlite_mcp_uses_the_saved_file_and_main_schema() -> anyhow::Result<()> {
        let file = tempfile::NamedTempFile::new()?;
        rusqlite::Connection::open(file.path())?.execute("CREATE TABLE notes(id INTEGER PRIMARY KEY)", [])?;
        let cfg = ConnectionConfig::from_uri(&format!("sqlite://{}", file.path().display()))?;
        let id = cfg.id.clone();
        let mut session = McpSession { active: Some(create_adapter(cfg)?), pinned: true, read_only: true };
        session.call(Tool::ConnectDatabase, &json!({"connection_id": id})).await?;
        assert_eq!(session.call(Tool::ListSchemas, &json!({})).await?, json!(["main"]));
        assert_eq!(session.call(Tool::DescribeTable, &json!({"table":"notes"})).await?["schema"], "main");
        let found = session.call(Tool::SearchObjects, &json!({"query":"not"})).await?;
        assert_eq!(found.as_array().unwrap().len(), 1);
        assert_eq!(found[0]["name"], "notes");
        assert_eq!(session.call(Tool::RunReadQuery, &json!({"sql":"SELECT count(*) FROM notes"})).await?["rows"], json!([["0"]]));
        assert!(session.call(Tool::RunReadQuery, &json!({"sql":"INSERT INTO notes DEFAULT VALUES"})).await.is_err());
        assert!(session.call(Tool::ConnectDatabase, &json!({"connection_id":id, "database":"/other.db"})).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn a_new_session_can_discover_tools_before_selecting_a_database() {
        let mut session = McpSession {
            active: None,
            pinned: false,
            read_only: true,
        };
        let response = handle_request(&mut session, json!(1), "tools/list", None).await;
        let tools = response.result.unwrap()["tools"]
            .as_array()
            .unwrap()
            .clone();
        for name in [
            "list_connections",
            "list_databases",
            "connect_database",
            "search_objects",
            "sample_table_rows",
            "get_server_health",
        ] {
            assert!(tools.iter().any(|tool| tool["name"] == name));
        }
        let error = session
            .call(Tool::RunReadQuery, &json!({"sql":"select 1"}))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("connect_database"));
    }

    #[test]
    fn mcp_allowed_filters_out_disabled_connections() {
        let mut allowed = ConnectionConfig::from_uri("postgres://u@localhost/a").unwrap();
        allowed.mcp_allowed = true;
        let mut blocked = ConnectionConfig::from_uri("postgres://u@localhost/b").unwrap();
        blocked.mcp_allowed = false;
        let visible = filter_mcp_connections(vec![allowed.clone(), blocked]);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].database, "a");
    }

    #[tokio::test]
    async fn sample_table_rows_masks_sensitive_columns_and_truncates_large_cells() -> anyhow::Result<()> {
        let file = tempfile::NamedTempFile::new()?;
        let conn = rusqlite::Connection::open(file.path())?;
        conn.execute(
            "CREATE TABLE users(id INTEGER PRIMARY KEY, email TEXT, phone TEXT, password_hash TEXT, bio TEXT)",
            [],
        )?;
        let long_bio = "x".repeat(300);
        conn.execute(
            "INSERT INTO users(id, email, phone, password_hash, bio) VALUES (1, 'alice@example.com', '13812345678', 's3cr3t', ?1)",
            [&long_bio],
        )?;
        let cfg = ConnectionConfig::from_uri(&format!("sqlite://{}", file.path().display()))?;
        let mut session = McpSession {
            active: Some(create_adapter(cfg)?),
            pinned: true,
            read_only: true,
        };
        let sampled = session
            .call(
                Tool::SampleTableRows,
                &json!({"table": "users", "limit": 5, "max_cell_chars": 50}),
            )
            .await?;
        assert_eq!(sampled["sampled_rows"], 1);
        assert_eq!(sampled["truncated_cells"], 1);
        let row = sampled["rows"][0].as_array().unwrap();
        assert_eq!(row[1], "a***@example.com");
        assert_eq!(row[2], "138****5678");
        assert_eq!(row[3], "[REDACTED]");
        assert!(row[4].as_str().unwrap().contains("[truncated, 300 bytes total]"));
        Ok(())
    }
}
