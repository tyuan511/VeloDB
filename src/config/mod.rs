pub(crate) mod connection_import;
pub(crate) mod recent_drivers;
pub mod secrets;
pub mod sync;

use crate::adapter::ConnectionConfig;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

pub const MIN_FONT_SIZE: u16 = 11;
pub const MAX_FONT_SIZE: u16 = 16;

fn default_font_size() -> u16 {
    13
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

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    #[serde(default = "default_auto_check_updates")]
    pub auto_check_updates: bool,
    pub theme: String,        // "system" | "light" | "dark"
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
            theme: "system".to_string(),
            font_family: "SF Mono".to_string(),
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

    pub fn set_global_font_size(&mut self, size: u16) {
        let clamped = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self.font_size = clamped;
        self.grid_font_size = clamped;
        self.editor_font_size = clamped;
    }

    pub fn to_toml_string(&self) -> String {
        format!(
            "# ~/.config/velodb/settings.toml\n\
             [appearance]\n\
             theme = \"{}\"\n\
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
            self.theme,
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryHistoryEntry {
    pub time: String,
    pub elapsed_ms: String,
    pub sql: Arc<str>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conn_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conn_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub database: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_count: Option<usize>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub is_error: bool,
}

pub fn config_dir() -> PathBuf {
    let base = dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config")
        .join("velodb");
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
            "刚刚".to_string()
        } else if secs < 3600 {
            format!("{} 分钟前", secs / 60)
        } else if secs < 86_400 {
            format!("{} 小时前", secs / 3600)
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

pub fn load_history() -> Vec<QueryHistoryEntry> {
    let path = config_dir().join("history.json");
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save_history(hist: &[QueryHistoryEntry]) {
    let path = config_dir().join("history.json");
    let _ = fs::write(
        path,
        serde_json::to_string_pretty(hist).unwrap_or_default(),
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
    fn saved_queries_keep_the_existing_json_string_format() {
        let sql = "SELECT '雪';\nSELECT 2;";
        let history = serde_json::json!({"time": "09:00", "elapsed_ms": "1 ms", "sql": sql});
        let snippet = serde_json::json!({"id": "example", "name": "demo", "sql": sql});
        let entry: QueryHistoryEntry = serde_json::from_value(history.clone()).unwrap();
        let saved: SqlSnippet = serde_json::from_value(snippet.clone()).unwrap();
        assert_eq!(serde_json::to_value(entry).unwrap(), history);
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
}
