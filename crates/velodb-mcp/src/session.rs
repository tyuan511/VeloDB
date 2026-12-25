use crate::approval::{request_write_approval, ApprovalOutcome, McpApprovalRequest};
use crate::RpcError;
use anyhow::{bail, ensure, Context as _};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::Arc;
use velodb_config::{
    append_execution_log, append_mcp_audit_entry, load_connections, load_settings,
    now_execution_timestamp, ExecutionLogEntry, ExecutionLogSource, McpAuditEntry,
};
use velodb_core::{
    strip_sql_leading_comments, AdapterError, ConnectionConfig, DatabaseAdapter, DbDriver,
    TableDataQuery,
};
use velodb_drivers::{create_adapter_async, is_query_read_only};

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
    RunWriteQuery,
    ExplainQuery,
    TableStats,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WriteRiskLevel {
    SafeWrite,
    HighRiskWrite,
}

/// Classifies a non-read-only SQL statement into SafeWrite (single INSERT, or single UPDATE
/// with a real top-level WHERE clause) vs HighRiskWrite (multi-statement, DELETE, DDL,
/// GRANT/REVOKE, or UPDATE without WHERE). Uses SQL lexing so comments, string literals,
/// and quoted identifiers cannot spoof keywords or smuggle extra statements.
pub(crate) fn classify_write_risk(sql: &str) -> WriteRiskLevel {
    use velodb_core::lexer::{scan_significant, Sig};
    let mut sigs = scan_significant(sql, true);
    while matches!(sigs.last(), Some(Sig::Semi)) {
        sigs.pop();
    }
    if sigs.is_empty() {
        return WriteRiskLevel::HighRiskWrite;
    }
    // Reject any multi-statement batch (e.g. `INSERT ...; DROP TABLE ...`).
    if sigs.iter().any(|s| matches!(s, Sig::Semi)) {
        return WriteRiskLevel::HighRiskWrite;
    }
    let first = match sigs.first() {
        Some(Sig::Word(w)) => w.to_ascii_uppercase(),
        _ => return WriteRiskLevel::HighRiskWrite,
    };
    match first.as_str() {
        "INSERT" => WriteRiskLevel::SafeWrite,
        "UPDATE" => {
            // Require a top-level WHERE keyword outside parentheses, strings, comments, and quotes.
            let mut depth = 0i32;
            let mut has_top_level_where = false;
            for tok in &sigs[1..] {
                match tok {
                    Sig::LParen => depth += 1,
                    Sig::RParen => depth = (depth - 1).max(0),
                    Sig::Word(w) if depth == 0 && w.eq_ignore_ascii_case("WHERE") => {
                        has_top_level_where = true;
                        break;
                    }
                    _ => {}
                }
            }
            if has_top_level_where {
                WriteRiskLevel::SafeWrite
            } else {
                WriteRiskLevel::HighRiskWrite
            }
        }
        // DELETE, DDL (DROP/TRUNCATE/ALTER/CREATE/RENAME), DCL (GRANT/REVOKE), CTE writes, etc.
        _ => WriteRiskLevel::HighRiskWrite,
    }
}

pub(crate) fn is_sensitive_col_name_with_custom(col: &str, custom_csv: &str) -> Option<&'static str> {
    if let Some(kind) = is_sensitive_col_name(col) {
        return Some(kind);
    }
    let lower = col.to_ascii_lowercase();
    for pat in custom_csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if lower.contains(&pat.to_ascii_lowercase()) {
            return Some("custom");
        }
    }
    None
}

pub(crate) fn parse_db_resource_uri(uri: &str) -> Option<(String, String, String)> {
    let rest = uri.strip_prefix("db://")?;
    let mut parts = rest.splitn(3, '/');
    let conn_id = parts.next()?.trim();
    let schema = parts.next()?.trim();
    let table = parts.next()?.trim();
    if conn_id.is_empty() || table.is_empty() {
        return None;
    }
    Some((conn_id.to_string(), schema.to_string(), table.to_string()))
}

fn default_schema_for(cfg: &ConnectionConfig) -> String {
    if cfg.driver.is_postgres() {
        "public".to_string()
    } else if cfg.driver == DbDriver::Sqlite {
        "main".to_string()
    } else if cfg.driver == DbDriver::Sqlserver {
        "dbo".to_string()
    } else {
        cfg.database.clone()
    }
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

#[derive(Clone)]
pub(crate) struct McpSession {
    pub(crate) active: Option<Arc<dyn DatabaseAdapter>>,
    pub(crate) pinned: bool,
    pub(crate) read_only: bool,
    pub(crate) check_settings_read_only: bool,
    pub(crate) client_name: Option<String>,
    pub(crate) approval_socket: PathBuf,
}

pub(crate) fn filter_mcp_connections(conns: Vec<ConnectionConfig>) -> Vec<ConnectionConfig> {
    conns
        .into_iter()
        .filter(|c| c.driver.is_supported() && c.mcp_allowed)
        .collect()
}

impl McpSession {
    fn effective_read_only(&self) -> bool {
        if self.read_only {
            return true;
        }
        if self.check_settings_read_only {
            let s = load_settings();
            return s.mcp_read_only || s.mcp_write_policy == "read_only";
        }
        false
    }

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
                let effective_ro = self.effective_read_only();
                let connections = self
                    .connections()
                    .into_iter()
                    .map(|c| {
                        json!({
                            "connection_id": c.id, "name": c.name, "driver": c.driver,
                            "database": c.database, "read_only": c.read_only || effective_ro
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
                                    "read_only": self.effective_read_only() || config.read_only});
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
                let custom_mask = load_settings().mcp_custom_mask_cols;
                let mut masked_columns = Vec::new();
                let col_mask_kinds: Vec<Option<&'static str>> = col_names
                    .iter()
                    .map(|c| {
                        let kind = if mask_sensitive {
                            is_sensitive_col_name_with_custom(c, &custom_mask)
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

                let cfg = adapter.config();
                let _ = append_mcp_audit_entry(McpAuditEntry::new(
                    self.client_name.as_deref().unwrap_or("MCP Client"),
                    &cfg.name,
                    &cfg.env,
                    &cfg.database,
                    "sample_table_rows",
                    format!("{schema}.{table} (limit {limit})"),
                    "allowed",
                    masked_columns.clone(),
                    data.elapsed_ms,
                ));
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
            Tool::TableStats => {
                let adapter = self.selected()?;
                let started = std::time::Instant::now();
                let table = required_string(args, "table")?;
                let schema = args
                    .get("schema")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| default_schema_for(adapter.config()));
                let st = adapter.get_table_structure(&schema, table).await?;
                let page = adapter
                    .query_table_page(
                        &TableDataQuery {
                            schema: schema.clone(),
                            table: table.to_string(),
                            where_clause: None,
                            sort_col: None,
                            sort_asc: true,
                            limit: 1,
                            offset: 0,
                        },
                        &st.columns,
                    )
                    .await?;
                let pk_cols: Vec<&str> = st
                    .columns
                    .iter()
                    .filter(|c| c.is_pk)
                    .map(|c| c.name.as_str())
                    .collect();
                let fk_cols: Vec<Value> = st
                    .columns
                    .iter()
                    .filter_map(|c| {
                        let target = c.fk_table.as_deref()?;
                        Some(json!({
                            "column": c.name,
                            "references_table": target,
                            "references_column": c.fk_column.as_deref().unwrap_or("id"),
                        }))
                    })
                    .collect();
                let elapsed = started.elapsed().as_secs_f64() * 1000.0;
                let cfg = adapter.config();
                let _ = append_mcp_audit_entry(McpAuditEntry::new(
                    self.client_name.as_deref().unwrap_or("MCP Client"),
                    &cfg.name,
                    &cfg.env,
                    &cfg.database,
                    "table_stats",
                    format!("{schema}.{table}"),
                    "allowed",
                    Vec::new(),
                    elapsed,
                ));
                Ok(json!({
                    "schema": schema,
                    "table": table,
                    "estimated_rows": page.total_estimate,
                    "column_count": st.columns.len(),
                    "primary_keys": pk_cols,
                    "foreign_keys": fk_cols,
                    "index_count": st.indexes.len(),
                    "indexes": st.indexes,
                    "constraint_count": st.constraints.len(),
                }))
            }
            Tool::GetServerHealth => {
                let adapter = self.selected()?;
                Ok(json!(adapter.get_server_metrics().await?))
            }
            Tool::RunReadQuery => {
                let sql = required_string(args, "sql")?;
                self.execute_query_tool("run_read_query", sql).await
            }
            Tool::RunWriteQuery => {
                let sql = required_string(args, "sql")?;
                self.execute_query_tool("run_write_query", sql).await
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

    async fn execute_query_tool(&self, tool_name: &str, sql: &str) -> anyhow::Result<Value> {
        let adapter = self.selected()?;
        let driver = adapter.driver();
        let cfg = adapter.config().clone();
        velodb_core::crash::record_sql(Some(driver), sql);

        let is_read = is_query_read_only(driver, sql);
        let started = std::time::Instant::now();
        let settings = load_settings();
        let client_label = self
            .client_name
            .clone()
            .unwrap_or_else(|| "MCP Client".to_string());

        let mut decision = "allowed";
        let res = if is_read {
            adapter.execute_sql(sql, true).await
        } else if tool_name == "run_read_query" || cfg.read_only {
            decision = "blocked_readonly";
            Err(AdapterError::ReadOnlyViolation)
        } else if self.effective_read_only() {
            decision = "blocked_readonly";
            Err(AdapterError::Query(
                "MCP is in read-only mode. Enable 'Allow Writes' in VeloDB Settings -> MCP (and remove --read-only from client config) to request write execution."
                    .into(),
            ))
        } else if settings.mcp_prod_force_readonly && cfg.env.eq_ignore_ascii_case("prod") {
            decision = "blocked_prod";
            Err(AdapterError::Query(
                "Production write guard: MCP writes are blocked on production connections. Disable 'Force Production Read-Only' in VeloDB MCP settings only if strictly necessary."
                    .into(),
            ))
        } else {
            let risk = classify_write_risk(sql);
            let is_local_env = cfg.env.eq_ignore_ascii_case("local")
                || cfg.env.eq_ignore_ascii_case("dev");
            let auto_allow_dev_safe = settings.mcp_write_policy == "dev_auto_safe"
                && is_local_env
                && risk == WriteRiskLevel::SafeWrite;

            if auto_allow_dev_safe {
                decision = "allowed";
                adapter.execute_sql(sql, false).await
            } else {
                let approval_req = McpApprovalRequest {
                    id: 0,
                    client: client_label.clone(),
                    conn_id: cfg.id.clone(),
                    conn_name: cfg.name.clone(),
                    driver: driver.display_name().to_string(),
                    database: cfg.database.clone(),
                    tool: tool_name.to_string(),
                    sql: sql.to_string(),
                    summary: summarize_write_query(sql),
                    time: now_execution_timestamp(),
                };
                let socket_path = self.approval_socket.clone();
                let outcome = tokio::task::spawn_blocking(move || {
                    request_write_approval(&socket_path, &approval_req)
                })
                .await
                .map_err(|e| anyhow::anyhow!("Approval task failed: {e}"))?;

                match outcome {
                    Ok(ApprovalOutcome::Approved) => {
                        decision = "approved";
                        adapter.execute_sql(sql, false).await
                    }
                    Ok(ApprovalOutcome::Denied) => {
                        decision = "denied";
                        Err(AdapterError::Query(
                            "Write query was denied by the user in VeloDB.".into(),
                        ))
                    }
                    Ok(ApprovalOutcome::TimedOut) => {
                        decision = "denied";
                        Err(AdapterError::Query(
                            "Write query approval timed out waiting for confirmation in VeloDB."
                                .into(),
                        ))
                    }
                    Err(err) => {
                        decision = "error";
                        Err(AdapterError::Query(format!(
                            "Write approval required, but the VeloDB desktop app is unavailable ({err}). Open VeloDB and retry."
                        )))
                    }
                }
            }
        };

        let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
        if res.is_err() && decision == "allowed" {
            decision = "error";
        }
        let sql_summary: String = sql.trim().chars().take(160).collect();
        let _ = append_mcp_audit_entry(McpAuditEntry::new(
            client_label,
            &cfg.name,
            &cfg.env,
            &cfg.database,
            tool_name,
            sql_summary,
            decision,
            Vec::new(),
            elapsed_ms,
        ));
        let entry = ExecutionLogEntry {
            timestamp: now_execution_timestamp(),
            elapsed_ms: format!("{elapsed_ms:.1} ms"),
            sql: std::sync::Arc::from(sql),
            source: ExecutionLogSource::Mcp,
            conn_id: Some(cfg.id),
            conn_name: Some(cfg.name),
            driver: Some(driver.display_name().to_string()),
            database: (!cfg.database.is_empty()).then_some(cfg.database),
            affected_rows: res
                .as_ref()
                .ok()
                .and_then(|r| (r.affected_rows > 0).then_some(r.affected_rows)),
            row_count: res.as_ref().ok().map(|r| r.rows.len()),
            is_error: res.is_err(),
            error_message: res.as_ref().err().map(|e| e.to_string()),
        };
        let _ = append_execution_log(entry);
        match res {
            Ok(val) => Ok(json!(val)),
            Err(err) => bail!("{err}"),
        }
    }

    pub(crate) async fn list_resources(&self) -> Result<Value, RpcError> {
        let Some(adapter) = self.active.as_deref() else {
            return Ok(json!({ "resources": [] }));
        };
        let cfg = adapter.config();
        let schema = default_schema_for(cfg);
        let objs = adapter
            .list_schema_objects(&schema)
            .await
            .map_err(|e| RpcError::new(-32000, e.to_string()))?;
        let mut resources = Vec::new();
        for list in objs.groups.values() {
            for obj in list {
                let sch = if obj.schema.is_empty() {
                    schema.as_str()
                } else {
                    obj.schema.as_str()
                };
                resources.push(json!({
                    "uri": format!("db://{}/{}/{}", cfg.id, sch, obj.name),
                    "name": format!("{sch}.{}", obj.name),
                    "description": format!("{} ({})", obj.name, cfg.name),
                    "mimeType": "application/json"
                }));
                if resources.len() >= 100 {
                    break;
                }
            }
            if resources.len() >= 100 {
                break;
            }
        }
        Ok(json!({ "resources": resources }))
    }

    pub(crate) async fn read_resource(&self, uri: &str) -> Result<Value, RpcError> {
        let Some((conn_id, schema, table)) = parse_db_resource_uri(uri) else {
            return Err(RpcError::new(
                -32602,
                format!("Invalid resource URI '{uri}'. Expected db://<connection_id>/<schema>/<table>"),
            ));
        };
        let adapter: Arc<dyn DatabaseAdapter> =
            if let Some(active) = self.active.as_ref().filter(|a| a.config().id == conn_id) {
                Arc::clone(active)
            } else {
                let mut cfg = self
                    .connections()
                    .into_iter()
                    .find(|c| c.id == conn_id)
                    .ok_or_else(|| {
                        RpcError::new(-32602, format!("Connection '{conn_id}' not found or not allowed for MCP"))
                    })?;
                cfg.read_only |= self.effective_read_only();
                create_adapter_async(cfg)
                    .await
                    .map_err(|e| RpcError::new(-32000, e.to_string()))?
            };
        let structure = adapter
            .get_table_structure(&schema, &table)
            .await
            .map_err(|e| RpcError::new(-32000, e.to_string()))?;
        let text = serde_json::to_string_pretty(&structure).unwrap_or_default();
        Ok(json!({
            "contents": [
                {
                    "uri": uri,
                    "mimeType": "application/json",
                    "text": text
                }
            ]
        }))
    }
}

fn summarize_write_query(sql: &str) -> String {
    let stripped = strip_sql_leading_comments(sql).trim();
    let verb = stripped
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .find(|s| !s.is_empty())
        .unwrap_or("WRITE")
        .to_ascii_uppercase();
    format!("{verb} statement requires manual approval")
}

pub(crate) fn required_string<'a>(args: &'a Value, key: &str) -> anyhow::Result<&'a str> {
    args.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .with_context(|| format!("Expected a nonempty string for {key}"))
}

// Existing callers supplying an adapter keep their original single-database scope.
