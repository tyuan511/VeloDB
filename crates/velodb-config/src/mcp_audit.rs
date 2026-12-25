use crate::{config_dir, now_execution_timestamp};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

const MAX_MCP_AUDIT_ENTRIES: usize = 500;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpAuditEntry {
    pub timestamp: String,
    pub client: String,
    pub conn_name: String,
    pub env: String,
    pub database: String,
    pub tool: String,
    pub summary: String,
    /// "allowed" | "approved" | "denied" | "blocked_readonly" | "blocked_prod" | "error"
    pub decision: String,
    #[serde(default)]
    pub masked_columns: Vec<String>,
    pub elapsed_ms: String,
}

impl McpAuditEntry {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        client: impl Into<String>,
        conn_name: impl Into<String>,
        env: impl Into<String>,
        database: impl Into<String>,
        tool: impl Into<String>,
        summary: impl Into<String>,
        decision: impl Into<String>,
        masked_columns: Vec<String>,
        elapsed_ms: f64,
    ) -> Self {
        Self {
            timestamp: now_execution_timestamp(),
            client: client.into(),
            conn_name: conn_name.into(),
            env: env.into(),
            database: database.into(),
            tool: tool.into(),
            summary: summary.into(),
            decision: decision.into(),
            masked_columns,
            elapsed_ms: format!("{elapsed_ms:.1} ms"),
        }
    }
}

pub fn load_mcp_audit_logs_in(dir: &Path) -> Vec<McpAuditEntry> {
    let path = dir.join("mcp_audit.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_mcp_audit_logs_in(dir: &Path, entries: &[McpAuditEntry]) {
    let _ = fs::create_dir_all(dir);
    let path = dir.join("mcp_audit.json");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = dir.join(format!("mcp_audit.{}.{}.tmp", std::process::id(), nanos));
    let Ok(payload) = serde_json::to_string_pretty(entries) else {
        return;
    };
    if fs::write(&tmp, payload).is_ok() && fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
    }
}

pub fn append_mcp_audit_entry_in(dir: &Path, entry: McpAuditEntry) -> Vec<McpAuditEntry> {
    let mut entries = load_mcp_audit_logs_in(dir);
    entries.insert(0, entry);
    if entries.len() > MAX_MCP_AUDIT_ENTRIES {
        entries.truncate(MAX_MCP_AUDIT_ENTRIES);
    }
    save_mcp_audit_logs_in(dir, &entries);
    entries
}

pub fn load_mcp_audit_logs() -> Vec<McpAuditEntry> {
    load_mcp_audit_logs_in(&config_dir())
}

pub fn append_mcp_audit_entry(entry: McpAuditEntry) -> Vec<McpAuditEntry> {
    append_mcp_audit_entry_in(&config_dir(), entry)
}

pub fn clear_mcp_audit_logs() -> Vec<McpAuditEntry> {
    let empty = Vec::new();
    save_mcp_audit_logs_in(&config_dir(), &empty);
    empty
}
