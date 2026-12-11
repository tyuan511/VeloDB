use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use velodeck_core::config_dir;

fn is_false(v: &bool) -> bool {
    !*v
}

pub const MAX_EXECUTION_LOGS: usize = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ExecutionLogSource {
    #[default]
    SqlWorkbench,
    GridCommit,
    CreateTable,
    AlterStructure,
    DatabaseAdmin,
    Import,
    DumpRestore,
    RedisEditor,
    MongoEditor,
    Mcp,
}

impl ExecutionLogSource {
    pub fn label(&self) -> &'static str {
        match self {
            Self::SqlWorkbench => velodeck_core::i18n::tr("SQL 工作台", "SQL Workbench"),
            Self::GridCommit => velodeck_core::i18n::tr("网格提交", "Grid Commit"),
            Self::CreateTable => velodeck_core::i18n::tr("新建表", "Create Table"),
            Self::AlterStructure => velodeck_core::i18n::tr("表结构变更", "Alter Structure"),
            Self::DatabaseAdmin => velodeck_core::i18n::tr("库表管理", "DB / Table Admin"),
            Self::Import => velodeck_core::i18n::tr("数据导入", "Data Import"),
            Self::DumpRestore => velodeck_core::i18n::tr("脚本还原", "Script Restore"),
            Self::RedisEditor => velodeck_core::i18n::tr("Redis 操作", "Redis Edit"),
            Self::MongoEditor => velodeck_core::i18n::tr("MongoDB 操作", "MongoDB Edit"),
            Self::Mcp => "MCP",
        }
    }

    pub fn is_ddl_or_admin(&self) -> bool {
        matches!(
            self,
            Self::CreateTable | Self::AlterStructure | Self::DatabaseAdmin
        )
    }

    pub fn is_import_or_restore(&self) -> bool {
        matches!(self, Self::Import | Self::DumpRestore)
    }

    pub fn is_nosql(&self) -> bool {
        matches!(self, Self::RedisEditor | Self::MongoEditor)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExecutionLogEntry {
    pub timestamp: String,
    pub elapsed_ms: String,
    pub sql: Arc<str>,
    #[serde(default)]
    pub source: ExecutionLogSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conn_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affected_rows: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_count: Option<usize>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_error: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_message: Option<String>,
}

/// Cap persisted execution log SQL entries to 64 KiB so giant bulk scripts
/// never bloat `execution_logs.json` or every open window's RAM.
pub fn cap_execution_log_sql(sql: Arc<str>) -> Arc<str> {
    const MAX_BYTES: usize = 64 * 1024;
    if sql.len() <= MAX_BYTES {
        return sql;
    }
    let mut cut = MAX_BYTES;
    while cut > 0 && !sql.is_char_boundary(cut) {
        cut -= 1;
    }
    let mut truncated = String::with_capacity(cut + 36);
    truncated.push_str(&sql[..cut]);
    truncated.push_str("\n-- [truncated in execution log]");
    Arc::from(truncated)
}

pub fn now_execution_timestamp() -> String {
    chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
}

#[derive(Debug, Clone, Deserialize)]
struct LegacyQueryHistoryEntry {
    time: String,
    elapsed_ms: String,
    sql: Arc<str>,
    #[serde(default)]
    conn_id: Option<String>,
    #[serde(default)]
    conn_name: Option<String>,
    #[serde(default)]
    database: Option<String>,
    #[serde(default)]
    row_count: Option<usize>,
    #[serde(default)]
    is_error: bool,
}

fn execution_log_mutex() -> &'static Mutex<()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
}

pub fn load_execution_logs_in(dir: &Path) -> Vec<ExecutionLogEntry> {
    let path = dir.join("execution_logs.json");
    if path.exists() {
        return fs::read_to_string(&path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
    }
    // One-time fallback migration from legacy `history.json` when `execution_logs.json` does not exist yet.
    let legacy_path = dir.join("history.json");
    let legacy: Vec<LegacyQueryHistoryEntry> = fs::read_to_string(&legacy_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    if legacy.is_empty() {
        return Vec::new();
    }
    let migrated: Vec<ExecutionLogEntry> = legacy
        .into_iter()
        .take(MAX_EXECUTION_LOGS)
        .map(|h| ExecutionLogEntry {
            timestamp: h.time,
            elapsed_ms: h.elapsed_ms,
            sql: cap_execution_log_sql(h.sql),
            source: ExecutionLogSource::SqlWorkbench,
            conn_id: h.conn_id,
            conn_name: h.conn_name,
            driver: None,
            database: h.database,
            affected_rows: None,
            row_count: h.row_count,
            is_error: h.is_error,
            error_message: None,
        })
        .collect();
    save_execution_logs_in(dir, &migrated);
    migrated
}

pub fn save_execution_logs_in(dir: &Path, logs: &[ExecutionLogEntry]) {
    let path = dir.join("execution_logs.json");
    let tmp = dir.join(format!(
        "execution_logs.{}.{}.tmp",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    let payload = serde_json::to_string_pretty(logs).unwrap_or_default();
    if fs::write(&tmp, &payload).is_ok() && fs::rename(&tmp, &path).is_err() {
        let _ = fs::remove_file(&tmp);
        let _ = fs::write(&path, payload);
    }
}

pub fn append_execution_logs_in(
    dir: &Path,
    new_entries: Vec<ExecutionLogEntry>,
) -> Vec<ExecutionLogEntry> {
    let _guard = execution_log_mutex().lock().unwrap_or_else(|e| e.into_inner());
    let mut logs = load_execution_logs_in(dir);
    for mut entry in new_entries {
        entry.sql = cap_execution_log_sql(entry.sql);
        logs.insert(0, entry);
    }
    logs.truncate(MAX_EXECUTION_LOGS);
    save_execution_logs_in(dir, &logs);
    logs
}

pub fn load_execution_logs() -> Vec<ExecutionLogEntry> {
    let _guard = execution_log_mutex().lock().unwrap_or_else(|e| e.into_inner());
    load_execution_logs_in(&config_dir())
}

pub fn save_execution_logs(logs: &[ExecutionLogEntry]) {
    let _guard = execution_log_mutex().lock().unwrap_or_else(|e| e.into_inner());
    save_execution_logs_in(&config_dir(), logs);
}

pub fn append_execution_logs(new_entries: Vec<ExecutionLogEntry>) -> Vec<ExecutionLogEntry> {
    if new_entries.is_empty() {
        return load_execution_logs();
    }
    append_execution_logs_in(&config_dir(), new_entries)
}

pub fn append_execution_log(entry: ExecutionLogEntry) -> Vec<ExecutionLogEntry> {
    append_execution_logs(vec![entry])
}

pub fn clear_execution_logs() -> Vec<ExecutionLogEntry> {
    let _guard = execution_log_mutex().lock().unwrap_or_else(|e| e.into_inner());
    save_execution_logs_in(&config_dir(), &[]);
    Vec::new()
}
