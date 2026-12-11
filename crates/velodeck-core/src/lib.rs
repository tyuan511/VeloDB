pub mod catalog;
pub mod crash;
pub mod i18n;
pub mod resource;
pub mod row_store;
pub mod sql_dialect;
pub mod storage;
pub mod types;

pub use catalog::{category_display_name, DbDriver, CATEGORIES};
pub use resource::*;
pub use row_store::{RowBuilder, RowRef, RowStore};
pub use sql_dialect::{
    build_stable_order_terms, csv_escape_cell, escape_markdown_cell, export_rows,
    export_rows_for_driver, format_dump_ddl, format_dump_inserts, format_qualified_table,
    format_sql, generate_mysql_staged_sql, generate_staged_sql, generate_staged_sql_for_driver,
    is_explainable_read_only_sql, is_mysql_read_only_sql, is_orderable_column_type,
    is_postgres_read_only_sql, mysql_quote_ident, mysql_sql_literal, postgres_quote_ident,
    postgres_sql_literal, strip_explain_prefix, strip_sql_leading_comments,
};
pub use storage::*;
pub use types::*;

use std::path::PathBuf;
use std::sync::OnceLock;

/// Returns the VeloDeck configuration directory (`$VELODECK_CONFIG_DIR`, falling back
/// to `$VELODB_CONFIG_DIR` or `~/.config/velodeck`).
///
/// On first run with the default `~/.config/velodeck` location, if `~/.config/velodeck`
/// does not exist yet while `~/.config/velodb` does, existing VeloDB configuration files
/// are non-destructively copied into `~/.config/velodeck`.
pub fn config_dir() -> PathBuf {
    if let Some(explicit) = std::env::var_os("VELODECK_CONFIG_DIR")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("VELODB_CONFIG_DIR").filter(|v| !v.is_empty()))
    {
        let base = PathBuf::from(explicit);
        let _ = std::fs::create_dir_all(&base);
        return base;
    }

    let config_root = dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".config");
    let base = config_root.join("velodeck");
    let _ = migrate_legacy_velodb_config_dir(&config_root.join("velodb"), &base);
    let _ = std::fs::create_dir_all(&base);
    base
}

const LEGACY_VELODB_CONFIG_FILES: &[&str] = &[
    "settings.json",
    "settings.toml",
    "connections.json",
    "connection_groups.json",
    "groups.json",
    "snippets.json",
    "favorites.json",
    "sync.json",
    "recent_quick_connections.json",
    "recent_quick.json",
    "secrets.vault",
    "execution_logs.json",
    "recent_drivers.json",
    "sql_drafts.json",
];

fn migrate_legacy_velodb_config_dir(
    legacy_dir: &std::path::Path,
    target_dir: &std::path::Path,
) -> std::io::Result<()> {
    if target_dir.exists() || !legacy_dir.is_dir() {
        return Ok(());
    }
    let parent = target_dir.parent().unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(parent)?;
    let suffix = format!(
        ".velodeck-migrate-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    );
    let staging = parent.join(suffix);
    std::fs::create_dir_all(&staging)?;
    for filename in LEGACY_VELODB_CONFIG_FILES {
        let src = legacy_dir.join(filename);
        if src.is_file() {
            let _ = std::fs::copy(&src, staging.join(filename));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let vault_path = staging.join("secrets.vault");
        if vault_path.is_file() {
            let _ = std::fs::set_permissions(&vault_path, std::fs::Permissions::from_mode(0o600));
        }
    }
    if std::fs::rename(&staging, target_dir).is_err() && !target_dir.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    Ok(())
}

static BENCH_MODE_ACTIVE: OnceLock<bool> = OnceLock::new();

/// Returns true when `VELODECK_BENCH_MODE` (or legacy `VELODB_BENCH_MODE`) enables one of the benchmark modes.
pub fn is_bench_mode() -> bool {
    *BENCH_MODE_ACTIVE.get_or_init(|| {
        std::env::var("VELODECK_BENCH_MODE")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| std::env::var("VELODB_BENCH_MODE").ok())
            .is_some_and(|raw| {
                matches!(
                    raw.trim().to_ascii_lowercase().as_str(),
                    "startup" | "idle" | "grid_scroll" | "scroll"
                )
            })
    })
}

/// Case-insensitive multi-token & fuzzy subsequence matcher for database objects.
pub fn matches_search_query(schema: &str, name: &str, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let name_lower = name.to_lowercase();
    let full_lower = if schema.is_empty() {
        name_lower.clone()
    } else {
        format!("{}.{name_lower}", schema.to_lowercase())
    };
    q.split_whitespace().all(|raw_tok| {
        let tok = raw_tok.to_lowercase();
        name_lower.contains(&tok)
            || full_lower.contains(&tok)
            || is_subsequence(&tok, &full_lower)
    })
}

fn is_subsequence(needle: &str, haystack: &str) -> bool {
    let mut h_chars = haystack.chars();
    for nc in needle.chars() {
        if !h_chars.any(|hc| hc == nc) {
            return false;
        }
    }
    true
}

/// Match-quality tier for a search hit; lower tiers are more precise.
/// 0 = exact match of `name` or `schema.name`, 1 = prefix, 2 = substring,
/// 3 = fuzzy subsequence only. Empty query ranks everything 0 so stable
/// sorting keeps the natural order.
///
/// Complements [`matches_search_query`]: whenever that returns true, this
/// returns a tier in 0..=3, so lists can be sorted to surface exact matches.
pub fn search_match_rank(schema: &str, name: &str, query: &str) -> u8 {
    let q = query.trim();
    if q.is_empty() {
        return 0;
    }
    let q_lower = q.to_lowercase();
    let name_lower = name.to_lowercase();
    let full_lower = if schema.is_empty() {
        name_lower.clone()
    } else {
        format!("{}.{}", schema.to_lowercase(), name_lower)
    };
    if name_lower == q_lower || full_lower == q_lower {
        return 0;
    }
    // A hit is only as precise as its least precise token.
    q.split_whitespace()
        .map(|raw_tok| {
            let tok = raw_tok.to_lowercase();
            if name_lower.starts_with(&tok) || full_lower.starts_with(&tok) {
                1
            } else if name_lower.contains(&tok) || full_lower.contains(&tok) {
                2
            } else {
                3
            }
        })
        .max()
        .unwrap_or(0)
}

/// Case-insensitive cell matcher shared by the Data Grid and SQL Result Grid.
pub struct GridSearchNeedle {
    lower: String,
    ascii: bool,
}

impl GridSearchNeedle {
    pub fn new(query: &str) -> Option<Self> {
        let query = query.trim();
        if query.is_empty() {
            return None;
        }
        let lower = query.to_lowercase();
        let ascii = lower.is_ascii();
        Some(Self { lower, ascii })
    }

    pub fn matches(&self, cell: Option<&str>) -> bool {
        let Some(value) = cell else {
            return self.lower == "null";
        };
        if self.ascii {
            let bytes = self.lower.as_bytes();
            let first = bytes[0];
            let tail = &bytes[1..];
            value.as_bytes().windows(bytes.len()).any(|window| {
                window[0].to_ascii_lowercase() == first && window[1..].eq_ignore_ascii_case(tail)
            })
        } else {
            !value.is_ascii() && value.to_lowercase().contains(&self.lower)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::migrate_legacy_velodb_config_dir;

    #[test]
    fn migrates_legacy_velodb_config_dir_non_destructively() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("velodb");
        let target = root.path().join("velodeck");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("connections.json"), "[{\"id\":\"1\"}]").unwrap();
        std::fs::write(legacy.join("secrets.vault"), "{\"version\":1}").unwrap();
        std::fs::write(legacy.join("unrelated.tmp"), "ignore").unwrap();

        migrate_legacy_velodb_config_dir(&legacy, &target).unwrap();

        assert_eq!(
            std::fs::read_to_string(target.join("connections.json")).unwrap(),
            "[{\"id\":\"1\"}]"
        );
        assert_eq!(
            std::fs::read_to_string(target.join("secrets.vault")).unwrap(),
            "{\"version\":1}"
        );
        assert!(!target.join("unrelated.tmp").exists());
        // Original legacy directory remains untouched.
        assert!(legacy.join("connections.json").exists());
    }

    #[test]
    fn migration_skips_when_target_already_exists() {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("velodb");
        let target = root.path().join("velodeck");
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(legacy.join("settings.json"), "{\"old\":true}").unwrap();
        std::fs::write(target.join("settings.json"), "{\"new\":true}").unwrap();

        migrate_legacy_velodb_config_dir(&legacy, &target).unwrap();

        assert_eq!(
            std::fs::read_to_string(target.join("settings.json")).unwrap(),
            "{\"new\":true}"
        );
    }
}
