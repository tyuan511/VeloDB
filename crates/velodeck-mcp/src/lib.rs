mod session;
#[cfg(test)]
mod tests;

use session::McpSession;
use velodeck_core::DatabaseAdapter;
use velodeck_drivers::create_adapter_async;
use velodeck_config::{load_connections, load_settings};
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
    velodeck_ssh::init_runtime(tokio::runtime::Handle::current());
    ensure!(
        load_settings().mcp_enabled,
        "MCP access is disabled in VeloDeck preferences"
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
            .context("Connection not found in VeloDeck")?;
        ensure!(
            config.mcp_allowed,
            "MCP access is disabled for connection '{}'",
            config.name
        );
        let mut config = config.clone();
        config.read_only |= read_only;
        run_stdio_mcp(create_adapter_async(config).await?, read_only).await?;
    } else {
        run_session(McpSession::new(None, false, read_only)).await?;
    }
    Ok(())
}


pub async fn run_stdio_mcp(
    adapter: Arc<dyn DatabaseAdapter>,
    read_only: bool,
) -> std::io::Result<()> {
    run_session(McpSession::new(Some(adapter), true, read_only)).await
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
            },
            {
                "name": "list_resources",
                "description": "List unified saved resources across databases, SSH hosts, and object storage (secrets are never returned).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "kind": {
                            "type": "string",
                            "enum": ["database", "ssh", "object_storage"],
                            "description": "Optional resource kind filter"
                        }
                    }
                }
            },
            {
                "name": "list_hosts",
                "description": "List saved SSH hosts with MCP access enabled. No SSH host is contacted.",
                "inputSchema": { "type": "object", "properties": {} }
            },
            {
                "name": "open_host_session",
                "description": "Open a reusable SSH session to a saved host from list_hosts.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "host_id": { "type": "string", "description": "ID from list_hosts or list_resources" }
                    },
                    "required": ["host_id"]
                }
            },
            {
                "name": "execute_command",
                "description": "Execute a shell command on an open SSH session. Rejected when session or host read-only mode is enabled.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string", "description": "Session ID from open_host_session" },
                        "command": { "type": "string", "description": "Shell command to execute" },
                        "timeout_secs": { "type": "integer", "description": "Timeout in seconds (1-300, default 30)" },
                        "max_bytes": { "type": "integer", "description": "Max captured output bytes (1024-1048576, default 65536)" }
                    },
                    "required": ["session_id", "command"]
                }
            },
            {
                "name": "close_host_session",
                "description": "Disconnect and close an open SSH host session.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" }
                    },
                    "required": ["session_id"]
                }
            },
            {
                "name": "sftp_list",
                "description": "List directory contents on an open SSH host via SFTP.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" },
                        "path": { "type": "string", "description": "Remote directory path" },
                        "timeout_secs": { "type": "integer", "description": "Timeout in seconds (1-300, default 30)" }
                    },
                    "required": ["session_id", "path"]
                }
            },
            {
                "name": "sftp_read",
                "description": "Read a remote file on an open SSH host via SFTP.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" },
                        "path": { "type": "string" },
                        "max_bytes": { "type": "integer", "description": "Max bytes to read (default 262144, max 2097152)" },
                        "encoding": { "type": "string", "enum": ["utf8", "base64"], "description": "Output encoding (default utf8)" },
                        "timeout_secs": { "type": "integer", "description": "Timeout in seconds (1-300, default 30)" }
                    },
                    "required": ["session_id", "path"]
                }
            },
            {
                "name": "sftp_write",
                "description": "Write content to a remote file via SFTP. Rejected when session or host read-only mode is enabled.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "session_id": { "type": "string" },
                        "path": { "type": "string" },
                        "content": { "type": "string" },
                        "encoding": { "type": "string", "enum": ["utf8", "base64"], "description": "Input encoding (default utf8)" },
                        "timeout_secs": { "type": "integer", "description": "Timeout in seconds (1-300, default 30)" }
                    },
                    "required": ["session_id", "path", "content"]
                }
            },
            {
                "name": "list_object_storages",
                "description": "List saved S3 / R2 / OSS / MinIO object storage resources with MCP access enabled (secrets are never returned).",
                "inputSchema": { "type": "object", "properties": {} }
            },
            {
                "name": "s3_list",
                "description": "List objects and folders in an object storage bucket prefix with optional cursor pagination.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "storage_id": { "type": "string", "description": "ID from list_object_storages or list_resources" },
                        "path": { "type": "string", "description": "Directory prefix path (defaults to storage root / configured prefix)" },
                        "cursor": { "type": "string", "description": "Continuation token from a previous s3_list response" },
                        "max_keys": { "type": "integer", "description": "Max entries per page (1-1000, default 200)" }
                    },
                    "required": ["storage_id"]
                }
            },
            {
                "name": "s3_read",
                "description": "Read object contents from an object storage resource (UTF-8 or Base64).",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "storage_id": { "type": "string", "description": "ID from list_object_storages or list_resources" },
                        "path": { "type": "string", "description": "Object path inside the bucket (e.g. /logs/app.log)" },
                        "max_bytes": { "type": "integer", "description": "Max bytes to read (default 262144, max 2097152)" },
                        "encoding": { "type": "string", "enum": ["utf8", "base64"], "description": "Output encoding (default utf8)" }
                    },
                    "required": ["storage_id", "path"]
                }
            },
            {
                "name": "s3_write",
                "description": "Write content to an object storage object. Rejected when session or storage read-only mode is enabled.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "storage_id": { "type": "string", "description": "ID from list_object_storages or list_resources" },
                        "path": { "type": "string", "description": "Object path inside the bucket (e.g. /exports/out.json)" },
                        "content": { "type": "string" },
                        "encoding": { "type": "string", "enum": ["utf8", "base64"], "description": "Input encoding (default utf8)" }
                    },
                    "required": ["storage_id", "path", "content"]
                }
            },
            {
                "name": "s3_metadata",
                "description": "Inspect object headers and metadata (content type, size, ETag, storage class, custom metadata) via S3 HEAD.",
                "inputSchema": {
                    "type": "object",
                    "properties": {
                        "storage_id": { "type": "string", "description": "ID from list_object_storages or list_resources" },
                        "path": { "type": "string", "description": "Object path inside the bucket" }
                    },
                    "required": ["storage_id", "path"]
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
                    "name": "velodeck-mcp",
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

