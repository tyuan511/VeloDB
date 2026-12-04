use crate::adapter::postgres::format_sql;
use crate::config::save_settings;
use crate::ui::app::VeloDbApp;
use crate::ui::data_grid::{
    default_column_width_for, grid_rows, grid_viewport, render_typed_cell_content, GridColumns,
    VisibleColumns, ROW_NUMBER_WIDTH,
};
use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{
    ColResizeState, ColResizeTarget, DrawerTab, SqlResultTab, SqlTabState,
};
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement, MouseButton,
    ParentElement, Styled,
};
use gpui_component::input::Editor;
use gpui_component::scroll::ScrollableElement;
use std::rc::Rc;

pub(super) fn format_markdown_table(
    columns: &[String],
    rows: &[Vec<Option<String>>],
) -> String {
    if columns.is_empty() {
        return String::new();
    }
    let esc = crate::adapter::escape_markdown_cell;
    let mut lines = Vec::with_capacity(rows.len() + 2);
    lines.push(format!(
        "| {} |",
        columns.iter().map(|c| esc(c)).collect::<Vec<_>>().join(" | ")
    ));
    lines.push(format!(
        "| {} |",
        vec!["---"; columns.len()].join(" | ")
    ));
    for r in rows {
        let cells: Vec<String> = (0..columns.len())
            .map(|ci| {
                r.get(ci)
                    .and_then(|v| v.as_deref())
                    .map(esc)
                    .unwrap_or_else(|| "NULL".to_string())
            })
            .collect();
        lines.push(format!("| {} |", cells.join(" | ")));
    }
    lines.join("\n")
}

fn fmt_stat_num(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 && v.abs() < 1e15 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.2}")
    }
}

pub(super) fn summarize_column(
    col_name: &str,
    rows: &crate::adapter::RowStore,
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
        Some(format!(
            "{col_name}: 非空 {non_null}{null_suffix} · SUM {} · AVG {} · MIN {} · MAX {}",
            fmt_stat_num(sum),
            fmt_stat_num(avg),
            fmt_stat_num(min_val),
            fmt_stat_num(max_val),
        ))
    } else {
        Some(format!(
            "{col_name}: 非空 {non_null}/{}{null_suffix} · 去重 {}",
            rows.len(),
            distinct.len()
        ))
    }
}

impl SqlTabState {
    pub(super) fn refresh_col_summary(&mut self) {
        let res_idx = self
            .active_result_idx
            .min(self.results.len().saturating_sub(1));
        let Some(ci) = self.selected_col_idx else {
            self.col_summary_cache = None;
            return;
        };
        if self
            .col_summary_cache
            .as_ref()
            .is_some_and(|(cached_r, cached_c, _)| *cached_r == res_idx && *cached_c == ci)
        {
            return;
        }
        let summary = self.active_result().and_then(|res| {
            let col_name = res.columns.get(ci)?;
            summarize_column(col_name, &res.rows, ci)
        });
        self.col_summary_cache = Some((res_idx, ci, summary));
    }
}

pub(super) fn sql_preview(sql: &str) -> String {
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

fn parse_dollar_tag(bytes: &[u8], idx: usize) -> Option<(usize, Vec<u8>)> {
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

fn has_executable_sql(sql: &str) -> bool {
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

/// Extracts top-level uppercase SQL tokens outside quotes, comments, and parenthesized sub-expressions.
fn sql_top_level_keywords(sql: &str) -> Vec<String> {
    let bytes = sql.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    let mut paren_depth = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        // Line comment --
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment /* ... */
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
        // PostgreSQL dollar-quoted string ($tag$...$tag$)
        if b == b'$' {
            let mut j = i + 1;
            while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            if j < bytes.len() && bytes[j] == b'$' {
                let tag = &bytes[i..=j];
                i = j + 1;
                while i + tag.len() <= bytes.len() {
                    if &bytes[i..i + tag.len()] == tag {
                        i += tag.len();
                        break;
                    }
                    i += 1;
                }
                continue;
            }
        }
        // Quoted string or identifier
        if b == b'\'' || b == b'"' || b == b'`' {
            let q = b;
            i += 1;
            while i < bytes.len() {
                if bytes[i] == b'\\' && q == b'\'' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == q {
                    if bytes.get(i + 1) == Some(&q) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        if b == b'(' {
            paren_depth += 1;
            i += 1;
            continue;
        }
        if b == b')' {
            paren_depth = paren_depth.saturating_sub(1);
            i += 1;
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            i += 1;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if paren_depth == 0 {
                tokens.push(sql[start..i].to_ascii_uppercase());
            }
            continue;
        }
        i += 1;
    }
    tokens
}

/// Inspects statements before execution and returns human-readable warnings for
/// destructive operations (DROP, TRUNCATE, DELETE/UPDATE without WHERE, ALTER ... DROP,
/// or Redis FLUSHDB/FLUSHALL).
pub fn detect_dangerous_sql(statements: &[String], uses_json: bool) -> Vec<String> {
    let mut warnings = Vec::new();
    let mut push_unique = |msg: String| {
        if !warnings.contains(&msg) {
            warnings.push(msg);
        }
    };

    for stmt in statements {
        let trimmed = stmt.trim();
        if trimmed.is_empty() {
            continue;
        }
        if uses_json {
            if trimmed.starts_with('{') {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(trimmed) {
                    let mut check_redis_cmd = |arr: &[serde_json::Value]| {
                        if let Some(cmd) = arr.first().and_then(|v| v.as_str()) {
                            let upper = cmd.to_ascii_uppercase();
                            if matches!(
                                upper.as_str(),
                                "FLUSHDB" | "FLUSHALL" | "SHUTDOWN" | "SWAPDB" | "EVAL" | "EVALSHA"
                            ) {
                                push_unique(format!(
                                    "包含高危 Redis 命令 {upper}（可能清空/替换数据、执行脚本或停服）"
                                ));
                            }
                        }
                    };
                    if let Some(arr) = val.get("command").and_then(|c| c.as_array()) {
                        check_redis_cmd(arr);
                    }
                    if let Some(cmds) = val.get("commands").and_then(|c| c.as_array()) {
                        for item in cmds {
                            if let Some(arr) = item.as_array() {
                                check_redis_cmd(arr);
                            }
                        }
                    }
                    let pipeline_stages = val
                        .get("aggregate")
                        .or_else(|| val.get("pipeline"))
                        .and_then(|p| p.as_array());
                    if let Some(stages) = pipeline_stages {
                        if stages.iter().any(|stage| {
                            stage.as_object().is_some_and(|obj| {
                                obj.contains_key("$out") || obj.contains_key("$merge")
                            })
                        }) {
                            push_unique(
                                "聚合管道包含 $out / $merge 写阶段（可能覆盖目标集合数据）"
                                    .to_string(),
                            );
                        }
                    }
                    if val.get("drop").is_some()
                        || val
                            .get("op")
                            .and_then(|o| o.as_str())
                            .is_some_and(|o| o.eq_ignore_ascii_case("drop_collection"))
                        || val
                            .get("action")
                            .and_then(|a| a.as_str())
                            .is_some_and(|a| a.eq_ignore_ascii_case("drop"))
                    {
                        push_unique("包含删除集合/数据库操作".to_string());
                    }
                }
            } else if let Ok(cmds) = crate::adapter::redis::parse_redis_cli_commands(trimmed) {
                for argv in cmds {
                    if let Some(first) = argv.first().and_then(|v| v.as_str()) {
                        let upper = first.to_ascii_uppercase();
                        if matches!(
                            upper.as_str(),
                            "FLUSHDB" | "FLUSHALL" | "SHUTDOWN" | "SWAPDB" | "EVAL" | "EVALSHA"
                        ) {
                            push_unique(format!(
                                "包含高危 Redis 命令 {upper}（可能清空/替换数据、执行脚本或停服）"
                            ));
                        }
                    }
                }
            } else {
                for line in trimmed.lines() {
                    let l = line.trim();
                    if l.is_empty() || l.starts_with('#') || l.starts_with("--") {
                        continue;
                    }
                    let first = l
                        .split_whitespace()
                        .next()
                        .unwrap_or("")
                        .trim_matches(|c| c == '"' || c == '\'')
                        .to_ascii_uppercase();
                    if matches!(
                        first.as_str(),
                        "FLUSHDB" | "FLUSHALL" | "SHUTDOWN" | "SWAPDB" | "EVAL" | "EVALSHA"
                    ) {
                        push_unique(format!(
                            "包含高危 Redis 命令 {first}（可能清空/替换数据、执行脚本或停服）"
                        ));
                    }
                }
            }
            continue;
        }

        let kws = sql_top_level_keywords(trimmed);
        let Some(first) = kws.first().map(|s| s.as_str()) else {
            continue;
        };
        // For CTEs (`WITH ... DELETE/UPDATE ...`), inspect from the top-level DML verb onward.
        let (verb, rest): (&str, &[String]) = if first == "WITH" {
            match kws.iter().position(|k| {
                matches!(
                    k.as_str(),
                    "DELETE" | "UPDATE" | "INSERT" | "SELECT" | "MERGE"
                )
            }) {
                Some(idx) => (kws[idx].as_str(), &kws[idx + 1..]),
                None => continue,
            }
        } else {
            (first, &kws[1..])
        };
        match verb {
            "DROP" => {
                let target = rest.first().map(|s| s.as_str()).unwrap_or("对象");
                push_unique(format!("包含 DROP {target} 语句（将永久删除对象及数据）"));
            }
            "TRUNCATE" => {
                push_unique("包含 TRUNCATE 语句（将不可恢复地清空整表数据）".to_string());
            }
            "DELETE" if !rest.iter().any(|k| k == "WHERE") => {
                push_unique("DELETE 语句缺少 WHERE 条件（将删除整表所有数据）".to_string());
            }
            "UPDATE" if !rest.iter().any(|k| k == "WHERE") => {
                push_unique("UPDATE 语句缺少 WHERE 条件（将修改整表所有数据）".to_string());
            }
            "ALTER" if rest.iter().any(|k| k == "DROP") => {
                push_unique("包含 ALTER ... DROP 语句（将删除表列、索引或约束）".to_string());
            }
            _ => {}
        }
    }

    warnings
}

/// Splits SQL text on top-level semicolons while ignoring semicolons inside
/// quotes, comments, or PostgreSQL dollar-quoted strings.
pub fn split_sql_statements(text: &str) -> Vec<SqlStatementSpan> {
    split_sql_statements_with_escapes(text, false)
}

pub fn split_sql_statements_with_escapes(
    text: &str,
    backslash_escapes: bool,
) -> Vec<SqlStatementSpan> {
    let bytes = text.as_bytes();
    let mut spans = Vec::new();
    let mut stmt_start = 0usize;
    let mut i = 0usize;

    let push_span = |spans: &mut Vec<SqlStatementSpan>, raw_start: usize, raw_end: usize| {
        if raw_start >= raw_end || raw_end > text.len() {
            return;
        }
        let slice = &text[raw_start..raw_end];
        let trimmed_start_ws = slice.len() - slice.trim_start().len();
        let trimmed_end_ws = slice.len() - slice.trim_end().len();
        let start = raw_start + trimmed_start_ws;
        let end = raw_end - trimmed_end_ws;
        if start < end && has_executable_sql(&text[start..end]) {
            spans.push(SqlStatementSpan {
                start,
                end,
                sql: text[start..end].to_string(),
            });
        }
    };

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' || b == b'"' || b == b'`' {
            let quote = b;
            let is_pg_escape_str = quote == b'\''
                && i > 0
                && matches!(bytes[i - 1], b'E' | b'e')
                && (i == 1 || !(bytes[i - 2].is_ascii_alphanumeric() || bytes[i - 2] == b'_'));
            let allow_backslash = quote == b'\'' && (backslash_escapes || is_pg_escape_str);
            i += 1;
            while i < bytes.len() {
                if allow_backslash && bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                    continue;
                }
                if bytes[i] == quote {
                    if i + 1 < bytes.len() && bytes[i + 1] == quote {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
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
        if b == b'$' {
            if let Some((after_open, tag)) = parse_dollar_tag(bytes, i) {
                i = after_open;
                while i < bytes.len() {
                    if bytes[i..].starts_with(&tag) {
                        i += tag.len();
                        break;
                    }
                    i += 1;
                }
                continue;
            }
        }
        if b == b';' {
            push_span(&mut spans, stmt_start, i);
            i += 1;
            stmt_start = i;
            continue;
        }
        i += 1;
    }

    push_span(&mut spans, stmt_start, bytes.len());
    spans
}

pub fn statement_at_cursor(
    text: &str,
    cursor_byte: usize,
    backslash_escapes: bool,
) -> Option<String> {
    let spans = split_sql_statements_with_escapes(text, backslash_escapes);
    if spans.is_empty() {
        return None;
    }
    let cursor = cursor_byte.min(text.len());
    if let Some(found) = spans.iter().find(|s| cursor >= s.start && cursor <= s.end) {
        return Some(found.sql.clone());
    }
    // If cursor is on trailing whitespace/semicolon right after a statement, pick the preceding one.
    if let Some(prev) = spans.iter().rev().find(|s| s.end <= cursor) {
        return Some(prev.sql.clone());
    }
    spans.first().map(|s| s.sql.clone())
}

pub fn select_sql_to_run(
    text: &str,
    selection: std::ops::Range<usize>,
    cursor_byte: usize,
    run_behavior: &str,
    uses_json: bool,
    backslash_escapes: bool,
) -> Vec<String> {
    if !selection.is_empty() && selection.end <= text.len() {
        let selected = &text[selection];
        if !selected.trim().is_empty() {
            if uses_json {
                return vec![selected.trim().to_string()];
            }
            return split_sql_statements_with_escapes(selected, backslash_escapes)
                .into_iter()
                .map(|s| s.sql)
                .collect();
        }
    }
    if uses_json {
        let trimmed = text.trim();
        return if trimmed.is_empty() {
            Vec::new()
        } else {
            vec![trimmed.to_string()]
        };
    }
    if run_behavior == "statement" {
        statement_at_cursor(text, cursor_byte, backslash_escapes)
            .into_iter()
            .collect()
    } else {
        split_sql_statements_with_escapes(text, backslash_escapes)
            .into_iter()
            .map(|s| s.sql)
            .collect()
    }
}

impl SqlTabState {
    pub(super) fn column_width_for(
        &self,
        column: usize,
        res: &crate::adapter::QueryResult,
    ) -> f32 {
        let name = res.columns.get(column).map(String::as_str).unwrap_or("");
        let data_type = res
            .column_types
            .get(column)
            .map(String::as_str)
            .unwrap_or("");
        self.col_widths
            .get(&column)
            .copied()
            .unwrap_or_else(|| default_column_width_for(name, data_type))
    }
}

pub(crate) fn extract_sql_parameters(
    statements: &[String],
    backslash_escapes: bool,
) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for sql in statements {
        for (_, _, token, name) in scan_sql_parameter_spans(sql, backslash_escapes) {
            if seen.insert(token.clone()) {
                found.push((token, name));
            }
        }
    }
    found
}

fn scan_sql_parameter_spans(
    sql: &str,
    backslash_escapes: bool,
) -> Vec<(usize, usize, String, String)> {
    let bytes = sql.as_bytes();
    let mut spans = Vec::new();
    // Each entry tracks whether the current `[` opened a subscript/slice (e.g. `arr[:n]`)
    // rather than an array literal (e.g. `ARRAY[:a, :b]` or `IN [:a, :b]`).
    let mut bracket_is_slice: Vec<bool> = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        // Line comment --
        if b == b'-' && bytes.get(i + 1) == Some(&b'-') {
            i += 2;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // MySQL/MariaDB `# ...` line comment
        if backslash_escapes && b == b'#' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        // Block comment /* ... */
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
        // Quoted literals/identifiers (including PostgreSQL E'...' backslash escapes)
        if matches!(b, b'\'' | b'"' | b'`') {
            let quote = b;
            let is_pg_escape_str = quote == b'\''
                && i > 0
                && matches!(bytes[i - 1], b'E' | b'e')
                && (i == 1 || !(bytes[i - 2].is_ascii_alphanumeric() || bytes[i - 2] == b'_'));
            let allow_backslash = quote == b'\'' && (backslash_escapes || is_pg_escape_str);
            i += 1;
            while i < bytes.len() {
                if allow_backslash && bytes[i] == b'\\' {
                    i = (i + 2).min(bytes.len());
                    continue;
                }
                if bytes[i] == quote {
                    if bytes.get(i + 1) == Some(&quote) {
                        i += 2;
                        continue;
                    }
                    i += 1;
                    break;
                }
                i += 1;
            }
            continue;
        }
        // Distinguish PostgreSQL array subscripts (`arr[:n]`, `arr[1 : m]`) from array literals
        // (`ARRAY[:a, :b]`, ClickHouse `IN [:a, :b]`).
        if b == b'[' {
            let is_slice = if i > 0 && (bytes[i - 1] == b')' || bytes[i - 1] == b']') {
                true
            } else if i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
                let mut ws = i;
                while ws > 0 && (bytes[ws - 1].is_ascii_alphanumeric() || bytes[ws - 1] == b'_') {
                    ws -= 1;
                }
                !&sql[ws..i].eq_ignore_ascii_case("ARRAY")
            } else {
                false
            };
            bracket_is_slice.push(is_slice);
            i += 1;
            continue;
        }
        if b == b']' {
            bracket_is_slice.pop();
            i += 1;
            continue;
        }
        // PostgreSQL dollar-quoted string ($tag$...$tag$) vs positional $1
        if b == b'$' {
            if let Some((after_tag, tag)) = parse_dollar_tag(bytes, i) {
                i = after_tag;
                let mut closed = false;
                while i + tag.len() <= bytes.len() {
                    if &bytes[i..i + tag.len()] == tag.as_slice() {
                        i += tag.len();
                        closed = true;
                        break;
                    }
                    i += 1;
                }
                if !closed {
                    i = bytes.len();
                }
                continue;
            }
            let prev_is_ident = i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_');
            if !prev_is_ident {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                if j > i + 1 && !bytes.get(j).is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
                {
                    let token = sql[i..j].to_string();
                    spans.push((i, j, token.clone(), token));
                    i = j;
                    continue;
                }
            }
            i += 1;
            continue;
        }
        // Mustache parameter {{name}} (normalize inner whitespace so `{{ status }}` and `{{status}}` share one key)
        if b == b'{' && bytes.get(i + 1) == Some(&b'{') {
            if let Some(rel_end) = sql[i + 2..].find("}}") {
                let inner = sql[i + 2..i + 2 + rel_end].trim();
                if !inner.is_empty()
                    && inner
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'.')
                {
                    let end = i + 2 + rel_end + 2;
                    let canonical_token = format!("{{{{{inner}}}}}");
                    spans.push((i, end, canonical_token, inner.to_string()));
                    i = end;
                    continue;
                }
            }
            i += 2;
            continue;
        }
        // Named colon parameter :name (excluding PostgreSQL ::cast, array slices arr[:n], and time literals like 12:30)
        if b == b':' {
            if bytes.get(i + 1) == Some(&b':') {
                i += 2;
                continue;
            }
            if bracket_is_slice.last().copied().unwrap_or(false) {
                i += 1;
                continue;
            }
            let prev_blocks = i > 0
                && (bytes[i - 1].is_ascii_alphanumeric()
                    || bytes[i - 1] == b'_'
                    || bytes[i - 1] == b':');
            if !prev_blocks
                && bytes
                    .get(i + 1)
                    .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
            {
                let mut j = i + 2;
                while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                    j += 1;
                }
                let token = sql[i..j].to_string();
                let name = sql[i + 1..j].to_string();
                spans.push((i, j, token, name));
                i = j;
                continue;
            }
            i += 1;
            continue;
        }
        i += 1;
    }
    spans
}

fn format_sql_param_value(raw: &str, as_raw: bool, driver: crate::adapter::DbDriver) -> String {
    if as_raw {
        let trimmed = raw.trim();
        return if trimmed.is_empty() {
            "NULL".to_string()
        } else {
            trimmed.to_string()
        };
    }
    let trimmed = raw.trim();
    if trimmed.eq_ignore_ascii_case("null") {
        return "NULL".to_string();
    }
    // Preserve leading-zero numeric codes and `+`-prefixed strings (phone/country codes) as strings.
    let is_plain_decimal = |s: &str| -> bool {
        let unsigned = s.strip_prefix('-').unwrap_or(s);
        if unsigned.is_empty() {
            return false;
        }
        let mut parts = unsigned.split('.');
        let int_part = parts.next().unwrap_or("");
        let frac_part = parts.next();
        if parts.next().is_some() || int_part.is_empty() {
            return false;
        }
        if !int_part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        if int_part.len() > 1 && int_part.starts_with('0') {
            return false;
        }
        if let Some(frac) = frac_part {
            if frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
        }
        true
    };
    if is_plain_decimal(trimmed) {
        return trimmed.to_string();
    }
    driver.sql_literal(&Some(raw.to_string()))
}

pub(crate) fn substitute_sql_parameters(
    statements: &[String],
    bindings: &[(String, String, bool)],
    driver: crate::adapter::DbDriver,
    backslash_escapes: bool,
) -> Vec<String> {
    let map: std::collections::HashMap<&str, (&str, bool)> = bindings
        .iter()
        .map(|(tok, val, raw)| (tok.as_str(), (val.as_str(), *raw)))
        .collect();
    statements
        .iter()
        .map(|sql| {
            let spans = scan_sql_parameter_spans(sql, backslash_escapes);
            if spans.is_empty() {
                return sql.clone();
            }
            let mut out = String::with_capacity(sql.len() + 32);
            let mut last = 0usize;
            for (start, end, token, _) in spans {
                out.push_str(&sql[last..start]);
                if let Some(&(val, as_raw)) = map.get(token.as_str()) {
                    out.push_str(&format_sql_param_value(val, as_raw, driver));
                } else {
                    out.push_str(&sql[start..end]);
                }
                last = end;
            }
            out.push_str(&sql[last..]);
            out
        })
        .collect()
}

#[derive(Clone, Copy)]
enum SqlSortKey<'a> {
    Int(i128, &'a str),
    Float(f64, &'a str),
    Text(&'a str),
}

impl<'a> SqlSortKey<'a> {
    fn parse(raw: &'a str) -> Self {
        let trimmed = raw.trim();
        if let Ok(n) = trimmed.parse::<i128>() {
            return Self::Int(n, raw);
        }
        if let Ok(f) = trimmed.parse::<f64>() {
            if f.is_finite() {
                return Self::Float(f, raw);
            }
        }
        Self::Text(raw)
    }

    fn cmp_total(&self, other: &Self) -> std::cmp::Ordering {
        use std::cmp::Ordering;
        match (*self, *other) {
            (Self::Int(a, ra), Self::Int(b, rb)) => a.cmp(&b).then_with(|| ra.cmp(rb)),
            (Self::Float(a, ra), Self::Float(b, rb)) => a.total_cmp(&b).then_with(|| ra.cmp(rb)),
            (Self::Int(a, ra), Self::Float(b, rb)) => {
                // Compare exact integer against finite float without violating transitivity.
                let ord = if b.is_nan() || b >= 170141183460469231731687303715884105728.0 {
                    Ordering::Less
                } else if b < -170141183460469231731687303715884105728.0 {
                    Ordering::Greater
                } else {
                    let b_trunc = b.trunc() as i128;
                    match a.cmp(&b_trunc) {
                        Ordering::Equal => {
                            let frac = b.fract();
                            if frac > 0.0 {
                                Ordering::Less
                            } else if frac < 0.0 {
                                Ordering::Greater
                            } else {
                                Ordering::Equal
                            }
                        }
                        non_eq => non_eq,
                    }
                };
                ord.then_with(|| ra.cmp(rb))
            }
            (Self::Float(_, _), Self::Int(_, _)) => other.cmp_total(self).reverse(),
            (Self::Int(_, _) | Self::Float(_, _), Self::Text(_)) => Ordering::Less,
            (Self::Text(_), Self::Int(_, _) | Self::Float(_, _)) => Ordering::Greater,
            (Self::Text(ra), Self::Text(rb)) => {
                // Allocation-free ASCII case-insensitive comparison with exact tie-breaker.
                let mut ca = ra.chars().flat_map(char::to_lowercase);
                let mut cb = rb.chars().flat_map(char::to_lowercase);
                loop {
                    match (ca.next(), cb.next()) {
                        (Some(xa), Some(xb)) => match xa.cmp(&xb) {
                            Ordering::Equal => continue,
                            non_eq => return non_eq,
                        },
                        (None, None) => return ra.cmp(rb),
                        (None, Some(_)) => return Ordering::Less,
                        (Some(_), None) => return Ordering::Greater,
                    }
                }
            }
        }
    }
}

pub(crate) fn compute_sql_result_row_order(
    rows: &crate::adapter::RowStore,
    sort_col: Option<usize>,
    sort_asc: bool,
    search_query: &str,
) -> Vec<usize> {
    let needle = search_query.trim().to_lowercase();
    let mut indices: Vec<usize> = if needle.is_empty() {
        (0..rows.len()).collect()
    } else {
        rows.iter()
            .enumerate()
            .filter_map(|(ri, row)| {
                let matched = row.iter().any(|cell| {
                    super::data_grid::cell_matches_needle(cell, &needle)
                });
                matched.then_some(ri)
            })
            .collect()
    };
    if let Some(ci) = sort_col {
        // Pre-parse sort keys once per row (O(N)) and use a strict total order comparator
        // so Rust's driftsort can never panic on mixed numeric/text columns.
        let keys: Vec<Option<SqlSortKey<'_>>> = rows
            .iter()
            .map(|r| r.cell(ci).map(SqlSortKey::parse))
            .collect();
        indices.sort_by(|&a, &b| match (keys[a], keys[b]) {
            (None, None) => a.cmp(&b),
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(ka), Some(kb)) => {
                let ord = ka.cmp_total(&kb);
                let ordered = if sort_asc { ord } else { ord.reverse() };
                ordered.then_with(|| a.cmp(&b))
            }
        });
    }
    indices
}

impl VeloDbApp {
    pub(super) fn format_active_sql(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_sql_editor() else { return };
        if self.active_driver().uses_json() {
            let text = editor.read(cx).text().to_string();
            let trimmed = text.trim();
            if matches!(
                self.active_driver(),
                crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
            ) && !trimmed.is_empty()
                && !trimmed.starts_with('{')
                && !trimmed.starts_with('[')
            {
                self.show_toast("纯文本 Redis CLI 命令无需 JSON 格式化", cx);
                return;
            }
            match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(v) => editor.update(cx, |s, cx| s.set_value(serde_json::to_string_pretty(&v).unwrap(), window, cx)),
                Err(e) => self.show_toast(format!("JSON 格式错误：{e}"), cx),
            }
            return;
        }
        let formatted = format_sql(
            &editor.read(cx).text().to_string(),
            self.data.settings.auto_uppercase,
            self.data.settings.tab_size,
        );
        editor.update(cx, |state, cx| state.set_value(formatted, window, cx));
        self.show_toast("SQL 已格式化", cx);
    }

    fn sql_header_cells(
        &self,
        visible: VisibleColumns<'_>,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let Some(ss) = self.active_tab().and_then(|tab| tab.sql_state.as_ref()) else {
            return div();
        };
        let Some(result) = ss.active_result() else {
            return div();
        };
        let sort_col_idx = ss.sort_col_idx;
        let sort_asc = ss.sort_asc;
        let header_h = t.table_header_h();
        let mut header_cells: Vec<AnyElement> = vec![div()
            .w(px(ROW_NUMBER_WIDTH))
            .h(header_h)
            .flex_shrink_0()
            .px(px(6.0))
            .border_r_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_center()
            .text_size(t.fs_sm())
            .text_color(t.text_3)
            .child("#")
            .into_any_element()];

        if visible.leading_space > px(0.0) {
            header_cells.push(
                div()
                    .w(visible.leading_space)
                    .flex_shrink_0()
                    .into_any_element(),
            );
        }

        for column in visible.cells {
            let ci = column.index;
            let width = column.width;
            let name = &result.columns[ci];
            let col_type = result
                .column_types
                .get(ci)
                .map(|s| s.as_str())
                .filter(|s| !s.is_empty());
            let col_tip = match col_type {
                Some(ty) => format!("{name} ({ty})"),
                None => name.clone(),
            };
            let col_tip_theme = *t;
            let is_resizing_col = matches!(
                &self.data.col_resizing,
                Some(ColResizeState {
                    target: ColResizeTarget::Sql {
                        col_idx
                    },
                    ..
                }) if *col_idx == ci
            );
            let sort_arrow = if sort_col_idx == Some(ci) {
                if sort_asc { " ↑" } else { " ↓" }
            } else {
                ""
            };
            header_cells.push(
                div()
                    .id(("sql-th", ci))
                    .relative()
                    .w(width)
                    .h(header_h)
                    .flex_shrink_0()
                    .px(px(10.0))
                    .border_r_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2))
                    .text_size(t.fs_md())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(if sort_col_idx == Some(ci) { t.accent } else { t.text_1 })
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(col_tip.clone(), col_tip_theme, window, cx)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(ss) = this.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
                            match (ss.sort_col_idx, ss.sort_asc) {
                                (Some(c), true) if c == ci => ss.sort_asc = false,
                                (Some(c), false) if c == ci => {
                                    ss.sort_col_idx = None;
                                    ss.sort_asc = true;
                                }
                                _ => {
                                    ss.sort_col_idx = Some(ci);
                                    ss.sort_asc = true;
                                }
                            }
                            ss.vertical_scroll
                                .scroll_to_item(0, gpui::ScrollStrategy::Top);
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("{name}{sort_arrow}")),
                    )
                    .when_some(col_type, |d, ty| {
                        d.child(
                            div()
                                .flex_shrink_0()
                                .whitespace_nowrap()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(t.surface_2)
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::NORMAL)
                                .text_color(t.text_3)
                                .child(ty.to_string()),
                        )
                    })
                    .child(
                        div()
                            .id(("sql-th-resize", ci))
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right(px(0.0))
                            .w(px(7.0))
                            .cursor_col_resize()
                            .flex()
                            .justify_end()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    if ev.click_count >= 2 {
                                        this.data.col_resizing = None;
                                        if let Some(ss) =
                                            this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                        {
                                            ss.col_widths.remove(&ci);
                                        }
                                    } else {
                                        this.data.col_resizing = Some(ColResizeState {
                                            target: ColResizeTarget::Sql { col_idx: ci },
                                            start_x: f32::from(ev.position.x),
                                            start_width: f32::from(width),
                                        });
                                    }
                                    cx.notify();
                                }),
                            )
                            .on_click(|_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(
                                div()
                                    .w(px(2.0))
                                    .h_full()
                                    .bg(if is_resizing_col {
                                        t.accent
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| s.bg(t.accent)),
                            ),
                    )
                    .into_any_element(),
            );
        }

        div().flex().items_center().children(header_cells)
    }

    fn render_sql_row(
        &self,
        ss: &SqlTabState,
        res: &crate::adapter::QueryResult,
        vis_i: usize,
        ri: usize,
        row: crate::adapter::RowRef<'_>,
        visible: VisibleColumns<'_>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_sel_row = ss.selected_row == Some(ri);
        let row_h = t.table_row_h(&self.data.settings.row_density);
        let mut cells: Vec<AnyElement> = vec![div()
            .w(px(ROW_NUMBER_WIDTH))
            .h(row_h)
            .flex_shrink_0()
            .px(px(6.0))
            .border_r_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .flex()
            .items_center()
            .justify_center()
            .text_size(t.fs_sm())
            .text_color(t.text_3)
            .child((vis_i + 1).to_string())
            .into_any_element()];

        if visible.leading_space > px(0.0) {
            cells.push(
                div()
                    .w(visible.leading_space)
                    .flex_shrink_0()
                    .into_any_element(),
            );
        }

        for column in visible.cells.iter().take_while(|c| c.index < row.len()) {
            let ci = column.index;
            let cell = row.cell(ci);
            let is_sel_cell = is_sel_row && ss.selected_col_idx == Some(ci);
            let col_name = res.columns.get(ci).map(String::as_str).unwrap_or("");
            let data_type = res.column_types.get(ci).map(String::as_str).unwrap_or("");
            let cell_content = render_typed_cell_content(
                col_name,
                data_type,
                cell,
                &self.data.settings.null_label,
                self.data.settings.thousand_sep,
                t,
            );
            cells.push(
                div()
                    .id(("sql-cell", ri * 10_000 + ci))
                    .relative()
                    .w(column.width)
                    .h(row_h)
                    .flex_shrink_0()
                    .px(px(10.0))
                    .border_r_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .text_size(t.fs_md())
                    .overflow_hidden()
                    .cursor_pointer()
                    .text_color(if cell.is_none() { t.text_3 } else { t.text_1 })
                    .on_click(cx.listener(
                        move |this, ev: &gpui::ClickEvent, window, cx| {
                            this.focus_handle.focus(window, cx);
                            if let Some(ss) =
                                this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                            {
                                ss.selected_row = Some(ri);
                                ss.selected_col_idx = Some(ci);
                                ss.refresh_col_summary();
                            }
                            if ev.click_count() >= 2 {
                                this.data.drawer_open = true;
                                this.data.drawer_tab = DrawerTab::Cell;
                            }
                            this.sync_inspector_for_active_cell(window, cx);
                            cx.notify();
                        },
                    ))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if let Some(ss) =
                                this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                            {
                                ss.selected_row = Some(ri);
                                ss.selected_col_idx = Some(ci);
                                ss.refresh_col_summary();
                            }
                            this.data.sidebar_ctx_menu.open = false;
                            this.data.tab_ctx_menu.open = false;
                            this.data.header_ctx_menu.open = false;
                            this.data.ctx_menu.open = true;
                            this.data.ctx_menu.is_sql = true;
                            this.data.ctx_menu.x = ev.position.x.into();
                            this.data.ctx_menu.y = ev.position.y.into();
                            this.data.ctx_menu.row_idx = ri;
                            this.data.ctx_menu.col_idx = ci;
                            cx.notify();
                        }),
                    )
                    .child(cell_content)
                    .when(is_sel_cell, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .border_1()
                                .border_color(t.accent),
                        )
                    })
                    .into_any_element(),
            );
        }

        div()
            .h(row_h)
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(if is_sel_row {
                t.row_selected
            } else if vis_i % 2 == 1 {
                t.zebra_row
            } else {
                gpui::transparent_black()
            })
            .border_b_1()
            .border_color(t.border)
            .hover(|s| s.bg(t.row_hover))
            .children(cells)
            .into_any_element()
    }

    pub fn render_sql_workbench(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ss) = self.active_tab().and_then(|tab| tab.sql_state.as_ref()) else {
            return div().into_any_element();
        };

        let active_res = ss.active_result();
        let res_count = active_res.map(|r| r.rows.len()).unwrap_or(0);
        let result_sets_count = ss.results.len();
        let active_res_idx = ss.active_result_idx.min(result_sets_count.saturating_sub(1));
        let has_result = active_res.is_some();
        let has_tabular_result = active_res.is_some_and(|r| !r.columns.is_empty());
        let col_summary = ss
            .col_summary_cache
            .as_ref()
            .and_then(|(_, _, summary)| summary.clone());
        let is_loading = ss.is_loading;
        let timing_text = if is_loading {
            "正在执行...".to_string()
        } else {
            active_res
                .map(|r| format!("{:.1} ms · {} 行", r.elapsed_ms, r.rows.len()))
                .unwrap_or_else(|| "未执行".into())
        };

        let res_tab_btn = |id: &'static str, label: String, target: SqlResultTab| {
            let active = ss.result_tab == target;
            div()
                .id(id)
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .text_size(t.fs_sm())
                .font_weight(gpui::FontWeight::MEDIUM)
                .cursor_pointer()
                .bg(if active {
                    t.panel_bg
                } else {
                    gpui::transparent_black()
                })
                .text_color(if active { t.text_1 } else { t.text_2 })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_sql_result_tab(target, cx);
                }))
                .child(label)
        };

        let result_body: AnyElement = match ss.result_tab {
            SqlResultTab::Result => {
                if let Some(res) = active_res {
                    let multi_bar = (result_sets_count > 1).then(|| {
                        div()
                            .px(px(12.0))
                            .py(px(5.0))
                            .border_b_1()
                            .border_color(t.border)
                            .bg(t.surface_1)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .children(ss.results.iter().enumerate().map(|(idx, r)| {
                                let is_cur = idx == active_res_idx;
                                let label = if r.columns.is_empty() {
                                    format!("语句 {} (完成)", idx + 1)
                                } else {
                                    format!("结果 {} ({} 行)", idx + 1, r.rows.len())
                                };
                                div()
                                    .id(("sql-res-set", idx))
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .bg(if is_cur { t.accent_soft } else { t.surface_2 })
                                    .border_1()
                                    .border_color(if is_cur { t.accent } else { t.border })
                                    .text_color(if is_cur { t.accent } else { t.text_2 })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if let Some(ss) =
                                            this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                        {
                                            ss.active_result_idx = idx;
                                            let (sel_row, sel_col) = ss
                                                .active_result()
                                                .map(|cur| {
                                                    (
                                                        (!cur.rows.is_empty()).then_some(0),
                                                        (!cur.columns.is_empty()).then_some(0),
                                                    )
                                                })
                                                .unwrap_or((None, None));
                                            ss.selected_row = sel_row;
                                            ss.selected_col_idx = sel_col;
                                            ss.col_summary_cache = None;
                                            ss.refresh_col_summary();
                                            ss.col_widths.clear();
                                            ss.sort_col_idx = None;
                                            ss.sort_asc = true;
                                        }
                                        this.sync_inspector_for_active_cell(window, cx);
                                        cx.notify();
                                    }))
                                    .child(label)
                            }))
                    });
                    let content = if res.columns.is_empty() {
                        div()
                            .p(px(16.0))
                            .text_size(t.fs_md())
                            .text_color(t.green)
                            .child(res.message.clone())
                            .into_any_element()
                    } else {
                        let columns = Rc::new(GridColumns::new(
                            px(ROW_NUMBER_WIDTH),
                            (0..res.columns.len()).map(|ci| (ci, px(ss.column_width_for(ci, res)))),
                        ));
                        let row_order = {
                            let mut cache = ss.row_order_cache.borrow_mut();
                            let rows_ptr = res.rows.cache_ptr();
                            let rows_len = res.rows.len();
                            if !cache.valid
                                || cache.active_result_idx != active_res_idx
                                || cache.rows_ptr != rows_ptr
                                || cache.rows_len != rows_len
                                || cache.sort_col_idx != ss.sort_col_idx
                                || cache.sort_asc != ss.sort_asc
                                || cache.search_query != ss.result_search_query
                            {
                                cache.order = Rc::new(compute_sql_result_row_order(
                                    &res.rows,
                                    ss.sort_col_idx,
                                    ss.sort_asc,
                                    &ss.result_search_query,
                                ));
                                cache.active_result_idx = active_res_idx;
                                cache.rows_ptr = rows_ptr;
                                cache.rows_len = rows_len;
                                cache.sort_col_idx = ss.sort_col_idx;
                                cache.sort_asc = ss.sort_asc;
                                cache.search_query.clone_from(&ss.result_search_query);
                                cache.valid = true;
                            }
                            Rc::clone(&cache.order)
                        };
                        let total_width = columns.width;
                        let header_h = t.table_header_h();
                        let row_h = t.table_row_h(&self.data.settings.row_density);
                        let theme = *t;
                        let header = self.grid_header(
                            header_h,
                            t,
                            &columns,
                            &ss.horizontal_scroll,
                            cx,
                            Self::sql_header_cells,
                        );
                        let order_for_list = Rc::clone(&row_order);
                        let list = grid_rows(
                            gpui::SharedString::from(format!(
                                "sql-rows-{}-{}",
                                self.data.active_tab_id, active_res_idx
                            )),
                            row_order.len(),
                            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                                let Some(ss) =
                                    this.active_tab().and_then(|tab| tab.sql_state.as_ref())
                                else {
                                    return Vec::new();
                                };
                                let Some(res) = ss.active_result() else {
                                    return Vec::new();
                                };
                                let visible = columns.visible(&ss.horizontal_scroll, window);
                                range
                                    .filter_map(|vis_i| {
                                        order_for_list.get(vis_i).copied().map(|ri| (vis_i, ri))
                                    })
                                    .filter_map(|(vis_i, ri)| {
                                        res.rows.get(ri).map(|row| (vis_i, ri, row))
                                    })
                                    .map(|(vis_i, ri, row)| {
                                        this.render_sql_row(
                                            ss,
                                            res,
                                            vis_i,
                                            ri,
                                            row,
                                            visible,
                                            &theme,
                                            cx,
                                        )
                                    })
                                    .collect()
                            }),
                        )
                        .flex_1()
                        .min_h_0()
                        .track_scroll(&ss.vertical_scroll);

                        grid_viewport(
                            &self.data.active_tab_id,
                            total_width,
                            row_h + px(1.0),
                            header,
                            list,
                            &ss.vertical_scroll,
                            &ss.horizontal_scroll,
                        )
                    };
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .children(multi_bar)
                        .child(content)
                        .into_any_element()
                } else {
                    div()
                        .p(px(20.0))
                        .text_size(t.fs_md())
                        .text_color(t.text_3)
                        .child("点击「运行 (⌘⏎)」执行查询")
                        .into_any_element()
                }
            }
            SqlResultTab::Explain => {
                if let Some(exp) = &ss.explain {
                    let raw_json_copy = exp.raw_json.clone();
                    let total_ms = exp.total_time_ms.max(0.001);
                    div()
                        .flex_1()
                        .overflow_y_scrollbar()
                        .p(px(12.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(t.fs_sm())
                                .text_color(t.text_2)
                                .child(if self.active_driver().is_postgres() {
                                    format!("总耗时：{:.2} ms · 规划：{:.2} ms · 缓存命中：{}", exp.total_time_ms, exp.planning_time_ms, exp.shared_hit_blocks)
                                } else {
                                    format!("{} 查询计划 · {} 个步骤", self.active_driver().display_name(), exp.nodes.len())
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .when(exp.warnings > 0, |d| {
                                            d.child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.amber_soft)
                                                    .text_color(t.amber)
                                                    .text_size(t.fs_xs())
                                                    .child(format!("{} 处全表扫描", exp.warnings)),
                                            )
                                        })
                                        .when(!raw_json_copy.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .id("explain-copy-raw")
                                                    .px(px(7.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.write_to_clipboard(
                                                            gpui::ClipboardItem::new_string(
                                                                raw_json_copy.clone(),
                                                            ),
                                                        );
                                                        this.show_toast("已复制原始 EXPLAIN JSON", cx);
                                                    }))
                                                    .child("复制 JSON"),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .rounded(px(9.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .flex()
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .bg(t.surface_1)
                                        .border_b_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_3)
                                        .child(div().flex_1().child("执行算子与细节"))
                                        .child(div().w(px(96.0)).flex().justify_end().child("实际行数"))
                                        .child(div().w(px(150.0)).flex().justify_end().child("耗时 / 占比")),
                                )
                                .children(exp.nodes.iter().map(|n| {
                                    let op_lower = n.operation.to_ascii_lowercase();
                                    let badge = if n.is_warn
                                        || op_lower.contains("seq scan")
                                        || op_lower.contains("full")
                                        || op_lower == "all"
                                    {
                                        Some(("全表扫描", t.amber_soft, t.amber))
                                    } else if op_lower.contains("index")
                                        || op_lower.contains("ref")
                                        || op_lower.contains("const")
                                        || op_lower.contains("primary")
                                    {
                                        Some(("索引命中", t.green_soft, t.green))
                                    } else if op_lower.contains("sort")
                                        || op_lower.contains("hash")
                                        || op_lower.contains("aggregate")
                                    {
                                        Some(("计算", t.purple_soft, t.purple))
                                    } else {
                                        None
                                    };
                                    let node_ms = n
                                        .time_ms
                                        .trim()
                                        .trim_end_matches("ms")
                                        .trim()
                                        .parse::<f64>()
                                        .unwrap_or(0.0);
                                    let pct = if exp.total_time_ms > 0.0 && node_ms > 0.0 {
                                        ((node_ms / total_ms) * 100.0).clamp(0.0, 100.0)
                                    } else {
                                        0.0
                                    };
                                    let bar_color = if pct >= 50.0 {
                                        t.red
                                    } else if pct >= 20.0 {
                                        t.amber
                                    } else {
                                        t.green
                                    };
                                    div()
                                        .flex()
                                        .items_center()
                                        .px(px(10.0))
                                        .py(px(7.0))
                                        .border_b_1()
                                        .border_color(t.border)
                                        .bg(if n.is_warn {
                                            t.amber_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .text_size(t.fs_md())
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .pl(px((n.depth * 16) as f32))
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .when_some(badge, |d, (lbl, bg, fg)| {
                                                    d.child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(bg)
                                                            .text_color(fg)
                                                            .text_size(px(9.5))
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .child(lbl),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(if n.is_warn {
                                                            t.amber
                                                        } else {
                                                            t.text_1
                                                        })
                                                        .child(format!(
                                                            "{}{}",
                                                            if n.depth > 0 { "└ " } else { "" },
                                                            n.operation
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(t.fs_sm())
                                                        .text_color(t.text_3)
                                                        .child(n.detail.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w(px(96.0))
                                                .flex()
                                                .justify_end()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_2)
                                                .child(n.actual_rows.clone()),
                                        )
                                        .child(
                                            div()
                                                .w(px(150.0))
                                                .flex()
                                                .flex_col()
                                                .items_end()
                                                .gap(px(3.0))
                                                .child(
                                                    div()
                                                        .text_size(t.fs_sm())
                                                        .text_color(t.text_1)
                                                        .child(if pct > 0.0 {
                                                            format!("{} ({pct:.0}%)", n.time_ms)
                                                        } else {
                                                            n.time_ms.clone()
                                                        }),
                                                )
                                                .when(pct > 0.0, |d| {
                                                    d.child(
                                                        div()
                                                            .w(px(90.0))
                                                            .h(px(3.0))
                                                            .rounded(px(2.0))
                                                            .bg(t.surface_2)
                                                            .overflow_hidden()
                                                            .child(
                                                                div()
                                                                    .w(px((pct as f32 * 0.9).max(3.0)))
                                                                    .h_full()
                                                                    .bg(bar_color),
                                                            ),
                                                    )
                                                }),
                                        )
                                })),
                        )
                        .into_any_element()
                } else {
                    div()
                        .p(px(20.0))
                        .text_size(t.fs_md())
                        .text_color(t.text_3)
                        .child(if is_loading { "正在生成执行计划…" } else { "点击上方 EXPLAIN 查看当前 SQL 的执行计划" })
                        .into_any_element()
                }
            }
            SqlResultTab::Messages => {
                let all_logs = ss.messages.join("\n");
                let has_logs = !ss.messages.is_empty();
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(format!("共 {} 条消息", ss.messages.len())),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(has_logs, |d| {
                                        d.child(
                                            div()
                                                .id("sql-msg-copy-btn")
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_2)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.write_to_clipboard(
                                                        gpui::ClipboardItem::new_string(
                                                            all_logs.clone(),
                                                        ),
                                                    );
                                                    this.show_toast("已复制消息日志", cx);
                                                }))
                                                .child("复制日志"),
                                        )
                                        .child(
                                            div()
                                                .id("sql-msg-clear-btn")
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_2)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(ss) = this
                                                        .active_tab_mut()
                                                        .and_then(|t| t.sql_state.as_mut())
                                                    {
                                                        ss.messages.clear();
                                                    }
                                                    cx.notify();
                                                }))
                                                .child("清空"),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .overflow_y_scrollbar()
                            .p(px(12.0))
                            .child(
                                div()
                                    .p(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .when(ss.messages.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child("暂无执行日志"),
                                        )
                                    })
                                    .children(ss.messages.iter().map(|line| {
                                        let lower = line.to_ascii_lowercase();
                                        let is_err = lower.contains("error")
                                            || line.contains("错误")
                                            || line.contains("失败")
                                            || line.contains("超时");
                                        let is_ok = line.contains("✓")
                                            || line.contains("成功")
                                            || line.contains("完成")
                                            || line.contains("行");
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(if is_err {
                                                t.red
                                            } else if is_ok {
                                                t.green
                                            } else {
                                                t.text_2
                                            })
                                            .child(line.clone())
                                    })),
                            ),
                    )
                    .into_any_element()
            }
            SqlResultTab::History => {
                let hist_query = self.history_search_input.read(cx).value();
                let q_lower = hist_query.trim().to_ascii_lowercase();
                let scope = self.data.history_filter_scope;
                let only_errors = self.data.history_only_errors;
                let cur_conn_id = self.data.active_conn.as_ref().map(|c| c.id.as_str());
                let cur_db = self.data.current_db.as_str();
                let filtered: Vec<&crate::config::QueryHistoryEntry> = self
                    .data
                    .history
                    .iter()
                    .filter(|h| {
                        let scope_ok = match scope {
                            crate::ui::state::HistoryFilterScope::All => true,
                            crate::ui::state::HistoryFilterScope::CurrentConn => cur_conn_id
                                .is_some_and(|cid| h.conn_id.as_deref() == Some(cid)),
                            crate::ui::state::HistoryFilterScope::CurrentDb => {
                                cur_conn_id.is_some_and(|cid| h.conn_id.as_deref() == Some(cid))
                                    && h.database.as_deref() == Some(cur_db)
                            }
                        };
                        let err_ok = !only_errors || h.is_error;
                        let text_ok = q_lower.is_empty()
                            || h.sql.to_ascii_lowercase().contains(&q_lower)
                            || h.time.to_ascii_lowercase().contains(&q_lower)
                            || h.conn_name
                                .as_deref()
                                .is_some_and(|n| n.to_ascii_lowercase().contains(&q_lower))
                            || h.database
                                .as_deref()
                                .is_some_and(|d| d.to_ascii_lowercase().contains(&q_lower));
                        scope_ok && err_ok && text_ok
                    })
                    .collect();
                let total_hist = self.data.history.len();

                let scope_pill = |id: &'static str,
                                  label: &'static str,
                                  target: crate::ui::state::HistoryFilterScope| {
                    let active = scope == target;
                    div()
                        .id(id)
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .text_size(t.fs_xs())
                        .cursor_pointer()
                        .bg(if active { t.accent_soft } else { t.panel_bg })
                        .border_1()
                        .border_color(if active { t.accent } else { t.border })
                        .text_color(if active { t.accent } else { t.text_2 })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.data.history_filter_scope = target;
                            cx.notify();
                        }))
                        .child(label)
                };

                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .border_b_1()
                            .border_color(t.border)
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(140.0))
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(hgi("search", 12.0, t.text_3))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            gpui_component::input::Input::new(
                                                &self.history_search_input,
                                            )
                                            .appearance(false)
                                            .cleanable(true)
                                            .px_0()
                                            .py_0()
                                            .h(px(22.0))
                                            .text_size(t.fs_sm()),
                                        ),
                                    ),
                            )
                            .child(scope_pill(
                                "hist-scope-all",
                                "全部",
                                crate::ui::state::HistoryFilterScope::All,
                            ))
                            .child(scope_pill(
                                "hist-scope-conn",
                                "当前连接",
                                crate::ui::state::HistoryFilterScope::CurrentConn,
                            ))
                            .child(scope_pill(
                                "hist-scope-db",
                                "当前库",
                                crate::ui::state::HistoryFilterScope::CurrentDb,
                            ))
                            .child(
                                div()
                                    .id("hist-only-err")
                                    .px(px(7.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .text_size(t.fs_xs())
                                    .cursor_pointer()
                                    .bg(if only_errors { t.red_soft } else { t.panel_bg })
                                    .border_1()
                                    .border_color(if only_errors { t.red } else { t.border })
                                    .text_color(if only_errors { t.red } else { t.text_2 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.history_only_errors =
                                            !this.data.history_only_errors;
                                        cx.notify();
                                    }))
                                    .child("仅报错"),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(format!("{} / {} 条", filtered.len(), total_hist)),
                            )
                            .when(total_hist > 0, |d| {
                                d.child(
                                    div()
                                        .id("hist-clear-btn")
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(5.0))
                                        .border_1()
                                        .border_color(t.border)
                                        .bg(t.panel_bg)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_2)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_sql_history(cx);
                                        }))
                                        .child("清空"),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("hist-list-scroll")
                            .flex_1()
                            .overflow_y_scrollbar()
                            .p(px(12.0))
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .when(filtered.is_empty(), |d| {
                                d.child(
                                    div()
                                        .py(px(24.0))
                                        .text_center()
                                        .text_size(t.fs_sm())
                                        .text_color(t.text_3)
                                        .child(if total_hist == 0 {
                                            "暂无查询历史"
                                        } else {
                                            "没有匹配的历史 SQL"
                                        }),
                                )
                            })
                            .children(filtered.into_iter().enumerate().map(|(i, h)| {
                                let sql = h.sql.clone();
                                let sql_copy = h.sql.clone();
                                let sql_new_tab = h.sql.clone();
                                let editor = ss.editor.clone();
                                div()
                                    .id(("hist-item", i))
                                    .p(px(10.0))
                                    .rounded(px(9.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.accent))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        editor.update(cx, |s, cx| {
                                            s.set_value(sql.to_string(), window, cx)
                                        });
                                        this.show_toast("已载入历史 SQL", cx);
                                    }))
                                    .flex()
                                    .flex_col()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(t.fs_md())
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .child(sql_preview(&h.sql)),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .child(h.elapsed_ms.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .text_size(t.fs_xs())
                                                            .text_color(t.text_3)
                                                            .child(format!("Executed at {}", h.time)),
                                                    )
                                                    .when_some(h.conn_name.clone(), |d, cname| {
                                                        let label = match h.database.as_deref() {
                                                            Some(db) if !db.is_empty() => {
                                                                format!("{cname} / {db}")
                                                            }
                                                            _ => cname,
                                                        };
                                                        d.child(
                                                            div()
                                                                .px(px(5.0))
                                                                .py(px(1.0))
                                                                .rounded(px(4.0))
                                                                .bg(t.surface_2)
                                                                .text_size(t.fs_xs())
                                                                .text_color(t.text_2)
                                                                .child(label),
                                                        )
                                                    })
                                                    .when_some(h.row_count, |d, rc| {
                                                        d.child(
                                                            div()
                                                                .px(px(5.0))
                                                                .py(px(1.0))
                                                                .rounded(px(4.0))
                                                                .bg(t.surface_2)
                                                                .text_size(t.fs_xs())
                                                                .text_color(t.text_3)
                                                                .child(format!("{rc} 行")),
                                                        )
                                                    })
                                                    .when(h.is_error, |d| {
                                                        d.child(
                                                            div()
                                                                .px(px(5.0))
                                                                .py(px(1.0))
                                                                .rounded(px(4.0))
                                                                .bg(t.red_soft)
                                                                .text_size(t.fs_xs())
                                                                .text_color(t.red)
                                                                .child("ERROR"),
                                                        )
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .id(("hist-copy", i))
                                                            .px(px(6.0))
                                                            .py(px(2.0))
                                                            .rounded(px(4.0))
                                                            .bg(t.surface_1)
                                                            .border_1()
                                                            .border_color(t.border)
                                                            .text_size(t.fs_xs())
                                                            .text_color(t.text_2)
                                                            .cursor_pointer()
                                                            .hover(|s| {
                                                                s.bg(t.surface_2)
                                                                    .text_color(t.text_1)
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    cx.stop_propagation();
                                                                    cx.write_to_clipboard(
                                                                        gpui::ClipboardItem::new_string(
                                                                            sql_copy.to_string(),
                                                                        ),
                                                                    );
                                                                    this.show_toast(
                                                                        "已复制历史 SQL",
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child("复制"),
                                                    )
                                                    .child(
                                                        div()
                                                            .id(("hist-newtab", i))
                                                            .px(px(6.0))
                                                            .py(px(2.0))
                                                            .rounded(px(4.0))
                                                            .bg(t.surface_1)
                                                            .border_1()
                                                            .border_color(t.border)
                                                            .text_size(t.fs_xs())
                                                            .text_color(t.text_2)
                                                            .cursor_pointer()
                                                            .hover(|s| {
                                                                s.bg(t.surface_2)
                                                                    .text_color(t.text_1)
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    cx.stop_propagation();
                                                                    this.add_sql_tab_with_sql(
                                                                        sql_new_tab.to_string(),
                                                                        window,
                                                                        cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child("新标签"),
                                                    ),
                                            ),
                                    )
                            })),
                    )
                    .into_any_element()
            }
        };

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .relative()
            .when(is_loading, |d| {
                d.child(
                    div()
                        .w_full()
                        .h(px(2.0))
                        .bg(t.accent_soft)
                        .child(div().w(px(160.0)).h_full().bg(t.accent)),
                )
            })
            // SQL Toolbar
            .child(
                div()
                    .px(px(12.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(t.border)
                    .bg(t.surface_1)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("run-sql-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.accent)
                                    .text_color(gpui::white())
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.run_active_sql(window, cx);
                                    }))
                                    .child(hgi("play", 13.0, gpui::white()))
                                    .child(if is_loading {
                                        "执行中..."
                                    } else {
                                        "运行 (⌘⏎)"
                                    }),
                            )
                            .when(is_loading, |d| {
                                d.child(
                                    div()
                                        .id("cancel-sql-btn")
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(t.red_soft)
                                        .border_1()
                                        .border_color(t.red)
                                        .text_color(t.red)
                                        .text_size(t.fs_md())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cancel_active_sql(cx);
                                        }))
                                        .child("停止"),
                                )
                            })
                            .when(self.active_driver().supports_explain(), |d| d.child(
                                div()
                                    .id("explain-sql-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.explain_active_sql(window, cx);
                                    }))
                                    .child(hgi("flash", 13.0, t.text_2))
                                    .child("EXPLAIN"),
                            ))
                            .child(
                                div()
                                    .id("format-sql-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.format_active_sql(window, cx);
                                    }))
                                    .child(hgi("magic", 13.0, t.text_2))
                                    .child("格式化"),
                            )
                            .when(!self.active_driver().uses_json(), |d| {
                                let is_stmt = self.data.settings.run_behavior == "statement";
                                d.child(
                                    div()
                                        .id("sql-run-mode-pill")
                                        .h(px(28.0))
                                        .px(px(9.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_2)
                                        .border_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_sm())
                                        .text_color(t.text_2)
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.data.settings.run_behavior =
                                                if this.data.settings.run_behavior == "statement" {
                                                    "all".to_string()
                                                } else {
                                                    "statement".to_string()
                                                };
                                            save_settings(&this.data.settings);
                                            this.maybe_auto_push_sync(cx);
                                            cx.notify();
                                        }))
                                        .child(if is_stmt {
                                            "范围：当前语句"
                                        } else {
                                            "范围：全部语句"
                                        }),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("open-sql-file-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_sql_file(cx);
                                    }))
                                    .child(hgi("folder", 13.0, t.text_2))
                                    .child("打开"),
                            )
                            .child(
                                div()
                                    .id("save-sql-file-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_sql_file(cx);
                                    }))
                                    .child(hgi("save", 13.0, t.text_2))
                                    .child("保存"),
                            )
                            .child(
                                div()
                                    .id("snippets-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_snippets_modal(window, cx);
                                    }))
                                    .child(hgi("code", 13.0, t.text_2))
                                    .child("代码片段")
                                    .child(hgi("arrow-down", 11.0, t.text_3)),
                            )
                            .child(
                                div()
                                    .id("save-snippet-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_snippets_modal(window, cx);
                                        this.snippet_name_input
                                            .focus_handle(cx)
                                            .focus(window, cx);
                                        cx.notify();
                                    }))
                                    .child(hgi("plus", 13.0, t.text_2))
                                    .child("保存片段"),
                            ),
                    ),
            )
            // SQL Editor Pane (GPUI Code Editor + tree-sitter-sql + SQL LSP)
            .child({
                let editor_h = self.data.settings.sql_editor_height.clamp(120.0, 560.0);
                let split_resizing = self.data.sql_split_resizing.is_some();
                div()
                    .h(px(editor_h))
                    .w_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .relative()
                    .border_b_1()
                    .border_color(t.border)
                    .bg(t.panel_bg)
                    .child(
                        Editor::new(&ss.editor)
                            .h(px(editor_h))
                            .appearance(false)
                            .bordered(false)
                            .text_size(t.fs_md()),
                    )
                    // Bottom-edge draggable split handle (double-click to reset height)
                    .child(
                        div()
                            .id("sql-split-handle")
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(-3.0))
                            .h(px(6.0))
                            .cursor_row_resize()
                            .flex()
                            .items_center()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    if ev.click_count >= 2 {
                                        this.data.sql_split_resizing = None;
                                        this.data.settings.sql_editor_height = 260.0;
                                        save_settings(&this.data.settings);
                                    } else {
                                        this.data.sql_split_resizing =
                                            Some((f32::from(ev.position.y), editor_h));
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .h(px(2.0))
                                    .w_full()
                                    .bg(if split_resizing {
                                        t.accent
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|s| s.bg(t.accent)),
                            ),
                    )
            })
            // Results Pane
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .min_h_0()
                    .bg(t.surface_1)
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .p(px(2.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .child(res_tab_btn(
                                        "sqlres-res",
                                        format!("查询结果 ({res_count})"),
                                        SqlResultTab::Result,
                                    ))
                                    .when(self.active_driver().supports_explain(), |d| d.child(res_tab_btn(
                                        "sqlres-exp",
                                        "执行计划".into(),
                                        SqlResultTab::Explain,
                                    )))
                                    .child(res_tab_btn(
                                        "sqlres-msg",
                                        "消息日志".into(),
                                        SqlResultTab::Messages,
                                    ))
                                    .child(res_tab_btn(
                                        "sqlres-hist",
                                        "查询历史".into(),
                                        SqlResultTab::History,
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .when_some(col_summary, |d, summary| {
                                        d.child(
                                            div()
                                                .px(px(7.0))
                                                .py(px(2.0))
                                                .rounded(px(4.0))
                                                .bg(t.surface_2)
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_2)
                                                .child(summary),
                                        )
                                    })
                                    .when(has_tabular_result && ss.result_tab == SqlResultTab::Result, |d| {
                                        d.child(
                                            div()
                                                .w(px(160.0))
                                                .h(px(24.0))
                                                .px(px(7.0))
                                                .rounded(px(5.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(if ss.result_search_query.is_empty() {
                                                    t.border
                                                } else {
                                                    t.accent
                                                })
                                                .flex()
                                                .items_center()
                                                .gap(px(5.0))
                                                .child(hgi("search", 11.0, t.text_3))
                                                .child(
                                                    div().flex_1().min_w_0().h_full().flex().items_center().child(
                                                        gpui_component::input::Input::new(
                                                            &self.sql_result_search_input,
                                                        )
                                                        .appearance(false)
                                                        .cleanable(true)
                                                        .px_0()
                                                        .py_0()
                                                        .h_full()
                                                        .text_size(t.fs_xs()),
                                                    ),
                                                ),
                                        )
                                    })
                                    .when(has_tabular_result, |d| {
                                        d.child(
                                            div()
                                                .id("sql-copy-md-btn")
                                                .h(px(24.0))
                                                .px(px(8.0))
                                                .rounded(px(5.0))
                                                .bg(t.surface_2)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_2)
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(ss) = this
                                                        .active_tab()
                                                        .and_then(|t| t.sql_state.as_ref())
                                                    {
                                                        if let Some(res) = ss.active_result() {
                                                            let order = compute_sql_result_row_order(
                                                                &res.rows,
                                                                ss.sort_col_idx,
                                                                ss.sort_asc,
                                                                &ss.result_search_query,
                                                            );
                                                            let ordered_rows: Vec<Vec<Option<String>>> =
                                                                order
                                                                    .into_iter()
                                                                    .filter_map(|ri| {
                                                                        res.rows.get(ri).map(|r| r.to_owned_vec())
                                                                    })
                                                                    .collect();
                                                            let md = format_markdown_table(
                                                                &res.columns,
                                                                &ordered_rows,
                                                            );
                                                            cx.write_to_clipboard(
                                                                gpui::ClipboardItem::new_string(md),
                                                            );
                                                            this.show_toast(
                                                                format!(
                                                                    "已复制 Markdown 表格（{} 行）",
                                                                    ordered_rows.len()
                                                                ),
                                                                cx,
                                                            );
                                                        }
                                                    }
                                                }))
                                                .child(hgi("copy", 11.0, t.text_2))
                                                .child("Markdown"),
                                        )
                                    })
                                    .when(has_result, |d| {
                                        d.child(
                                            div()
                                                .id("sql-export-result-btn")
                                                .h(px(24.0))
                                                .px(px(8.0))
                                                .rounded(px(5.0))
                                                .bg(t.surface_2)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_2)
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.open_export_modal(
                                                        crate::ui::state::ExportTarget::SqlResult,
                                                        cx,
                                                    );
                                                }))
                                                .child(hgi("download", 11.0, t.text_2))
                                                .child("导出结果"),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.green)
                                            .child(timing_text),
                                    ),
                            ),
                    )
                    .child(result_body),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        detect_dangerous_sql, format_markdown_table, select_sql_to_run, split_sql_statements,
        sql_preview, statement_at_cursor, summarize_column,
    };

    #[test]
    fn formats_markdown_table_and_summarizes_columns() {
        let cols = vec!["id".into(), "note".into()];
        let rows = vec![
            vec![Some("10".into()), Some("a|b".into())],
            vec![Some("20".into()), None],
        ];
        let md = format_markdown_table(&cols, &rows);
        assert_eq!(
            md,
            "| id | note |\n| --- | --- |\n| 10 | a\\|b |\n| 20 | NULL |"
        );
        let store = crate::adapter::RowStore::from_vecs(rows);
        assert_eq!(
            summarize_column("id", &store, 0).as_deref(),
            Some("id: 非空 2 · SUM 30 · AVG 15 · MIN 10 · MAX 20")
        );
        assert_eq!(
            summarize_column("note", &store, 1).as_deref(),
            Some("note: 非空 1/2 · NULL 1 · 去重 1")
        );
    }

    #[test]
    fn sql_card_preview_preserves_utf8_boundaries_and_only_marks_a_truncated_query() {
        assert_eq!(sql_preview("SELECT\n'值'"), "SELECT '值'");
        let full = "字".repeat(180);
        assert_eq!(sql_preview(&full), full);
        assert_eq!(sql_preview(&format!("{full}😀")), format!("{full}…"));
    }

    #[test]
    fn splits_sql_respecting_quotes_comments_and_dollar_blocks() {
        let script = r#"
-- first; ignored
SELECT 'a;b' AS s;
/* multi;
   line; comment */
CREATE FUNCTION f() RETURNS void AS $$
BEGIN
  PERFORM 1;
  PERFORM 2;
END;
$$ LANGUAGE plpgsql;
SELECT 42
"#;
        let spans = split_sql_statements(script);
        assert_eq!(spans.len(), 3);
        assert!(spans[0].sql.ends_with("SELECT 'a;b' AS s"));
        assert!(spans[1].sql.contains("CREATE FUNCTION f()"));
        assert!(spans[1].sql.ends_with("$$ LANGUAGE plpgsql"));
        assert_eq!(spans[2].sql, "SELECT 42");

        // Trailing comment-only tail is ignored
        let with_tail = format!("{script};\n-- trailing comment\n/* block */");
        assert_eq!(split_sql_statements(&with_tail).len(), 3);

        // Cursor inside second statement
        let mid = spans[1].start + 20;
        assert_eq!(
            statement_at_cursor(script, mid, false).as_deref(),
            Some(spans[1].sql.as_str())
        );

        // Selection overrides run_behavior
        let sel_run = select_sql_to_run(
            script,
            spans[0].start..spans[0].end,
            spans[2].start,
            "statement",
            false,
            false,
        );
        assert_eq!(sel_run, vec![spans[0].sql.clone()]);

        // "all" runs every statement
        let all_run = select_sql_to_run(script, 0..0, 0, "all", false, false);
        assert_eq!(all_run.len(), 3);

        // PostgreSQL standard_conforming_strings: backslash is literal in '...'
        let pg_backslash = "SELECT 'C:\\'; SELECT 2;";
        let pg_spans = split_sql_statements(pg_backslash);
        assert_eq!(pg_spans.len(), 2);
        assert_eq!(pg_spans[0].sql, "SELECT 'C:\\'");
        assert_eq!(pg_spans[1].sql, "SELECT 2");

        // PostgreSQL E'...' supports backslash escapes
        let pg_escape = "SELECT E'a\\'b;c'; SELECT 2;";
        let pg_esc_spans = split_sql_statements(pg_escape);
        assert_eq!(pg_esc_spans.len(), 2);
        assert_eq!(pg_esc_spans[0].sql, "SELECT E'a\\'b;c'");
        assert_eq!(pg_esc_spans[1].sql, "SELECT 2");
    }

    #[test]
    fn detects_dangerous_sql_and_ignores_safe_queries() {
        assert!(detect_dangerous_sql(&["SELECT * FROM users".into()], false).is_empty());
        assert!(detect_dangerous_sql(&["DELETE FROM users WHERE id = 1".into()], false).is_empty());
        assert!(detect_dangerous_sql(
            &["UPDATE users SET active = false WHERE id = 1".into()],
            false
        )
        .is_empty());

        // Missing WHERE (including WHERE hidden in comments or strings)
        assert!(!detect_dangerous_sql(&["DELETE FROM users".into()], false).is_empty());
        assert!(
            !detect_dangerous_sql(&["DELETE FROM users -- WHERE id = 1".into()], false).is_empty()
        );
        assert!(
            !detect_dangerous_sql(&["UPDATE users SET note = 'WHERE id=1'".into()], false)
                .is_empty()
        );

        // DROP / TRUNCATE / ALTER DROP
        assert!(!detect_dangerous_sql(&["/* c */ DROP TABLE users".into()], false).is_empty());
        assert!(!detect_dangerous_sql(&["TRUNCATE TABLE audit_logs".into()], false).is_empty());
        assert!(
            !detect_dangerous_sql(&["ALTER TABLE users DROP COLUMN phone".into()], false)
                .is_empty()
        );

        // Dollar-quoted strings and CTEs
        assert!(
            !detect_dangerous_sql(&["UPDATE users SET body = $$WHERE id = 1$$".into()], false)
                .is_empty()
        );
        assert!(!detect_dangerous_sql(
            &["WITH stale AS (SELECT id FROM users WHERE active = false) DELETE FROM users".into()],
            false
        )
        .is_empty());
        assert!(detect_dangerous_sql(
            &["WITH stale AS (SELECT id FROM users) DELETE FROM users WHERE id IN (SELECT id FROM stale)".into()],
            false
        )
        .is_empty());

        // Redis FLUSHALL (JSON, plain CLI, and quoted CLI command)
        assert!(!detect_dangerous_sql(&[r#"{"command":["FLUSHALL"]}"#.into()], true).is_empty());
        assert!(!detect_dangerous_sql(&["FLUSHDB".into()], true).is_empty());
        assert!(!detect_dangerous_sql(&[r#""FLUSHALL""#.into()], true).is_empty());
        assert!(detect_dangerous_sql(&[r#"{"command":["GET","k"]}"#.into()], true).is_empty());
    }

    #[test]
    fn ignores_pg_escape_strings_and_array_slices_in_parameter_scan() {
        let sqls = vec![
            r"SELECT E'it\'s :not_a_param', arr[:n], arr[1 : m], col FROM t WHERE id = :real_id"
                .to_string(),
        ];
        let params = super::extract_sql_parameters(&sqls, false);
        assert_eq!(params, vec![(":real_id".to_string(), "real_id".to_string())]);
    }

    #[test]
    fn extracts_and_substitutes_sql_parameters_ignoring_casts_strings_and_comments() {
        let sqls = vec![
            "SELECT id::bigint, ':not_a_param' /* :ignored */ FROM orders WHERE user_id = :uid AND status = {{status}} AND total >= $1 AND created_at > '2026-01-01 12:30:00' -- $2\nAND tenant_id = :uid".to_string(),
        ];
        let params = super::extract_sql_parameters(&sqls, false);
        assert_eq!(
            params,
            vec![
                (":uid".to_string(), "uid".to_string()),
                ("{{status}}".to_string(), "status".to_string()),
                ("$1".to_string(), "$1".to_string()),
            ]
        );

        let bound = super::substitute_sql_parameters(
            &sqls,
            &[
                (":uid".into(), "42".into(), false),
                ("{{status}}".into(), "paid".into(), false),
                ("$1".into(), "100.5".into(), false),
            ],
            crate::adapter::DbDriver::Postgres,
            false,
        );
        assert!(bound[0].contains("user_id = 42"));
        assert!(bound[0].contains("status = 'paid'"));
        assert!(bound[0].contains("total >= 100.5"));
        assert!(bound[0].contains("tenant_id = 42"));
        assert!(bound[0].contains("id::bigint"));
        assert!(bound[0].contains("':not_a_param'"));

        // Leading-zero codes remain strings; raw SQL mode inserts verbatim
        let code_bound = super::substitute_sql_parameters(
            &["SELECT * FROM t WHERE zip = :zip AND id IN (:ids) AND note = :note".into()],
            &[
                (":zip".into(), "00123".into(), false),
                (":ids".into(), "1, 2, 3".into(), true),
                (":note".into(), "NULL".into(), false),
            ],
            crate::adapter::DbDriver::Postgres,
            false,
        );
        assert_eq!(
            code_bound[0],
            "SELECT * FROM t WHERE zip = '00123' AND id IN (1, 2, 3) AND note = NULL"
        );
    }

    #[test]
    fn sorts_and_filters_sql_results_numerically_with_nulls_last() {
        let rows = crate::adapter::RowStore::from_vecs(vec![
            vec![Some("10".into()), Some("Beta".into())],
            vec![None, Some("Gamma".into())],
            vec![Some("2".into()), Some("alpha".into())],
        ]);
        assert_eq!(
            super::compute_sql_result_row_order(&rows, Some(0), true, ""),
            vec![2, 0, 1]
        );
        assert_eq!(
            super::compute_sql_result_row_order(&rows, Some(0), false, ""),
            vec![0, 2, 1]
        );
        assert_eq!(
            super::compute_sql_result_row_order(&rows, Some(1), true, "a"),
            vec![2, 0, 1]
        );
        assert_eq!(
            super::compute_sql_result_row_order(&rows, None, true, "alp"),
            vec![2]
        );

        // Regression: mixed numeric/text column must define a strict total order (no driftsort panic)
        // and preserve 64-bit integer precision beyond f64's 2^53 mantissa.
        let mut mixed = crate::adapter::RowStore::new();
        for _ in 0..40 {
            mixed.push(vec![Some("10".into())]);
            mixed.push(vec![Some("2".into())]);
            mixed.push(vec![Some("1a".into())]);
            mixed.push(vec![None]);
        }
        mixed.push(vec![Some("9007199254740993".into())]);
        mixed.push(vec![Some("9007199254740992".into())]);
        let asc = super::compute_sql_result_row_order(&mixed, Some(0), true, "");
        assert_eq!(asc.len(), mixed.len());
        let vals: Vec<Option<&str>> = asc.iter().map(|&i| mixed.cell(i, 0)).collect();
        let pos_992 = vals.iter().position(|v| *v == Some("9007199254740992")).unwrap();
        let pos_993 = vals.iter().position(|v| *v == Some("9007199254740993")).unwrap();
        assert!(pos_992 < pos_993);
        assert_eq!(vals.last().copied().flatten(), None);
    }

    #[test]
    fn parameter_scan_handles_array_literals_clickhouse_escapes_phones_and_comments() {
        // PostgreSQL ARRAY[:t1, :t2] and ClickHouse IN [:a, :b] must extract params,
        // while arr[:n] slices remain ignored.
        let pg_params = super::extract_sql_parameters(
            &["SELECT arr[:n] FROM t WHERE tags && ARRAY[:t1, :t2] AND status = {{ status }} AND s2 = {{status}}".into()],
            false,
        );
        assert_eq!(
            pg_params,
            vec![
                (":t1".into(), "t1".into()),
                (":t2".into(), "t2".into()),
                ("{{status}}".into(), "status".into()),
            ]
        );

        // ClickHouse backslash escaping in parameter substitution prevents quote breakout.
        let ch_bound = super::substitute_sql_parameters(
            &["SELECT * FROM t WHERE id IN [:a, :b] AND path = :p".into()],
            &[
                (":a".into(), "1".into(), false),
                (":b".into(), "+8613800138000".into(), false),
                (":p".into(), r"C:\logs\".into(), false),
            ],
            crate::adapter::DbDriver::Clickhouse,
            true,
        );
        assert_eq!(
            ch_bound[0],
            r"SELECT * FROM t WHERE id IN [1, '+8613800138000'] AND path = 'C:\\logs\\'"
        );

        // Unclosed dollar tag & MySQL `#` comment must not leak false parameters; `$1$` is not a dollar tag.
        assert!(super::extract_sql_parameters(&["SELECT $longtag$:hidden".into()], false).is_empty());
        assert!(super::extract_sql_parameters(&["# filter :commented\nSELECT 1".into()], true).is_empty());

        // Safe Mode catches MongoDB $out / $merge write pipelines and Redis SWAPDB / EVAL.
        assert!(!detect_dangerous_sql(
            &[r#"{"collection":"tmp","aggregate":[{"$out":"prod_users"}]}"#.into()],
            true
        )
        .is_empty());
        assert!(!detect_dangerous_sql(&["SWAPDB 0 1".into()], true).is_empty());

        // Markdown escaping preserves `\|` without splitting GFM columns.
        let md = super::format_markdown_table(
            &["expr".into()],
            &[vec![Some(r"a\|b".into())]],
        );
        assert!(md.contains(r"| a\\\|b |"), "unexpected markdown: {md}");
    }
}
