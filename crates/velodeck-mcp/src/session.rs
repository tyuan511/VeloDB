use crate::RpcError;
use anyhow::{bail, ensure, Context as _};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use velodeck_config::{
    append_execution_log, load_connections, load_object_storage_resources, load_ssh_resources,
    now_execution_timestamp, ExecutionLogEntry, ExecutionLogSource,
};
use velodeck_core::resource::ObjectStorageConfig;
use velodeck_core::storage::FileResourceProvider;
use velodeck_core::{
    ConnectionConfig, DatabaseAdapter, DbDriver, ResourceRecord, SshResourceConfig, TableDataQuery,
};
use velodeck_drivers::create_adapter_async;
use velodeck_files::S3FileProvider;
use velodeck_ssh::ssh::{connect_mcp_target, McpSshSession};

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
    ListResources,
    ListHosts,
    OpenHostSession,
    ExecuteCommand,
    CloseHostSession,
    SftpList,
    SftpRead,
    SftpWrite,
    ListObjectStorages,
    S3List,
    S3Read,
    S3Write,
    S3Metadata,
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

pub(crate) struct ActiveSshSession {
    pub(crate) host_id: String,
    pub(crate) host_name: String,
    pub(crate) read_only: bool,
    pub(crate) session: McpSshSession,
}

pub(crate) struct McpSession {
    pub(crate) active: Option<Arc<dyn DatabaseAdapter>>,
    pub(crate) pinned: bool,
    pub(crate) read_only: bool,
    pub(crate) ssh_sessions: HashMap<String, ActiveSshSession>,
    pub(crate) ssh_hosts_override: Option<Vec<SshResourceConfig>>,
    pub(crate) db_connections_override: Option<Vec<ConnectionConfig>>,
    pub(crate) object_storage_override: Option<Vec<ObjectStorageConfig>>,
}

pub(crate) fn filter_mcp_connections(conns: Vec<ConnectionConfig>) -> Vec<ConnectionConfig> {
    conns
        .into_iter()
        .filter(|c| c.driver.is_supported() && c.mcp_allowed)
        .collect()
}

pub(crate) fn filter_mcp_ssh_hosts(hosts: Vec<SshResourceConfig>) -> Vec<SshResourceConfig> {
    hosts.into_iter().filter(|h| h.mcp_allowed).collect()
}

pub(crate) fn filter_mcp_object_storage(
    stores: Vec<ObjectStorageConfig>,
) -> Vec<ObjectStorageConfig> {
    stores.into_iter().filter(|s| s.mcp_allowed).collect()
}

fn check_write_allowed(
    session_read_only: bool,
    resource_read_only: bool,
    resource_label: &str,
    op: &str,
) -> anyhow::Result<()> {
    ensure!(
        !session_read_only,
        "MCP session is running in --read-only mode; {op} is disabled"
    );
    ensure!(
        !resource_read_only,
        "{resource_label} is configured as read-only; {op} is disabled"
    );
    Ok(())
}

pub(crate) fn check_ssh_write_allowed(
    session_read_only: bool,
    host_read_only: bool,
    op: &str,
) -> anyhow::Result<()> {
    check_write_allowed(session_read_only, host_read_only, "SSH host", op)
}

pub(crate) fn check_storage_write_allowed(
    session_read_only: bool,
    storage_read_only: bool,
    op: &str,
) -> anyhow::Result<()> {
    check_write_allowed(
        session_read_only,
        storage_read_only,
        "Object storage",
        op,
    )
}

fn encode_bytes_for_mcp(
    bytes: Vec<u8>,
    requested_encoding: &str,
) -> anyhow::Result<(usize, String, &'static str)> {
    ensure!(
        matches!(requested_encoding, "utf8" | "base64"),
        "Unsupported encoding '{requested_encoding}'. Expected 'utf8' or 'base64'."
    );
    let len = bytes.len();
    let (content, actual_enc) = if requested_encoding == "base64" {
        (BASE64.encode(&bytes), "base64")
    } else {
        match String::from_utf8(bytes) {
            Ok(text) => (text, "utf8"),
            Err(err) => (BASE64.encode(err.as_bytes()), "base64"),
        }
    };
    Ok((len, content, actual_enc))
}

fn decode_mcp_write_payload(content: &str, encoding: &str) -> anyhow::Result<Vec<u8>> {
    match encoding {
        "utf8" => Ok(content.as_bytes().to_vec()),
        "base64" => BASE64
            .decode(content.trim().as_bytes())
            .context("Invalid base64 content"),
        other => bail!("Unsupported encoding '{other}'. Expected 'utf8' or 'base64'."),
    }
}

fn normalize_storage_path(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.starts_with('/') {
        trimmed.to_owned()
    } else {
        format!("/{trimmed}")
    }
}

impl McpSession {
    pub(crate) fn new(
        active: Option<Arc<dyn DatabaseAdapter>>,
        pinned: bool,
        read_only: bool,
    ) -> Self {
        Self {
            active,
            pinned,
            read_only,
            ssh_sessions: HashMap::new(),
            ssh_hosts_override: None,
            db_connections_override: None,
            object_storage_override: None,
        }
    }

    fn connections(&self) -> Vec<ConnectionConfig> {
        if self.pinned {
            return self.active.iter().map(|a| a.config().clone()).collect();
        }
        let raw = self
            .db_connections_override
            .clone()
            .unwrap_or_else(load_connections);
        filter_mcp_connections(raw)
    }

    fn all_ssh_hosts(&self) -> Vec<SshResourceConfig> {
        if self.pinned {
            return Vec::new();
        }
        self.ssh_hosts_override
            .clone()
            .unwrap_or_else(load_ssh_resources)
    }

    fn ssh_hosts(&self) -> Vec<SshResourceConfig> {
        filter_mcp_ssh_hosts(self.all_ssh_hosts())
    }

    fn all_object_storage_resources(&self) -> Vec<ObjectStorageConfig> {
        if self.pinned {
            return Vec::new();
        }
        self.object_storage_override
            .clone()
            .unwrap_or_else(load_object_storage_resources)
    }

    fn object_storage_resources(&self) -> Vec<ObjectStorageConfig> {
        filter_mcp_object_storage(self.all_object_storage_resources())
    }

    fn resolve_mcp_object_storage(&self, storage_id: &str) -> anyhow::Result<ObjectStorageConfig> {
        ensure!(
            !self.pinned,
            "This MCP session is pinned to a single database connection"
        );
        let store = self
            .all_object_storage_resources()
            .into_iter()
            .find(|s| s.id == storage_id)
            .context(
                "Unknown storage_id. Call list_object_storages or list_resources first.",
            )?;
        ensure!(
            store.mcp_allowed,
            "MCP access is disabled for object storage '{}'",
            store.display_title()
        );
        Ok(store)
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
                velodeck_core::crash::record_sql(Some(adapter.driver()), sql);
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
                velodeck_core::crash::record_sql(Some(adapter.driver()), sql);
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
            Tool::ListResources => {
                let kind_filter = args
                    .get("kind")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                if let Some(k) = kind_filter {
                    ensure!(
                        matches!(k, "database" | "ssh" | "object_storage"),
                        "Unknown resource kind '{k}'. Expected 'database', 'ssh', or 'object_storage'."
                    );
                }

                let mut resources = Vec::new();
                if kind_filter.is_none() || kind_filter == Some("database") {
                    for conn in self.connections() {
                        let effective_ro = conn.read_only || self.read_only;
                        let rec = ResourceRecord::from_db_connection(conn);
                        resources.push(json!({
                            "id": rec.meta.id,
                            "kind": rec.meta.kind,
                            "subtype": rec.subtype_label(),
                            "name": rec.meta.name,
                            "env": rec.meta.env,
                            "group": rec.meta.group,
                            "read_only": effective_ro,
                            "summary": rec.endpoint_summary(),
                        }));
                    }
                }
                if kind_filter.is_none() || kind_filter == Some("ssh") {
                    for host in self.ssh_hosts() {
                        let effective_ro = host.read_only || self.read_only;
                        let rec = ResourceRecord::from_ssh(host);
                        resources.push(json!({
                            "id": rec.meta.id,
                            "kind": rec.meta.kind,
                            "subtype": rec.subtype_label(),
                            "name": rec.meta.name,
                            "env": rec.meta.env,
                            "group": rec.meta.group,
                            "read_only": effective_ro,
                            "summary": rec.endpoint_summary(),
                        }));
                    }
                }
                if kind_filter.is_none() || kind_filter == Some("object_storage") {
                    for store in self.object_storage_resources() {
                        let effective_ro = store.read_only || self.read_only;
                        let provider = store.provider;
                        let endpoint = store.endpoint.clone();
                        let region = store.region.clone();
                        let bucket = store.bucket.clone();
                        let prefix = store.prefix.clone();
                        let rec = ResourceRecord::from_object_storage_config(store);
                        resources.push(json!({
                            "id": rec.meta.id,
                            "kind": rec.meta.kind,
                            "subtype": rec.subtype_label(),
                            "name": rec.meta.name,
                            "provider": provider,
                            "endpoint": endpoint,
                            "region": region,
                            "bucket": bucket,
                            "prefix": prefix,
                            "env": rec.meta.env,
                            "group": rec.meta.group,
                            "read_only": effective_ro,
                            "summary": rec.endpoint_summary(),
                        }));
                    }
                }
                Ok(json!(resources))
            }
            Tool::ListHosts => {
                let hosts = self
                    .ssh_hosts()
                    .into_iter()
                    .map(|h| {
                        json!({
                            "host_id": h.id,
                            "name": h.display_title(),
                            "address": h.address,
                            "port": h.port,
                            "username": h.username,
                            "group": h.group,
                            "read_only": h.read_only || self.read_only,
                            "has_jump": h.has_jump(),
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(json!(hosts))
            }
            Tool::OpenHostSession => {
                ensure!(
                    !self.pinned,
                    "This MCP session is pinned to a single database connection"
                );
                let host_id = required_string(args, "host_id")?;
                let all_hosts = self.all_ssh_hosts();
                let host = all_hosts
                    .iter()
                    .find(|h| h.id == host_id)
                    .cloned()
                    .context("Unknown host_id. Call list_hosts to see available SSH hosts.")?;
                ensure!(
                    host.mcp_allowed,
                    "MCP access is disabled for SSH host '{}'",
                    host.display_title()
                );
                let session = connect_mcp_target(&host, &all_hosts)
                    .await
                    .map_err(anyhow::Error::msg)?;
                let session_id = uuid::Uuid::new_v4().to_string();
                let host_name = host.display_title().to_owned();
                let effective_ro = host.read_only || self.read_only;
                let summary = json!({
                    "session_id": session_id,
                    "host_id": host.id,
                    "name": host_name,
                    "endpoint": host.endpoint(),
                    "read_only": effective_ro,
                });
                self.ssh_sessions.insert(
                    session_id,
                    ActiveSshSession {
                        host_id: host.id,
                        host_name,
                        read_only: host.read_only,
                        session,
                    },
                );
                Ok(summary)
            }
            Tool::ExecuteCommand => {
                let sid = required_string(args, "session_id")?;
                let command = required_string(args, "command")?;
                let entry = self
                    .ssh_sessions
                    .get(sid)
                    .context("Unknown session_id. Call open_host_session first.")?;
                check_ssh_write_allowed(self.read_only, entry.read_only, "execute_command")?;
                let timeout_secs = args
                    .get("timeout_secs")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(1, 300))
                    .unwrap_or(30);
                let max_bytes = args
                    .get("max_bytes")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(1024, 1_048_576) as usize)
                    .unwrap_or(65_536);

                let host_id = entry.host_id.clone();
                let host_name = entry.host_name.clone();
                let started = std::time::Instant::now();
                let res = entry
                    .session
                    .exec(command, max_bytes, Duration::from_secs(timeout_secs))
                    .await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let entry_log = ExecutionLogEntry {
                    timestamp: now_execution_timestamp(),
                    elapsed_ms: format!("{elapsed_ms:.1} ms"),
                    sql: Arc::from(format!("[ssh:{host_name}] {command}")),
                    source: ExecutionLogSource::Mcp,
                    conn_id: Some(host_id),
                    conn_name: Some(host_name),
                    driver: Some("SSH".to_string()),
                    database: None,
                    affected_rows: None,
                    row_count: None,
                    is_error: res.is_err(),
                    error_message: res.as_ref().err().cloned(),
                };
                let _ = append_execution_log(entry_log);
                let out = res.map_err(anyhow::Error::msg)?;
                Ok(json!({
                    "exit_code": out.exit_code,
                    "output": out.output,
                }))
            }
            Tool::CloseHostSession => {
                let sid = required_string(args, "session_id")?;
                let entry = self
                    .ssh_sessions
                    .remove(sid)
                    .context("Unknown session_id.")?;
                entry.session.disconnect().await;
                Ok(json!({ "closed": true, "session_id": sid }))
            }
            Tool::SftpList => {
                let sid = required_string(args, "session_id")?;
                let path = required_string(args, "path")?;
                let timeout_secs = args
                    .get("timeout_secs")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(1, 300))
                    .unwrap_or(30);
                let entry = self
                    .ssh_sessions
                    .get(sid)
                    .context("Unknown session_id. Call open_host_session first.")?;
                let entries = entry
                    .session
                    .sftp_list(path, Duration::from_secs(timeout_secs))
                    .await
                    .map_err(anyhow::Error::msg)?;
                Ok(json!({ "path": path, "entries": entries }))
            }
            Tool::SftpRead => {
                let sid = required_string(args, "session_id")?;
                let path = required_string(args, "path")?;
                let max_bytes = args
                    .get("max_bytes")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(1, 2_097_152) as usize)
                    .unwrap_or(262_144);
                let encoding = args
                    .get("encoding")
                    .and_then(Value::as_str)
                    .unwrap_or("utf8");
                ensure!(
                    matches!(encoding, "utf8" | "base64"),
                    "Unsupported encoding '{encoding}'. Expected 'utf8' or 'base64'."
                );
                let timeout_secs = args
                    .get("timeout_secs")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(1, 300))
                    .unwrap_or(30);
                let entry = self
                    .ssh_sessions
                    .get(sid)
                    .context("Unknown session_id. Call open_host_session first.")?;
                let bytes = entry
                    .session
                    .sftp_read(path, max_bytes, Duration::from_secs(timeout_secs))
                    .await
                    .map_err(anyhow::Error::msg)?;
                let (len, content, actual_enc) = encode_bytes_for_mcp(bytes, encoding)?;
                Ok(json!({
                    "path": path,
                    "bytes": len,
                    "encoding": actual_enc,
                    "content": content,
                }))
            }
            Tool::SftpWrite => {
                let sid = required_string(args, "session_id")?;
                let path = required_string(args, "path")?;
                let content = args
                    .get("content")
                    .and_then(Value::as_str)
                    .context("Expected a string for content")?;
                let encoding = args
                    .get("encoding")
                    .and_then(Value::as_str)
                    .unwrap_or("utf8");
                let entry = self
                    .ssh_sessions
                    .get(sid)
                    .context("Unknown session_id. Call open_host_session first.")?;
                check_ssh_write_allowed(self.read_only, entry.read_only, "sftp_write")?;
                let payload = decode_mcp_write_payload(content, encoding)?;
                let timeout_secs = args
                    .get("timeout_secs")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(1, 300))
                    .unwrap_or(30);
                let host_id = entry.host_id.clone();
                let host_name = entry.host_name.clone();
                let started = std::time::Instant::now();
                let res = entry
                    .session
                    .sftp_write(path, &payload, Duration::from_secs(timeout_secs))
                    .await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let entry_log = ExecutionLogEntry {
                    timestamp: now_execution_timestamp(),
                    elapsed_ms: format!("{elapsed_ms:.1} ms"),
                    sql: Arc::from(format!("[sftp:{host_name}] write {path} ({} bytes)", payload.len())),
                    source: ExecutionLogSource::Mcp,
                    conn_id: Some(host_id),
                    conn_name: Some(host_name),
                    driver: Some("SSH".to_string()),
                    database: None,
                    affected_rows: None,
                    row_count: None,
                    is_error: res.is_err(),
                    error_message: res.as_ref().err().cloned(),
                };
                let _ = append_execution_log(entry_log);
                res.map_err(anyhow::Error::msg)?;
                Ok(json!({
                    "path": path,
                    "bytes_written": payload.len(),
                }))
            }
            Tool::ListObjectStorages => {
                let stores = self
                    .object_storage_resources()
                    .into_iter()
                    .map(|s| {
                        json!({
                            "storage_id": s.id,
                            "name": s.display_title(),
                            "provider": s.provider,
                            "endpoint": s.endpoint,
                            "region": s.region,
                            "bucket": s.bucket,
                            "prefix": s.prefix,
                            "group": s.group,
                            "force_path_style": s.force_path_style,
                            "read_only": s.read_only || self.read_only,
                        })
                    })
                    .collect::<Vec<_>>();
                Ok(json!(stores))
            }
            Tool::S3List => {
                let storage_id = required_string(args, "storage_id")?;
                let store = self.resolve_mcp_object_storage(storage_id)?;
                let bucket = store.bucket.clone();
                let provider = S3FileProvider::new(store).map_err(anyhow::Error::msg)?;
                let path = args
                    .get("path")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(normalize_storage_path)
                    .unwrap_or_else(|| provider.initial_path());
                let cursor = args
                    .get("cursor")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty());
                let max_keys = args
                    .get("max_keys")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(1, 1000) as usize)
                    .unwrap_or(200);
                let page = provider
                    .list_page(&path, cursor, max_keys)
                    .await
                    .map_err(anyhow::Error::msg)?;
                Ok(json!({
                    "storage_id": storage_id,
                    "bucket": bucket,
                    "path": path,
                    "entries": page.entries,
                    "next_cursor": page.next_cursor,
                }))
            }
            Tool::S3Read => {
                let storage_id = required_string(args, "storage_id")?;
                let path = normalize_storage_path(required_string(args, "path")?);
                let max_bytes = args
                    .get("max_bytes")
                    .and_then(Value::as_u64)
                    .map(|n| n.clamp(1, 2_097_152) as usize)
                    .unwrap_or(262_144);
                let encoding = args
                    .get("encoding")
                    .and_then(Value::as_str)
                    .unwrap_or("utf8");
                ensure!(
                    matches!(encoding, "utf8" | "base64"),
                    "Unsupported encoding '{encoding}'. Expected 'utf8' or 'base64'."
                );
                let store = self.resolve_mcp_object_storage(storage_id)?;
                let bucket = store.bucket.clone();
                let provider = S3FileProvider::new(store).map_err(anyhow::Error::msg)?;
                let bytes = provider
                    .read_bytes(&path, max_bytes)
                    .await
                    .map_err(anyhow::Error::msg)?;
                let (len, content, actual_enc) = encode_bytes_for_mcp(bytes, encoding)?;
                Ok(json!({
                    "storage_id": storage_id,
                    "bucket": bucket,
                    "path": path,
                    "bytes": len,
                    "encoding": actual_enc,
                    "content": content,
                }))
            }
            Tool::S3Write => {
                let storage_id = required_string(args, "storage_id")?;
                let path = normalize_storage_path(required_string(args, "path")?);
                let content = args
                    .get("content")
                    .and_then(Value::as_str)
                    .context("Expected a string for content")?;
                let encoding = args
                    .get("encoding")
                    .and_then(Value::as_str)
                    .unwrap_or("utf8");
                let store = self.resolve_mcp_object_storage(storage_id)?;
                check_storage_write_allowed(self.read_only, store.read_only, "s3_write")?;
                let payload = decode_mcp_write_payload(content, encoding)?;
                let store_id = store.id.clone();
                let store_name = store.display_title().to_owned();
                let bucket = store.bucket.clone();
                let provider = S3FileProvider::new(store).map_err(anyhow::Error::msg)?;
                let started = std::time::Instant::now();
                let res = provider.write_bytes(&path, &payload).await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let err_msg = res.as_ref().err().map(ToString::to_string);
                let entry_log = ExecutionLogEntry {
                    timestamp: now_execution_timestamp(),
                    elapsed_ms: format!("{elapsed_ms:.1} ms"),
                    sql: Arc::from(format!(
                        "[s3:{store_name}] write s3://{bucket}{path} ({} bytes)",
                        payload.len()
                    )),
                    source: ExecutionLogSource::Mcp,
                    conn_id: Some(store_id),
                    conn_name: Some(store_name),
                    driver: Some("S3".to_string()),
                    database: Some(bucket.clone()),
                    affected_rows: None,
                    row_count: None,
                    is_error: res.is_err(),
                    error_message: err_msg,
                };
                let _ = append_execution_log(entry_log);
                res.map_err(anyhow::Error::msg)?;
                Ok(json!({
                    "storage_id": storage_id,
                    "bucket": bucket,
                    "path": path,
                    "bytes_written": payload.len(),
                }))
            }
            Tool::S3Metadata => {
                let storage_id = required_string(args, "storage_id")?;
                let path = normalize_storage_path(required_string(args, "path")?);
                let store = self.resolve_mcp_object_storage(storage_id)?;
                let bucket = store.bucket.clone();
                let provider = S3FileProvider::new(store).map_err(anyhow::Error::msg)?;
                let metadata = provider
                    .head_metadata(&path)
                    .await
                    .map_err(anyhow::Error::msg)?;
                Ok(json!({
                    "storage_id": storage_id,
                    "bucket": bucket,
                    "path": path,
                    "metadata": metadata,
                }))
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
