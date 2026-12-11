use serde_json::Value;
use std::collections::{HashMap, HashSet};
use velodeck_core::ColumnDef;

const MAX_SCAN_ROWS: usize = 64;
const MAX_CELL_BYTES: usize = 64 * 1024;
const MAX_DEPTH: usize = 4;
const MAX_PATHS_PER_COL: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum JsonPathStep {
    Key(String),
    Index(usize),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JsonFieldHint {
    pub steps: Vec<JsonPathStep>,
    /// Human-readable dot/bracket path relative to root (e.g. `"gpu"`, `"Mounts[0].key"`).
    pub display_path: String,
    pub value_type: &'static str,
}

pub fn is_json_column_type(data_type: &str) -> bool {
    data_type.to_ascii_lowercase().contains("json")
}

pub fn format_display_path(steps: &[JsonPathStep]) -> String {
    let mut out = String::new();
    for step in steps {
        match step {
            JsonPathStep::Key(k) => {
                if !out.is_empty() {
                    out.push('.');
                }
                if is_simple_json_key(k) {
                    out.push_str(k);
                } else {
                    out.push('"');
                    for ch in k.chars() {
                        if matches!(ch, '"' | '\\') {
                            out.push('\\');
                        }
                        out.push(ch);
                    }
                    out.push('"');
                }
            }
            JsonPathStep::Index(idx) => {
                out.push('[');
                out.push_str(&idx.to_string());
                out.push(']');
            }
        }
    }
    out
}

/// Formats steps into an unquoted SQL JSONPath string starting with `$` (e.g. `$.Mounts[0].key`).
pub fn format_sql_json_path(steps: &[JsonPathStep]) -> String {
    let mut out = String::from("$");
    for step in steps {
        match step {
            JsonPathStep::Key(k) => {
                out.push('.');
                if is_simple_json_key(k) {
                    out.push_str(k);
                } else {
                    out.push('"');
                    for ch in k.chars() {
                        if matches!(ch, '"' | '\\') {
                            out.push('\\');
                        }
                        out.push(ch);
                    }
                    out.push('"');
                }
            }
            JsonPathStep::Index(idx) => {
                out.push('[');
                out.push_str(&idx.to_string());
                out.push(']');
            }
        }
    }
    out
}

pub fn format_postgres_braced_path(steps: &[JsonPathStep]) -> String {
    let parts: Vec<String> = steps
        .iter()
        .map(|s| match s {
            JsonPathStep::Key(k) => {
                let needs_quotes = k.is_empty()
                    || k.chars()
                        .any(|c| c.is_whitespace() || matches!(c, ',' | '{' | '}' | '"' | '\\'));
                if needs_quotes {
                    let esc = k.replace('\\', "\\\\").replace('"', "\\\"");
                    format!("\"{esc}\"")
                } else {
                    k.clone()
                }
            }
            JsonPathStep::Index(i) => i.to_string(),
        })
        .collect();
    format!("{{{}}}", parts.join(","))
}

pub fn format_single_quoted_literal(raw: &str, backslash_escape: bool) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('\'');
    for ch in raw.chars() {
        if ch == '\'' {
            out.push_str("''");
        } else if backslash_escape && ch == '\\' {
            out.push_str("\\\\");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

fn is_simple_json_key(k: &str) -> bool {
    let mut chars = k.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn json_value_type(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn collect_value_paths(
    val: &Value,
    prefix: &mut Vec<JsonPathStep>,
    depth: usize,
    out: &mut Vec<JsonFieldHint>,
    index_by_key: &mut HashMap<Vec<JsonPathStep>, usize>,
) {
    if depth >= MAX_DEPTH || out.len() >= MAX_PATHS_PER_COL {
        return;
    }
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                if out.len() >= MAX_PATHS_PER_COL {
                    break;
                }
                prefix.push(JsonPathStep::Key(k.clone()));
                let vtype = json_value_type(v);
                if let Some(&existing_idx) = index_by_key.get(prefix) {
                    if out[existing_idx].value_type == "null" && vtype != "null" {
                        out[existing_idx].value_type = vtype;
                    }
                } else {
                    let steps = prefix.clone();
                    let display_path = format_display_path(&steps);
                    let idx = out.len();
                    index_by_key.insert(steps.clone(), idx);
                    out.push(JsonFieldHint {
                        steps,
                        display_path,
                        value_type: vtype,
                    });
                }
                collect_value_paths(v, prefix, depth + 1, out, index_by_key);
                prefix.pop();
            }
        }
        Value::Array(items) => {
            if let Some(first) = items.first() {
                if matches!(first, Value::Object(_) | Value::Array(_)) {
                    prefix.push(JsonPathStep::Index(0));
                    collect_value_paths(first, prefix, depth + 1, out, index_by_key);
                    prefix.pop();
                }
            }
        }
        _ => {}
    }
}

pub fn extract_json_fields_from_cells<'a>(
    cells: impl IntoIterator<Item = &'a str>,
) -> Vec<JsonFieldHint> {
    let mut out = Vec::new();
    let mut index_by_key = HashMap::new();
    let mut prefix = Vec::new();

    for cell in cells.into_iter().take(MAX_SCAN_ROWS) {
        if out.len() >= MAX_PATHS_PER_COL {
            break;
        }
        let trimmed = cell.trim();
        if trimmed.len() < 2
            || trimmed.len() > MAX_CELL_BYTES
            || !(trimmed.starts_with('{') || trimmed.starts_with('['))
        {
            continue;
        }
        let Ok(val) = serde_json::from_str::<Value>(trimmed) else {
            continue;
        };
        collect_value_paths(&val, &mut prefix, 0, &mut out, &mut index_by_key);
    }

    out
}

pub fn extract_json_fields_for_columns<'a, F>(
    columns: &[ColumnDef],
    row_count: usize,
    mut cell_at: F,
) -> HashMap<String, Vec<JsonFieldHint>>
where
    F: FnMut(usize, usize) -> Option<&'a str>,
{
    let sample_rows = row_count.min(MAX_SCAN_ROWS);
    let mut result = HashMap::new();
    if sample_rows == 0 || columns.is_empty() {
        return result;
    }

    for (ci, col) in columns.iter().enumerate() {
        let mut cells = Vec::new();
        for ri in 0..sample_rows {
            if let Some(s) = cell_at(ri, ci) {
                let trimmed = s.trim();
                if trimmed.len() >= 2
                    && trimmed.len() <= MAX_CELL_BYTES
                    && (trimmed.starts_with('{') || trimmed.starts_with('['))
                {
                    cells.push(trimmed);
                }
            }
        }
        if !cells.is_empty() {
            let hints = extract_json_fields_from_cells(cells);
            if !hints.is_empty() {
                result.insert(col.name.clone(), hints);
            }
        }
    }

    result
}

pub fn json_column_names(
    columns: &[ColumnDef],
    json_fields: &HashMap<String, Vec<JsonFieldHint>>,
) -> HashSet<String> {
    columns
        .iter()
        .filter(|col| is_json_column_type(&col.data_type) || json_fields.contains_key(&col.name))
        .map(|col| col.name.to_ascii_lowercase())
        .collect()
}
