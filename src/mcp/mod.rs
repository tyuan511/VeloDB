use crate::adapter::{create_adapter_async, ConnectionConfig, DatabaseAdapter, DbDriver};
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
    RunReadQuery,
    ExplainQuery,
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
        for name in ["list_connections", "list_databases", "connect_database", "search_objects"] {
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
}
