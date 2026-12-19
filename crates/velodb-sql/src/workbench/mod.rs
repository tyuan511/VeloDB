use std::borrow::Cow;
use velodb_core::i18n::tr;
use velodb_core::sql_dialect::parse_redis_cli_commands;
use velodb_core::{export_rows, tf, ExportFormat};

pub fn format_markdown_table(columns: &[String], rows: &[Vec<Option<String>>]) -> String {
    export_rows(columns, rows, "", "", ExportFormat::Markdown)
}

fn fmt_stat_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.2}")
    }
}

pub fn summarize_column(
    col_name: &str,
    rows: &velodb_core::RowStore,
    col_idx: usize,
) -> Option<String> {
    if rows.is_empty() {
        return None;
    }
    let mut non_null = 0usize;
    let mut numeric_count = 0usize;
    let mut sum = 0.0_f64;
    let mut min_val = f64::INFINITY;
    let mut max_val = f64::NEG_INFINITY;
    let mut distinct = std::collections::HashSet::new();
    for r in rows.iter() {
        if let Some(val) = r.cell(col_idx) {
            non_null += 1;
            distinct.insert(val);
            if let Ok(num) = val.trim().parse::<f64>() {
                if num.is_finite() {
                    numeric_count += 1;
                    sum += num;
                    if num < min_val {
                        min_val = num;
                    }
                    if num > max_val {
                        max_val = num;
                    }
                }
            }
        }
    }
    let null_count = rows.len().saturating_sub(non_null);
    let null_suffix = if null_count > 0 {
        format!(" · NULL {null_count}")
    } else {
        String::new()
    };
    if non_null > 0 && numeric_count == non_null {
        let avg = sum / numeric_count as f64;
        let sum_s = fmt_stat_num(sum);
        let avg_s = fmt_stat_num(avg);
        let min_s = fmt_stat_num(min_val);
        let max_s = fmt_stat_num(max_val);
        Some(tf!(
            "{col_name}: 非空 {non_null}{null_suffix} · SUM {sum_s} · AVG {avg_s} · MIN {min_s} · MAX {max_s}",
            "{col_name}: Non-null {non_null}{null_suffix} · SUM {sum_s} · AVG {avg_s} · MIN {min_s} · MAX {max_s}"
        ))
    } else {
        let total = rows.len();
        let distinct_cnt = distinct.len();
        Some(tf!(
            "{col_name}: 非空 {non_null}/{total}{null_suffix} · 去重 {distinct_cnt}",
            "{col_name}: Non-null {non_null}/{total}{null_suffix} · Distinct {distinct_cnt}"
        ))
    }
}

pub fn sql_preview(sql: &str) -> String {
    const MAX_CHARS: usize = 180;
    let mut chars = sql.chars();
    let mut preview: String = chars.by_ref().take(MAX_CHARS)
        .map(|ch| if matches!(ch, '\n' | '\r') { ' ' } else { ch })
        .collect();
    if chars.next().is_some() {
        preview.push('…');
    }
    preview
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SqlStatementSpan {
    pub start: usize,
    pub end: usize,
    pub sql: String,
}

pub(super) fn parse_dollar_tag(bytes: &[u8], idx: usize) -> Option<(usize, Vec<u8>)> {
    if bytes.get(idx) != Some(&b'$') {
        return None;
    }
    let mut j = idx + 1;
    // PostgreSQL dollar-quote tags cannot start with an ASCII digit (e.g. `$1$` is invalid).
    if bytes.get(j).is_some_and(|b| b.is_ascii_digit()) {
        return None;
    }
    while j < bytes.len() {
        let b = bytes[j];
        if b == b'$' {
            return Some((j + 1, bytes[idx..=j].to_vec()));
        }
        if !(b.is_ascii_alphanumeric() || b == b'_') {
            return None;
        }
        j += 1;
    }
    None
}

pub(super) fn has_executable_sql(sql: &str) -> bool {
    let bytes = sql.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            continue;
        }
        return true;
    }
    false
}

mod diagnostics;
mod editor_actions;
mod params;
mod select_meta;
mod statements;
pub use diagnostics::*;
pub use editor_actions::*;
pub use params::*;
pub use select_meta::*;
pub use statements::*;

#[cfg(test)]
mod tests;
