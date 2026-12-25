pub mod approval;
pub mod http;
mod session;
#[cfg(test)]
mod tests;

pub use approval::{
    default_approval_socket_path, request_write_approval, ApprovalOutcome, McpApprovalEvent,
    McpApprovalMonitor, McpApprovalRequest, APPROVAL_TIMEOUT_SECS,
};
use http::run_http_mcp;
use session::McpSession;
use velodb_core::DatabaseAdapter;
use velodb_drivers::create_adapter_async;
use velodb_config::{load_connections, load_settings};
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
pub(crate) struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    pub(crate) fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn into_value(self) -> Value {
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
    let mut args = std::env::args().skip(1).peekable();
    let mut target = None;
    let mut read_only = false;
    let mut http_bind: Option<String> = None;
    let mut http_token: Option<String> = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--connection" => target = Some(args.next().context("Missing connection name or ID")?),
            "--read-only" => read_only = true,
            "--token" => http_token = Some(args.next().context("Missing bearer token for --token")?),
            "--http" | "--mcp-http" => {
                let next_addr = args
                    .peek()
                    .filter(|s| !s.starts_with('-'))
                    .cloned();
                if next_addr.is_some() {
                    let _ = args.next();
                }
                http_bind = Some(next_addr.unwrap_or_else(|| "127.0.0.1:7432".to_string()));
            }
            _ => {}
        }
    }
    let session = if let Some(key) = target {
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
        McpSession {
            active: Some(create_adapter_async(config).await?),
            pinned: true,
            read_only,
            check_settings_read_only: !read_only,
            client_name: None,
            approval_socket: approval::default_approval_socket_path(),
        }
    } else {
        McpSession {
            active: None,
            pinned: false,
            read_only,
            check_settings_read_only: true,
            client_name: None,
            approval_socket: approval::default_approval_socket_path(),
        }
    };
    if let Some(addr) = http_bind {
        run_http_mcp(&addr, session, http_token).await?;
    } else {
        run_session(session).await?;
    }
    Ok(())
}


pub async fn run_stdio_mcp(
    adapter: Arc<dyn DatabaseAdapter>,
    read_only: bool,
) -> std::io::Result<()> {
    run_session(McpSession {
        active: Some(adapter),
        pinned: true,
        read_only,
        check_settings_read_only: false,
        client_name: None,
        approval_socket: approval::default_approval_socket_path(),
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
                "description": "Execute a read-only SQL query, or a read-only serialized JSON query for document, key-value, search, graph and wide-column drivers. JSON supports collection, filter, limit and offset.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "sql": { "type": "string" }
                    },
                    "required": ["sql"]
                }
            },
            {
                "name": "run_write_query",
                "description": "Execute a write or DDL SQL/mutation query (INSERT, UPDATE, DELETE, CREATE, ALTER, DROP, etc.). Requires 'Allow Writes' enabled in VeloDB MCP settings and manual user confirmation in the VeloDB desktop app.",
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
            },
            {
                "name": "table_stats",
                "description": "Return estimated row count, column count, primary/foreign keys, and index summary for a table to help plan efficient queries.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "schema": { "type": "string", "description": "Optional schema name" },
                        "table": { "type": "string", "description": "Table or collection name" }
                    },
                    "required": ["table"]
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
        "initialize" => {
            if let Some(name) = params
                .as_ref()
                .and_then(|p| p.get("clientInfo"))
                .and_then(|c| c.get("name"))
                .and_then(|n| n.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                session.client_name = Some(name.to_owned());
            }
            JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result: Some(json!({
                    "protocolVersion": "2024-11-05",
                    "capabilities": {
                        "tools": {},
                        "resources": {}
                    },
                    "serverInfo": {
                        "name": "velodb-mcp",
                        "version": env!("CARGO_PKG_VERSION")
                    }
                })),
                error: None,
            }
        }
        "tools/list" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(tool_catalog()),
            error: None,
        },
        "resources/templates/list" => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: Some(json!({
                "resourceTemplates": [
                    {
                        "uriTemplate": "db://{connection_id}/{schema}/{table}",
                        "name": "Table Schema & DDL",
                        "description": "Inspect columns, primary/foreign keys, indexes, and DDL for a table in a saved VeloDB connection.",
                        "mimeType": "application/json"
                    }
                ]
            })),
            error: None,
        },
        "resources/list" => {
            let (result, error) = match session.list_resources().await {
                Ok(val) => (Some(val), None),
                Err(err) => (None, Some(err.into_value())),
            };
            JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result,
                error,
            }
        }
        "resources/read" => {
            let uri = params
                .as_ref()
                .and_then(|p| p.get("uri"))
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let (result, error) = match session.read_resource(uri).await {
                Ok(val) => (Some(val), None),
                Err(err) => (None, Some(err.into_value())),
            };
            JsonRpcResponse {
                jsonrpc: "2.0",
                id,
                result,
                error,
            }
        }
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

