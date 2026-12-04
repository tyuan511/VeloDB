pub(crate) mod connection_import;
pub(crate) mod recent_drivers;
pub mod secrets;
pub mod sync;

use crate::adapter::ConnectionConfig;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

pub const MIN_FONT_SIZE: u16 = 11;
pub const MAX_FONT_SIZE: u16 = 16;
pub const MAX_EDITOR_FONT_SIZE: u16 = 18;
pub const SYSTEM_UI_FONT: &str = ".SystemUIFont";

const MONO_FONT_DEFAULTS: &[&str] = if cfg!(target_os = "macos") {
    &["Menlo", "Monaco", "Courier New"]
} else if cfg!(target_os = "windows") {
    &["Cascadia Mono", "Consolas", "Courier New"]
} else {
    &[
        "JetBrains Mono",
        "Noto Sans Mono",
        "DejaVu Sans Mono",
        "Liberation Mono",
        "Ubuntu Mono",
    ]
};

fn default_font_size() -> u16 {
    13
}

fn default_ui_font_family() -> String {
    "system".to_string()
}

fn default_mono_font_family() -> String {
    "system".to_string()
}

fn default_auto_check_updates() -> bool {
    true
}

fn default_sidebar_width() -> f32 {
    256.0
}

fn default_inspector_width() -> f32 {
    360.0
}

fn default_sql_editor_height() -> f32 {
    260.0
}

fn default_launcher_view_mode() -> String {
    "grid".to_string()
}

fn default_language() -> String {
    "system".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    #[serde(default = "default_language")]
    pub language: String,     // "system" | "zh-CN" | "en"
    pub theme: String,        // "system" | "light" | "dark"
    #[serde(default = "default_ui_font_family")]
    pub ui_font_family: String,
    #[serde(default = "default_mono_font_family")]
    pub font_family: String,
    #[serde(default = "default_font_size")]
    pub font_size: u16,
    #[serde(default = "default_font_size")]
    pub grid_font_size: u16,
    pub row_density: String,  // "compact" | "comfortable" | "spacious"
    pub vibrancy: bool,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    #[serde(default = "default_inspector_width")]
    pub inspector_width: f32,
    #[serde(default = "default_sql_editor_height")]
    pub sql_editor_height: f32,
    pub default_limit: usize,
    pub null_label: String,
    pub timezone: String,     // "UTC" | "Local"
    pub thousand_sep: bool,
    pub show_fk_jump: bool,
    #[serde(default = "default_font_size")]
    pub editor_font_size: u16,
    pub show_line_numbers: bool,
    pub tab_size: u8,
    pub auto_uppercase: bool,
    pub run_behavior: String, // "statement" | "all"
    pub safe_mode: bool,
    pub query_timeout_secs: u64,
    pub keep_alive: bool,
    pub vim_mode: bool,
    pub keymap_preset: String, // "macos" | "datagrip"
    pub mcp_enabled: bool,
    pub mcp_read_only: bool,
    #[serde(default = "default_launcher_view_mode")]
    pub launcher_view_mode: String, // "grid" | "list"
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_check_updates: default_auto_check_updates(),
            language: default_language(),
            theme: "system".to_string(),
            ui_font_family: default_ui_font_family(),
            font_family: default_mono_font_family(),
            font_size: default_font_size(),
            grid_font_size: default_font_size(),
            row_density: "comfortable".to_string(),
            vibrancy: true,
            sidebar_width: default_sidebar_width(),
            inspector_width: default_inspector_width(),
            sql_editor_height: default_sql_editor_height(),
            default_limit: 100,
            null_label: "NULL".to_string(),
            timezone: "UTC".to_string(),
            thousand_sep: false,
            show_fk_jump: true,
            editor_font_size: default_font_size(),
            show_line_numbers: true,
            tab_size: 2,
            auto_uppercase: true,
            run_behavior: "statement".to_string(),
            safe_mode: true,
            query_timeout_secs: 30,
            keep_alive: true,
            vim_mode: false,
            keymap_preset: "macos".to_string(),
            mcp_enabled: true,
            mcp_read_only: true,
            launcher_view_mode: default_launcher_view_mode(),
        }
    }
}

impl AppSettings {
    pub fn effective_font_size(&self) -> f32 {
        self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE) as f32
    }

    pub fn effective_editor_font_size(&self) -> f32 {
        self.editor_font_size
            .clamp(MIN_FONT_SIZE, MAX_EDITOR_FONT_SIZE) as f32
    }

    pub fn set_global_font_size(&mut self, size: u16) {
        let clamped = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self.font_size = clamped;
        self.grid_font_size = clamped;
        self.editor_font_size = clamped;
    }

    pub fn is_system_ui_font(&self) -> bool {
        let raw = self.ui_font_family.trim();
        raw.is_empty() || raw.eq_ignore_ascii_case("system") || raw == SYSTEM_UI_FONT
    }

    pub fn is_system_mono_font(&self) -> bool {
        let raw = self.font_family.trim();
        raw.is_empty() || raw.eq_ignore_ascii_case("system")
    }

    pub fn platform_default_mono_font(installed: &[String]) -> String {
        MONO_FONT_DEFAULTS
            .iter()
            .copied()
            .find(|candidate| installed.iter().any(|name| name == candidate))
            .unwrap_or_else(|| {
                if installed.is_empty() {
                    MONO_FONT_DEFAULTS[0]
                } else {
                    SYSTEM_UI_FONT
                }
            })
            .to_string()
    }

    pub fn resolve_ui_font_family(&self, installed: &[String]) -> String {
        if self.is_system_ui_font() {
            return SYSTEM_UI_FONT.to_string();
        }
        let raw = self.ui_font_family.trim();
        if installed.is_empty() || installed.iter().any(|name| name == raw) {
            raw.to_string()
        } else {
            SYSTEM_UI_FONT.to_string()
        }
    }

    pub fn resolve_mono_font_family(&self, installed: &[String]) -> String {
        if self.is_system_mono_font() {
            return Self::platform_default_mono_font(installed);
        }
        let raw = self.font_family.trim();
        if installed.is_empty() || installed.iter().any(|name| name == raw) {
            raw.to_string()
        } else {
            Self::platform_default_mono_font(installed)
        }
    }

    pub fn to_toml_string(&self) -> String {
        format!(
            "# ~/.config/velodb/settings.toml\n\
             [appearance]\n\
             language = \"{}\"\n\
             theme = \"{}\"\n\
             ui_font_family = \"{}\"\n\
             font_family = \"{}\"\n\
             font_size = {}\n\
             row_density = \"{}\"\n\
             vibrancy = {}\n\
             grid_font_size = {}\n\n\
             [grid]\n\
             default_limit = {}\n\
             null_label = \"{}\"\n\
             timezone = \"{}\"\n\
             thousand_separator = {}\n\
             fk_jump_links = {}\n\n\
             [editor]\n\
             font_size = {}\n\
             line_numbers = {}\n\
             tab_size = {}\n\
             auto_uppercase_keywords = {}\n\
             run_behavior = \"{}\"\n\
             vim_mode = {}\n\n\
             [safety]\n\
             safe_mode = {}\n\
             query_timeout_secs = {}\n\
             keep_alive = {}\n\n\
             [keybindings]\n\
             preset = \"{}\"\n\n\
             [mcp]\n\
             enabled = {}\n\
             read_only = {}\n\n\
             [updates]\n\
             auto_check = {}\n",
            self.language,
            self.theme,
            self.ui_font_family,
            self.font_family,
            self.font_size,
            self.row_density,
            self.vibrancy,
            self.grid_font_size,
            self.default_limit,
            self.null_label,
            self.timezone,
            self.thousand_sep,
            self.show_fk_jump,
            self.editor_font_size,
            self.show_line_numbers,
            self.tab_size,
            self.auto_uppercase,
            self.run_behavior,
            self.vim_mode,
            self.safe_mode,
            self.query_timeout_secs,
            self.keep_alive,
            self.keymap_preset,
            self.mcp_enabled,
            self.mcp_read_only,
            self.auto_check_updates,
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlSnippet {
    pub id: String,
    pub name: String,
    pub sql: Arc<str>,
}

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
            Self::SqlWorkbench => crate::i18n::tr("SQL 工作台", "SQL Workbench"),
            Self::GridCommit => crate::i18n::tr("网格提交", "Grid Commit"),
            Self::CreateTable => crate::i18n::tr("新建表", "Create Table"),
            Self::AlterStructure => crate::i18n::tr("表结构变更", "Alter Structure"),
            Self::DatabaseAdmin => crate::i18n::tr("库表管理", "DB / Table Admin"),
            Self::Import => crate::i18n::tr("数据导入", "Data Import"),
            Self::DumpRestore => crate::i18n::tr("脚本还原", "Script Restore"),
            Self::RedisEditor => crate::i18n::tr("Redis 操作", "Redis Edit"),
            Self::MongoEditor => crate::i18n::tr("MongoDB 操作", "MongoDB Edit"),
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

pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("VELODB_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            dirs::home_dir()
                .unwrap_or_else(|| PathBuf::from("."))
                .join(".config")
                .join("velodb")
        });
    let _ = fs::create_dir_all(&base);
    base
}

pub fn load_settings() -> AppSettings {
    let path = config_dir().join("settings.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_settings(settings: &AppSettings) {
    let dir = config_dir();
    let _ = fs::write(
        dir.join("settings.json"),
        serde_json::to_string_pretty(settings).unwrap_or_default(),
    );
    let _ = fs::write(dir.join("settings.toml"), settings.to_toml_string());
}

pub fn load_connections() -> Vec<ConnectionConfig> {
    let path = config_dir().join("connections.json");
    let mut list = if let Ok(s) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<Vec<ConnectionConfig>>(&s) {
            parsed
        } else if let Ok(raw_list) = serde_json::from_str::<Vec<serde_json::Value>>(&s) {
            // Gracefully skip entries whose driver was retired instead of dropping all saved connections.
            raw_list
                .into_iter()
                .filter_map(|v| serde_json::from_value::<ConnectionConfig>(v).ok())
                .collect()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    if secrets::hydrate_connections_from_keyring("conn", &mut list) {
        save_connections(&list);
    }
    list
}

pub fn save_connections(conns: &[ConnectionConfig]) {
    let _ = try_save_connections(&config_dir(), conns);
}

fn try_save_connections(dir: &std::path::Path, conns: &[ConnectionConfig]) -> anyhow::Result<()> {
    let redacted = secrets::redact_connections_for_disk("conn", conns);
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(file.as_file_mut(), &redacted)?;
    file.persist(dir.join("connections.json"))?;
    Ok(())
}

pub fn normalize_connection_groups(
    groups: &[String],
    conns: &[ConnectionConfig],
) -> Vec<String> {
    let mut out = Vec::new();
    let mut push_unique = |raw: &str| {
        let name = raw.trim();
        if !name.is_empty() && !out.iter().any(|g: &String| g == name) {
            out.push(name.to_string());
        }
    };
    for g in groups {
        push_unique(g);
    }
    for conn in conns {
        if let Some(g) = conn.normalized_group() {
            push_unique(g);
        }
    }
    out
}

pub fn load_connection_groups(conns: &[ConnectionConfig]) -> Vec<String> {
    let path = config_dir().join("connection_groups.json");
    let saved = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default();
    normalize_connection_groups(&saved, conns)
}

pub fn save_connection_groups(groups: &[String]) {
    let dir = config_dir();
    if let Ok(mut file) = tempfile::NamedTempFile::new_in(&dir) {
        if serde_json::to_writer_pretty(file.as_file_mut(), groups).is_ok() {
            let _ = file.persist(dir.join("connection_groups.json"));
        }
    }
}

pub const MAX_RECENT_QUICK_CONNECTIONS: usize = 12;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecentQuickConnection {
    pub config: ConnectionConfig,
    pub connected_at: chrono::DateTime<chrono::Utc>,
}

impl RecentQuickConnection {
    pub fn key(&self) -> String {
        self.config.to_dsn()
    }

    pub fn format_relative_time(&self) -> String {
        let now = chrono::Utc::now();
        let secs = now.signed_duration_since(self.connected_at).num_seconds();
        if secs < 60 {
            crate::i18n::tr("刚刚", "Just now").to_string()
        } else if secs < 3600 {
            crate::tf!("{} 分钟前", "{}m ago", secs / 60)
        } else if secs < 86_400 {
            crate::tf!("{} 小时前", "{}h ago", secs / 3600)
        } else {
            let local = self.connected_at.with_timezone(&chrono::Local);
            local.format("%m-%d %H:%M").to_string()
        }
    }
}

pub fn upsert_recent_quick_connection(
    list: &mut Vec<RecentQuickConnection>,
    config: ConnectionConfig,
    now: chrono::DateTime<chrono::Utc>,
) {
    let key = config.to_dsn();
    let id = config.id.clone();
    list.retain(|item| item.config.id != id && item.key() != key);
    list.insert(
        0,
        RecentQuickConnection {
            config,
            connected_at: now,
        },
    );
    list.truncate(MAX_RECENT_QUICK_CONNECTIONS);
}

/// Synchronize `recent_quick_connections` when a connection is saved from the form.
/// Matches by saved `id`, new DSN, previous saved DSN, or the source recent-quick DSN
/// (when promoting a quick connection to a saved one), then deduplicates by `id` and DSN.
pub fn sync_recent_quick_connections_on_save(
    list: &mut Vec<RecentQuickConnection>,
    saved: &ConnectionConfig,
    prev_dsn: Option<&str>,
    source_recent_dsn: Option<&str>,
) -> bool {
    let saved_dsn = saved.to_dsn();
    let mut updated = false;
    for item in list.iter_mut() {
        let item_dsn = item.key();
        if item.config.id == saved.id
            || item_dsn == saved_dsn
            || prev_dsn.is_some_and(|d| d == item_dsn)
            || source_recent_dsn.is_some_and(|d| d == item_dsn)
        {
            item.config = saved.clone();
            updated = true;
        }
    }
    if updated {
        let mut seen_ids = std::collections::HashSet::new();
        let mut seen_dsns = std::collections::HashSet::new();
        list.retain(|item| {
            let id_new = seen_ids.insert(item.config.id.clone());
            let dsn_new = seen_dsns.insert(item.key());
            id_new && dsn_new
        });
    }
    updated
}

pub fn load_recent_quick_connections() -> Vec<RecentQuickConnection> {
    let path = config_dir().join("recent_quick_connections.json");
    let mut list = if let Ok(s) = fs::read_to_string(&path) {
        if let Ok(parsed) = serde_json::from_str::<Vec<RecentQuickConnection>>(&s) {
            parsed
        } else if let Ok(raw_list) = serde_json::from_str::<Vec<serde_json::Value>>(&s) {
            raw_list
                .into_iter()
                .filter_map(|v| serde_json::from_value::<RecentQuickConnection>(v).ok())
                .collect()
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };
    let mut configs: Vec<ConnectionConfig> = list.iter().map(|item| item.config.clone()).collect();
    if secrets::hydrate_connections_from_keyring("recent", &mut configs) {
        for (item, cfg) in list.iter_mut().zip(configs) {
            item.config = cfg;
        }
        save_recent_quick_connections(&list);
    } else {
        for (item, cfg) in list.iter_mut().zip(configs) {
            item.config = cfg;
        }
    }
    list
}

pub fn save_recent_quick_connections(items: &[RecentQuickConnection]) {
    let dir = config_dir();
    let configs: Vec<ConnectionConfig> = items.iter().map(|item| item.config.clone()).collect();
    let redacted_configs = secrets::redact_connections_for_disk("recent", &configs);
    let redacted_items: Vec<RecentQuickConnection> = items
        .iter()
        .zip(redacted_configs)
        .map(|(item, config)| RecentQuickConnection {
            config,
            connected_at: item.connected_at,
        })
        .collect();
    if let Ok(mut file) = tempfile::NamedTempFile::new_in(&dir) {
        if serde_json::to_writer_pretty(file.as_file_mut(), &redacted_items).is_ok() {
            let _ = file.persist(dir.join("recent_quick_connections.json"));
        }
    }
}

pub fn default_snippets() -> Vec<SqlSnippet> {
    vec![
        SqlSnippet {
            id: "ltv".into(),
            name: "Top LTV Users".into(),
            sql: "SELECT\n  u.id,\n  u.email,\n  COUNT(o.id) AS orders,\n  SUM(o.amount_cents) / 100.0 AS ltv_usd\nFROM public.users u\nLEFT JOIN public.orders o ON o.user_id = u.id\nGROUP BY 1, 2\nORDER BY ltv_usd DESC\nLIMIT 50;".into(),
        },
        SqlSnippet {
            id: "slow".into(),
            name: "Slow Join Explain".into(),
            sql: "EXPLAIN (ANALYZE, BUFFERS)\nSELECT *\nFROM public.orders o\nJOIN public.users u ON u.id = o.user_id\nWHERE o.amount_cents > 5000;".into(),
        },
        SqlSnippet {
            id: "locks".into(),
            name: "Active Sessions & Locks".into(),
            sql: "SELECT pid, usename, state, wait_event_type, LEFT(query, 80) AS query\nFROM pg_stat_activity\nWHERE state != 'idle'\nORDER BY query_start;".into(),
        },
        SqlSnippet {
            id: "sizes".into(),
            name: "Table Sizes (Data + Index)".into(),
            sql: "SELECT schemaname, relname, pg_size_pretty(pg_total_relation_size(relid)) AS total_size\nFROM pg_stat_user_tables\nORDER BY pg_total_relation_size(relid) DESC\nLIMIT 20;".into(),
        },
    ]
}

pub fn load_snippets() -> Vec<SqlSnippet> {
    let path = config_dir().join("snippets.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(default_snippets)
}

pub fn save_snippets(snips: &[SqlSnippet]) {
    let path = config_dir().join("snippets.json");
    let _ = fs::write(
        path,
        serde_json::to_string_pretty(snips).unwrap_or_default(),
    );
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

pub fn load_favorites() -> std::collections::HashSet<String> {
    let path = config_dir().join("favorites.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .map(|list| list.into_iter().collect())
        .unwrap_or_default()
}

pub fn save_favorites(favorites: &std::collections::HashSet<String>) {
    let path = config_dir().join("favorites.json");
    let mut sorted: Vec<&String> = favorites.iter().collect();
    sorted.sort();
    let _ = fs::write(
        path,
        serde_json::to_string_pretty(&sorted).unwrap_or_default(),
    );
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlDraftTab {
    pub title: String,
    pub sql: String,
    #[serde(default)]
    pub file_path: Option<String>,
}

fn load_all_sql_drafts_in(
    dir: &std::path::Path,
) -> std::collections::BTreeMap<String, Vec<SqlDraftTab>> {
    let path = dir.join("sql_drafts.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_all_sql_drafts_in(
    dir: &std::path::Path,
    map: &std::collections::BTreeMap<String, Vec<SqlDraftTab>>,
) {
    let path = dir.join("sql_drafts.json");
    let _ = fs::write(
        path,
        serde_json::to_string_pretty(map).unwrap_or_default(),
    );
}

pub fn load_sql_drafts_for(conn_id: &str) -> Vec<SqlDraftTab> {
    if conn_id.trim().is_empty() {
        return Vec::new();
    }
    load_all_sql_drafts_in(&config_dir())
        .remove(conn_id)
        .unwrap_or_default()
}

pub fn save_sql_drafts_for(conn_id: &str, drafts: &[SqlDraftTab]) {
    if conn_id.trim().is_empty() {
        return;
    }
    let dir = config_dir();
    let mut map = load_all_sql_drafts_in(&dir);
    let cleaned: Vec<SqlDraftTab> = drafts
        .iter()
        .filter(|d| !d.sql.trim().is_empty() || d.file_path.is_some())
        .take(20)
        .cloned()
        .collect();
    if cleaned.is_empty() {
        map.remove(conn_id);
    } else {
        map.insert(conn_id.to_string(), cleaned);
    }
    save_all_sql_drafts_in(&dir, &map);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_connections_skip_retired_drivers_gracefully() {
        use crate::adapter::DbDriver;

        let dir = tempfile::tempdir().unwrap();
        let pg = ConnectionConfig::from_uri("postgresql://localhost/example").unwrap();
        let ch = ConnectionConfig::from_uri("clickhouse://default@localhost:8123/default").unwrap();
        let raw = serde_json::json!([
            pg,
            {
                "id": "conn-retired",
                "driver": "snowflake",
                "name": "old_snowflake",
                "env": "custom",
                "label": "旧连接",
                "color": "#3b82f6",
                "host": "account",
                "port": 443,
                "database": "demo",
                "username": "user",
                "password": "",
                "file_path": null,
                "driver_uri": "snowflake://user@account/demo/public",
                "ssl_mode": "prefer",
                "ssh": null,
                "read_only": false
            },
            ch,
        ]);
        fs::write(
            dir.path().join("connections.json"),
            serde_json::to_string_pretty(&raw).unwrap(),
        )
        .unwrap();
        let text = fs::read_to_string(dir.path().join("connections.json")).unwrap();
        let parsed: Vec<ConnectionConfig> = serde_json::from_str::<Vec<serde_json::Value>>(&text)
            .unwrap()
            .into_iter()
            .filter_map(|v| serde_json::from_value::<ConnectionConfig>(v).ok())
            .collect();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].driver, DbDriver::Postgres);
        assert_eq!(parsed[1].driver, DbDriver::Clickhouse);
    }

    #[test]
    fn execution_logs_migrate_legacy_history_and_cap_entries() {
        let dir = tempfile::tempdir().unwrap();
        let sql = "SELECT '雪';\nSELECT 2;";
        let legacy_history = serde_json::json!([
            {"time": "09:00", "elapsed_ms": "1 ms", "sql": sql, "conn_id": "c1", "conn_name": "Local PG"}
        ]);
        fs::write(
            dir.path().join("history.json"),
            serde_json::to_string_pretty(&legacy_history).unwrap(),
        )
        .unwrap();

        let migrated = load_execution_logs_in(dir.path());
        assert_eq!(migrated.len(), 1);
        assert_eq!(migrated[0].timestamp, "09:00");
        assert_eq!(migrated[0].source, ExecutionLogSource::SqlWorkbench);
        assert_eq!(migrated[0].conn_id.as_deref(), Some("c1"));
        assert!(dir.path().join("execution_logs.json").exists());

        let extra: Vec<ExecutionLogEntry> = (0..(MAX_EXECUTION_LOGS + 5))
            .map(|i| ExecutionLogEntry {
                timestamp: format!("2026-12-04 23:00:{:02}", i % 60),
                elapsed_ms: "2.0 ms".into(),
                sql: Arc::from(format!("INSERT INTO t VALUES ({i});")),
                source: ExecutionLogSource::GridCommit,
                conn_id: Some("c1".into()),
                conn_name: Some("Local PG".into()),
                driver: Some("PostgreSQL".into()),
                database: Some("app".into()),
                affected_rows: Some(1),
                row_count: None,
                is_error: false,
                error_message: None,
            })
            .collect();
        let updated = append_execution_logs_in(dir.path(), extra);
        assert_eq!(updated.len(), MAX_EXECUTION_LOGS);
        assert_eq!(
            updated[0].sql.as_ref(),
            format!("INSERT INTO t VALUES ({});", MAX_EXECUTION_LOGS + 4)
        );

        let snippet = serde_json::json!({"id": "example", "name": "demo", "sql": sql});
        let saved: SqlSnippet = serde_json::from_value(snippet.clone()).unwrap();
        assert_eq!(serde_json::to_value(saved).unwrap(), snippet);
    }

    #[test]
    fn connection_groups_normalize_and_merge_from_connections() {
        let mut pg = ConnectionConfig::from_uri("postgresql://localhost/orders").unwrap();
        pg.group = Some(" 核心业务 ".into());
        let mut my = ConnectionConfig::from_uri("mysql://localhost/analytics").unwrap();
        my.group = Some("数仓".into());
        let groups = normalize_connection_groups(
            &[
                " ".into(),
                "核心业务".into(),
                "空分组".into(),
                "核心业务".into(),
            ],
            &[pg, my],
        );
        assert_eq!(groups, vec!["核心业务", "空分组", "数仓"]);
    }

    #[test]
    fn recent_quick_connections_dedupe_order_and_cap() {
        let mut list = Vec::new();
        let t0 = chrono::Utc::now();
        for i in 0..(MAX_RECENT_QUICK_CONNECTIONS + 3) {
            let cfg = ConnectionConfig::from_uri(&format!("postgresql://localhost:5432/db_{i}"))
                .unwrap();
            upsert_recent_quick_connection(&mut list, cfg, t0 + chrono::Duration::seconds(i as i64));
        }
        assert_eq!(list.len(), MAX_RECENT_QUICK_CONNECTIONS);
        assert_eq!(list[0].config.database, format!("db_{}", MAX_RECENT_QUICK_CONNECTIONS + 2));

        // Reconnecting an existing DSN moves it back to the top without duplicating.
        let again = ConnectionConfig::from_uri("postgresql://localhost:5432/db_5").unwrap();
        upsert_recent_quick_connection(&mut list, again, t0 + chrono::Duration::seconds(999));
        assert_eq!(list.len(), MAX_RECENT_QUICK_CONNECTIONS);
        assert_eq!(list[0].config.database, "db_5");
    }

    #[test]
    fn sync_recent_quick_on_save_updates_by_prev_and_source_dsn_without_dupes() {
        let t0 = chrono::Utc::now();
        let mut quick = ConnectionConfig::from_uri("postgresql://localhost:5432/old_db").unwrap();
        quick.id = "quick-1".into();
        let old_dsn = quick.to_dsn();

        let mut list = vec![RecentQuickConnection {
            config: quick,
            connected_at: t0,
        }];

        // Case 1: Promoting a recent quick connection to a newly saved connection with edited DSN.
        let mut saved = ConnectionConfig::from_uri("postgresql://localhost:5432/new_db").unwrap();
        saved.id = "conn-100".into();
        let changed = sync_recent_quick_connections_on_save(&mut list, &saved, None, Some(&old_dsn));
        assert!(changed);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].config.id, "conn-100");
        assert_eq!(list[0].config.database, "new_db");

        // Case 2: Editing a saved connection whose recent entry had a different id, changing DSN again.
        list[0].config.id = "quick-legacy".into();
        let prev_dsn = saved.to_dsn();
        saved.database = "renamed_db".into();
        let changed =
            sync_recent_quick_connections_on_save(&mut list, &saved, Some(&prev_dsn), None);
        assert!(changed);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].config.id, "conn-100");
        assert_eq!(list[0].config.database, "renamed_db");
    }

    #[test]
    fn sql_drafts_roundtrip_and_prune_empty_entries() {
        let dir = tempfile::tempdir().unwrap();
        let mut map = std::collections::BTreeMap::new();
        map.insert(
            "conn-1".to_string(),
            vec![SqlDraftTab {
                title: "report.sql".into(),
                sql: "SELECT count(*) FROM orders;".into(),
                file_path: Some("/tmp/report.sql".into()),
            }],
        );
        save_all_sql_drafts_in(dir.path(), &map);
        let loaded = load_all_sql_drafts_in(dir.path());
        assert_eq!(loaded.get("conn-1").unwrap().len(), 1);
        assert_eq!(
            loaded.get("conn-1").unwrap()[0].file_path.as_deref(),
            Some("/tmp/report.sql")
        );
    }

    #[test]
    fn app_settings_font_resolution_and_legacy_defaults() {
        let legacy: AppSettings = serde_json::from_str(r#"{"font_family":"SF Mono"}"#).unwrap();
        assert_eq!(legacy.ui_font_family, "system");
        assert_eq!(legacy.font_family, "SF Mono");

        let installed = vec![
            "Inter".to_string(),
            "JetBrains Mono".to_string(),
            "Menlo".to_string(),
            "Monaco".to_string(),
        ];

        assert_eq!(legacy.resolve_ui_font_family(&installed), SYSTEM_UI_FONT);
        // When "SF Mono" is not installed, it safely resolves to platform mono default (Menlo on macOS).
        let expected_default = AppSettings::platform_default_mono_font(&installed);
        assert_eq!(legacy.resolve_mono_font_family(&installed), expected_default);

        let mut custom = legacy;
        custom.ui_font_family = "Inter".to_string();
        custom.font_family = "JetBrains Mono".to_string();
        assert_eq!(custom.resolve_ui_font_family(&installed), "Inter");
        assert_eq!(custom.resolve_mono_font_family(&installed), "JetBrains Mono");

        // Missing custom fonts fall back cleanly instead of passing broken names.
        custom.ui_font_family = "MissingFont".to_string();
        custom.font_family = "MissingMono".to_string();
        assert_eq!(custom.resolve_ui_font_family(&installed), SYSTEM_UI_FONT);
        assert_eq!(custom.resolve_mono_font_family(&installed), expected_default);

        custom.editor_font_size = 18;
        assert_eq!(custom.effective_editor_font_size(), 18.0);
        custom.editor_font_size = 99;
        assert_eq!(
            custom.effective_editor_font_size(),
            MAX_EDITOR_FONT_SIZE as f32
        );
    }
}
