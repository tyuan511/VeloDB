pub mod catalog;
pub mod crash;
pub mod i18n;
pub mod lexer;
pub mod row_store;
pub mod sql_dialect;
pub mod types;

pub use catalog::{category_display_name, DbDriver, CATEGORIES};
pub use row_store::{RowBuilder, RowRef, RowStore};
pub use sql_dialect::{
    build_stable_order_terms, csv_escape_cell, escape_markdown_cell, export_rows,
    export_rows_for_driver, format_dump_ddl, format_dump_inserts, format_qualified_table,
    format_sql, generate_mysql_staged_sql, generate_staged_sql, generate_staged_sql_for_driver,
    is_explainable_read_only_sql, is_mysql_read_only_sql, is_orderable_column_type,
    is_postgres_read_only_sql, is_sql_read_only_for_dialect, mysql_quote_ident, mysql_sql_literal,
    postgres_quote_ident, postgres_sql_literal, strip_explain_prefix, strip_sql_leading_comments,
    classify_tx_statement, SqlReadDialect, TxStatementKind,
};
pub use types::*;

use std::path::PathBuf;
use std::sync::OnceLock;

/// Returns the VeloDB configuration directory (`$VELODB_CONFIG_DIR` or `~/.config/velodb`).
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
    let _ = std::fs::create_dir_all(&base);
    base
}

static BENCH_MODE_ACTIVE: OnceLock<bool> = OnceLock::new();

/// Returns true when `VELODB_BENCH_MODE` enables one of the benchmark modes.
pub fn is_bench_mode() -> bool {
    *BENCH_MODE_ACTIVE.get_or_init(|| {
        std::env::var("VELODB_BENCH_MODE").is_ok_and(|raw| {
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
