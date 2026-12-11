pub mod connection_import;
pub mod execution_log;
pub mod recent_drivers;
pub mod resources;
pub mod secrets;
pub mod sync;

pub use execution_log::{
    append_execution_log, append_execution_logs, append_execution_logs_in,
    cap_execution_log_sql, clear_execution_logs, load_execution_logs, load_execution_logs_in,
    now_execution_timestamp, save_execution_logs, save_execution_logs_in, ExecutionLogEntry,
    ExecutionLogSource, MAX_EXECUTION_LOGS,
};
pub use resources::{
    default_shell_snippets, detect_portus_config_dir, ensure_portus_migrated,
    import_portus_settings, import_ssh_config_resources, load_all_resource_groups,
    load_all_resources, load_object_storage_resources, load_port_forwards, load_resource_groups,
    load_shell_snippets, load_ssh_resources, migrate_portus_into_dir_with,
    parse_ssh_config_resources, save_object_storage_resources, save_port_forwards,
    save_shell_snippets, save_ssh_resources, PortusImportBundle, PortusMigrationReport,
};
pub use velodeck_core::config_dir;

use velodeck_core::ConnectionConfig;
use serde::{Deserialize, Serialize};
use std::fs;
use std::sync::Arc;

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

fn default_true() -> bool {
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

fn default_terminal_cursor_style() -> String {
    "block".to_string()
}

fn default_terminal_cursor_blink() -> bool {
    true
}

fn default_terminal_scrollback() -> usize {
    10_000
}

fn default_terminal_option_as_meta() -> bool {
    true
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
    #[serde(default = "default_font_size")]
    pub terminal_font_size: u16,
    #[serde(default = "default_terminal_cursor_style")]
    pub terminal_cursor_style: String, // "block" | "bar" | "underline"
    #[serde(default = "default_terminal_cursor_blink")]
    pub terminal_cursor_blink: bool,
    #[serde(default = "default_terminal_scrollback")]
    pub terminal_scrollback: usize,
    #[serde(default)]
    pub terminal_shell: String,
    #[serde(default = "default_terminal_option_as_meta")]
    pub terminal_option_as_meta: bool,
    #[serde(default)]
    pub terminal_copy_on_select: bool,
    #[serde(default = "default_true")]
    pub restore_workspace_session: bool,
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
            terminal_font_size: default_font_size(),
            terminal_cursor_style: default_terminal_cursor_style(),
            terminal_cursor_blink: default_terminal_cursor_blink(),
            terminal_scrollback: default_terminal_scrollback(),
            terminal_shell: String::new(),
            terminal_option_as_meta: default_terminal_option_as_meta(),
            terminal_copy_on_select: false,
            restore_workspace_session: true,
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

    pub fn effective_terminal_font_size(&self) -> f32 {
        self.terminal_font_size.clamp(10, 22) as f32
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
            "# ~/.config/velodeck/settings.toml\n\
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
             [terminal]\n\
             font_size = {}\n\
             cursor_style = \"{}\"\n\
             cursor_blink = {}\n\
             scrollback = {}\n\
             option_as_meta = {}\n\
             copy_on_select = {}\n\n\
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
            self.terminal_font_size,
            self.terminal_cursor_style,
            self.terminal_cursor_blink,
            self.terminal_scrollback,
            self.terminal_option_as_meta,
            self.terminal_copy_on_select,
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

pub fn load_connection_groups_in(dir: &std::path::Path, conns: &[ConnectionConfig]) -> Vec<String> {
    let path = dir.join("connection_groups.json");
    let saved = fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str::<Vec<String>>(&s).ok())
        .unwrap_or_default();
    normalize_connection_groups(&saved, conns)
}

pub fn load_connection_groups(conns: &[ConnectionConfig]) -> Vec<String> {
    load_connection_groups_in(&config_dir(), conns)
}

pub fn save_connection_groups_in(dir: &std::path::Path, groups: &[String]) {
    let _ = fs::create_dir_all(dir);
    if let Ok(mut file) = tempfile::NamedTempFile::new_in(dir) {
        if serde_json::to_writer_pretty(file.as_file_mut(), groups).is_ok() {
            let _ = file.persist(dir.join("connection_groups.json"));
        }
    }
}

pub fn save_connection_groups(groups: &[String]) {
    save_connection_groups_in(&config_dir(), groups);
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
            velodeck_core::i18n::tr("刚刚", "Just now").to_string()
        } else if secs < 3600 {
            velodeck_core::tf!("{} 分钟前", "{}m ago", secs / 60)
        } else if secs < 86_400 {
            velodeck_core::tf!("{} 小时前", "{}h ago", secs / 3600)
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SavedWorkspaceTab {
    LocalTerminal {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        working_dir: Option<String>,
    },
    SshTerminal {
        resource_id: String,
    },
    FileManager {
        protocol: velodeck_core::storage::FileProtocol,
        resource_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WorkspaceSession {
    pub active_db_connection_id: Option<String>,
    pub active_db_name: Option<String>,
    pub tabs: Vec<SavedWorkspaceTab>,
    pub active_tab_index: Option<usize>,
    pub show_home_tab: bool,
}

const WORKSPACE_SESSION_FILE: &str = "workspace_session.json";

pub fn load_workspace_session() -> WorkspaceSession {
    load_workspace_session_in(&config_dir())
}

pub fn load_workspace_session_in(dir: &std::path::Path) -> WorkspaceSession {
    let path = dir.join(WORKSPACE_SESSION_FILE);
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_workspace_session(session: &WorkspaceSession) {
    save_workspace_session_in(&config_dir(), session);
}

pub fn save_workspace_session_in(dir: &std::path::Path, session: &WorkspaceSession) {
    let _ = fs::create_dir_all(dir);
    let Ok(payload) = serde_json::to_string_pretty(session) else {
        return;
    };
    if let Ok(mut tmp) = tempfile::NamedTempFile::new_in(dir) {
        use std::io::Write as _;
        if tmp.write_all(payload.as_bytes()).is_ok()
            && tmp.persist(dir.join(WORKSPACE_SESSION_FILE)).is_ok()
        {
            return;
        }
    }
    let _ = fs::write(dir.join(WORKSPACE_SESSION_FILE), payload);
}

#[cfg(test)]
mod tests;
