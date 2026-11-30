use crate::adapter::{create_adapter, ConnectionConfig, DatabaseAdapter, DbDriver};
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

/// Shared stdio entry point for the app bundle and the standalone MCP binary.
#[tokio::main]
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
        run_stdio_mcp(create_adapter(config.clone())?, read_only).await?;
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
    DescribeTable,
    RunReadQuery,
    ExplainQuery,
}

struct McpSession {
    active: Option<Arc<dyn DatabaseAdapter>>,
    pinned: bool,
    read_only: bool,
}

impl McpSession {
    fn connections(&self) -> Vec<ConnectionConfig> {
        if self.pinned {
            return self.active.iter().map(|a| a.config().clone()).collect();
        }
        load_connections()
            .into_iter()
            .filter(|c| c.driver.is_supported())
            .collect()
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
                let config = self.connection(args)?;
                if self.pinned {
                    return Ok(json!([config.database]));
                }
                Ok(json!(create_adapter(config)?.list_databases().await?))
            }
            Tool::ConnectDatabase => {
                let mut config = self.connection(args)?;
                if args.get("database").is_some() {
                    let database = required_string(args, "database")?;
                    ensure!(
                        !self.pinned || config.database == database,
                        "This --connection configuration is pinned to its original database"
                    );
                    config.database = database.to_owned();
                }
                let result = json!({"connection_id": config.id, "database": config.database,
                                    "read_only": self.read_only || config.read_only});
                let next = create_adapter(config)?;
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
            Tool::DescribeTable => {
                let adapter = self.selected()?;
                let schema = match args.get("schema") {
                    Some(_) => required_string(args, "schema")?,
                    None if adapter.driver() == DbDriver::Mysql => &adapter.config().database,
                    None => "public",
                };
                Ok(json!(
                    adapter
                        .get_table_structure(schema, required_string(args, "table")?)
                        .await?
                ))
            }
            Tool::RunReadQuery => Ok(json!(
                self.selected()?
                    .execute_sql(required_string(args, "sql")?, self.read_only)
                    .await?
            )),
            Tool::ExplainQuery => Ok(json!(
                self.selected()?
                    .explain_sql(required_string(args, "sql")?)
                    .await?
            )),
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
            result: Some(json!({
                "tools": [
                    {
                        "name": "list_connections",
                        "description": "List saved PostgreSQL and MySQL connections and their IDs. No database is contacted.",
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
                        "name": "describe_table",
                        "description": "Get columns, indexes, constraints, and DDL for a table",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "schema": { "type": "string", "description": "Defaults to public for PostgreSQL or the selected database for MySQL" },
                                "table": { "type": "string" }
                            },
                            "required": ["table"]
                        }
                    },
                    {
                        "name": "run_read_query",
                        "description": "Execute a SQL query (enforces read-only lock when enabled)",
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
                        "description": "Run EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON) on a SQL query",
                        "inputSchema": {
                            "type": "object",
                            "properties": {
                                "sql": { "type": "string" }
                            },
                            "required": ["sql"]
                        }
                    }
                ]
            })),
            error: None,
        },
        "tools/call" => {
            let params = params.unwrap_or(Value::Null);
            let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let Ok(tool) = Tool::deserialize(params.get("name").unwrap_or(&Value::Null)) else {
                return JsonRpcResponse {
                    jsonrpc: "2.0",
                    id,
                    result: None,
                    error: Some(
                        json!({ "code": -32601, "message": format!("Unknown tool: {name}") }),
                    ),
                };
            };
            let args = params.get("arguments").unwrap_or(&Value::Null);
            match session.call(tool, args).await {
                Ok(value) => JsonRpcResponse {
                    jsonrpc: "2.0",
                    id,
                    result: Some(json!({
                        "content": [{ "type": "text", "text": serde_json::to_string_pretty(&value).expect("JSON value") }]
                    })),
                    error: None,
                },
                Err(e) => JsonRpcResponse {
                    jsonrpc: "2.0",
                    id,
                    result: Some(json!({
                        "isError": true,
                        "content": [{ "type": "text", "text": e.to_string() }]
                    })),
                    error: None,
                },
            }
        }
        _ => JsonRpcResponse {
            jsonrpc: "2.0",
            id,
            result: None,
            error: Some(
                json!({ "code": -32601, "message": format!("Method not found: {method}") }),
            ),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        for name in ["list_connections", "list_databases", "connect_database"] {
            assert!(tools.iter().any(|tool| tool["name"] == name));
        }
        let error = session
            .call(Tool::RunReadQuery, &json!({"sql":"select 1"}))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("connect_database"));
    }
}
