use super::*;

pub fn parse_redis_row_info(
    columns: &[crate::adapter::ColumnDef],
    row: &[Option<String>],
) -> Option<(String, String, String)> {
    // RedisAdapter::query_table_page returns a single JSON `document` column:
    // {"key":"...","type":"string","ttl":-1}
    let doc_idx = columns.iter().position(|c| c.name == "document");
    if let Some(raw_doc) = doc_idx
        .or_else(|| (columns.len() == 1).then_some(0))
        .and_then(|idx| row.get(idx))
        .and_then(|v| v.as_deref())
    {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str::<serde_json::Value>(raw_doc)
        {
            if let Some(key) = map.get("key").and_then(|v| v.as_str()).map(str::to_string) {
                let key_type = map
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("string")
                    .to_string();
                let ttl = match map.get("ttl") {
                    Some(serde_json::Value::Number(n)) => n.to_string(),
                    Some(serde_json::Value::String(s)) => s.clone(),
                    _ => "-1".to_string(),
                };
                return Some((key, key_type, ttl));
            }
        }
    }
    let key_idx = columns.iter().position(|c| c.name == "key").unwrap_or(0);
    let type_idx = columns.iter().position(|c| c.name == "type").unwrap_or(1);
    let ttl_idx = columns.iter().position(|c| c.name == "ttl").unwrap_or(2);
    let key = row.get(key_idx).and_then(|v| v.clone())?;
    let key_type = row
        .get(type_idx)
        .and_then(|v| v.clone())
        .unwrap_or_else(|| "string".into());
    let ttl = row
        .get(ttl_idx)
        .and_then(|v| v.clone())
        .unwrap_or_else(|| "-1".into());
    Some((key, key_type, ttl))
}

pub fn extract_redis_row_info(
    ts: &crate::ui::state::TableTabState,
    row_idx: usize,
) -> Option<(String, String, String)> {
    let row = ts.rows.get(row_idx)?.to_owned_vec();
    parse_redis_row_info(&ts.columns, &row)
}

pub fn is_clickhouse_numeric_type(data_type: &str) -> bool {
    let mut ty = data_type.trim();
    while let Some(inner) = ty
        .strip_prefix("Nullable(")
        .or_else(|| ty.strip_prefix("LowCardinality("))
        .and_then(|s| s.strip_suffix(')'))
    {
        ty = inner.trim();
    }
    ty.starts_with("Int")
        || ty.starts_with("UInt")
        || ty.starts_with("Float")
        || ty.starts_with("Decimal")
}

pub fn is_bool_type(data_type: &str) -> bool {
    let mut ty = data_type.trim();
    while let Some(inner) = ty
        .strip_prefix("Nullable(")
        .or_else(|| ty.strip_prefix("LowCardinality("))
        .and_then(|s| s.strip_suffix(')'))
    {
        ty = inner.trim();
    }
    let lower = ty.to_ascii_lowercase();
    lower == "bool" || lower == "boolean" || lower == "tinyint(1)" || lower == "bit"
}

pub fn is_int_type(data_type: &str) -> bool {
    let ty = data_type.trim().to_ascii_lowercase();
    let base = ty
        .split('(')
        .next()
        .unwrap_or(&ty)
        .split_whitespace()
        .next()
        .unwrap_or("");
    matches!(
        base,
        "int"
            | "int2"
            | "int4"
            | "int8"
            | "int16"
            | "int32"
            | "int64"
            | "int128"
            | "uint8"
            | "uint16"
            | "uint32"
            | "uint64"
            | "integer"
            | "bigint"
            | "smallint"
            | "tinyint"
            | "mediumint"
            | "serial"
            | "bigserial"
            | "smallserial"
    ) || is_clickhouse_numeric_type(data_type) && (ty.contains("int"))
}

pub fn is_numeric_type(data_type: &str) -> bool {
    if is_int_type(data_type) || is_clickhouse_numeric_type(data_type) {
        return true;
    }
    let ty = data_type.trim().to_ascii_lowercase();
    let base = ty.split('(').next().unwrap_or(&ty).trim();
    let base = base
        .strip_suffix(" unsigned")
        .or_else(|| base.strip_suffix(" signed"))
        .unwrap_or(base)
        .trim();
    matches!(
        base,
        "float"
            | "float4"
            | "float8"
            | "double"
            | "double precision"
            | "real"
            | "numeric"
            | "decimal"
            | "money"
            | "number"
    )
}

pub fn format_redis_ttl(raw: &str) -> String {
    let Ok(secs) = raw.trim().parse::<i64>() else {
        return raw.to_string();
    };
    if secs < 0 {
        return tr("永久", "Never").to_string();
    }
    if secs < 60 {
        return format!("{secs}s");
    }
    let mins = secs / 60;
    let rem_s = secs % 60;
    if mins < 60 {
        return format!("{mins}m {rem_s}s");
    }
    let hours = mins / 60;
    let rem_m = mins % 60;
    if hours < 24 {
        return format!("{hours}h {rem_m}m");
    }
    let days = hours / 24;
    let rem_h = hours % 24;
    format!("{days}d {rem_h}h")
}

pub fn is_boolean_col_type(data_type: &str) -> bool {
    let dt = data_type.trim().to_ascii_lowercase();
    matches!(dt.as_str(), "bool" | "boolean" | "tinyint(1)" | "bit(1)")
}

pub fn next_boolean_value(current: Option<&str>, nullable: bool) -> Option<String> {
    match current.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("true" | "t" | "1" | "yes") => Some("false".to_string()),
        Some("false" | "f" | "0" | "no") => {
            if nullable {
                None
            } else {
                Some("true".to_string())
            }
        }
        _ => Some("true".to_string()),
    }
}

/// Parses tab-separated clipboard text (e.g. from Excel / Google Sheets / another grid)
/// into row vectors aligned to `col_count`. Returns empty if input doesn't look like TSV/multi-row data.
pub fn parse_tsv_clipboard_rows(raw: &str, col_count: usize) -> Vec<Vec<Option<String>>> {
    if col_count == 0 {
        return Vec::new();
    }
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = normalized
        .lines()
        .filter(|l| !l.trim().is_empty())
        .collect();
    if lines.is_empty() {
        return Vec::new();
    }
    let has_tab = lines.iter().any(|l| l.contains('\t'));
    // For multi-column tables require an explicit tab delimiter so plain multi-line text
    // pasted accidentally with Cmd+V never creates stray staged rows.
    if col_count > 1 && !has_tab {
        return Vec::new();
    }
    if !has_tab && lines.len() < 2 {
        return Vec::new();
    }
    lines
        .into_iter()
        .map(|line| {
            let mut fields: Vec<Option<String>> = line
                .split('\t')
                .take(col_count)
                .map(|cell| {
                    let trimmed = cell.trim();
                    if trimmed.eq_ignore_ascii_case("NULL") || trimmed == "\\N" {
                        None
                    } else {
                        Some(cell.to_string())
                    }
                })
                .collect();
            if fields.len() < col_count {
                fields.resize(col_count, None);
            }
            fields
        })
        .collect()
}

pub fn render_typed_cell_content(
    col_name: &str,
    data_type: &str,
    val: Option<&str>,
    null_label: &str,
    thousand_sep: bool,
    t: &VeloTheme,
) -> AnyElement {
    match val {
        None => div()
            .px(px(5.0))
            .py(px(1.0))
            .rounded(px(4.0))
            .bg(t.surface_2)
            .text_size(t.fs_xs())
            .text_color(t.text_3)
            .italic()
            .child(null_label.to_string())
            .into_any_element(),
        Some(s) if data_type == "REDIS_TYPE" => {
            let (bg, fg) = match s {
                "string" => (t.cyan_soft, t.cyan),
                "hash" => (t.purple_soft, t.purple),
                "list" => (t.amber_soft, t.amber),
                "set" => (t.green_soft, t.green),
                "zset" => (t.accent_soft, t.accent),
                _ => (t.surface_2, t.text_2),
            };
            div()
                .px(px(7.0))
                .py(px(1.0))
                .rounded(px(4.0))
                .bg(bg)
                .text_color(fg)
                .text_size(t.fs_xs())
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(s.to_string())
                .into_any_element()
        }
        Some(s) if data_type == "REDIS_TTL" => {
            let label = format_redis_ttl(s);
            let is_perm = s.trim() == "-1";
            div()
                .w_full()
                .flex()
                .justify_end()
                .text_size(t.fs_sm())
                .text_color(if is_perm { t.text_3 } else { t.amber })
                .child(label)
                .into_any_element()
        }
        Some(s) if is_bool_type(data_type) => {
            let is_true = matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "t" | "1");
            div()
                .px(px(6.0))
                .py(px(1.0))
                .rounded(px(99.0))
                .bg(if is_true { t.green_soft } else { t.surface_2 })
                .text_color(if is_true { t.green } else { t.text_3 })
                .text_size(t.fs_xs())
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(if is_true { "true" } else { "false" })
                .into_any_element()
        }
        Some(s) if is_json_type(data_type) => {
            let preview = compact_cell_preview(s, 80);
            div()
                .max_w_full()
                .min_w_0()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(4.0))
                .bg(t.purple_soft)
                .text_color(t.purple)
                .text_size(t.fs_sm())
                .truncate()
                .child(preview)
                .into_any_element()
        }
        Some(s) if col_name == "status" => {
            let (bg, fg) = match s {
                "active" | "paid" => (t.green_soft, t.green),
                "pending" | "idle" => (t.amber_soft, t.amber),
                _ => (t.red_soft, t.red),
            };
            div()
                .max_w_full()
                .min_w_0()
                .px(px(7.0))
                .py(px(1.0))
                .rounded(px(99.0))
                .bg(bg)
                .text_color(fg)
                .text_size(t.fs_sm())
                .truncate()
                .child(format!("● {}", compact_cell_preview(s, 40)))
                .into_any_element()
        }
        Some(s) => {
            let is_num = is_numeric_type(data_type);
            let display = if thousand_sep && is_int_type(data_type) {
                if let Ok(n) = s.parse::<i64>() {
                    format_thousands(n)
                } else {
                    compact_cell_preview(s, 120)
                }
            } else {
                compact_cell_preview(s, 120)
            };
            div()
                .w_full()
                .min_w_0()
                .when(is_num, |d| d.flex().justify_end())
                .truncate()
                .child(display)
                .into_any_element()
        }
    }
}

