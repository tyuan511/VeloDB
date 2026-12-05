use crate::adapter::{ColumnDef, DbDriver, StagedChange, StagedChangeKind};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_only;
use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, matches_search_query, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{
    ActiveModal, ColResizeState, ColResizeTarget, DrawerTab, FilterCondition, FilterOp,
    TableSubview, TableTabState,
};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    deferred, div, prelude::*, px, uniform_list, AnyElement, Context, Focusable,
    InteractiveElement, KeyDownEvent, MouseButton, ParentElement, Pixels, ScrollHandle, Styled,
    UniformListScrollHandle,
};
use gpui_component::input::{
    Enter, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MoveEnd, MoveHome,
    MoveLeft, MoveRight, MoveUp,
};
use gpui_component::scroll::{ScrollableElement, Scrollbar};
use gpui_component::InteractiveElementExt;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;

pub(super) const ROW_NUMBER_WIDTH: f32 = 44.0;

fn hash_visible_cols(visible_cols: &[usize]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    visible_cols.hash(&mut h);
    h.finish()
}

pub(crate) fn build_displayed_table_rows(
    rows_len: usize,
    added_rows: &HashSet<usize>,
    cancelled_added_rows: &HashSet<usize>,
    matched_rows: Option<&[usize]>,
) -> Vec<usize> {
    let mut added: Vec<usize> = added_rows
        .iter()
        .copied()
        .filter(|&ri| ri < rows_len && !cancelled_added_rows.contains(&ri))
        .collect();
    added.sort_unstable();

    let mut out = Vec::with_capacity(rows_len);
    out.extend_from_slice(&added);

    if let Some(matched) = matched_rows {
        let mut rest: Vec<usize> = matched
            .iter()
            .copied()
            .filter(|&ri| {
                ri < rows_len && !added_rows.contains(&ri) && !cancelled_added_rows.contains(&ri)
            })
            .collect();
        rest.sort_unstable();
        rest.dedup();
        out.extend(rest);
    } else {
        for ri in 0..rows_len {
            if !added_rows.contains(&ri) && !cancelled_added_rows.contains(&ri) {
                out.push(ri);
            }
        }
    }
    out
}

fn cached_grid_search_and_rows(
    ts: &TableTabState,
    visible_cols: &[usize],
) -> (Rc<Vec<(usize, usize)>>, Rc<Vec<usize>>) {
    let rows_ptr = ts.rows.cache_ptr();
    let rows_len = ts.rows.len();
    let added_len = ts.added_rows.len();
    let cancelled_len = ts.cancelled_added_rows.len();
    let cols_hash = hash_visible_cols(visible_cols);
    let mut cache = ts.render_cache.borrow_mut();
    if !cache.search_valid
        || cache.search_data_revision != ts.data_revision
        || cache.search_rows_ptr != rows_ptr
        || cache.search_rows_len != rows_len
        || cache.search_added_len != added_len
        || cache.search_cancelled_len != cancelled_len
        || cache.search_open != ts.grid_search_open
        || cache.search_query != ts.grid_search_query
        || cache.search_filter_rows != ts.grid_search_filter_rows
        || cache.hidden_cols_hash != cols_hash
    {
        let needle = ts.grid_search_query.trim();
        let matches: Vec<(usize, usize)> = if ts.grid_search_open && !needle.is_empty() {
            collect_grid_search_matches(&ts.rows, visible_cols, needle)
                .into_iter()
                .filter(|(r, _)| !ts.cancelled_added_rows.contains(r))
                .collect()
        } else {
            Vec::new()
        };
        let displayed = if ts.grid_search_open && ts.grid_search_filter_rows && !needle.is_empty() {
            let matched_rows: Vec<usize> = matches.iter().map(|(r, _)| *r).collect();
            build_displayed_table_rows(
                rows_len,
                &ts.added_rows,
                &ts.cancelled_added_rows,
                Some(&matched_rows),
            )
        } else {
            build_displayed_table_rows(rows_len, &ts.added_rows, &ts.cancelled_added_rows, None)
        };
        cache.search_data_revision = ts.data_revision;
        cache.search_rows_ptr = rows_ptr;
        cache.search_rows_len = rows_len;
        cache.search_added_len = added_len;
        cache.search_cancelled_len = cancelled_len;
        cache.search_valid = true;
        cache.search_open = ts.grid_search_open;
        cache.search_query.clone_from(&ts.grid_search_query);
        cache.search_filter_rows = ts.grid_search_filter_rows;
        cache.hidden_cols_hash = cols_hash;
        cache.search_matches = Rc::new(matches);
        cache.displayed_rows = Rc::new(displayed);
    }
    (Rc::clone(&cache.search_matches), Rc::clone(&cache.displayed_rows))
}

fn cached_table_col_summary(ts: &TableTabState) -> Option<String> {
    let col = ts.columns.get(ts.selected_col_idx)?;
    let rows_ptr = ts.rows.cache_ptr();
    let rows_len = ts.rows.len();
    let mut cache = ts.render_cache.borrow_mut();
    if cache.summary_data_revision != ts.data_revision
        || cache.summary_rows_ptr != rows_ptr
        || cache.summary_rows_len != rows_len
        || cache.summary_col_idx != Some(ts.selected_col_idx)
    {
        cache.summary_data_revision = ts.data_revision;
        cache.summary_rows_ptr = rows_ptr;
        cache.summary_rows_len = rows_len;
        cache.summary_col_idx = Some(ts.selected_col_idx);
        cache.summary_text =
            super::sql_workbench::summarize_column(&col.name, &ts.rows, ts.selected_col_idx);
    }
    cache.summary_text.clone()
}

fn build_mongo_doc_json(ts: &TableTabState, row_idx: usize, include_id: bool) -> String {
    let Some(row) = ts.rows.get(row_idx) else {
        return "{}".to_string();
    };
    let mut map = serde_json::Map::new();
    for (ci, col) in ts.columns.iter().enumerate() {
        if !include_id && col.name == "_id" {
            continue;
        }
        if let Some(val) = row.cell(ci) {
            let json_v = serde_json::from_str::<serde_json::Value>(val)
                .unwrap_or_else(|_| serde_json::Value::String(val.to_string()));
            map.insert(col.name.clone(), json_v);
        } else if include_id {
            map.insert(col.name.clone(), serde_json::Value::Null);
        }
    }
    serde_json::to_string_pretty(&map).unwrap_or_else(|_| "{}".to_string())
}

struct TableRowLayout {
    height: Pixels,
    font_size: Pixels,
    updated_columns: HashMap<usize, HashSet<String>>,
    inserted_columns: HashMap<usize, HashSet<String>>,
    search_needle: Option<GridSearchNeedle>,
    active_search_cell: Option<(usize, usize)>,
}

pub(crate) struct GridColumn {
    pub index: usize,
    pub width: Pixels,
    left: Pixels,
}

pub(crate) struct GridColumns {
    gutter: Pixels,
    columns: Vec<GridColumn>,
    pub width: Pixels,
}

#[derive(Clone, Copy)]
pub(crate) struct VisibleColumns<'a> {
    pub cells: &'a [GridColumn],
    pub leading_space: Pixels,
}

impl GridColumns {
    pub fn new(gutter: Pixels, widths: impl Iterator<Item = (usize, Pixels)>) -> Self {
        let mut left = gutter;
        let columns = widths
            .map(|(index, width)| {
                let column = GridColumn { index, left, width };
                left += width;
                column
            })
            .collect();
        Self {
            gutter,
            columns,
            width: left,
        }
    }

    fn all(&self) -> VisibleColumns<'_> {
        VisibleColumns {
            cells: &self.columns,
            leading_space: px(0.0),
        }
    }

    pub fn visible(&self, handle: &ScrollHandle, window: &gpui::Window) -> VisibleColumns<'_> {
        let bounds = handle.bounds();
        if self.width <= bounds.size.width {
            return self.all();
        }
        // A retained scroll layer can request a larger paint region than the viewport.
        let clip = window.content_mask().bounds;
        let origin = bounds.left() + handle.offset().x;
        self.visible_at(clip.left() - origin, clip.size.width)
    }

    pub(crate) fn visible_at(&self, left: Pixels, width: Pixels) -> VisibleColumns<'_> {
        // Keep one neighbor at either edge, including partially scrolled columns.
        let start = self
            .columns
            .partition_point(|c| c.left + c.width <= left)
            .saturating_sub(1);
        let end =
            (self.columns.partition_point(|c| c.left < left + width) + 1).min(self.columns.len());
        let cells = &self.columns[start..end];
        VisibleColumns {
            leading_space: cells.first().map_or(px(0.), |c| c.left - self.gutter),
            cells,
        }
    }
}

pub(super) fn grid_rows(
    id: gpui::SharedString,
    count: usize,
    render: impl Fn(std::ops::Range<usize>, &mut gpui::Window, &mut gpui::App) -> Vec<AnyElement>
        + 'static,
) -> gpui::UniformList {
    let mut rows = uniform_list(id, count, render);
    // Otherwise a purely horizontal wheel event also scrolls this vertical list.
    rows.style().restrict_scroll_to_axis = Some(true);
    rows
}

fn is_json_type(data_type: &str) -> bool {
    let dt = data_type.trim();
    dt.eq_ignore_ascii_case("json")
        || dt.eq_ignore_ascii_case("jsonb")
        || dt.eq_ignore_ascii_case("array")
}

pub(super) fn default_column_width_for(col_name: &str, data_type: &str) -> f32 {
    match data_type {
        "REDIS_KEY" => 260.0,
        "REDIS_TYPE" => 92.0,
        "REDIS_VALUE" => 360.0,
        "REDIS_TTL" => 96.0,
        "ObjectId" => 210.0,
        "Date" => 195.0,
        "Boolean" => 92.0,
        "Number" => 115.0,
        _ if is_json_type(data_type) => 230.0,
        _ if col_name == "email" => 200.0,
        _ => 155.0,
    }
}

fn default_column_width(col: &crate::adapter::ColumnDef) -> f32 {
    default_column_width_for(&col.name, &col.data_type)
}

pub(super) fn column_width(ts: &TableTabState, col: &crate::adapter::ColumnDef) -> f32 {
    ts.col_widths
        .get(&col.name)
        .copied()
        .unwrap_or_else(|| default_column_width(col))
}

fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let mut in_single = false;
    let mut in_double = false;
    let mut depth = 0usize;
    let mut chars = s[open_idx..].char_indices().peekable();
    while let Some((rel_i, c)) = chars.next() {
        if in_single {
            if c == '\'' {
                if chars.peek().map(|(_, nc)| *nc) == Some('\'') {
                    chars.next();
                } else {
                    in_single = false;
                }
            } else if c == '\\' {
                chars.next();
            }
        } else if in_double {
            if c == '"' {
                if chars.peek().map(|(_, nc)| *nc) == Some('"') {
                    chars.next();
                } else {
                    in_double = false;
                }
            } else if c == '\\' {
                chars.next();
            }
        } else {
            match c {
                '\'' => in_single = true,
                '"' => in_double = true,
                '(' => depth += 1,
                ')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Some(open_idx + rel_i);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

fn count_top_level_csv_items(inner: &str) -> usize {
    let trimmed = inner.trim();
    if trimmed.is_empty() {
        return 0;
    }
    let mut count = 1usize;
    let mut in_single = false;
    let mut in_double = false;
    let mut depth = 0usize;
    let mut chars = trimmed.chars().peekable();
    while let Some(c) = chars.next() {
        if in_single {
            if c == '\'' {
                if chars.peek() == Some(&'\'') {
                    chars.next();
                } else {
                    in_single = false;
                }
            } else if c == '\\' {
                chars.next();
            }
        } else if in_double {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                } else {
                    in_double = false;
                }
            } else if c == '\\' {
                chars.next();
            }
        } else {
            match c {
                '\'' => in_single = true,
                '"' => in_double = true,
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => count += 1,
                _ => {}
            }
        }
    }
    count
}

/// Format a SQL/NoSQL column data type into a compact label suitable for table headers and badges.
/// Verbose enum/set value lists and standard long SQL type aliases are shortened while the full
/// raw definition remains visible in hover tooltips.
pub(crate) fn compact_type_badge_label(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    // Recursively compact ClickHouse wrapper types like Nullable(Enum8(...)).
    if let Some(open) = trimmed.find('(') {
        if let Some(close) = find_matching_paren(trimmed, open) {
            let head = trimmed[..open].trim();
            let head_lower = head.to_ascii_lowercase();
            let inner = &trimmed[open + 1..close];
            let tail = trimmed[close + 1..].trim();

            if tail.is_empty()
                && matches!(
                    head_lower.as_str(),
                    "nullable" | "lowcardinality" | "array"
                )
            {
                let compacted_inner = compact_type_badge_label(inner);
                return format!("{head}({compacted_inner})");
            }

            if matches!(head_lower.as_str(), "enum" | "set" | "enum8" | "enum16") {
                let inner_trimmed = inner.trim();
                let label_head = match head_lower.as_str() {
                    "enum" => "enum",
                    "set" => "set",
                    "enum8" => "Enum8",
                    "enum16" => "Enum16",
                    _ => head,
                };
                if inner_trimmed.is_empty() {
                    return label_head.to_string();
                }
                if inner_trimmed.chars().all(|c| c.is_ascii_digit()) {
                    return format!("{label_head}({inner_trimmed})");
                }
                let n = count_top_level_csv_items(inner_trimmed);
                return if n > 0 {
                    format!("{label_head}({n})")
                } else {
                    label_head.to_string()
                };
            }
        }
    }

    let lower = trimmed.to_ascii_lowercase();
    if lower == "character varying" {
        return "varchar".to_string();
    }
    if let Some(rest) = lower.strip_prefix("character varying") {
        let rest_trimmed = rest.trim();
        if rest_trimmed.starts_with('(') {
            let orig_rest = trimmed[trimmed.len() - rest.len()..].trim();
            return format!("varchar{orig_rest}");
        }
    }
    if lower == "double precision" {
        return "double".to_string();
    }
    if let Some(prefix) = lower.strip_suffix(" without time zone") {
        let orig_prefix = trimmed[..prefix.len()].trim();
        if prefix.starts_with("timestamp") || prefix.starts_with("time") {
            return orig_prefix.to_string();
        }
    }
    if let Some(prefix) = lower.strip_suffix(" with time zone") {
        let orig_prefix = trimmed[..prefix.len()].trim();
        if let Some(rest) = prefix.strip_prefix("timestamp") {
            let orig_rest = orig_prefix[orig_prefix.len() - rest.len()..].trim();
            return format!("timestamptz{orig_rest}");
        }
        if let Some(rest) = prefix.strip_prefix("time") {
            let orig_rest = orig_prefix[orig_prefix.len() - rest.len()..].trim();
            return format!("timetz{orig_rest}");
        }
    }

    trimmed.to_string()
}

/// Compute `(min_name_w, max_badge_w)` for a table header cell so the column name always stays
/// readable and the type badge never overflows into adjacent columns. Returns `None` when the
/// column is too narrow to show a badge comfortably alongside the column name.
pub(super) fn header_badge_layout(
    col_w: f32,
    col_name: &str,
    has_icon: bool,
    has_sort_arrow: bool,
    font_size: f32,
) -> Option<(f32, f32)> {
    let scale = (font_size / 12.0).max(0.85);
    let inner_w = col_w - 20.0; // px(10.0) left + right padding
    let gap = 6.0;
    let min_badge_w = 36.0 * scale;

    if inner_w < 90.0 * scale {
        return None;
    }

    let icon_w = if has_icon { 16.0 * scale } else { 0.0 };
    let arrow_w = if has_sort_arrow { 14.0 * scale } else { 0.0 };
    let name_units: f32 = col_name
        .chars()
        .map(|c| if c.is_ascii() { 1.0 } else { 1.7 })
        .sum();
    let est_name_w = icon_w + arrow_w + name_units * 7.2 * scale + 4.0;

    let name_floor = (inner_w * 0.52).clamp(48.0 * scale, 110.0 * scale);
    let min_name_w = est_name_w.min(name_floor).max((32.0 * scale) + icon_w);

    let max_badge_w = (inner_w - min_name_w - gap).min(140.0 * scale);
    if max_badge_w < min_badge_w {
        return None;
    }
    Some((min_name_w, max_badge_w))
}

pub(crate) fn compact_cell_preview(s: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(max_chars.min(s.len()) + 3);
    let mut count = 0usize;
    let mut prev_space = false;
    let mut truncated = false;

    for ch in s.trim().chars() {
        if ch.is_whitespace() {
            if !prev_space {
                if count >= max_chars {
                    truncated = true;
                    break;
                }
                out.push(' ');
                count += 1;
                prev_space = true;
            }
        } else {
            if count >= max_chars {
                truncated = true;
                break;
            }
            out.push(ch);
            count += 1;
            prev_space = false;
        }
    }

    if truncated {
        while out.ends_with(' ') {
            out.pop();
        }
        out.push('…');
    }
    out
}

pub(super) fn reveal_grid_cell(
    vertical: &UniformListScrollHandle,
    horizontal: &ScrollHandle,
    row: usize,
    left: f32,
    width: f32,
) {
    vertical.scroll_to_item(row, gpui::ScrollStrategy::Nearest);
    let viewport = f32::from(horizontal.bounds().size.width);
    if viewport <= 0.0 {
        return;
    }
    let offset = horizontal.offset();
    let visible_left = -f32::from(offset.x);
    let target = visible_left.clamp((left + width - viewport).min(left), left);
    if target != visible_left {
        horizontal.set_offset(gpui::point(px(-target.max(0.0)), offset.y));
    }
}

// Keep header and rows in one horizontal viewport. Only the list owns vertical scrolling.
pub(super) fn grid_viewport(
    tab_id: &str,
    width: Pixels,
    header_height: Pixels,
    header: gpui::Div,
    body: impl IntoElement,
    vertical: &UniformListScrollHandle,
    horizontal: &ScrollHandle,
) -> AnyElement {
    div()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .relative()
        .overflow_hidden()
        .child(
            div()
                .id(gpui::SharedString::from(format!("grid-scroll-{tab_id}")))
                .size_full()
                .overflow_x_scroll()
                .lock_scroll_axis()
                .track_scroll(horizontal)
                .child(
                    div()
                        .w(width)
                        .min_w_full()
                        .h_full()
                        .flex()
                        .flex_col()
                        .child(header)
                        .child(body),
                ),
        )
        .child(
            div().absolute().inset_0().top(header_height).child(
                Scrollbar::vertical(vertical)
                    .id(gpui::SharedString::from(format!("grid-vbar-{tab_id}")))
                    .viewport_from_layout(),
            ),
        )
        .child(
            div().absolute().inset_0().child(
                Scrollbar::horizontal(horizontal)
                    .id(gpui::SharedString::from(format!("grid-hbar-{tab_id}")))
                    .viewport_from_layout(),
            ),
        )
        .into_any_element()
}

fn parse_redis_row_info(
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

fn extract_redis_row_info(
    ts: &crate::ui::state::TableTabState,
    row_idx: usize,
) -> Option<(String, String, String)> {
    let row = ts.rows.get(row_idx)?.to_owned_vec();
    parse_redis_row_info(&ts.columns, &row)
}

fn is_clickhouse_numeric_type(data_type: &str) -> bool {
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

fn is_bool_type(data_type: &str) -> bool {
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

fn is_int_type(data_type: &str) -> bool {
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

fn is_numeric_type(data_type: &str) -> bool {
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

fn format_redis_ttl(raw: &str) -> String {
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

pub(crate) fn is_boolean_col_type(data_type: &str) -> bool {
    let dt = data_type.trim().to_ascii_lowercase();
    matches!(dt.as_str(), "bool" | "boolean" | "tinyint(1)" | "bit(1)")
}

pub(crate) fn next_boolean_value(current: Option<&str>, nullable: bool) -> Option<String> {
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
pub(crate) fn parse_tsv_clipboard_rows(raw: &str, col_count: usize) -> Vec<Vec<Option<String>>> {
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

pub(super) fn render_typed_cell_content(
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

impl VeloDbApp {
    fn apply_cell_quick_filter(
        &mut self,
        row_idx: usize,
        col_idx: usize,
        negate: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let driver = self.active_driver();
        let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) else {
            return;
        };
        let Some(col) = ts.columns.get(col_idx) else {
            return;
        };
        let Some(cell) = ts.rows.cell_opt(row_idx, col_idx) else {
            return;
        };
        let col_q = driver.quote_ident(&col.name);
        let cond = match cell {
            None => {
                if negate {
                    format!("{col_q} IS NOT NULL")
                } else {
                    format!("{col_q} IS NULL")
                }
            }
            Some(raw) => {
                let op = if negate { "!=" } else { "=" };
                let literal = if driver == crate::adapter::DbDriver::Clickhouse
                    && is_clickhouse_numeric_type(&col.data_type)
                    && raw.trim().parse::<f64>().is_ok_and(f64::is_finite)
                {
                    raw.trim().to_string()
                } else {
                    driver.sql_literal(&Some(raw.to_string()))
                };
                format!("{col_q} {op} {literal}")
            }
        };
        let prev = ts.where_clause.trim();
        let next_where = if prev.is_empty() {
            cond
        } else {
            format!("({prev}) AND {cond}")
        };
        ts.where_clause = next_where.clone();
        ts.applied_where_clause = next_where.clone();
        ts.page = 0;
        self.where_input
            .update(cx, |s, cx| s.set_value(next_where, window, cx));
        self.query_active_table(cx);
    }
    pub(super) fn grid_header(
        &self,
        height: Pixels,
        theme: &VeloTheme,
        columns: &Rc<GridColumns>,
        horizontal: &ScrollHandle,
        cx: &Context<Self>,
        render: fn(&Self, VisibleColumns<'_>, &VeloTheme, &Context<Self>) -> gpui::Div,
    ) -> gpui::Div {
        let header = div()
            .h(height + px(1.0))
            .flex_shrink_0()
            .bg(theme.titlebar_bg)
            .border_b_1()
            .border_color(theme.border_strong);
        if columns.width <= horizontal.bounds().size.width {
            return header.child(render(self, columns.all(), theme, cx).size_full());
        }
        // A wide header needs this frame's clamped offset and paint region. Both
        // are available after the horizontal viewport enters prepaint.
        let columns = Rc::clone(columns);
        let horizontal = horizontal.clone();
        let theme = *theme;
        let row = cx.processor(move |this, (), window, cx| {
            render(this, columns.visible(&horizontal, window), &theme, cx)
        });
        header.child(
            gpui::canvas(
                move |bounds, window, cx| {
                    let mut row = row((), window, cx).size_full().into_any_element();
                    row.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                    row
                },
                |_, mut row, window, cx| row.paint(window, cx),
            )
            .size_full(),
        )
    }

    pub fn render_table_view(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div().into_any_element();
        };
        let driver = self.active_driver();
        let is_redis = matches!(
            driver,
            crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
        );
        if is_redis {
            return self.render_redis_workspace(ts, t, cx);
        }
        let is_mongo = driver == crate::adapter::DbDriver::Mongodb;
        let is_data = ts.subview == TableSubview::Data;

        let subtoolbar = div()
            .px(px(12.0))
            .py(px(7.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .flex()
            .items_center()
            .gap(px(8.0))
            .when(!is_redis, |d| {
                d.child(
                    div()
                        .flex()
                        .p(px(2.0))
                        .rounded(px(6.0))
                        .bg(t.surface_2)
                        .border_1()
                        .border_color(t.border)
                        .child(
                            div()
                                .id("subview-data")
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(px(4.0))
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .cursor_pointer()
                                .bg(if is_data {
                                    t.panel_bg
                                } else {
                                    gpui::transparent_black()
                                })
                                .text_color(if is_data { t.text_1 } else { t.text_2 })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.select_table_subview(TableSubview::Data, window, cx);
                                }))
                                .child(if is_mongo {
                                    tr("表格", "Table")
                                } else {
                                    tr("数据", "Data")
                                }),
                        )
                        .child(
                            div()
                                .id("subview-structure")
                                .px(px(10.0))
                                .py(px(4.0))
                                .rounded(px(4.0))
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .cursor_pointer()
                                .bg(if !is_data {
                                    t.panel_bg
                                } else {
                                    gpui::transparent_black()
                                })
                                .text_color(if !is_data { t.text_1 } else { t.text_2 })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.select_table_subview(TableSubview::Structure, window, cx);
                                }))
                                .child(if is_mongo {
                                    tr("文档", "Docs")
                                } else {
                                    tr("表结构", "Structure")
                                }),
                        ),
                )
            })
            .when(is_data || is_mongo, |d| {
                let has_where = !ts.where_clause.is_empty() || !ts.applied_where_clause.is_empty();
                let filter_changed = ts.where_clause != ts.applied_where_clause;
                let refresh_tip_theme = *t;
                d.child(
                    div()
                        .flex_1()
                        .h(t.control_h())
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .bg(t.panel_bg)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(if is_redis { t.red } else { t.purple })
                                .child(if is_redis {
                                    "MATCH"
                                } else if driver.uses_json() {
                                    "FILTER"
                                } else {
                                    "WHERE"
                                }),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .flex()
                                .items_center()
                                .capture_key_down(cx.listener(
                                    |this, ev: &KeyDownEvent, window, cx| {
                                        if ev.keystroke.modifiers.control
                                            && !ev.keystroke.modifiers.platform
                                            && !ev.keystroke.modifiers.alt
                                            && ev.keystroke.key == "space"
                                        {
                                            this.refresh_where_autocomplete(true, cx);
                                            window.prevent_default();
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                                    if this.where_autocomplete.open {
                                        this.where_autocomplete.move_selection(1);
                                        cx.notify();
                                        cx.stop_propagation();
                                    } else {
                                        this.refresh_where_autocomplete(true, cx);
                                        if this.where_autocomplete.open {
                                            cx.stop_propagation();
                                        }
                                    }
                                }))
                                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                                    if this.where_autocomplete.open {
                                        this.where_autocomplete.move_selection(-1);
                                        cx.notify();
                                        cx.stop_propagation();
                                    }
                                }))
                                .capture_action(cx.listener(
                                    |this, _: &IndentInline, window, cx| {
                                        if this.where_autocomplete.open {
                                            let idx = this.where_autocomplete.selected_idx;
                                            this.accept_where_completion(idx, window, cx);
                                            window.prevent_default();
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                                .capture_action(cx.listener(
                                    |this, action: &Enter, window, cx| {
                                        if this.where_autocomplete.open && !action.secondary {
                                            let idx = this.where_autocomplete.selected_idx;
                                            this.accept_where_completion(idx, window, cx);
                                            cx.stop_propagation();
                                        } else if this.where_autocomplete.open {
                                            this.close_where_autocomplete(cx);
                                        }
                                    },
                                ))
                                .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                                    if this.where_autocomplete.open {
                                        this.close_where_autocomplete(cx);
                                        cx.stop_propagation();
                                    }
                                }))
                                .capture_action(cx.listener(|this, _: &MoveLeft, _, cx| {
                                    this.close_where_autocomplete(cx);
                                }))
                                .capture_action(cx.listener(|this, _: &MoveRight, _, cx| {
                                    this.close_where_autocomplete(cx);
                                }))
                                .capture_action(cx.listener(|this, _: &MoveHome, _, cx| {
                                    this.close_where_autocomplete(cx);
                                }))
                                .capture_action(cx.listener(|this, _: &MoveEnd, _, cx| {
                                    this.close_where_autocomplete(cx);
                                }))
                                .child(
                                    Input::new(&self.where_input)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h_full()
                                        .text_size(t.fs_md()),
                                )
                                .children(self.render_where_autocomplete_popup(t, cx)),
                        )
                        .when(has_where, |bar| {
                            bar.child(
                                div()
                                    .id("clear-where-btn")
                                    .w(px(18.0))
                                    .h(px(18.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.where_input
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        this.apply_table_filter(String::new(), cx);
                                    }))
                                    .child(hgi("cancel", 10.0, t.text_3)),
                            )
                        })
                        .child(
                            div()
                                .id("apply-where-btn")
                                .h(px(22.0))
                                .px(px(8.0))
                                .rounded(px(5.0))
                                .bg(if filter_changed { t.accent_soft } else { t.surface_2 })
                                .border_1()
                                .border_color(if filter_changed { t.accent } else { t.border })
                                .text_size(t.fs_sm())
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_3))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let val = this.where_input.read(cx).value().to_string();
                                    this.apply_table_filter(val, cx);
                                }))
                                .child(if filter_changed {
                                    tr("应用筛选", "Apply")
                                } else {
                                    tr("筛选", "Filter")
                                }),
                        ),
                )
                .when(!driver.uses_json(), |d| {
                    let fb_open = ts.filter_builder_open;
                    let active_conds = ts.filter_conditions.iter().filter(|c| c.enabled).count();
                    d.child(
                        div()
                            .id("filter-builder-toggle-btn")
                            .h(t.control_h())
                            .px(px(9.0))
                            .rounded(px(6.0))
                            .bg(if fb_open || active_conds > 0 {
                                t.accent_soft
                            } else {
                                t.surface_2
                            })
                            .border_1()
                            .border_color(if fb_open || active_conds > 0 {
                                t.accent
                            } else {
                                t.border
                            })
                            .text_color(if fb_open || active_conds > 0 {
                                t.accent
                            } else {
                                t.text_1
                            })
                            .text_size(t.fs_sm())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.border_strong))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_filter_builder(window, cx);
                            }))
                            .child(hgi(
                                "sliders",
                                12.0,
                                if fb_open || active_conds > 0 {
                                    t.accent
                                } else {
                                    t.text_2
                                },
                            ))
                            .child(if active_conds > 0 {
                                tf!("条件 ({active_conds})", "Rules ({active_conds})")
                            } else {
                                tr("条件", "Rules").to_string()
                            }),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("refresh-table-btn")
                                .h(t.control_h())
                                .w(t.control_h())
                                .rounded(px(6.0))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_3).border_color(t.border_strong))
                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                .tooltip(move |window, cx| {
                                    build_sidebar_tooltip(
                                        tr("刷新当前表 (⌘R)", "Refresh Table (⌘R)").to_string(),
                                        refresh_tip_theme,
                                        window,
                                        cx,
                                    )
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.commit_inline_cell_edit(window, cx);
                                    this.reload_active_table(cx);
                                }))
                                .child(hgi("refresh", 13.0, t.text_2)),
                        )
                        .when(is_data, |d| {
                            let search_active = ts.grid_search_open || !ts.grid_search_query.is_empty();
                            let tip_theme = *t;
                            d.child(
                                div()
                                    .id("grid-search-toggle-btn")
                                    .h(t.control_h())
                                    .w(t.control_h())
                                    .rounded(px(6.0))
                                    .bg(if search_active { t.accent_soft } else { t.surface_2 })
                                    .border_1()
                                    .border_color(if search_active { t.accent } else { t.border })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.border_strong))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr(
                                                "在当前结果中查找 (⌘F)",
                                                "Find in Current Page (⌘F)",
                                            )
                                            .to_string(),
                                            tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let is_open = this
                                            .active_tab()
                                            .and_then(|t| t.table_state.as_ref())
                                            .is_some_and(|ts| ts.grid_search_open);
                                        if is_open {
                                            this.close_grid_search(window, cx);
                                        } else {
                                            this.open_grid_search(window, cx);
                                        }
                                    }))
                                    .child(hgi(
                                        "search",
                                        13.0,
                                        if search_active { t.accent } else { t.text_2 },
                                    )),
                            )
                        })
                        .child(self.toolbar_btn(
                            "cols-picker-btn",
                            tr("列显示", "Columns"),
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.columns_search_input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                this.columns_search_input
                                    .focus_handle(cx)
                                    .focus(window, cx);
                                this.data.active_modal = ActiveModal::ColumnsPicker;
                                cx.notify();
                            }),
                        ))
                        .when(self.is_grid_writable(), |d| d
                            .child(div().w(px(1.0)).h(px(14.0)).bg(t.border_strong).mx(px(2.0)))
                            .child(self.toolbar_btn(
                            "add-row-btn",
                            tr("+ 新增行", "+ Row"),
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.add_new_table_row(window, cx);
                            }),
                        ))
                        .child(
                            div()
                                .id("del-row-btn")
                                .h(t.control_h())
                                .px(px(10.0))
                                .rounded(px(6.0))
                                .bg(t.red_soft)
                                .border_1()
                                .border_color(with_alpha(t.red, 0.3))
                                .text_color(t.red)
                                .text_size(t.fs_md())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let staged_snapshot = this.data.staged_changes.clone();
                                    let tab_id = this.data.active_tab_id.clone();
                                    let Some(tab) = this.active_tab_mut() else {
                                        return;
                                    };
                                    let Some(ts) = tab.table_state.as_mut() else {
                                        return;
                                    };
                                    let targets: Vec<usize> = if !ts.checked_rows.is_empty() {
                                        ts.checked_rows.iter().copied().collect()
                                    } else {
                                        vec![ts.selected_row]
                                    };
                                    let schema = ts.schema.clone();
                                    let table = ts.table.clone();
                                    let has_non_added =
                                        targets.iter().any(|i| !ts.added_rows.contains(i));
                                    if has_non_added && !ts.columns.iter().any(|c| c.is_pk) {
                                        this.show_toast(
                                            tr(
                                                "当前表没有主键，暂不支持网格删除（请使用 SQL 删除）",
                                                "Table has no primary key; grid delete is unavailable (use SQL)",
                                            ),
                                            cx,
                                        );
                                        return;
                                    }
                                    let mut new_changes = Vec::new();
                                    let mut cancelled_inserts = std::collections::HashSet::new();
                                    let mut deleted_count = 0usize;
                                    let mut missing_pk = false;
                                    for i in targets {
                                        if i < ts.rows.len()
                                            && !ts.deleted_rows.contains(&i)
                                            && !ts.cancelled_added_rows.contains(&i)
                                        {
                                            if ts.added_rows.remove(&i) {
                                                cancelled_inserts.insert(i);
                                                ts.cancelled_added_rows.insert(i);
                                                ts.data_revision = ts.data_revision.wrapping_add(1);
                                                if ts.editing_cell.is_some_and(|(r, _)| r == i) {
                                                    ts.editing_cell = None;
                                                }
                                                continue;
                                            }
                                            let row_vec = ts
                                                .rows
                                                .get(i)
                                                .map(|r| r.to_owned_vec())
                                                .unwrap_or_default();
                                            if let Some((pk_col, pk_val, extra_pk)) =
                                                StagedChange::extract_row_pks(
                                                    &ts.columns,
                                                    &row_vec,
                                                    &tab_id,
                                                    &schema,
                                                    &table,
                                                    i,
                                                    &staged_snapshot,
                                                )
                                            {
                                                ts.deleted_rows.insert(i);
                                                new_changes.push(StagedChange {
                                                    tab_id: tab_id.clone(),
                                                    schema: schema.clone(),
                                                    table: table.clone(),
                                                    row_idx: i,
                                                    pk_col,
                                                    pk_val,
                                                    extra_pk,
                                                    kind: StagedChangeKind::Delete,
                                                });
                                                deleted_count += 1;
                                            } else {
                                                missing_pk = true;
                                            }
                                        }
                                    }
                                    ts.checked_rows.clear();
                                    if !cancelled_inserts.is_empty() {
                                        if cancelled_inserts.contains(&ts.selected_row) {
                                            if let Some(&first_vis) =
                                                compute_displayed_table_rows(ts).first()
                                            {
                                                ts.selected_row = first_vis;
                                            }
                                        }
                                        this.data.staged_changes.retain(|c| {
                                            !(c.tab_id == tab_id
                                                && c.schema == schema
                                                && c.table == table
                                                && cancelled_inserts.contains(&c.row_idx)
                                                && matches!(c.kind, StagedChangeKind::Insert { .. }))
                                        });
                                    }
                                    this.data.staged_changes.extend(new_changes);
                                    if deleted_count > 0 && !cancelled_inserts.is_empty() {
                                        let cancelled = cancelled_inserts.len();
                                        this.show_toast(
                                            tf!(
                                                "已取消 {cancelled} 条新增行，并标记删除 {deleted_count} 行",
                                                "Cancelled {cancelled} new rows and marked {deleted_count} for deletion"
                                            ),
                                            cx,
                                        );
                                    } else if !cancelled_inserts.is_empty() {
                                        let cancelled = cancelled_inserts.len();
                                        this.show_toast(
                                            tf!(
                                                "已取消 {cancelled} 条新增行",
                                                "Cancelled {cancelled} new rows"
                                            ),
                                            cx,
                                        );
                                    } else if deleted_count > 0 {
                                        this.show_toast(
                                            tf!(
                                                "已标记删除 {deleted_count} 行",
                                                "Marked {deleted_count} rows for deletion"
                                            ),
                                            cx,
                                        );
                                    } else if missing_pk {
                                        this.show_toast(
                                            tr(
                                                "当前表没有主键，暂不支持网格删除（请使用 SQL 删除）",
                                                "Table has no primary key; grid delete is unavailable (use SQL)",
                                            ),
                                            cx,
                                        );
                                    }
                                }))
                                .child(tr("删除", "Delete")),
                        ))
                        .when(
                            matches!(
                                self.active_driver(),
                                crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
                            ) && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only),
                            |d| {
                                d.child(div().w(px(1.0)).h(px(14.0)).bg(t.border_strong).mx(px(2.0)))
                                .child(self.toolbar_btn(
                                    "redis-new-key-btn",
                                    tr("+ 新增键", "+ Key"),
                                    t,
                                    cx.listener(|this, _, window, cx| {
                                        this.open_redis_new_key_modal(window, cx);
                                    }),
                                ))
                                .child(self.toolbar_btn(
                                    "redis-edit-key-btn",
                                    tr("编辑键", "Edit Key"),
                                    t,
                                    cx.listener(|this, _, window, cx| {
                                        let info = this
                                            .active_tab()
                                            .and_then(|t| t.table_state.as_ref())
                                            .and_then(|ts| extract_redis_row_info(ts, ts.selected_row));
                                        if let Some((key, ty, ttl)) = info {
                                            this.open_redis_edit_key_modal(key, ty, ttl, window, cx);
                                        } else {
                                            this.show_toast(
                                                tr("请先选中一个键", "Select a key first"),
                                                cx,
                                            );
                                        }
                                    }),
                                ))
                                .child(self.toolbar_btn(
                                    "redis-del-key-btn",
                                    tr("删除键", "Delete Key"),
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        let key = this
                                            .active_tab()
                                            .and_then(|t| t.table_state.as_ref())
                                            .and_then(|ts| extract_redis_row_info(ts, ts.selected_row))
                                            .map(|(k, _, _)| k);
                                        if let Some(k) = key {
                                            this.delete_redis_key(k, cx);
                                        } else {
                                            this.show_toast(
                                                tr("请先选中一个键", "Select a key first"),
                                                cx,
                                            );
                                        }
                                    }),
                                ))
                            },
                        )
                        .when(
                            is_mongo
                                && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only),
                            |d| {
                                let coll = ts.table.clone();
                                d.child(div().w(px(1.0)).h(px(14.0)).bg(t.border_strong).mx(px(2.0)))
                                    .child(self.toolbar_btn(
                                        "mongo-new-doc-btn",
                                        tr("+ 新增文档", "+ Doc"),
                                        t,
                                        cx.listener(move |this, _, window, cx| {
                                            this.open_mongo_new_doc_modal(coll.clone(), window, cx);
                                        }),
                                    ))
                            },
                        )
                        .when(!is_redis && !is_mongo, |d| {
                            d.child(div().w(px(1.0)).h(px(14.0)).bg(t.border_strong).mx(px(2.0)))
                                .child(self.toolbar_btn(
                                    "import-btn",
                                    tr("导入", "Import"),
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        this.open_import_modal(cx);
                                    }),
                                ))
                        })
                        .child(self.toolbar_btn(
                            "export-btn",
                            tr("导出", "Export"),
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.open_export_modal(
                                    crate::ui::state::ExportTarget::Table,
                                    cx,
                                );
                            }),
                        )),
                )
            });

        let body = if !is_data {
            if is_mongo {
                self.render_mongo_doc_cards(t, cx)
            } else {
                self.render_structure_view(t, cx)
            }
        } else {
            self.render_data_grid(t, cx)
        };

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .child(subtoolbar)
            .when(is_data && !driver.uses_json() && ts.filter_builder_open, |d| {
                d.child(self.render_filter_builder(ts, t, cx))
            })
            .when(is_data && ts.grid_search_open, |d| {
                d.child(self.render_grid_search_bar(ts, t, cx))
            })
            .when(ts.is_loading(), |d| {
                d.child(div().w_full().h(px(2.0)).bg(t.accent_soft).child(div().w(px(140.0)).h_full().bg(t.accent)))
            })
            .when_some(ts.load_error(), |d, error| {
                d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px(px(12.0))
                        .py(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .bg(t.red_soft)
                        .text_size(t.fs_md())
                        .text_color(t.red)
                        .child(div().flex_1().min_w_0().child(error.clone()))
                        .child(self.toolbar_btn(
                            "retry-table-page",
                            tr("重试", "Retry"),
                            t,
                            cx.listener(|this, _, _, cx| this.reload_active_table(cx)),
                        )),
                )
            })
            .child(body)
            .into_any_element()
    }

    pub(super) fn open_grid_search(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let cur_q = if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.grid_search_open = true;
            ts.grid_search_query.clone()
        } else {
            return;
        };
        self.grid_search_input
            .update(cx, |s, cx| s.set_value(cur_q, window, cx));
        self.grid_search_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn close_grid_search(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.grid_search_open = false;
            ts.grid_search_query.clear();
            ts.grid_search_filter_rows = false;
            ts.grid_search_match_idx = 0;
        }
        self.grid_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(super) fn jump_grid_search_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) else {
            return;
        };
        let visible_cols: Vec<usize> = ts
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
            .map(|(i, _)| i)
            .collect();
        let matches = collect_grid_search_matches(&ts.rows, &visible_cols, &ts.grid_search_query);
        if matches.is_empty() {
            return;
        }
        let len = matches.len();
        let next_idx = if forward {
            (ts.grid_search_match_idx + 1) % len
        } else {
            (ts.grid_search_match_idx + len - 1) % len
        };
        ts.grid_search_match_idx = next_idx;
        let (target_row, target_col) = matches[next_idx];
        ts.selected_row = target_row;
        ts.selected_col_idx = target_col;
        let vis_row = if ts.grid_search_filter_rows {
            let displayed = compute_displayed_table_rows(ts);
            displayed
                .iter()
                .position(|&r| r == target_row)
                .unwrap_or(0)
        } else {
            target_row
        };
        let col_pos = visible_cols.iter().position(|&c| c == target_col).unwrap_or(0);
        let left = visible_cols[..col_pos]
            .iter()
            .fold(ROW_NUMBER_WIDTH, |x, &i| x + column_width(ts, &ts.columns[i]));
        reveal_grid_cell(
            &ts.vertical_scroll,
            &ts.horizontal_scroll,
            vis_row,
            left,
            column_width(ts, &ts.columns[target_col]),
        );
        cx.notify();
    }

    pub(super) fn commit_page_jump(
        &mut self,
        raw: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let parsed = raw.trim().parse::<usize>().ok().filter(|&n| n >= 1);
        let mut toast_msg: Option<String> = None;
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.page_jump_open = false;
            match parsed {
                None => {
                    if !raw.trim().is_empty() {
                        toast_msg =
                            Some(tr("请输入有效页码（≥ 1）", "Enter a valid page number (≥ 1)").to_string());
                    }
                }
                Some(page_num) => {
                    let target_page = page_num - 1;
                    let valid_offset = target_page
                        .checked_mul(ts.limit)
                        .is_some_and(|off| off <= i64::MAX as usize);
                    if !valid_offset {
                        toast_msg = Some(
                            tr("页码超出有效范围", "Page number out of range").to_string(),
                        );
                    } else if !ts.has_next_page && target_page > ts.page {
                        let cur_page = ts.page + 1;
                        toast_msg = Some(tf!(
                            "当前已是末页（第 {cur_page} 页）",
                            "Already on the last page (Page {cur_page})"
                        ));
                    } else if target_page != ts.page {
                        ts.page = target_page;
                        ts.vertical_scroll
                            .scroll_to_item(0, gpui::ScrollStrategy::Top);
                        self.focus_handle.focus(window, cx);
                        self.query_active_table(cx);
                        return;
                    }
                }
            }
        }
        self.focus_handle.focus(window, cx);
        if let Some(msg) = toast_msg {
            self.show_toast(msg, cx);
        } else {
            cx.notify();
        }
    }

    fn render_grid_search_bar(
        &self,
        ts: &TableTabState,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let visible_cols: Vec<usize> = ts
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
            .map(|(i, _)| i)
            .collect();
        let needle = ts.grid_search_query.trim();
        let (matches, _) = cached_grid_search_and_rows(ts, &visible_cols);
        let match_count = matches.len();
        let matched_row_count = {
            let mut rows_set: Vec<usize> = matches.iter().map(|(r, _)| *r).collect();
            rows_set.dedup();
            rows_set.len()
        };
        let status_label = if needle.is_empty() {
            tr("输入关键词高亮当前页", "Type to highlight matches on this page").to_string()
        } else if match_count == 0 {
            tr("无匹配单元格", "No matching cells").to_string()
        } else {
            let cur = (ts.grid_search_match_idx % match_count) + 1;
            tf!(
                "{cur}/{match_count} · {matched_row_count} 行",
                "{cur}/{match_count} · {matched_row_count} rows"
            )
        };
        let filter_on = ts.grid_search_filter_rows;

        div()
            .px(px(12.0))
            .py(px(6.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(260.0))
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(t.accent)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(hgi("search", 12.0, t.accent))
                    .child(
                        div().flex_1().min_w_0().h_full().flex().items_center().child(
                            Input::new(&self.grid_search_input)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h_full()
                                .text_size(t.fs_sm()),
                        ),
                    ),
            )
            .child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(if !needle.is_empty() && match_count == 0 {
                        t.red
                    } else {
                        t.text_2
                    })
                    .child(status_label),
            )
            .child(
                div()
                    .id("grid-search-prev")
                    .h(px(24.0))
                    .px(px(7.0))
                    .rounded(px(5.0))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_sm())
                    .text_color(t.text_1)
                    .flex()
                    .items_center()
                    .opacity(if match_count > 0 { 1.0 } else { 0.45 })
                    .when(match_count > 0, |d| {
                        d.cursor_pointer().hover(|s| s.bg(t.surface_3))
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.jump_grid_search_match(false, cx)))
                    .child("‹"),
            )
            .child(
                div()
                    .id("grid-search-next")
                    .h(px(24.0))
                    .px(px(7.0))
                    .rounded(px(5.0))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_sm())
                    .text_color(t.text_1)
                    .flex()
                    .items_center()
                    .opacity(if match_count > 0 { 1.0 } else { 0.45 })
                    .when(match_count > 0, |d| {
                        d.cursor_pointer().hover(|s| s.bg(t.surface_3))
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.jump_grid_search_match(true, cx)))
                    .child("›"),
            )
            .child(
                div()
                    .id("grid-search-filter-toggle")
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .bg(if filter_on { t.accent_soft } else { t.surface_2 })
                    .border_1()
                    .border_color(if filter_on { t.accent } else { t.border })
                    .text_size(t.fs_xs())
                    .text_color(if filter_on { t.accent } else { t.text_2 })
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.border_strong))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                        {
                            ts.grid_search_filter_rows = !ts.grid_search_filter_rows;
                            ts.vertical_scroll
                                .scroll_to_item(0, gpui::ScrollStrategy::Top);
                        }
                        cx.notify();
                    }))
                    .child(tr("仅看匹配行", "Matched rows only")),
            )
            .child(div().flex_1())
            .child(
                div()
                    .id("grid-search-close")
                    .w(px(22.0))
                    .h(px(22.0))
                    .rounded(px(5.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_grid_search(window, cx);
                    }))
                    .child(hgi("cancel", 11.0, t.text_2)),
            )
            .into_any_element()
    }

    fn add_filter_condition_for_column(
        &mut self,
        col_name: String,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let val_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入匹配值…", "Enter value…"))
        });
        cx.subscribe_in(&val_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.apply_filter_builder(window, cx);
            }
        })
        .detach();
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.filter_builder_open = true;
            ts.filter_dropdown = None;
            ts.filter_conditions.push(FilterCondition {
                column: col_name,
                op: FilterOp::Eq,
                value_input: val_input.clone(),
                enabled: true,
            });
        }
        val_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn toggle_filter_builder(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let (empty_cols, should_add_first) = {
            let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) else {
                return;
            };
            if !ts.filter_builder_open && ts.columns.is_empty() {
                (true, false)
            } else {
                ts.filter_builder_open = !ts.filter_builder_open;
                ts.filter_dropdown = None;
                (false, ts.filter_builder_open && ts.filter_conditions.is_empty())
            }
        };
        if empty_cols {
            self.show_toast(
                tr(
                    "表结构尚未加载完成，请稍后再试",
                    "Table schema is still loading, please try again",
                ),
                cx,
            );
            return;
        }
        if should_add_first {
            self.add_filter_condition(window, cx);
        } else {
            cx.notify();
        }
    }

    fn add_filter_condition(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let default_col = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .and_then(|ts| ts.columns.first().map(|c| c.name.clone()))
            .unwrap_or_default();
        let value_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入匹配值…", "Enter value…"))
        });
        cx.subscribe_in(&value_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.apply_filter_builder(window, cx);
            }
        })
        .detach();
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.filter_conditions.push(FilterCondition {
                column: default_col,
                op: FilterOp::Eq,
                value_input: value_input.clone(),
                enabled: true,
            });
        }
        value_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn apply_filter_builder(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let driver = self.active_driver();
        let sql_where = {
            let Some(ts) = self.active_tab().and_then(|t| t.table_state.as_ref()) else {
                return;
            };
            let specs: Vec<(String, FilterOp, String)> = ts
                .filter_conditions
                .iter()
                .filter(|c| c.enabled && !c.column.is_empty())
                .map(|c| (c.column.clone(), c.op, c.value_input.read(cx).value().to_string()))
                .collect();
            build_filter_builder_where(driver, &ts.columns, &specs, ts.filter_match_all)
        };
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.filter_dropdown = None;
        }
        self.where_input
            .update(cx, |s, cx| s.set_value(sql_where.clone(), window, cx));
        self.apply_table_filter(sql_where, cx);
    }

    fn render_filter_builder(
        &self,
        ts: &TableTabState,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let col_search = self.columns_search_input.read(cx).value();
        let all_cols = ts.columns.clone();
        let cond_count = ts.filter_conditions.len();
        let match_all = ts.filter_match_all;

        div()
            .px(px(12.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(ts.filter_conditions.iter().enumerate().map(|(idx, cond)| {
                let col_open = ts.filter_dropdown == Some((idx, true));
                let op_open = ts.filter_dropdown == Some((idx, false));
                let needs_val = cond.op.needs_value();
                let current_col = cond.column.clone();
                let filtered_cols: Vec<String> = if col_open {
                    all_cols
                        .iter()
                        .filter(|c| {
                            matches_search_query("", &c.name, &col_search)
                                || matches_search_query("", &c.data_type, &col_search)
                        })
                        .map(|c| c.name.clone())
                        .collect()
                } else {
                    Vec::new()
                };

                div()
                    .id(("fb-row", idx))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        checkbox_only(
                            ("fb-en", idx),
                            {
                                let n = idx + 1;
                                tf!("启用第 {n} 条筛选条件", "Enable filter condition {n}")
                            },
                            cond.enabled,
                            t,
                            cx.listener(move |this, &checked, _, cx| {
                                if let Some(ts) =
                                    this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                                {
                                    if let Some(c) = ts.filter_conditions.get_mut(idx) {
                                        c.enabled = checked;
                                    }
                                }
                                cx.notify();
                            }),
                        )
                        .w(px(22.0))
                        .h(px(26.0)),
                    )
                    // Column searchable picker
                    .child(
                        div()
                            .relative()
                            .w(px(180.0))
                            .child(
                                div()
                                    .id(("fb-col-btn", idx))
                                    .w_full()
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(px(5.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(if col_open { t.accent } else { t.border })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.0))
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_1)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.border_strong))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            let opening = this
                                                .active_tab()
                                                .and_then(|t| t.table_state.as_ref())
                                                .and_then(|ts| ts.filter_dropdown)
                                                != Some((idx, true));
                                            if let Some(ts) = this
                                                .active_tab_mut()
                                                .and_then(|t| t.table_state.as_mut())
                                            {
                                                ts.filter_dropdown =
                                                    opening.then_some((idx, true));
                                            }
                                            if opening {
                                                this.columns_search_input.update(cx, |s, cx| {
                                                    s.set_value("", window, cx)
                                                });
                                                this.columns_search_input
                                                    .focus_handle(cx)
                                                    .focus(window, cx);
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(if current_col.is_empty() {
                                                tr("选择列", "Select column").to_string()
                                            } else {
                                                current_col.clone()
                                            }),
                                    )
                                    .child(hgi("arrow-down", 11.0, t.text_3)),
                            )
                            .when(col_open, |d| {
                                d.child(
                                    deferred(
                                        div()
                                            .id(("fb-col-menu", idx))
                                            .absolute()
                                            .top(px(30.0))
                                            .left_0()
                                            .w(px(220.0))
                                            .occlude()
                                            .rounded(px(8.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .shadow_lg()
                                            .flex()
                                            .flex_col()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                div()
                                                    .px(px(8.0))
                                                    .py(px(5.0))
                                                    .border_b_1()
                                                    .border_color(t.border)
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .child(hgi("search", 12.0, t.text_3))
                                                    .child(
                                                        div().flex_1().min_w_0().child(
                                                            Input::new(&self.columns_search_input)
                                                                .appearance(false)
                                                                .cleanable(true)
                                                                .px_0()
                                                                .py_0()
                                                                .h(px(22.0))
                                                                .text_size(t.fs_sm()),
                                                        ),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(("fb-col-scroll", idx))
                                                    .max_h(px(220.0))
                                                    .overflow_y_scrollbar()
                                                    .p(px(4.0))
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .when(filtered_cols.is_empty(), |d| {
                                                        d.child(
                                                            div()
                                                                .py(px(10.0))
                                                                .text_center()
                                                                .text_size(t.fs_xs())
                                                                .text_color(t.text_3)
                                                                .child(tr("没有匹配的列", "No matching columns")),
                                                        )
                                                    })
                                                    .children(
                                                        filtered_cols.into_iter().enumerate().map(
                                                            |(ci, col_name)| {
                                                                let active =
                                                                    col_name == current_col;
                                                                let picked = col_name.clone();
                                                                div()
                                                                    .id((
                                                                        "fb-col-opt",
                                                                        idx * 1000 + ci,
                                                                    ))
                                                                    .px(px(8.0))
                                                                    .py(px(5.0))
                                                                    .rounded(px(5.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_between()
                                                                    .text_size(t.fs_sm())
                                                                    .cursor_pointer()
                                                                    .bg(if active {
                                                                        t.accent_soft
                                                                    } else {
                                                                        gpui::transparent_black()
                                                                    })
                                                                    .text_color(if active {
                                                                        t.accent
                                                                    } else {
                                                                        t.text_1
                                                                    })
                                                                    .hover(|s| s.bg(t.surface_2))
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                cx.stop_propagation(
                                                                                );
                                                                                if let Some(ts) = this
                                                                                    .active_tab_mut(
                                                                                    )
                                                                                    .and_then(|t| {
                                                                                        t.table_state
                                                                                            .as_mut()
                                                                                    })
                                                                                {
                                                                                    if let Some(c) =
                                                                                        ts.filter_conditions
                                                                                            .get_mut(idx)
                                                                                    {
                                                                                        c.column = picked.clone();
                                                                                    }
                                                                                    ts.filter_dropdown = None;
                                                                                }
                                                                                cx.notify();
                                                                            },
                                                                        ),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .min_w_0()
                                                                            .truncate()
                                                                            .child(col_name),
                                                                    )
                                                                    .when(active, |d| {
                                                                        d.child(
                                                                            div()
                                                                                .text_size(t.fs_xs())
                                                                                .child("✓"),
                                                                        )
                                                                    })
                                                            },
                                                        ),
                                                    ),
                                            ),
                                    )
                                    .with_priority(20),
                                )
                            }),
                    )
                    // Operator dropdown
                    .child(
                        div()
                            .relative()
                            .w(px(110.0))
                            .child(
                                div()
                                    .id(("fb-op-btn", idx))
                                    .w_full()
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(px(5.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(if op_open { t.accent } else { t.border })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.0))
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_1)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.border_strong))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(ts) = this
                                                .active_tab_mut()
                                                .and_then(|t| t.table_state.as_mut())
                                            {
                                                ts.filter_dropdown =
                                                    if ts.filter_dropdown == Some((idx, false)) {
                                                        None
                                                    } else {
                                                        Some((idx, false))
                                                    };
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(cond.op.label())
                                    .child(hgi("arrow-down", 11.0, t.text_3)),
                            )
                            .when(op_open, |d| {
                                d.child(
                                    deferred(
                                        div()
                                            .id(("fb-op-menu", idx))
                                            .absolute()
                                            .top(px(30.0))
                                            .left_0()
                                            .w(px(136.0))
                                            .occlude()
                                            .rounded(px(8.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .shadow_lg()
                                            .p(px(4.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .children(FilterOp::ALL.iter().enumerate().map(
                                                |(oi, &op)| {
                                                    let active = cond.op == op;
                                                    div()
                                                        .id(("fb-op-opt", idx * 100 + oi))
                                                        .px(px(8.0))
                                                        .py(px(5.0))
                                                        .rounded(px(5.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .text_size(t.fs_sm())
                                                        .cursor_pointer()
                                                        .bg(if active {
                                                            t.accent_soft
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .text_color(if active {
                                                            t.accent
                                                        } else {
                                                            t.text_1
                                                        })
                                                        .hover(|s| s.bg(t.surface_2))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                if let Some(ts) = this
                                                                    .active_tab_mut()
                                                                    .and_then(|t| {
                                                                        t.table_state.as_mut()
                                                                    })
                                                                {
                                                                    if let Some(c) = ts
                                                                        .filter_conditions
                                                                        .get_mut(idx)
                                                                    {
                                                                        c.op = op;
                                                                    }
                                                                    ts.filter_dropdown = None;
                                                                }
                                                                cx.notify();
                                                            }),
                                                        )
                                                        .child(op.label())
                                                        .when(active, |d| {
                                                            d.child(
                                                                div()
                                                                    .text_size(t.fs_xs())
                                                                    .child("✓"),
                                                            )
                                                        })
                                                },
                                            )),
                                    )
                                    .with_priority(20),
                                )
                            }),
                    )
                    // Value input
                    .when(needs_val, |row| {
                        row.child(
                            div()
                                .flex_1()
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(5.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Input::new(&cond.value_input)
                                            .appearance(false)
                                            .cleanable(true)
                                            .px_0()
                                            .py_0()
                                            .h(px(22.0))
                                            .text_size(t.fs_sm()),
                                    ),
                                ),
                        )
                    })
                    .when(!needs_val, |row| {
                        row.child(
                            div()
                                .flex_1()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(tr("无需输入值", "No value needed")),
                        )
                    })
                    // Remove row
                    .child(
                        div()
                            .id(("fb-del", idx))
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(5.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.red_soft))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(ts) =
                                    this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                                {
                                    if idx < ts.filter_conditions.len() {
                                        ts.filter_conditions.remove(idx);
                                    }
                                    ts.filter_dropdown = None;
                                }
                                cx.notify();
                            }))
                            .child(hgi("cancel", 11.0, t.text_3)),
                    )
            }))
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
                            .child(
                                div()
                                    .id("fb-add-row")
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_1)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_filter_condition(window, cx);
                                    }))
                                    .child(tr("+ 添加条件", "+ Add Rule")),
                            )
                            .when(cond_count >= 2, |d| {
                                d.child(
                                    div()
                                        .id("fb-logic-toggle")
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
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(ts) = this
                                                .active_tab_mut()
                                                .and_then(|t| t.table_state.as_mut())
                                            {
                                                ts.filter_match_all = !ts.filter_match_all;
                                            }
                                            cx.notify();
                                        }))
                                        .child(if match_all {
                                            tr("逻辑：AND（全部满足）", "Match: ALL (AND)")
                                        } else {
                                            tr("逻辑：OR（满足任一）", "Match: ANY (OR)")
                                        }),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(cond_count > 0, |d| {
                                d.child(
                                    div()
                                        .id("fb-clear")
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
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if let Some(ts) = this
                                                .active_tab_mut()
                                                .and_then(|t| t.table_state.as_mut())
                                            {
                                                ts.filter_conditions.clear();
                                                ts.filter_dropdown = None;
                                            }
                                            this.where_input
                                                .update(cx, |s, cx| s.set_value("", window, cx));
                                            this.apply_table_filter(String::new(), cx);
                                        }))
                                        .child(tr("清空", "Clear")),
                                )
                            })
                            .child(
                                div()
                                    .id("fb-apply")
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(t.accent)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(gpui::white())
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.88))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_filter_builder(window, cx);
                                    }))
                                    .child(tr("应用条件", "Apply")),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn toolbar_btn(
        &self,
        id: &'static str,
        label: &'static str,
        t: &VeloTheme,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> AnyElement {
        div()
            .id(id)
            .h(t.control_h())
            .px(px(10.0))
            .rounded(px(6.0))
            .bg(t.surface_2)
            .border_1()
            .border_color(t.border)
            .text_color(t.text_1)
            .text_size(t.fs_md())
            .font_weight(gpui::FontWeight::MEDIUM)
            .flex()
            .items_center()
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_3).border_color(t.border_strong))
            .on_click(on_click)
            .child(label)
            .into_any_element()
    }

    fn render_mongo_doc_cards(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div().into_any_element();
        };
        if ts.rows.is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(t.fs_md())
                .text_color(t.text_3)
                .child(if ts.is_loading() {
                    tr("正在加载文档…", "Loading documents…")
                } else {
                    tr("当前集合没有匹配的文档", "No matching documents in collection")
                })
                .into_any_element();
        }
        let is_ro = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
        let coll_name = ts.table.clone();
        let id_col_idx = ts.columns.iter().position(|c| c.name == "_id");
        let cards = ts.rows.iter().enumerate().map(|(ri, row)| {
            let is_sel = ts.selected_row == ri;
            let doc_id = id_col_idx
                .and_then(|i| row.cell(i))
                .unwrap_or("—")
                .to_string();
            let mut kv_rows: Vec<(String, String, String, bool)> =
                Vec::with_capacity(ts.columns.len());
            for (ci, col) in ts.columns.iter().enumerate() {
                if let Some(val) = row.cell(ci) {
                    kv_rows.push((col.name.clone(), col.data_type.clone(), val.to_string(), false));
                } else {
                    kv_rows.push((
                        col.name.clone(),
                        col.data_type.clone(),
                        self.data.settings.null_label.clone(),
                        true,
                    ));
                }
            }
            let edit_coll = coll_name.clone();
            let edit_id = doc_id.clone();
            let del_coll = coll_name.clone();
            let del_id = doc_id.clone();
            let can_edit_doc = !is_ro && doc_id != "—";
            let field_count = kv_rows.iter().filter(|(_, _, _, is_null)| !is_null).count();

            div()
                .id(("mongo-doc-card", ri))
                .rounded(px(9.0))
                .bg(t.panel_bg)
                .border_1()
                .border_color(if is_sel { t.accent } else { t.border })
                .overflow_hidden()
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.selected_row = ri;
                        ts.selected_col_idx = 0;
                    }
                    this.sync_inspector_for_active_cell(window, cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .px(px(12.0))
                        .py(px(7.0))
                        .bg(t.surface_1)
                        .border_b_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(format!("#{}", ri + 1)),
                                )
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(t.green_soft)
                                        .text_color(t.green)
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(format!("_id: {doc_id}")),
                                )
                                .child(
                                    div()
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(tf!("{field_count} 字段", "{field_count} fields")),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when(can_edit_doc, |d| {
                                    d.child(
                                        div()
                                            .id(("mongo-edit-doc", ri))
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(t.accent_soft)
                                            .text_size(t.fs_xs())
                                            .text_color(t.accent)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                let edit_json = this
                                                    .active_tab()
                                                    .and_then(|tab| tab.table_state.as_ref())
                                                    .map(|ts| build_mongo_doc_json(ts, ri, false))
                                                    .unwrap_or_else(|| "{}".into());
                                                this.open_mongo_edit_doc_modal(
                                                    edit_coll.clone(),
                                                    edit_id.clone(),
                                                    edit_json,
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child(tr("编辑", "Edit")),
                                    )
                                    .child(
                                        div()
                                            .id(("mongo-del-doc", ri))
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(t.red_soft)
                                            .text_size(t.fs_xs())
                                            .text_color(t.red)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.delete_mongo_doc(
                                                    del_coll.clone(),
                                                    del_id.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child(tr("删除", "Delete")),
                                    )
                                })
                                .child(
                                    div()
                                        .id(("mongo-copy-doc", ri))
                                        .px(px(8.0))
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
                                            cx.stop_propagation();
                                            let copy_json = this
                                                .active_tab()
                                                .and_then(|tab| tab.table_state.as_ref())
                                                .map(|ts| build_mongo_doc_json(ts, ri, true))
                                                .unwrap_or_default();
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                copy_json,
                                            ));
                                            this.show_toast(
                                                tr("已复制完整文档 JSON", "Document JSON copied"),
                                                cx,
                                            );
                                        }))
                                        .child(tr("复制 JSON", "Copy JSON")),
                                ),
                        ),
                )
                .child(
                    div()
                        .px(px(12.0))
                        .py(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(kv_rows.into_iter().filter(|(k, _, _, is_null)| k != "_id" && !*is_null).map(
                            |(k, ty, v, _)| {
                                let val_color = if is_bool_type(&ty) {
                                    t.green
                                } else if is_numeric_type(&ty) {
                                    t.amber
                                } else if is_json_type(&ty) {
                                    t.purple
                                } else if ty == "Date" {
                                    t.cyan
                                } else {
                                    t.text_1
                                };
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(10.0))
                                    .text_size(t.fs_sm())
                                    .child(
                                        div()
                                            .w(px(140.0))
                                            .flex_shrink_0()
                                            .truncate()
                                            .text_color(t.accent)
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .child(k),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(val_color)
                                            .child(compact_cell_preview(&v, 220)),
                                    )
                            },
                        )),
                )
        });

        div()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .children(cards)
            .into_any_element()
    }

    fn render_data_grid(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div().into_any_element();
        };

        let visible_col_indices: Vec<usize> = ts
            .columns
            .iter()
            .enumerate()
            .filter(|(_, col)| !ts.hidden_cols.contains(&col.name))
            .map(|(i, _)| i)
            .collect();
        let search_needle = if ts.grid_search_open {
            GridSearchNeedle::new(&ts.grid_search_query)
        } else {
            None
        };
        let (search_matches, displayed_rows) = cached_grid_search_and_rows(ts, &visible_col_indices);
        let active_search_cell = if !search_matches.is_empty() {
            Some(search_matches[ts.grid_search_match_idx % search_matches.len()])
        } else {
            None
        };

        let mut layout = TableRowLayout {
            height: t.table_row_h(&self.data.settings.row_density),
            font_size: t.fs_md(),
            updated_columns: HashMap::new(),
            inserted_columns: HashMap::new(),
            search_needle,
            active_search_cell,
        };
        for change in &self.data.staged_changes {
            if change.tab_id == self.data.active_tab_id
                && change.schema == ts.schema
                && change.table == ts.table
            {
                match &change.kind {
                    StagedChangeKind::Update { col, .. } => {
                        layout
                            .updated_columns
                            .entry(change.row_idx)
                            .or_default()
                            .insert(col.clone());
                    }
                    StagedChangeKind::Insert { values } => {
                        let set = layout.inserted_columns.entry(change.row_idx).or_default();
                        for col_name in values.keys() {
                            set.insert(col_name.clone());
                        }
                    }
                    StagedChangeKind::Delete => {}
                }
            }
        }
        let columns = Rc::new(GridColumns::new(
            px(ROW_NUMBER_WIDTH),
            visible_col_indices
                .iter()
                .map(|&i| (i, px(column_width(ts, &ts.columns[i])))),
        ));
        let total_width = columns.width;
        let theme = *t;
        let header_h = t.table_header_h();
        let header = self.grid_header(
            header_h,
            t,
            &columns,
            &ts.horizontal_scroll,
            cx,
            Self::table_header_cells,
        );
        let row_map = Rc::clone(&displayed_rows);
        let list = grid_rows(
            gpui::SharedString::from(format!("table-rows-{}", self.data.active_tab_id)),
            displayed_rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                let Some(ts) = this.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
                    return Vec::new();
                };
                let visible = columns.visible(&ts.horizontal_scroll, window);
                range
                    .filter_map(|vis_i| row_map.get(vis_i).copied())
                    .filter(|&ri| ri < ts.rows.len())
                    .map(|ri| this.render_table_row(ts, ri, &layout, visible, &theme, cx))
                    .collect()
            }),
        )
        .size_full()
        .track_scroll(&ts.vertical_scroll);

        let col_stats = cached_table_col_summary(ts);

        let loaded_row_count = ts
            .rows
            .len()
            .saturating_sub(ts.added_rows.len() + ts.cancelled_added_rows.len());
        let added_row_count = ts.added_rows.len();
        let row_summary = if ts.is_loading() {
            let page_num = ts.page + 1;
            tf!("正在加载第 {page_num} 页…", "Loading page {page_num}…")
        } else if ts.load_error().is_some() {
            if ts.rows.is_empty() {
                tr("查询失败", "Query failed")
            } else {
                tr("查询失败 · 保留上次结果", "Query failed · showing previous")
            }
            .to_string()
        } else if ts.checked_rows.is_empty() {
            let base = format_loaded_row_summary(
                loaded_row_count,
                ts.page,
                ts.limit,
                ts.has_next_page,
                !ts.applied_where_clause.trim().is_empty(),
                ts.total_estimate,
                ts.elapsed_ms,
            );
            let with_added = if added_row_count > 0 {
                tf!("{base} · +{added_row_count} 新增", "{base} · +{added_row_count} new")
            } else {
                base
            };
            if ts.grid_search_filter_rows && !ts.grid_search_query.trim().is_empty() {
                let matched = displayed_rows.len();
                let total = loaded_row_count + added_row_count;
                tf!(
                    "匹配 {matched}/{total} 行 · {with_added}",
                    "Matched {matched}/{total} rows · {with_added}"
                )
            } else {
                with_added
            }
        } else {
            let selected = ts.checked_rows.len();
            let total = loaded_row_count + added_row_count;
            tf!(
                "已选 {selected} 行 / 共 {total} 行",
                "{selected} / {total} rows selected"
            )
        };
        let ready = !ts.is_loading() && ts.load_error().is_none();
        let has_prev = ready && ts.page > 0;
        let has_next = ready && ts.has_next_page;
        let number = ts.page + 1;
        let page_label = if !ready {
            String::new()
        } else if !has_next {
            tf!("第 {number} 页 · 末页", "Page {number} · Last")
        } else if ts.applied_where_clause.trim().is_empty() && ts.total_estimate > 0 {
            let estimate = (ts.total_estimate as usize).div_ceil(ts.limit).max(number + 1);
            tf!("第 {number} 页 / 约 {estimate} 页", "Page {number} / ~{estimate}")
        } else {
            tf!("第 {number} 页", "Page {number}")
        };
        let body = div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(list)
            .when(displayed_rows.is_empty(), |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .w_full()
                        .p(px(28.0))
                        .text_center()
                        .text_size(t.fs_md())
                        .text_color(t.text_3)
                        .child(if ts.is_loading() {
                            tr("正在加载数据...", "Loading data...")
                        } else if ts.load_error().is_some() {
                            tr("未能加载数据", "Failed to load data")
                        } else if !ts.rows.is_empty() && ts.grid_search_filter_rows {
                            tr(
                                "当前页没有匹配查找词的行",
                                "No matching rows on this page",
                            )
                        } else if !ts.applied_where_clause.trim().is_empty() {
                            tr("没有符合筛选条件的行", "No rows match the filter")
                        } else {
                            tr("暂无数据行", "No rows")
                        }),
                )
            });

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(grid_viewport(
                &self.data.active_tab_id,
                total_width,
                header_h + px(1.0),
                header,
                body,
                &ts.vertical_scroll,
                &ts.horizontal_scroll,
            ))
            // Pagination & column stats footer
            .child(
                div()
                    .h(px(34.0))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(t.border)
                    .bg(t.surface_1)
                    .px(px(12.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .text_size(t.fs_sm())
                    .text_color(t.text_2)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .min_w_0()
                            .flex_1()
                            .child(div().flex_shrink_0().child(row_summary))
                            .when_some(col_stats, |d, stats| {
                                d.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .px(px(7.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(t.surface_2)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_2)
                                        .child(stats),
                                )
                            })
                            .when(ts.editing_cell.is_some(), |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(7.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(t.accent_soft)
                                        .text_size(t.fs_xs())
                                        .text_color(t.accent)
                                        .child(tr(
                                            "Enter 暂存 · Tab 下一列 · Esc 取消",
                                            "Enter stage · Tab next · Esc cancel",
                                        )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .id("cycle-limit-btn")
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(ts) = this
                                            .active_tab_mut()
                                            .and_then(|t| t.table_state.as_mut())
                                        {
                                            ts.limit = next_limit_step(ts.limit);
                                            ts.page = 0;
                                            ts.page_jump_open = false;
                                            ts.vertical_scroll
                                                .scroll_to_item(0, gpui::ScrollStrategy::Top);
                                        }
                                        this.query_active_table(cx);
                                    }))
                                    .child(format!("LIMIT {}", ts.limit)),
                            )
                            .child(
                                div()
                                    .id("first-page-btn")
                                    .h(px(22.0))
                                    .px(px(5.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .opacity(if has_prev { 1.0 } else { 0.4 })
                                    .when(has_prev, |d| {
                                        d.cursor_pointer().hover(|s| s.bg(t.surface_3))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(ts) = this
                                            .active_tab_mut()
                                            .and_then(|t| t.table_state.as_mut())
                                        {
                                            if ts.page > 0 && !ts.is_loading() {
                                                ts.page = 0;
                                                ts.page_jump_open = false;
                                                ts.vertical_scroll
                                                    .scroll_to_item(0, gpui::ScrollStrategy::Top);
                                                this.query_active_table(cx);
                                            }
                                        }
                                    }))
                                    .child("«"),
                            )
                            .child(
                                div()
                                    .id("prev-page-btn")
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .opacity(if has_prev { 1.0 } else { 0.4 })
                                    .when(has_prev, |d| {
                                        d.cursor_pointer().hover(|s| s.bg(t.surface_3))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| this.change_table_page(false, cx)))
                                    .child("‹"),
                            )
                            .child(if ts.page_jump_open {
                                div()
                                    .w(px(62.0))
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.accent)
                                    .flex()
                                    .items_center()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        Input::new(&self.page_jump_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h_full()
                                            .text_size(t.fs_xs()),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .id("page-jump-trigger")
                                    .px(px(5.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .when(ready, |d| {
                                        d.cursor_pointer().hover(|s| s.bg(t.surface_2))
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let cur_page = this
                                            .active_tab_mut()
                                            .and_then(|t| t.table_state.as_mut())
                                            .filter(|ts| !ts.is_loading())
                                            .map(|ts| {
                                                ts.page_jump_open = true;
                                                (ts.page + 1).to_string()
                                            });
                                        if let Some(p) = cur_page {
                                            this.page_jump_input
                                                .update(cx, |s, cx| s.set_value(p, window, cx));
                                            this.page_jump_input
                                                .focus_handle(cx)
                                                .focus(window, cx);
                                            cx.notify();
                                        }
                                    }))
                                    .child(page_label)
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .id("next-page-btn")
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .opacity(if has_next { 1.0 } else { 0.4 })
                                    .when(has_next, |d| {
                                        d.cursor_pointer().hover(|s| s.bg(t.surface_3))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| this.change_table_page(true, cx)))
                                    .child("›"),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn change_table_page(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(ts) = self.active_tab_mut().and_then(|tab| tab.table_state.as_mut()) else {
            return;
        };
        if ts.is_loading() || ts.load_error().is_some() {
            return;
        }
        match forward {
            true if ts.has_next_page => ts.page += 1,
            false if ts.page > 0 => ts.page -= 1,
            _ => return,
        }
        ts.page_jump_open = false;
        ts.vertical_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
        self.query_active_table(cx);
    }

    fn table_header_cells(
        &self,
        visible: VisibleColumns<'_>,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div();
        };
        let header_h = t.table_header_h();
        let displayed = compute_displayed_table_rows(ts);
        let checked_in_view = displayed
            .iter()
            .filter(|r| ts.checked_rows.contains(r))
            .count();
        let all_checked = !displayed.is_empty() && checked_in_view == displayed.len();
        let some_checked = checked_in_view > 0 && !all_checked;
        let box_size = (t.font_size + 2.0).clamp(14.0, 17.0);
        let mut header_cells: Vec<AnyElement> = vec![div()
            .id("th-select-all")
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
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_2))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    let visible_rows = compute_displayed_table_rows(ts);
                    if visible_rows.is_empty() {
                        return;
                    }
                    let all_vis_checked = visible_rows.iter().all(|r| ts.checked_rows.contains(r));
                    if all_vis_checked {
                        for r in visible_rows {
                            ts.checked_rows.remove(&r);
                        }
                    } else {
                        for r in visible_rows {
                            ts.checked_rows.insert(r);
                        }
                    }
                }
                cx.notify();
            }))
            .child(if all_checked {
                div()
                    .size(px(box_size))
                    .rounded(px(4.0))
                    .bg(t.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hgi("check", box_size, gpui::white()))
                    .into_any_element()
            } else if some_checked {
                div()
                    .size(px(box_size))
                    .rounded(px(4.0))
                    .bg(t.accent_soft)
                    .border_1()
                    .border_color(t.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().w(px(8.0)).h(px(2.0)).rounded(px(1.0)).bg(t.accent))
                    .into_any_element()
            } else {
                div().child("#").into_any_element()
            })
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
            let col = &ts.columns[ci];
            let col_name = col.name.clone();
            let col_name_ctx = col.name.clone();
            let resize_col_name = col.name.clone();
            let reset_col_name = col.name.clone();
            let arrow = if ts.sort_col.as_deref() == Some(&col.name) {
                if ts.sort_asc {
                    " ↑"
                } else {
                    " ↓"
                }
            } else {
                ""
            };
            let is_pk = col.is_pk;
            let is_fk = col.fk_table.is_some();
            let w = column.width;
            let col_w_val = f32::from(w);
            let is_resizing_col = matches!(
                &self.data.col_resizing,
                Some(ColResizeState {
                    target: ColResizeTarget::Table { col_name },
                    ..
                }) if col_name == &col.name
            );
            let mut tip_parts = vec![format!("{} ({})", col.name, col.data_type)];
            if is_pk {
                tip_parts.push("PK".to_string());
            }
            if let Some(fk) = &col.fk_table {
                tip_parts.push(format!("FK → {fk}"));
            }
            if !col.nullable {
                tip_parts.push("NOT NULL".to_string());
            }
            let th_tip = tip_parts.join(" · ");
            let th_tip_theme = *t;
            let badge_label = compact_type_badge_label(&col.data_type);
            let badge_layout = if badge_label.is_empty() {
                None
            } else {
                header_badge_layout(
                    col_w_val,
                    &col.name,
                    is_pk || is_fk,
                    !arrow.is_empty(),
                    t.font_size,
                )
            };

            header_cells.push(
                div()
                    .id(("th", ci))
                    .relative()
                    .w(w)
                    .h(header_h)
                    .flex_shrink_0()
                    .overflow_hidden()
                    .px(px(10.0))
                    .border_r_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2))
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(th_tip.clone(), th_tip_theme, window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.commit_inline_cell_edit(window, cx);
                        if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                        {
                            ts.page = 0;
                            ts.vertical_scroll
                                .scroll_to_item(0, gpui::ScrollStrategy::Top);
                            let (next_col, next_asc) =
                                next_sort_state(ts.sort_col.as_deref(), ts.sort_asc, &col_name);
                            ts.sort_col = next_col;
                            ts.sort_asc = next_asc;
                        }
                        this.query_active_table(cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.commit_inline_cell_edit(window, cx);
                            this.data.ctx_menu.open = false;
                            this.data.sidebar_ctx_menu.open = false;
                            this.data.tab_ctx_menu.open = false;
                            this.data.header_ctx_menu.open = true;
                            this.data.header_ctx_menu.x = ev.position.x.into();
                            this.data.header_ctx_menu.y = ev.position.y.into();
                            this.data.header_ctx_menu.col_idx = ci;
                            this.data.header_ctx_menu.col_name = col_name_ctx.clone();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .when_some(badge_layout, |d, (min_name_w, _)| {
                                d.min_w(px(min_name_w))
                            })
                            .when(badge_layout.is_none(), |d| d.min_w_0())
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_1)
                            .when(is_pk, |d| {
                                d.child(div().flex_shrink_0().child(hgi("key", 12.0, t.amber)))
                            })
                            .when(!is_pk && is_fk, |d| {
                                d.child(div().flex_shrink_0().child(hgi("link-up", 12.0, t.accent)))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("{}{arrow}", col.name)),
                            ),
                    )
                    .when_some(badge_layout, |d, (_, max_badge_w)| {
                        d.child(
                            div()
                                .flex_shrink(1.0)
                                .min_w_0()
                                .max_w(px(max_badge_w))
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(t.surface_2)
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .truncate()
                                .child(badge_label),
                        )
                    })
                    .child(
                        div()
                            .id(("th-resize", ci))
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
                                        if let Some(ts) = this
                                            .active_tab_mut()
                                            .and_then(|t| t.table_state.as_mut())
                                        {
                                            ts.col_widths.remove(&reset_col_name);
                                        }
                                    } else {
                                        this.data.col_resizing = Some(ColResizeState {
                                            target: ColResizeTarget::Table {
                                                col_name: resize_col_name.clone(),
                                            },
                                            start_x: f32::from(ev.position.x),
                                            start_width: col_w_val,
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

    fn render_table_row(
        &self,
        ts: &TableTabState,
        ri: usize,
        layout: &TableRowLayout,
        visible: VisibleColumns<'_>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row) = ts.rows.get(ri) else {
            return div().into_any_element();
        };
        let updated_columns = layout.updated_columns.get(&ri);
        let inserted_columns = layout.inserted_columns.get(&ri);
        let is_sel_row = ts.selected_row == ri;
        let is_checked = ts.checked_rows.contains(&ri);
        let is_added = ts.added_rows.contains(&ri);
        let is_deleted = ts.deleted_rows.contains(&ri);

        let row_bg = if is_deleted {
            t.red_soft
        } else if is_added {
            t.green_soft
        } else if is_checked {
            t.accent_soft
        } else if is_sel_row {
            t.row_selected
        } else if ri % 2 == 1 {
            t.zebra_row
        } else {
            gpui::transparent_black()
        };

        let box_size = (t.font_size + 2.0).clamp(14.0, 17.0);
        let checkbox = div()
            .size(px(box_size))
            .rounded(px(4.0))
            .flex()
            .items_center()
            .justify_center()
            .when(is_checked, |d| {
                d.bg(t.accent).child(hgi("check", box_size, gpui::white()))
            })
            .when(!is_checked, |d| {
                d.border_1()
                    .border_color(t.text_3)
                    .opacity(0.0)
                    .group_hover("table-data-row", |s| s.opacity(1.0))
            });
        let mut cells: Vec<AnyElement> = vec![div()
            .id(("rn", ri))
            .role(gpui::Role::CheckBox)
            .aria_label(if is_added {
                tr("选择新增行", "Select new row").to_string()
            } else {
                let row_num = ri + 1;
                tf!("选择第 {row_num} 行", "Select row {row_num}")
            })
            .aria_toggled(is_checked.into())
            .relative()
            .w(px(ROW_NUMBER_WIDTH))
            .h(layout.height)
            .flex_shrink_0()
            .px(px(6.0))
            .border_r_1()
            .border_color(t.border)
            .when(is_added, |d| {
                d.border_l_2()
                    .border_color(t.green)
                    .bg(with_alpha(t.green, 0.14))
            })
            .when(!is_added, |d| d.bg(t.surface_1))
            .flex()
            .items_center()
            .justify_center()
            .text_size(t.fs_sm())
            .text_color(t.text_3)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    if ts.checked_rows.contains(&ri) {
                        ts.checked_rows.remove(&ri);
                    } else {
                        ts.checked_rows.insert(ri);
                    }
                }
                cx.notify();
            }))
            .child(checkbox)
            .when(!is_checked, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .group_hover("table-data-row", |s| s.opacity(0.0))
                        .child(if is_added {
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(with_alpha(t.green, 0.2))
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.green)
                                .child("+")
                                .into_any_element()
                        } else {
                            div().child((ri + 1).to_string()).into_any_element()
                        }),
                )
            })
            .into_any_element()];

        if visible.leading_space > px(0.0) {
            cells.push(div().w(visible.leading_space).flex_shrink_0().into_any_element());
        }
        for column in visible.cells {
            let col_idx = column.index;
            let w = column.width;
            let col = &ts.columns[col_idx];
            let val = row.cell(col_idx);
            let is_sel_cell = ts.selected_row == ri && ts.selected_col_idx == col_idx;
            let is_editing = ts.editing_cell == Some((ri, col_idx));
            let is_dirty = updated_columns.is_some_and(|cols| cols.contains(&col.name));
            let is_insert_edited =
                is_added && inserted_columns.is_some_and(|cols| cols.contains(&col.name));
            let is_search_hit = layout
                .search_needle
                .as_ref()
                .is_some_and(|needle| needle.matches(val));
            let is_active_search_hit = layout.active_search_cell == Some((ri, col_idx));

            let cell_content: AnyElement = if is_editing {
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .h_full()
                    .min_w_0()
                    .px(px(9.0))
                    .bg(t.panel_bg)
                    .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                        if ev.keystroke.key == "tab"
                            && !ev.keystroke.modifiers.control
                            && !ev.keystroke.modifiers.platform
                            && !ev.keystroke.modifiers.alt
                        {
                            let step = if ev.keystroke.modifiers.shift { -1 } else { 1 };
                            this.commit_inline_cell_edit_and_step(step, window, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .child(
                                Input::new(&self.inline_cell_input)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h_full()
                                    .text_size(layout.font_size),
                            ),
                    )
                    .into_any_element()
            } else if self.is_grid_writable() && is_boolean_col_type(&col.data_type) {
                let nullable = col.nullable;
                let cur_opt = val.map(str::to_owned);
                let (badge_bg, badge_fg, badge_text) = match cur_opt
                    .as_deref()
                    .map(|s| s.trim().to_ascii_lowercase())
                    .as_deref()
                {
                    Some("true" | "t" | "1" | "yes") => (t.green_soft, t.green, "✓ true"),
                    Some("false" | "f" | "0" | "no") => (t.surface_2, t.text_2, "✕ false"),
                    _ => (t.surface_2, t.text_3, self.data.settings.null_label.as_str()),
                };
                div()
                    .id(("bool-toggle-pill", ri * 10_000 + col_idx))
                    .px(px(7.0))
                    .py(px(1.5))
                    .rounded(px(99.0))
                    .bg(badge_bg)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_xs())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(badge_fg)
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.commit_inline_cell_edit(window, cx);
                        let next = next_boolean_value(cur_opt.as_deref(), nullable);
                        this.stage_cell_update(ri, col_idx, next, cx);
                        this.sync_inspector_for_active_cell(window, cx);
                    }))
                    .child(badge_text.to_string())
                    .into_any_element()
            } else if is_added && !is_insert_edited {
                if let Some(def) = col.default_expr.as_deref() {
                    div()
                        .max_w_full()
                        .min_w_0()
                        .truncate()
                        .italic()
                        .text_color(t.text_3)
                        .child(compact_cell_preview(def, 80))
                        .into_any_element()
                } else if !col.nullable && !is_auto_generated_pk(col) {
                    div()
                        .max_w_full()
                        .min_w_0()
                        .truncate()
                        .italic()
                        .text_color(with_alpha(t.amber, 0.85))
                        .child(tr("必填", "Required"))
                        .into_any_element()
                } else if is_auto_generated_pk(col) {
                    div()
                        .max_w_full()
                        .min_w_0()
                        .truncate()
                        .italic()
                        .text_color(t.text_3)
                        .child("AUTO")
                        .into_any_element()
                } else {
                    div()
                        .max_w_full()
                        .min_w_0()
                        .truncate()
                        .italic()
                        .text_color(t.text_3)
                        .child(self.data.settings.null_label.clone())
                        .into_any_element()
                }
            } else if let Some(s) = val.filter(|_| col.fk_table.is_some() && self.data.settings.show_fk_jump) {
                let target = col.fk_table.clone().unwrap_or_default();
                let fk_col = col.fk_column.clone().unwrap_or_else(|| "id".into());
                div()
                    .id(("fk-jump", ri * 100 + col_idx))
                    .max_w_full()
                    .min_w_0()
                    .truncate()
                    .text_color(t.cyan)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        let Some(value) = this
                            .active_tab()
                            .and_then(|tab| tab.table_state.as_ref())
                            .and_then(|ts| ts.rows.cell(ri, col_idx))
                            .map(str::to_owned)
                        else {
                            return;
                        };
                        let driver = this.active_driver();
                        let where_expr = format!("{} = {}", driver.quote_ident(&fk_col), driver.sql_literal(&Some(value.clone())));
                        let sch = this.data.current_schema.clone();
                        this.open_table_tab(&sch, &target, Some(where_expr), window, cx);
                        this.show_toast(
                            tf!(
                                "外键跳转 → {target} ({fk_col} = {value})",
                                "FK jump → {target} ({fk_col} = {value})"
                            ),
                            cx,
                        );
                    }))
                    .child(format!("{} ↗", compact_cell_preview(s, 80)))
                    .into_any_element()
            } else {
                render_typed_cell_content(
                    &col.name,
                    &col.data_type,
                    val,
                    &self.data.settings.null_label,
                    self.data.settings.thousand_sep,
                    t,
                )
            };

            cells.push(
                div()
                    .id(("cell", ri * 10_000 + col_idx))
                    .relative()
                    .w(w)
                    .h(layout.height)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px(if is_editing { px(0.0) } else { px(10.0) })
                    .border_r_1()
                    .border_color(if is_dirty {
                        t.amber
                    } else if is_insert_edited {
                        with_alpha(t.green, 0.5)
                    } else {
                        t.border
                    })
                    .bg(if is_dirty {
                        t.amber_soft
                    } else if is_active_search_hit {
                        with_alpha(t.amber, 0.30)
                    } else if is_search_hit {
                        with_alpha(t.amber, 0.14)
                    } else if is_insert_edited {
                        with_alpha(t.green, 0.12)
                    } else {
                        gpui::transparent_black()
                    })
                    .text_size(layout.font_size)
                    .overflow_hidden()
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                        if is_editing {
                            return;
                        }
                        this.commit_inline_cell_edit(window, cx);
                        this.focus_handle.focus(window, cx);
                        if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                        {
                            ts.selected_row = ri;
                            ts.selected_col_idx = col_idx;
                        }
                        if ev.click_count() >= 2 {
                            let is_writable_redis = matches!(
                                this.active_driver(),
                                crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
                            ) && !this.data.active_conn.as_ref().is_some_and(|c| c.read_only);
                            if is_writable_redis {
                                if let Some((k, ty, ttl)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| extract_redis_row_info(ts, ri))
                                {
                                    this.open_redis_edit_key_modal(k, ty, ttl, window, cx);
                                    return;
                                }
                            }
                            if this.is_grid_writable() {
                                this.start_inline_cell_edit(ri, col_idx, window, cx);
                                return;
                            }
                            this.data.drawer_open = true;
                            this.data.drawer_tab = DrawerTab::Cell;
                        }
                        this.sync_inspector_for_active_cell(window, cx);
                        cx.notify();
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.commit_inline_cell_edit(window, cx);
                            if let Some(ts) =
                                this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                            {
                                ts.selected_row = ri;
                                ts.selected_col_idx = col_idx;
                            }
                            this.data.sidebar_ctx_menu.open = false;
                            this.data.tab_ctx_menu.open = false;
                            this.data.header_ctx_menu.open = false;
                            this.data.ctx_menu.open = true;
                            this.data.ctx_menu.is_sql = false;
                            this.data.ctx_menu.x = ev.position.x.into();
                            this.data.ctx_menu.y = ev.position.y.into();
                            this.data.ctx_menu.row_idx = ri;
                            this.data.ctx_menu.col_idx = col_idx;
                            cx.notify();
                        }),
                    )
                    .child(cell_content)
                    .when(is_sel_cell || is_editing, |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .when(is_editing, |b| b.border_2().border_color(t.accent))
                                .when(!is_editing, |b| b.border_1().border_color(t.accent)),
                        )
                    })
                    .into_any_element(),
            );
        }

        div()
            .group("table-data-row")
            .h(layout.height)
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(row_bg)
            .border_b_1()
            .border_color(if is_added {
                with_alpha(t.green, 0.35)
            } else {
                t.border
            })
            .when(!is_checked && !is_sel_row && !is_added && !is_deleted, |d| {
                d.hover(|s| s.bg(t.row_hover))
            })
            .children(cells)
            .into_any_element()
    }

    pub fn render_staged_bar(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let count = self.data.staged_changes.len();
        if count == 0 {
            return div().into_any_element();
        }
        let (summary_text, detail_text, locate_label) =
            format_staged_bar_labels(&self.data.staged_changes);
        let active_kind = self.active_tab().map(|tab| tab.kind);
        let drawer_open = self.data.drawer_open
            && matches!(active_kind, Some(crate::ui::state::TabKind::Table | crate::ui::state::TabKind::Sql));
        let inspector_w = self.data.settings.inspector_width.clamp(260.0, 900.0);

        div()
            .id("staged-changes-bar")
            .w_full()
            .h(px(40.0))
            .flex_shrink_0()
            .bg(t.panel_bg)
            .border_t_1()
            .border_color(with_alpha(t.amber, 0.45))
            .pl(px(12.0))
            .pr(px(if drawer_open { inspector_w + 12.0 } else { 12.0 }))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.amber)
                            .child(summary_text),
                    )
                    .when(!detail_text.is_empty(), |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(t.surface_2)
                                .text_size(t.fs_xs())
                                .text_color(t.text_2)
                                .child(detail_text),
                        )
                    })
                    .child(
                        div()
                            .id("locate-staged-btn")
                            .h(t.control_h())
                            .px(px(9.0))
                            .rounded(px(6.0))
                            .bg(t.accent_soft)
                            .border_1()
                            .border_color(with_alpha(t.accent, 0.35))
                            .text_color(t.accent)
                            .text_size(t.fs_sm())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.accent))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.locate_next_staged_change(window, cx);
                            }))
                            .child(hgi("search", 12.0, t.accent))
                            .child(locate_label),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(8.0))
                    .child(self.toolbar_btn(
                        "preview-sql-btn",
                        tr("预览 SQL", "Preview SQL"),
                        t,
                        cx.listener(|this, _, window, cx| {
                            this.commit_inline_cell_edit(window, cx);
                            this.data.active_modal = ActiveModal::PreviewSql;
                            cx.notify();
                        }),
                    ))
                    .child(self.toolbar_btn(
                        "discard-staged-btn",
                        tr("丢弃", "Discard"),
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.discard_staged_changes(cx);
                        }),
                    ))
                    .child(
                        div()
                            .id("commit-staged-btn")
                            .h(t.control_h())
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(t.green_solid())
                            .text_color(gpui::white())
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.9))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.commit_inline_cell_edit(window, cx);
                                let is_prod = this
                                    .data
                                    .active_conn
                                    .as_ref()
                                    .map(|c| c.env == "prod")
                                    .unwrap_or(false);
                                if this.data.settings.safe_mode && is_prod {
                                    this.data.active_modal = ActiveModal::PreviewSql;
                                    cx.notify();
                                } else {
                                    this.commit_staged_changes(cx);
                                }
                            }))
                            .child(tr("提交修改", "Commit")),
                    ),
            )
            .into_any_element()
    }

    pub fn render_header_context_menu(
        &self,
        t: &VeloTheme,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hm = &self.data.header_ctx_menu;
        let col_idx = hm.col_idx;
        let col_name = hm.col_name.clone();
        let is_sql_driver = !self.active_driver().uses_json();
        let is_sorted = self
            .active_tab()
            .and_then(|tab| tab.table_state.as_ref())
            .is_some_and(|ts| ts.sort_col.as_deref() == Some(col_name.as_str()));
        let vp = window.viewport_size();
        let max_x = (f32::from(vp.width) - 208.0).max(8.0);
        let max_y = (f32::from(vp.height) - 270.0).max(8.0);

        let item = |id: &'static str,
                    label: &'static str,
                    on_click: Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)>| {
            div()
                .id(id)
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(5.0))
                .text_size(t.fs_md())
                .text_color(t.text_1)
                .cursor_pointer()
                .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                .on_click(on_click)
                .child(label)
        };

        let col_asc = col_name.clone();
        let col_desc = col_name.clone();
        let col_filter = col_name.clone();
        let col_fit = col_name.clone();
        let col_reset = col_name.clone();
        let col_hide = col_name.clone();
        let col_copy = col_name.clone();

        div()
            .id("header-ctx-menu")
            .absolute()
            .left(px(hm.x.clamp(8.0, max_x)))
            .top(px(hm.y.clamp(8.0, max_y)))
            .w(px(196.0))
            .p(px(5.0))
            .rounded(px(9.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border_strong)
            .shadow_lg()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(item(
                "hctx-sort-asc",
                tr("升序排列 (ASC ↑)", "Sort ASC ↑"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.sort_col = Some(col_asc.clone());
                        ts.sort_asc = true;
                        ts.page = 0;
                    }
                    this.query_active_table(cx);
                })),
            ))
            .child(item(
                "hctx-sort-desc",
                tr("降序排列 (DESC ↓)", "Sort DESC ↓"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.sort_col = Some(col_desc.clone());
                        ts.sort_asc = false;
                        ts.page = 0;
                    }
                    this.query_active_table(cx);
                })),
            ))
            .when(is_sorted, |d| {
                d.child(item(
                    "hctx-sort-clear",
                    tr("清除排序", "Clear Sort"),
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.data.header_ctx_menu.open = false;
                        if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                        {
                            ts.sort_col = None;
                            ts.page = 0;
                        }
                        this.query_active_table(cx);
                    })),
                ))
            })
            .when(is_sql_driver, |d| {
                d.child(div().h(px(1.0)).bg(t.border).my(px(4.0))).child(item(
                    "hctx-filter-col",
                    tr("筛选此列…", "Filter Column…"),
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.data.header_ctx_menu.open = false;
                        this.add_filter_condition_for_column(col_filter.clone(), window, cx);
                    })),
                ))
            })
            .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
            .child(item(
                "hctx-autofit",
                tr("自动适配列宽", "Auto-fit Width"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        if let Some(col) = ts.columns.get(col_idx) {
                            let w = compute_auto_fit_col_width(
                                &col.name,
                                &col.data_type,
                                &ts.rows,
                                col_idx,
                            );
                            ts.col_widths.insert(col_fit.clone(), w);
                        }
                    }
                    cx.notify();
                })),
            ))
            .child(item(
                "hctx-reset-width",
                tr("重置列宽", "Reset Width"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.col_widths.remove(&col_reset);
                    }
                    cx.notify();
                })),
            ))
            .child(item(
                "hctx-hide-col",
                tr("隐藏此列", "Hide Column"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        let visible_count = ts
                            .columns
                            .iter()
                            .filter(|c| !ts.hidden_cols.contains(&c.name))
                            .count();
                        if visible_count <= 1 {
                            this.show_toast(
                                tr("至少保留一列显示", "At least one column must stay visible"),
                                cx,
                            );
                            return;
                        }
                        ts.hidden_cols.insert(col_hide.clone());
                        if ts
                            .columns
                            .get(ts.selected_col_idx)
                            .is_some_and(|c| ts.hidden_cols.contains(&c.name))
                        {
                            if let Some(first_vis) = ts
                                .columns
                                .iter()
                                .position(|c| !ts.hidden_cols.contains(&c.name))
                            {
                                ts.selected_col_idx = first_vis;
                            }
                            ts.editing_cell = None;
                        }
                        this.show_toast(
                            tf!(
                                "已隐藏列 {col_hide}（可在「列显示」中恢复）",
                                "Hidden column {col_hide} (restore in Columns)"
                            ),
                            cx,
                        );
                    }
                })),
            ))
            .child(item(
                "hctx-copy-col-name",
                tr("复制列名", "Copy Column Name"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(col_copy.clone()));
                    this.show_toast(
                        tf!("已复制列名 {col_copy}", "Copied column name {col_copy}"),
                        cx,
                    );
                })),
            ))
            .into_any_element()
    }

    pub fn render_context_menu(
        &self,
        t: &VeloTheme,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cm = &self.data.ctx_menu;
        let row_idx = cm.row_idx;
        let col_idx = cm.col_idx;
        let is_sql = cm.is_sql;
        let driver = self.active_driver();
        let grid_writable = !is_sql && self.is_grid_writable();
        let is_sql_driver = !driver.uses_json();
        let checked_count = if !is_sql {
            self.active_tab()
                .and_then(|t| t.table_state.as_ref())
                .map(|ts| ts.checked_rows.len())
                .unwrap_or(0)
        } else {
            0
        };
        let active_col_meta: Option<(String, String, Vec<String>, bool)> = if !is_sql {
            self.active_tab()
                .and_then(|t| t.table_state.as_ref())
                .and_then(|ts| ts.columns.get(col_idx))
                .map(|c| {
                    (
                        c.name.clone(),
                        c.data_type.clone(),
                        c.enum_values.clone(),
                        c.nullable,
                    )
                })
        } else {
            None
        };
        let incoming_fks: Vec<crate::ui::app::IncomingForeignKey> = if !is_sql && is_sql_driver {
            self.active_tab()
                .and_then(|t| t.table_state.as_ref())
                .map(|ts| self.find_incoming_references(&ts.table))
                .unwrap_or_default()
        } else {
            Vec::new()
        };
        let row_scope_suffix = if checked_count > 1 {
            tf!("（{checked_count} 行）", " ({checked_count} rows)")
        } else {
            String::new()
        };
        let approx_h = if grid_writable {
            620.0
        } else if is_sql_driver {
            360.0
        } else {
            300.0
        };
        let vp = window.viewport_size();
        let max_x = (f32::from(vp.width) - 226.0).max(8.0);
        let max_y = (f32::from(vp.height) - approx_h - 12.0).max(8.0);
        let menu_left = cm.x.clamp(8.0, max_x);
        let menu_top = cm.y.clamp(8.0, max_y);
        let menu_max_h = (f32::from(vp.height) - menu_top - 12.0).max(160.0);

        let item = |id: &'static str,
                    label: String,
                    danger: bool,
                    on_click: Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)>| {
            div()
                .id(id)
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(5.0))
                .text_size(t.fs_md())
                .text_color(if danger { t.red } else { t.text_1 })
                .cursor_pointer()
                .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                .on_click(on_click)
                .child(label)
        };

        let menu_content = div()
            .id("cell-ctx-menu-scroll")
            .w_full()
            .h_auto()
            .min_w_0()
            .max_h(px(menu_max_h))
            .overflow_y_scrollbar()
            .p(px(5.0))
            .flex()
            .flex_col()
            .when(grid_writable, |d| {
                d.child(item(
                    "ctx-inline-edit",
                    tr("编辑单元格 (Enter)", "Edit Cell (Enter)").to_string(),
                    false,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.data.ctx_menu.open = false;
                        this.start_inline_cell_edit(row_idx, col_idx, window, cx);
                    })),
                ))
            })
            .child(item(
                "ctx-inspect",
                tr("在右侧检视器查看 (Space)", "Inspect in Sidebar (Space)").to_string(),
                false,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.data.ctx_menu.open = false;
                    this.data.drawer_open = true;
                    this.data.drawer_tab = DrawerTab::Cell;
                    this.sync_inspector_for_active_cell(window, cx);
                    cx.notify();
                })),
            ))
            .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
            .child(item(
                "ctx-copy",
                tr("复制单元格 (⌘C)", "Copy Cell (⌘C)").to_string(),
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.ctx_menu.open = false;
                    let val = if is_sql {
                        this.active_tab()
                            .and_then(|t| t.sql_state.as_ref())
                            .and_then(|ss| ss.active_result())
                            .and_then(|r| r.rows.cell(row_idx, col_idx))
                            .unwrap_or("NULL")
                            .to_string()
                    } else {
                        this.active_tab()
                            .and_then(|t| t.table_state.as_ref())
                            .and_then(|ts| ts.rows.cell(row_idx, col_idx))
                            .unwrap_or("NULL")
                            .to_string()
                    };
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(val));
                    this.show_toast(tr("已复制单元格值", "Cell value copied"), cx);
                })),
            ))
            .child(item(
                "ctx-copy-json",
                tf!("复制为 JSON{row_scope_suffix}", "Copy as JSON{row_scope_suffix}"),
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.ctx_menu.open = false;
                    let Some((cols, types, rows, _)) = extract_ctx_copy_rows(this, is_sql, row_idx) else {
                        return;
                    };
                    let row_refs: Vec<&Vec<Option<String>>> = rows.iter().collect();
                    let json_str = format_rows_as_json(&cols, types.as_deref(), &row_refs);
                    let count = rows.len();
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(json_str));
                    this.show_toast(
                        if count > 1 {
                            tf!("已复制 {count} 行 JSON", "Copied {count} rows as JSON")
                        } else {
                            tr("已复制整行 JSON", "Copied row as JSON").to_string()
                        },
                        cx,
                    );
                })),
            ))
            .child(item(
                "ctx-copy-csv",
                tf!("复制为 CSV{row_scope_suffix}", "Copy as CSV{row_scope_suffix}"),
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.ctx_menu.open = false;
                    let Some((cols, _, rows, _)) = extract_ctx_copy_rows(this, is_sql, row_idx) else {
                        return;
                    };
                    let row_refs: Vec<&Vec<Option<String>>> = rows.iter().collect();
                    let csv_str = format_rows_as_csv(&cols, &row_refs);
                    let count = rows.len();
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(csv_str));
                    this.show_toast(
                        tf!("已复制 {count} 行 CSV", "Copied {count} rows as CSV"),
                        cx,
                    );
                })),
            ))
            .child(item(
                "ctx-copy-tsv",
                tf!(
                    "复制为 TSV（表格）{row_scope_suffix}",
                    "Copy as TSV{row_scope_suffix}"
                ),
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.ctx_menu.open = false;
                    let Some((cols, _, rows, _)) = extract_ctx_copy_rows(this, is_sql, row_idx) else {
                        return;
                    };
                    let row_refs: Vec<&Vec<Option<String>>> = rows.iter().collect();
                    let tsv_str = format_rows_as_tsv(&cols, &row_refs);
                    let count = rows.len();
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(tsv_str));
                    this.show_toast(
                        tf!(
                            "已复制 {count} 行 TSV（可直接粘贴到 Excel）",
                            "Copied {count} rows as TSV (ready to paste in Excel)"
                        ),
                        cx,
                    );
                })),
            ))
            .child(item(
                "ctx-copy-md",
                tf!(
                    "复制为 Markdown{row_scope_suffix}",
                    "Copy as Markdown{row_scope_suffix}"
                ),
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.ctx_menu.open = false;
                    let Some((cols, _, rows, _)) = extract_ctx_copy_rows(this, is_sql, row_idx) else {
                        return;
                    };
                    let md = super::sql_workbench::format_markdown_table(&cols, &rows);
                    let count = rows.len();
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(md));
                    this.show_toast(
                        tf!(
                            "已复制 {count} 行 Markdown 表格",
                            "Copied {count} rows as Markdown"
                        ),
                        cx,
                    );
                })),
            ))
            .when(is_sql_driver, |d| {
                d.child(item(
                    "ctx-copy-insert-sql",
                    tf!(
                        "复制为 INSERT SQL{row_scope_suffix}",
                        "Copy as INSERT SQL{row_scope_suffix}"
                    ),
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.data.ctx_menu.open = false;
                        let driver = this.active_driver();
                        let Some((cols, types, rows, table_meta)) =
                            extract_ctx_copy_rows(this, is_sql, row_idx)
                        else {
                            return;
                        };
                        let (schema, table) = table_meta
                            .as_ref()
                            .map(|(s, t, _)| (s.as_str(), t.as_str()))
                            .unwrap_or(("", "query_result"));
                        let row_refs: Vec<&Vec<Option<String>>> = rows.iter().collect();
                        let sql = format_rows_as_insert_sql(
                            driver,
                            schema,
                            table,
                            &cols,
                            types.as_deref(),
                            &row_refs,
                        );
                        if !sql.is_empty() {
                            let count = rows.len();
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(sql));
                            this.show_toast(
                                tf!(
                                    "已复制 {count} 条 INSERT SQL",
                                    "Copied {count} INSERT statements"
                                ),
                                cx,
                            );
                        }
                    })),
                ))
                .when(!is_sql, |d2| {
                    d2.child(item(
                        "ctx-copy-update-sql",
                        tf!(
                            "复制为 UPDATE SQL{row_scope_suffix}",
                            "Copy as UPDATE SQL{row_scope_suffix}"
                        ),
                        false,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.ctx_menu.open = false;
                            let driver = this.active_driver();
                            let Some((_, _, rows, Some((schema, table, col_defs)))) =
                                extract_ctx_copy_rows(this, false, row_idx)
                            else {
                                return;
                            };
                            let row_refs: Vec<&Vec<Option<String>>> = rows.iter().collect();
                            let sql = format_rows_as_update_sql(
                                driver, &schema, &table, &col_defs, &row_refs,
                            );
                            if !sql.is_empty() {
                                let count = rows.len();
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(sql));
                                this.show_toast(
                                    tf!(
                                        "已复制 {count} 条 UPDATE SQL",
                                        "Copied {count} UPDATE statements"
                                    ),
                                    cx,
                                );
                            }
                        })),
                    ))
                })
                .child(item(
                    "ctx-copy-in-clause",
                    tr("复制该列为 IN (…)", "Copy Column as IN (…)").to_string(),
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.data.ctx_menu.open = false;
                        let driver = this.active_driver();
                        let mut seen = std::collections::HashSet::new();
                        let mut literals = Vec::new();
                        let col_name: String = if is_sql {
                            if let Some(res) = this
                                .active_tab()
                                .and_then(|t| t.sql_state.as_ref())
                                .and_then(|ss| ss.active_result())
                            {
                                let dt = res.column_types.get(col_idx).map(String::as_str);
                                for row in &res.rows {
                                    if let Some(v) = row.cell(col_idx) {
                                        let v_owned = v.to_string();
                                        if seen.insert(v_owned.clone()) {
                                            literals.push(sql_literal_for_col(
                                                driver,
                                                dt,
                                                &Some(v_owned),
                                            ));
                                        }
                                    }
                                }
                                res.columns.get(col_idx).cloned().unwrap_or_default()
                            } else {
                                String::new()
                            }
                        } else if let Some(ts) =
                            this.active_tab().and_then(|t| t.table_state.as_ref())
                        {
                            let dt = ts.columns.get(col_idx).map(|c| c.data_type.as_str());
                            let use_checked = ts.checked_rows.len() > 1
                                || ts.checked_rows.contains(&row_idx);
                            let indices: Vec<usize> = if use_checked {
                                let mut v: Vec<usize> = ts.checked_rows.iter().copied().collect();
                                v.sort_unstable();
                                v
                            } else {
                                compute_displayed_table_rows(ts)
                            };
                            for ri in indices {
                                if let Some(v) = ts.rows.cell(ri, col_idx) {
                                    let v_owned = v.to_string();
                                    if seen.insert(v_owned.clone()) {
                                        literals.push(sql_literal_for_col(
                                            driver,
                                            dt,
                                            &Some(v_owned),
                                        ));
                                    }
                                }
                            }
                            ts.columns
                                .get(col_idx)
                                .map(|c| c.name.clone())
                                .unwrap_or_default()
                        } else {
                            String::new()
                        };
                        if literals.is_empty() {
                            this.show_toast(
                                tr("该列没有非空值可复制", "No non-null values to copy in column"),
                                cx,
                            );
                            return;
                        }
                        let expr = if col_name.is_empty() {
                            format!("IN ({})", literals.join(", "))
                        } else {
                            format!(
                                "{} IN ({})",
                                driver.quote_ident(&col_name),
                                literals.join(", ")
                            )
                        };
                        let count = literals.len();
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(expr));
                        this.show_toast(
                            tf!(
                                "已复制 {count} 个值的 IN 条件",
                                "Copied IN clause ({count} values)"
                            ),
                            cx,
                        );
                    })),
                ))
            })
            .when(!is_sql && is_sql_driver, |d| {
                d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    .child(item(
                        "ctx-filter-eq",
                        tr("筛选：仅看此值", "Filter: Equals Value").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.ctx_menu.open = false;
                            this.apply_cell_quick_filter(row_idx, col_idx, false, window, cx);
                        })),
                    ))
                    .child(item(
                        "ctx-filter-neq",
                        tr("筛选：排除此值", "Filter: Exclude Value").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.ctx_menu.open = false;
                            this.apply_cell_quick_filter(row_idx, col_idx, true, window, cx);
                        })),
                    ))
            })
            .when(
                !is_sql
                    && driver == crate::adapter::DbDriver::Mongodb
                    && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only),
                |d| {
                    d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                        .child(item(
                            "ctx-mongo-edit",
                            tr("编辑 MongoDB 文档", "Edit MongoDB Doc").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.ctx_menu.open = false;
                                if let Some((coll, doc_id)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| {
                                        let id_idx = ts.columns.iter().position(|c| c.name == "_id")?;
                                        let id = ts.rows.cell(row_idx, id_idx)?.to_string();
                                        Some((ts.table.clone(), id))
                                    })
                                {
                                    this.open_mongo_edit_doc_modal(
                                        coll,
                                        doc_id,
                                        "{}".into(),
                                        window,
                                        cx,
                                    );
                                }
                            })),
                        ))
                        .child(item(
                            "ctx-mongo-clone",
                            tr("克隆 MongoDB 文档", "Duplicate MongoDB Doc").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.ctx_menu.open = false;
                                if let Some((coll, doc_id)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| {
                                        let id_idx = ts.columns.iter().position(|c| c.name == "_id")?;
                                        let id = ts.rows.cell(row_idx, id_idx)?.to_string();
                                        Some((ts.table.clone(), id))
                                    })
                                {
                                    this.duplicate_mongo_doc(coll, doc_id, window, cx);
                                }
                            })),
                        ))
                        .child(item(
                            "ctx-mongo-del",
                            tr("删除 MongoDB 文档", "Delete MongoDB Doc").to_string(),
                            true,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                if let Some((coll, doc_id)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| {
                                        let id_idx = ts.columns.iter().position(|c| c.name == "_id")?;
                                        let id = ts.rows.cell(row_idx, id_idx)?.to_string();
                                        Some((ts.table.clone(), id))
                                    })
                                {
                                    this.delete_mongo_doc(coll, doc_id, cx);
                                }
                            })),
                        ))
                },
            )
            .when(
                !is_sql
                    && matches!(
                        driver,
                        crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
                    )
                    && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only),
                |d| {
                    d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                        .child(item(
                            "ctx-redis-edit",
                            tr("编辑 Redis 键", "Edit Redis Key").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.ctx_menu.open = false;
                                if let Some((k, ty, ttl)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| extract_redis_row_info(ts, row_idx))
                                {
                                    this.open_redis_edit_key_modal(k, ty, ttl, window, cx);
                                }
                            })),
                        ))
                        .child(item(
                            "ctx-redis-del",
                            tr("删除 Redis 键", "Delete Redis Key").to_string(),
                            true,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                if let Some((k, _, _)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| extract_redis_row_info(ts, row_idx))
                                {
                                    this.delete_redis_key(k, cx);
                                }
                            })),
                        ))
                },
            )
            .when(!incoming_fks.is_empty(), |d| {
                d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(3.0))
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(tr("查看关联子表记录 (Referenced By)", "Referenced By")),
                    )
                    .children(incoming_fks.into_iter().take(8).enumerate().map(
                        |(fi, fk)| {
                            let label = format!(
                                "↳ {}.{} = {}",
                                fk.child_table, fk.child_col, fk.parent_col
                            );
                            div()
                                .id(("ctx-rev-fk", fi))
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(5.0))
                                .text_size(t.fs_sm())
                                .text_color(t.cyan)
                                .cursor_pointer()
                                .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.data.ctx_menu.open = false;
                                    this.jump_to_incoming_fk(row_idx, &fk, window, cx);
                                }))
                                .child(label)
                        },
                    ))
            })
            .when(grid_writable, |d| {
                let enum_vals = active_col_meta
                    .as_ref()
                    .map(|m| m.2.clone())
                    .unwrap_or_default();
                let is_bool_col = active_col_meta
                    .as_ref()
                    .is_some_and(|m| is_boolean_col_type(&m.1));
                let col_name_for_batch = active_col_meta
                    .as_ref()
                    .map(|m| m.0.clone())
                    .unwrap_or_else(|| tr("当前列", "current column").into());
                d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    .when(!enum_vals.is_empty(), |d2| {
                        d2.child(
                            div()
                                .px(px(10.0))
                                .py(px(3.0))
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(tr("选择枚举值", "Choose Enum Value")),
                        )
                        .children(enum_vals.into_iter().take(12).enumerate().map(
                            |(ei, ev)| {
                                let ev_click = ev.clone();
                                div()
                                    .id(("ctx-enum-val", ei))
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .text_size(t.fs_sm())
                                    .text_color(t.accent)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.data.ctx_menu.open = false;
                                        this.stage_cell_update(
                                            row_idx,
                                            col_idx,
                                            Some(ev_click.clone()),
                                            cx,
                                        );
                                        this.sync_inspector_for_active_cell(window, cx);
                                    }))
                                    .child(format!("• {ev}"))
                            },
                        ))
                        .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    })
                    .when(is_bool_col, |d2| {
                        d2.child(item(
                            "ctx-bool-true",
                            tr("设为 true", "Set to true").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.ctx_menu.open = false;
                                this.stage_cell_update(
                                    row_idx,
                                    col_idx,
                                    Some("true".to_string()),
                                    cx,
                                );
                                this.sync_inspector_for_active_cell(window, cx);
                            })),
                        ))
                        .child(item(
                            "ctx-bool-false",
                            tr("设为 false", "Set to false").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.ctx_menu.open = false;
                                this.stage_cell_update(
                                    row_idx,
                                    col_idx,
                                    Some("false".to_string()),
                                    cx,
                                );
                                this.sync_inspector_for_active_cell(window, cx);
                            })),
                        ))
                    })
                    .when(checked_count > 1, |d2| {
                        let col_label = col_name_for_batch.clone();
                        d2.child(
                            div()
                                .px(px(10.0))
                                .py(px(3.0))
                                .text_size(t.fs_xs())
                                .text_color(t.amber)
                                .child(tf!(
                                    "批量更新 {checked_count} 行的 {col_label}",
                                    "Batch update {col_label} ({checked_count} rows)"
                                )),
                        )
                        .child(item(
                            "ctx-batch-cur",
                            tr("批量设为当前单元格值", "Batch: Set Current Value").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                let cur_val = this
                                    .active_tab()
                                    .and_then(|tab| tab.table_state.as_ref())
                                    .and_then(|ts| ts.rows.cell(row_idx, col_idx))
                                    .map(str::to_owned);
                                this.batch_update_checked_rows_col(col_idx, cur_val, cx);
                            })),
                        ))
                        .child(item(
                            "ctx-batch-clip",
                            tr("批量设为剪贴板文本", "Batch: Set Clipboard Text").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                let Some(text) =
                                    cx.read_from_clipboard().and_then(|c| c.text())
                                else {
                                    this.show_toast(tr("剪贴板为空", "Clipboard is empty"), cx);
                                    return;
                                };
                                this.batch_update_checked_rows_col(col_idx, Some(text), cx);
                            })),
                        ))
                        .child(item(
                            "ctx-batch-null",
                            tr("批量设为 NULL", "Batch: Set NULL").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                this.batch_update_checked_rows_col(col_idx, None, cx);
                            })),
                        ))
                        .child(item(
                            "ctx-batch-now",
                            tr("批量设为当前时间 (NOW)", "Batch: Set NOW").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                let now =
                                    current_timestamp_for_timezone(&this.data.settings.timezone);
                                this.batch_update_checked_rows_col(col_idx, Some(now), cx);
                            })),
                        ))
                        .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    })
                    .child(item(
                        "ctx-paste-tsv",
                        tr(
                            "从剪贴板粘贴 TSV 新增行 (⌘V)",
                            "Paste TSV as New Rows (⌘V)",
                        )
                        .to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.ctx_menu.open = false;
                            if !this.paste_tsv_into_staged_rows(cx) {
                                this.show_toast(
                                    tr(
                                        "剪贴板不是多列/多行 TSV 表格数据",
                                        "Clipboard does not contain multi-column/row TSV data",
                                    ),
                                    cx,
                                );
                            }
                        })),
                    ))
                    .child(item(
                        "ctx-set-null",
                        tr("设为 NULL", "Set NULL").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.ctx_menu.open = false;
                            this.stage_cell_update(row_idx, col_idx, None, cx);
                        })),
                    ))
                    .child(item(
                        "ctx-set-empty",
                        tr("设为空字符串 ''", "Set Empty String ''").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.ctx_menu.open = false;
                            this.stage_cell_update(row_idx, col_idx, Some(String::new()), cx);
                        })),
                    ))
                    .child(item(
                        "ctx-set-now",
                        tr("设为当前时间 (NOW)", "Set Current Time (NOW)").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.ctx_menu.open = false;
                            let now = current_timestamp_for_timezone(&this.data.settings.timezone);
                            this.stage_cell_update(row_idx, col_idx, Some(now), cx);
                        })),
                    ))
                    .child(item(
                        "ctx-set-uuid",
                        tr("生成 UUID v4", "Generate UUID v4").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.ctx_menu.open = false;
                            let id = uuid::Uuid::new_v4().to_string();
                            this.stage_cell_update(row_idx, col_idx, Some(id), cx);
                        })),
                    ))
                    .child(item(
                        "ctx-clone-row",
                        tr("克隆该行", "Duplicate Row").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.ctx_menu.open = false;
                            this.duplicate_table_row(row_idx, cx);
                        })),
                    ))
                    .child(item(
                        "ctx-del-row",
                        tr("删除该行", "Delete Row").to_string(),
                        true,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.ctx_menu.open = false;
                            let staged_snapshot = this.data.staged_changes.clone();
                            let tab_id = this.data.active_tab_id.clone();
                            if let Some(ts) =
                                this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                            {
                                if row_idx < ts.rows.len()
                                    && !ts.deleted_rows.contains(&row_idx)
                                    && !ts.cancelled_added_rows.contains(&row_idx)
                                {
                                    let schema = ts.schema.clone();
                                    let table = ts.table.clone();
                                    if ts.added_rows.remove(&row_idx) {
                                        ts.cancelled_added_rows.insert(row_idx);
                                        ts.checked_rows.remove(&row_idx);
                                        ts.data_revision = ts.data_revision.wrapping_add(1);
                                        if ts.editing_cell.is_some_and(|(r, _)| r == row_idx) {
                                            ts.editing_cell = None;
                                        }
                                        if ts.selected_row == row_idx {
                                            if let Some(&first_vis) =
                                                compute_displayed_table_rows(ts).first()
                                            {
                                                ts.selected_row = first_vis;
                                            }
                                        }
                                        this.data.staged_changes.retain(|c| {
                                            !(c.tab_id == tab_id
                                                && c.schema == schema
                                                && c.table == table
                                                && c.row_idx == row_idx
                                                && matches!(c.kind, StagedChangeKind::Insert { .. }))
                                        });
                                        this.show_toast(
                                            tr("已取消该新增行", "New row cancelled"),
                                            cx,
                                        );
                                        cx.notify();
                                        return;
                                    }
                                    let row_vec = ts
                                        .rows
                                        .get(row_idx)
                                        .map(|r| r.to_owned_vec())
                                        .unwrap_or_default();
                                    let Some((pk_col, pk_val, extra_pk)) =
                                        StagedChange::extract_row_pks(
                                            &ts.columns,
                                            &row_vec,
                                            &tab_id,
                                            &schema,
                                            &table,
                                            row_idx,
                                            &staged_snapshot,
                                        )
                                    else {
                                        this.show_toast(
                                            tr(
                                                "当前表没有主键，暂不支持网格删除（请使用 SQL 删除）",
                                                "Table has no primary key; grid delete is unavailable (use SQL)",
                                            ),
                                            cx,
                                        );
                                        return;
                                    };
                                    ts.deleted_rows.insert(row_idx);
                                    this.data.staged_changes.push(StagedChange {
                                        tab_id,
                                        schema,
                                        table,
                                        row_idx,
                                        pk_col,
                                        pk_val,
                                        extra_pk,
                                        kind: StagedChangeKind::Delete,
                                    });
                                    this.show_toast(
                                        tr("已标记删除该行", "Row marked for deletion"),
                                        cx,
                                    );
                                }
                            }
                            cx.notify();
                        })),
                    ))
            });

        div()
            .id("cell-ctx-menu")
            .absolute()
            .left(px(menu_left))
            .top(px(menu_top))
            .w(px(214.0))
            .rounded(px(9.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border_strong)
            .shadow_lg()
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_content)
            .into_any_element()
    }
}

pub(super) fn rebind_preserved_inserts(
    tab_id: &str,
    schema: &str,
    table: &str,
    columns: &[ColumnDef],
    rows: &mut crate::adapter::RowStore,
    added_rows: &mut HashSet<usize>,
    staged_changes: &mut Vec<StagedChange>,
) -> (usize, bool) {
    let mut had_non_insert_staged = false;
    staged_changes.retain(|c| {
        if c.tab_id == tab_id && !matches!(c.kind, StagedChangeKind::Insert { .. }) {
            had_non_insert_staged = true;
            false
        } else {
            true
        }
    });
    let mut preserved = 0usize;
    for change in staged_changes.iter_mut() {
        if change.tab_id == tab_id && change.schema == schema && change.table == table {
            if let StagedChangeKind::Insert { values } = &change.kind {
                let row: Vec<Option<String>> = columns
                    .iter()
                    .map(|col| {
                        values
                            .get(&col.name)
                            .cloned()
                            .unwrap_or_else(|| col.default_expr.clone())
                    })
                    .collect();
                let new_idx = rows.len();
                rows.push(row);
                added_rows.insert(new_idx);
                change.row_idx = new_idx;
                preserved += 1;
            }
        }
    }
    (preserved, had_non_insert_staged)
}

pub(super) fn format_staged_bar_labels(
    changes: &[StagedChange],
) -> (String, String, &'static str) {
    let mut inserts = 0usize;
    let mut updates = 0usize;
    let mut deletes = 0usize;
    for c in changes {
        match c.kind {
            StagedChangeKind::Insert { .. } => inserts += 1,
            StagedChangeKind::Update { .. } => updates += 1,
            StagedChangeKind::Delete => deletes += 1,
        }
    }
    let summary = if inserts > 0 && updates == 0 && deletes == 0 {
        tf!("● {inserts} 行待提交新增", "● {inserts} staged inserts")
    } else {
        let total = changes.len();
        tf!("● {total} 项待提交修改", "● {total} staged changes")
    };
    let mut parts = Vec::new();
    if inserts > 0 {
        parts.push(tf!("新增 {inserts}", "+{inserts} insert"));
    }
    if updates > 0 {
        parts.push(tf!("修改 {updates}", "{updates} update"));
    }
    if deletes > 0 {
        parts.push(tf!("删除 {deletes}", "{deletes} delete"));
    }
    let detail = if parts.len() > 1 {
        parts.join(" · ")
    } else {
        String::new()
    };
    let locate_label = if inserts > 0 && updates == 0 && deletes == 0 {
        tr("定位新增行", "Locate New Row")
    } else {
        tr("定位修改", "Locate Change")
    };
    (summary, detail, locate_label)
}

pub(super) fn is_inline_editable_col(col: &ColumnDef) -> bool {
    let dt = col.data_type.trim().to_ascii_lowercase();
    !is_boolean_col_type(&dt) && !matches!(dt.as_str(), "json" | "jsonb" | "array")
}

pub(super) fn pick_initial_insert_col(
    columns: &[ColumnDef],
    hidden_cols: &HashSet<String>,
    edited_values: Option<&BTreeMap<String, Option<String>>>,
) -> usize {
    let visible: Vec<usize> = columns
        .iter()
        .enumerate()
        .filter(|(_, c)| !hidden_cols.contains(&c.name))
        .map(|(i, _)| i)
        .collect();
    if visible.is_empty() {
        return 0;
    }
    let is_unedited = |i: usize| {
        edited_values.is_none_or(|vals| !vals.contains_key(&columns[i].name))
    };
    // 1. Required, unedited, no default, non-auto PK
    if let Some(&idx) = visible.iter().find(|&&i| {
        let c = &columns[i];
        !is_auto_generated_pk(c) && c.default_expr.is_none() && !c.nullable && is_unedited(i)
    }) {
        return idx;
    }
    // 2. Unedited, no default, non-auto PK
    if let Some(&idx) = visible.iter().find(|&&i| {
        let c = &columns[i];
        !is_auto_generated_pk(c) && c.default_expr.is_none() && is_unedited(i)
    }) {
        return idx;
    }
    // 3. Unedited, non-auto PK
    if let Some(&idx) = visible.iter().find(|&&i| {
        let c = &columns[i];
        !is_auto_generated_pk(c) && is_unedited(i)
    }) {
        return idx;
    }
    // 4. Non-auto PK
    if let Some(&idx) = visible.iter().find(|&&i| !is_auto_generated_pk(&columns[i])) {
        return idx;
    }
    visible[0]
}

pub(super) fn reveal_table_cell(
    ts: &TableTabState,
    row_idx: usize,
    col_idx: usize,
    pin_top: bool,
) {
    let displayed = compute_displayed_table_rows(ts);
    if let Some(vis_row) = displayed.iter().position(|&r| r == row_idx) {
        let strategy = if pin_top {
            gpui::ScrollStrategy::Top
        } else {
            gpui::ScrollStrategy::Nearest
        };
        ts.vertical_scroll.scroll_to_item(vis_row, strategy);
    }
    let mut left = ROW_NUMBER_WIDTH;
    let mut width = 0.0;
    for (i, col) in ts.columns.iter().enumerate() {
        if ts.hidden_cols.contains(&col.name) {
            continue;
        }
        let w = column_width(ts, col);
        if i == col_idx {
            width = w;
            break;
        }
        left += w;
    }
    if width > 0.0 {
        let viewport = f32::from(ts.horizontal_scroll.bounds().size.width);
        if viewport > 0.0 {
            let offset = ts.horizontal_scroll.offset();
            let visible_left = -f32::from(offset.x);
            let target = visible_left.clamp((left + width - viewport).min(left), left);
            if target != visible_left {
                ts.horizontal_scroll
                    .set_offset(gpui::point(px(-target.max(0.0)), offset.y));
            }
        }
    }
}

pub(super) fn compute_displayed_table_rows(ts: &TableTabState) -> Vec<usize> {
    let needle = ts.grid_search_query.trim();
    if ts.grid_search_open && ts.grid_search_filter_rows && !needle.is_empty() {
        let visible_cols: Vec<usize> = ts
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
            .map(|(i, _)| i)
            .collect();
        let matched_rows: Vec<usize> =
            collect_grid_search_matches(&ts.rows, &visible_cols, needle)
                .into_iter()
                .map(|(r, _)| r)
                .collect();
        build_displayed_table_rows(
            ts.rows.len(),
            &ts.added_rows,
            &ts.cancelled_added_rows,
            Some(&matched_rows),
        )
    } else {
        build_displayed_table_rows(
            ts.rows.len(),
            &ts.added_rows,
            &ts.cancelled_added_rows,
            None,
        )
    }
}

fn extract_ctx_copy_rows(
    app: &VeloDbApp,
    is_sql: bool,
    row_idx: usize,
) -> Option<(
    Vec<String>,
    Option<Vec<String>>,
    Vec<Vec<Option<String>>>,
    Option<(String, String, Vec<ColumnDef>)>,
)> {
    if is_sql {
        let res = app
            .active_tab()
            .and_then(|t| t.sql_state.as_ref())
            .and_then(|ss| ss.active_result())?;
        let row = res.rows.get(row_idx)?.to_owned_vec();
        let types = (!res.column_types.is_empty()).then(|| res.column_types.clone());
        Some((res.columns.clone(), types, vec![row], None))
    } else {
        let ts = app.active_tab().and_then(|t| t.table_state.as_ref())?;
        let use_checked = ts.checked_rows.len() > 1 || ts.checked_rows.contains(&row_idx);
        let indices: Vec<usize> = if use_checked {
            let mut v: Vec<usize> = ts.checked_rows.iter().copied().collect();
            v.sort_unstable();
            v
        } else {
            vec![row_idx]
        };
        let rows: Vec<Vec<Option<String>>> = indices
            .into_iter()
            .filter_map(|ri| ts.rows.get(ri).map(|r| r.to_owned_vec()))
            .collect();
        if rows.is_empty() {
            return None;
        }
        let cols: Vec<String> = ts.columns.iter().map(|c| c.name.clone()).collect();
        let types: Vec<String> = ts.columns.iter().map(|c| c.data_type.clone()).collect();
        Some((
            cols,
            Some(types),
            rows,
            Some((ts.schema.clone(), ts.table.clone(), ts.columns.to_vec())),
        ))
    }
}

pub(crate) fn next_sort_state(
    current_col: Option<&str>,
    current_asc: bool,
    clicked_col: &str,
) -> (Option<String>, bool) {
    if current_col == Some(clicked_col) {
        if current_asc {
            (Some(clicked_col.to_string()), false)
        } else {
            (None, true)
        }
    } else {
        (Some(clicked_col.to_string()), true)
    }
}

pub(crate) fn next_limit_step(current: usize) -> usize {
    match current {
        0..=49 => 50,
        50..=99 => 100,
        100..=199 => 200,
        200..=499 => 500,
        500..=999 => 1000,
        1000..=1999 => 2000,
        _ => 50,
    }
}

pub(crate) fn compute_auto_fit_col_width(
    col_name: &str,
    data_type: &str,
    rows: &crate::adapter::RowStore,
    col_idx: usize,
) -> f32 {
    let badge = compact_type_badge_label(data_type);
    let header_chars = col_name.chars().count() + badge.chars().count().min(14) + 6;
    let mut max_chars = header_chars;
    for row in rows.iter().take(200) {
        if let Some(val) = row.cell(col_idx) {
            let line_len = val
                .lines()
                .next()
                .map(|l| l.trim().chars().count())
                .unwrap_or(0)
                .min(60);
            if line_len > max_chars {
                max_chars = line_len;
            }
        }
    }
    ((max_chars as f32) * 7.6 + 34.0).clamp(90.0, 460.0)
}

pub(super) struct GridSearchNeedle {
    lower: String,
    ascii: bool,
}

impl GridSearchNeedle {
    pub(super) fn new(query: &str) -> Option<Self> {
        let query = query.trim();
        if query.is_empty() {
            return None;
        }
        let lower = query.to_lowercase();
        // Classify the folded needle: e.g. the Kelvin sign folds to ASCII 'k'.
        let ascii = lower.is_ascii();
        Some(Self { lower, ascii })
    }

    pub(super) fn matches(&self, cell: Option<&str>) -> bool {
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
            // Lowercasing ASCII cannot produce a Unicode match. Avoid allocating for these cells.
            !value.is_ascii() && value.to_lowercase().contains(&self.lower)
        }
    }
}

pub(crate) fn collect_grid_search_matches(
    rows: &crate::adapter::RowStore,
    visible_cols: &[usize],
    query: &str,
) -> Vec<(usize, usize)> {
    let Some(needle) = GridSearchNeedle::new(query) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    for (ri, row) in rows.iter().enumerate() {
        for &ci in visible_cols {
            if needle.matches(row.cell(ci)) {
                hits.push((ri, ci));
            }
        }
    }
    hits
}

pub(crate) fn current_timestamp_for_timezone(timezone: &str) -> String {
    if timezone.eq_ignore_ascii_case("local") {
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    } else {
        chrono::Utc::now().format("%Y-%m-%d %H:%M:%S").to_string()
    }
}

fn is_auto_generated_pk(col: &ColumnDef) -> bool {
    if !col.is_pk {
        return false;
    }
    if col.is_auto_increment {
        return true;
    }
    let dt = col.data_type.trim().to_ascii_lowercase();
    if dt.contains("serial") {
        return true;
    }
    if let Some(def) = col.default_expr.as_deref() {
        let d = def.to_ascii_lowercase();
        if d.contains("nextval(")
            || d.contains("auto_increment")
            || d.contains("autoincrement")
            || d.contains("identity")
            || d.contains("gen_random_uuid")
            || d.contains("uuid_generate")
        {
            return true;
        }
    }
    false
}

pub(crate) fn build_duplicated_row(
    columns: &[ColumnDef],
    source_row: &[Option<String>],
) -> (Vec<Option<String>>, BTreeMap<String, Option<String>>) {
    let mut new_row = Vec::with_capacity(columns.len());
    let mut insert_values = BTreeMap::new();
    for (idx, col) in columns.iter().enumerate() {
        if is_auto_generated_pk(col) {
            new_row.push(col.default_expr.clone());
            continue;
        }
        let val = source_row.get(idx).cloned().unwrap_or(None);
        insert_values.insert(col.name.clone(), val.clone());
        new_row.push(val);
    }
    (new_row, insert_values)
}

pub(crate) fn json_value_for_cell(
    val: Option<&str>,
    data_type: Option<&str>,
) -> serde_json::Value {
    let Some(raw) = val else {
        return serde_json::Value::Null;
    };
    let trimmed = raw.trim();
    if let Some(dt) = data_type {
        if is_bool_type(dt) {
            match trimmed.to_ascii_lowercase().as_str() {
                "true" | "t" | "1" => return serde_json::Value::Bool(true),
                "false" | "f" | "0" => return serde_json::Value::Bool(false),
                _ => {}
            }
        }
        if is_int_type(dt) || is_clickhouse_numeric_type(dt) || is_numeric_type(dt) {
            if let Ok(i) = trimmed.parse::<i64>() {
                return serde_json::Value::Number(i.into());
            }
            if let Ok(u) = trimmed.parse::<u64>() {
                return serde_json::Value::Number(u.into());
            }
            if let Ok(f) = trimmed.parse::<f64>() {
                if let Some(n) = serde_json::Number::from_f64(f) {
                    return serde_json::Value::Number(n);
                }
            }
        }
        if is_json_type(dt) || dt.eq_ignore_ascii_case("object") {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) {
                return parsed;
            }
        }
    } else if (trimmed.starts_with('{') && trimmed.ends_with('}'))
        || (trimmed.starts_with('[') && trimmed.ends_with(']'))
    {
        if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(trimmed) {
            return parsed;
        }
    }
    serde_json::Value::String(raw.to_string())
}

pub(crate) fn format_rows_as_json(
    columns: &[String],
    col_types: Option<&[String]>,
    rows: &[&Vec<Option<String>>],
) -> String {
    let row_to_obj = |row: &Vec<Option<String>>| -> serde_json::Value {
        let mut map = serde_json::Map::new();
        for (i, col_name) in columns.iter().enumerate() {
            let cell = row.get(i).and_then(|v| v.as_deref());
            let dt = col_types.and_then(|ts| ts.get(i)).map(String::as_str);
            map.insert(col_name.clone(), json_value_for_cell(cell, dt));
        }
        serde_json::Value::Object(map)
    };
    if rows.len() == 1 {
        serde_json::to_string_pretty(&row_to_obj(rows[0])).unwrap_or_default()
    } else {
        let arr: Vec<serde_json::Value> = rows.iter().map(|r| row_to_obj(r)).collect();
        serde_json::to_string_pretty(&arr).unwrap_or_default()
    }
}

fn csv_escape_field(cell: &str) -> String {
    if cell.contains(',') || cell.contains('"') || cell.contains('\n') || cell.contains('\r') {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

pub(crate) fn format_rows_as_csv(
    columns: &[String],
    rows: &[&Vec<Option<String>>],
) -> String {
    let mut lines = Vec::with_capacity(rows.len() + 1);
    lines.push(
        columns
            .iter()
            .map(|c| csv_escape_field(c))
            .collect::<Vec<_>>()
            .join(","),
    );
    for row in rows {
        let cells: Vec<String> = (0..columns.len())
            .map(|i| {
                row.get(i)
                    .and_then(|v| v.as_deref())
                    .map(csv_escape_field)
                    .unwrap_or_default()
            })
            .collect();
        lines.push(cells.join(","));
    }
    lines.join("\n")
}

pub(crate) fn format_rows_as_tsv(
    columns: &[String],
    rows: &[&Vec<Option<String>>],
) -> String {
    let sanitize = |s: &str| s.replace('\t', " ").replace('\r', "").replace('\n', " ");
    let mut lines = Vec::with_capacity(rows.len() + 1);
    lines.push(
        columns
            .iter()
            .map(|c| sanitize(c))
            .collect::<Vec<_>>()
            .join("\t"),
    );
    for row in rows {
        let cells: Vec<String> = (0..columns.len())
            .map(|i| {
                row.get(i)
                    .and_then(|v| v.as_deref())
                    .map(sanitize)
                    .unwrap_or_default()
            })
            .collect();
        lines.push(cells.join("\t"));
    }
    lines.join("\n")
}

fn sql_literal_for_col(driver: DbDriver, data_type: Option<&str>, cell: &Option<String>) -> String {
    if let (Some(dt), Some(raw)) = (data_type, cell.as_deref()) {
        let trimmed = raw.trim();
        if (is_int_type(dt) || is_numeric_type(dt) || is_clickhouse_numeric_type(dt))
            && !trimmed.is_empty()
            && trimmed.parse::<f64>().is_ok_and(f64::is_finite)
        {
            return trimmed.to_string();
        }
        if is_bool_type(dt) {
            let is_mssql = driver == DbDriver::Sqlserver;
            match trimmed.to_ascii_lowercase().as_str() {
                "true" | "t" => return if is_mssql { "1" } else { "TRUE" }.to_string(),
                "false" | "f" => return if is_mssql { "0" } else { "FALSE" }.to_string(),
                _ => {}
            }
        }
    }
    driver.sql_literal(cell)
}

pub(crate) fn format_rows_as_insert_sql(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[String],
    col_types: Option<&[String]>,
    rows: &[&Vec<Option<String>>],
) -> String {
    if columns.is_empty() || rows.is_empty() {
        return String::new();
    }
    let q_tbl = if schema.trim().is_empty() || driver == DbDriver::Sqlite {
        driver.quote_ident(table)
    } else {
        format!("{}.{}", driver.quote_ident(schema), driver.quote_ident(table))
    };
    let cols_sql = columns
        .iter()
        .map(|c| driver.quote_ident(c))
        .collect::<Vec<_>>()
        .join(", ");
    rows.iter()
        .map(|row| {
            let vals = columns
                .iter()
                .enumerate()
                .map(|(ci, _)| {
                    let dt = col_types.and_then(|ts| ts.get(ci)).map(String::as_str);
                    sql_literal_for_col(driver, dt, row.get(ci).unwrap_or(&None))
                })
                .collect::<Vec<_>>()
                .join(", ");
            format!("INSERT INTO {q_tbl} ({cols_sql}) VALUES ({vals});")
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn format_rows_as_update_sql(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[ColumnDef],
    rows: &[&Vec<Option<String>>],
) -> String {
    if columns.is_empty() || rows.is_empty() {
        return String::new();
    }
    let q_tbl = if schema.trim().is_empty() || driver == DbDriver::Sqlite {
        driver.quote_ident(table)
    } else {
        format!("{}.{}", driver.quote_ident(schema), driver.quote_ident(table))
    };
    let pk_indices: Vec<usize> = columns
        .iter()
        .enumerate()
        .filter_map(|(i, c)| c.is_pk.then_some(i))
        .collect();
    let has_pk = !pk_indices.is_empty();
    let set_indices: Vec<usize> = if has_pk {
        let non_pk: Vec<usize> = (0..columns.len())
            .filter(|i| !columns[*i].is_pk)
            .collect();
        if non_pk.is_empty() {
            (0..columns.len()).collect()
        } else {
            non_pk
        }
    } else {
        (0..columns.len()).collect()
    };

    let mut out = Vec::new();
    if !has_pk {
        out.push(
            tr(
                "-- 注意：表无主键，WHERE 条件已按全列匹配生成",
                "-- Note: table has no primary key; WHERE clause matches all columns",
            )
            .to_string(),
        );
    }
    for row in rows {
        let set_clause = set_indices
            .iter()
            .map(|&ci| {
                let col = &columns[ci];
                let lit = sql_literal_for_col(
                    driver,
                    Some(&col.data_type),
                    row.get(ci).unwrap_or(&None),
                );
                format!("{} = {lit}", driver.quote_ident(&col.name))
            })
            .collect::<Vec<_>>()
            .join(", ");
        let where_indices = if has_pk { &pk_indices } else { &set_indices };
        let where_clause = where_indices
            .iter()
            .map(|&ci| {
                let col = &columns[ci];
                let val = row.get(ci).unwrap_or(&None);
                match val {
                    None => format!("{} IS NULL", driver.quote_ident(&col.name)),
                    Some(_) => {
                        let lit = sql_literal_for_col(driver, Some(&col.data_type), val);
                        format!("{} = {lit}", driver.quote_ident(&col.name))
                    }
                }
            })
            .collect::<Vec<_>>()
            .join(" AND ");
        if driver == DbDriver::Clickhouse {
            out.push(format!(
                "ALTER TABLE {q_tbl} UPDATE {set_clause} WHERE {where_clause};"
            ));
        } else {
            out.push(format!("UPDATE {q_tbl} SET {set_clause} WHERE {where_clause};"));
        }
    }
    out.join("\n")
}

fn format_loaded_row_summary(
    rows_len: usize,
    page: usize,
    limit: usize,
    has_next_page: bool,
    has_where: bool,
    total_estimate: i64,
    elapsed_ms: f64,
) -> String {
    let seen_total = page.saturating_mul(limit).saturating_add(rows_len);
    if !has_next_page {
        if page == 0 {
            let total_s = format_thousands(seen_total as i64);
            tf!(
                "共 {total_s} 行 · {elapsed_ms:.1} ms",
                "{total_s} rows · {elapsed_ms:.1} ms"
            )
        } else if rows_len == 0 {
            tf!(
                "当前页无数据 · {elapsed_ms:.1} ms",
                "No rows on this page · {elapsed_ms:.1} ms"
            )
        } else {
            let total_s = format_thousands(seen_total as i64);
            tf!(
                "显示 {rows_len} 行 / 共 {total_s} 行 · {elapsed_ms:.1} ms",
                "Showing {rows_len} / {total_s} rows · {elapsed_ms:.1} ms"
            )
        }
    } else if !has_where && total_estimate > seen_total as i64 {
        let est_s = format_thousands(total_estimate);
        tf!(
            "显示 {rows_len} 行 / 约 {est_s} 行 · {elapsed_ms:.1} ms",
            "Showing {rows_len} / ~{est_s} rows · {elapsed_ms:.1} ms"
        )
    } else {
        tf!(
            "显示 {rows_len} 行 · {elapsed_ms:.1} ms",
            "Showing {rows_len} rows · {elapsed_ms:.1} ms"
        )
    }
}

fn format_thousands(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if n < 0 {
        out.push('-');
    }
    out.chars().rev().collect()
}

pub(crate) fn build_filter_builder_where(
    driver: DbDriver,
    columns: &[ColumnDef],
    specs: &[(String, FilterOp, String)],
    match_all: bool,
) -> String {
    let mut clauses = Vec::new();
    for (col_name, op, raw_val) in specs {
        let q_col = driver.quote_ident(col_name);
        let col_type = columns
            .iter()
            .find(|c| c.name == *col_name)
            .map(|c| c.data_type.as_str())
            .unwrap_or("");
        let is_num_col = is_numeric_type(col_type) || is_clickhouse_numeric_type(col_type);
        let format_scalar = |v: &str| -> String {
            let trimmed = v.trim();
            if is_num_col && trimmed.parse::<f64>().is_ok_and(f64::is_finite) {
                trimmed.to_string()
            } else {
                driver.sql_literal(&Some(trimmed.to_string()))
            }
        };

        let val = raw_val.trim();
        let clause = match op {
            FilterOp::IsNull => format!("{q_col} IS NULL"),
            FilterOp::IsNotNull => format!("{q_col} IS NOT NULL"),
            FilterOp::Eq
            | FilterOp::Ne
            | FilterOp::Gt
            | FilterOp::Gte
            | FilterOp::Lt
            | FilterOp::Lte => {
                if val.is_empty() {
                    continue;
                }
                let sym = match op {
                    FilterOp::Eq => "=",
                    FilterOp::Ne => "!=",
                    FilterOp::Gt => ">",
                    FilterOp::Gte => ">=",
                    FilterOp::Lt => "<",
                    FilterOp::Lte => "<=",
                    _ => unreachable!(),
                };
                format!("{q_col} {sym} {}", format_scalar(val))
            }
            FilterOp::Contains | FilterOp::StartsWith => {
                if val.is_empty() {
                    continue;
                }
                let escaped = val
                    .replace('\\', "\\\\")
                    .replace('\'', "''")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                let pat = if matches!(op, FilterOp::Contains) {
                    format!("'%{escaped}%'")
                } else {
                    format!("'{escaped}%'")
                };
                if driver.is_postgres() {
                    format!("CAST({q_col} AS TEXT) ILIKE {pat} ESCAPE '\\'")
                } else if driver == DbDriver::Clickhouse {
                    let safe = val.replace('\\', "\\\\").replace('\'', "''");
                    if matches!(op, FilterOp::Contains) {
                        format!("positionCaseInsensitive(toString({q_col}), '{safe}') > 0")
                    } else {
                        format!("startsWith(toString({q_col}), '{safe}')")
                    }
                } else if driver.is_mysql_family() {
                    format!("CAST({q_col} AS CHAR) LIKE {pat}")
                } else {
                    format!("CAST({q_col} AS TEXT) LIKE {pat} ESCAPE '\\'")
                }
            }
            FilterOp::InList => {
                let items: Vec<String> = val
                    .split(',')
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .map(format_scalar)
                    .collect();
                if items.is_empty() {
                    continue;
                }
                format!("{q_col} IN ({})", items.join(", "))
            }
        };
        clauses.push(clause);
    }
    clauses.join(if match_all { " AND " } else { " OR " })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_columns_keep_geometry_and_source_indices_across_a_scroll_jump() {
        // Column 1 is hidden, column 3 was resized. The gutter always precedes column 0.
        let widths = [(0, 90.), (2, 60.), (3, 280.), (4, 80.), (5, 70.), (6, 100.)];
        let columns = GridColumns::new(px(44.), widths.into_iter().map(|(i, w)| (i, px(w))));
        assert_eq!(columns.width, px(724.));
        let first = columns.visible_at(px(0.), px(134.));
        assert_eq!(
            first.cells.iter().map(|c| c.index).collect::<Vec<_>>(),
            [0, 2]
        );
        assert_eq!(first.leading_space, px(0.));

        let last = columns.visible_at(px(554.), px(170.));
        assert_eq!(
            last.cells.iter().map(|c| c.index).collect::<Vec<_>>(),
            [4, 5, 6]
        );
        assert_eq!(last.leading_space + px(44.), px(474.));
        let partial = columns.visible_at(px(430.), px(80.));
        assert_eq!(
            partial.cells.iter().map(|c| c.index).collect::<Vec<_>>(),
            [2, 3, 4, 5]
        );
    }

    #[test]
    fn empty_grid_keeps_its_gutter_and_a_wide_viewport_includes_every_column() {
        let empty = GridColumns::new(px(44.), std::iter::empty());
        assert_eq!(empty.width, px(44.));
        assert!(empty.visible_at(px(0.), px(800.)).cells.is_empty());
        let columns = GridColumns::new(px(0.), (0..3).map(|i| (i, px(160.))));
        let visible = columns.visible_at(px(0.), px(800.));
        assert_eq!(visible.cells.len(), 3);
        assert_eq!(visible.leading_space, px(0.));
    }

    #[test]
    fn extracts_redis_row_from_json_document_column() {
        let cols = vec![crate::adapter::ColumnDef {
            name: "document".into(),
            data_type: "JSON".into(),
            is_pk: false,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: true,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }];
        let row = vec![Some(
            r#"{"key":"session:42","type":"hash","ttl":120}"#.into(),
        )];
        let info = parse_redis_row_info(&cols, &row).expect("redis row");
        assert_eq!(info, ("session:42".into(), "hash".into(), "120".into()));
        assert!(is_clickhouse_numeric_type("Nullable(UInt64)"));
        assert!(!is_clickhouse_numeric_type("String"));
        assert!(is_bool_type("boolean"));
        assert!(is_int_type("BIGINT(20)"));
        assert!(is_numeric_type("decimal(10,2)"));
        assert_eq!(format_redis_ttl("-1"), "永久");
        assert_eq!(format_redis_ttl("125"), "2m 5s");
        assert_eq!(format_redis_ttl("3665"), "1h 1m");
    }

    #[test]
    fn builds_visual_filter_builder_where_clause_per_driver() {
        let col = |name: &str, data_type: &str| ColumnDef {
            name: name.into(),
            data_type: data_type.into(),
            is_pk: name == "id",
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: true,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        };
        let cols = vec![
            col("id", "bigint"),
            col("email", "varchar(255)"),
            col("status", "varchar(32)"),
            col("deleted_at", "timestamp"),
        ];
        let specs = vec![
            ("id".into(), FilterOp::Gte, "100".into()),
            ("email".into(), FilterOp::Contains, "alice".into()),
            ("status".into(), FilterOp::InList, "active, pending".into()),
            ("deleted_at".into(), FilterOp::IsNull, String::new()),
        ];

        let pg = build_filter_builder_where(DbDriver::Postgres, &cols, &specs, true);
        assert_eq!(
            pg,
            "\"id\" >= 100 AND CAST(\"email\" AS TEXT) ILIKE '%alice%' ESCAPE '\\' AND \"status\" IN ('active', 'pending') AND \"deleted_at\" IS NULL"
        );

        let my_or = build_filter_builder_where(
            DbDriver::Mysql,
            &cols,
            &[
                ("id".into(), FilterOp::Eq, "42".into()),
                ("email".into(), FilterOp::StartsWith, "bob".into()),
            ],
            false,
        );
        assert_eq!(
            my_or,
            "`id` = 42 OR CAST(`email` AS CHAR) LIKE 'bob%'"
        );
    }

    #[test]
    fn formats_loaded_row_summary_with_exact_or_estimated_total() {
        // Single page (exact total)
        assert_eq!(
            format_loaded_row_summary(42, 0, 100, false, false, 42, 3.2),
            "共 42 行 · 3.2 ms"
        );
        // Last page after paging (exact total)
        assert_eq!(
            format_loaded_row_summary(42, 1, 100, false, false, 142, 4.1),
            "显示 42 行 / 共 142 行 · 4.1 ms"
        );
        // Multi-page without filter and valid estimate
        assert_eq!(
            format_loaded_row_summary(100, 0, 100, true, false, 150_000, 5.0),
            "显示 100 行 / 约 150,000 行 · 5.0 ms"
        );
        // Multi-page with filter hides unfiltered table estimate
        assert_eq!(
            format_loaded_row_summary(100, 0, 100, true, true, 150_000, 5.0),
            "显示 100 行 · 5.0 ms"
        );
        // Multi-page with missing or stale estimate <= seen_total
        assert_eq!(
            format_loaded_row_summary(100, 0, 100, true, false, 0, 5.0),
            "显示 100 行 · 5.0 ms"
        );
        assert_eq!(
            format_loaded_row_summary(100, 0, 100, true, false, 100, 5.0),
            "显示 100 行 · 5.0 ms"
        );
        // Out-of-bounds empty page does not fabricate a total count
        assert_eq!(
            format_loaded_row_summary(0, 5, 100, false, false, 100, 2.3),
            "当前页无数据 · 2.3 ms"
        );
    }

    #[test]
    fn formats_rows_for_rich_copy_as_json_csv_tsv_insert_and_update() {
        let col = |name: &str, data_type: &str, is_pk: bool, default_expr: Option<&str>| ColumnDef {
            name: name.into(),
            data_type: data_type.into(),
            is_pk,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: !is_pk,
            default_expr: default_expr.map(str::to_string),
            comment: None,
            enum_values: Vec::new(),
        };
        let col_defs = vec![
            col("id", "bigint", true, Some("nextval('users_id_seq')")),
            col("name", "varchar(64)", false, None),
            col("active", "boolean", false, None),
            col("meta", "jsonb", false, None),
        ];
        let cols: Vec<String> = col_defs.iter().map(|c| c.name.clone()).collect();
        let types: Vec<String> = col_defs.iter().map(|c| c.data_type.clone()).collect();
        let r1 = vec![
            Some("42".into()),
            Some("Alice, \"A\"".into()),
            Some("true".into()),
            Some(r#"{"tier":1}"#.into()),
        ];
        let r2 = vec![Some("43".into()), Some("Bob\tB".into()), Some("false".into()), None];

        // Single-row JSON preserves types
        let json1 = format_rows_as_json(&cols, Some(&types), &[&r1]);
        let parsed1: serde_json::Value = serde_json::from_str(&json1).unwrap();
        assert_eq!(parsed1["id"], serde_json::json!(42));
        assert_eq!(parsed1["active"], serde_json::json!(true));
        assert_eq!(parsed1["meta"], serde_json::json!({"tier": 1}));

        // Multi-row JSON outputs an array
        let json2 = format_rows_as_json(&cols, Some(&types), &[&r1, &r2]);
        let parsed2: serde_json::Value = serde_json::from_str(&json2).unwrap();
        assert_eq!(parsed2.as_array().unwrap().len(), 2);
        assert!(parsed2[1]["meta"].is_null());

        // CSV & TSV escaping
        let csv = format_rows_as_csv(&cols, &[&r1, &r2]);
        assert!(csv.contains("\"Alice, \"\"A\"\"\""));
        let tsv = format_rows_as_tsv(&cols, &[&r2]);
        assert!(tsv.contains("43\tBob B\tfalse\t"));

        // INSERT & UPDATE SQL generation
        let insert_sql =
            format_rows_as_insert_sql(DbDriver::Postgres, "public", "users", &cols, Some(&types), &[&r1]);
        assert_eq!(
            insert_sql,
            "INSERT INTO \"public\".\"users\" (\"id\", \"name\", \"active\", \"meta\") VALUES (42, 'Alice, \"A\"', TRUE, '{\"tier\":1}');"
        );
        let update_sql = format_rows_as_update_sql(DbDriver::Postgres, "public", "users", &col_defs, &[&r1]);
        assert_eq!(
            update_sql,
            "UPDATE \"public\".\"users\" SET \"name\" = 'Alice, \"A\"', \"active\" = TRUE, \"meta\" = '{\"tier\":1}' WHERE \"id\" = 42;"
        );

        // Duplicated row omits auto-generated PK so DB assigns a fresh key
        let (dup_row, insert_map) = build_duplicated_row(&col_defs, &r1);
        assert_eq!(dup_row[0].as_deref(), Some("nextval('users_id_seq')"));
        assert!(!insert_map.contains_key("id"));
        assert_eq!(insert_map.get("name"), Some(&Some("Alice, \"A\"".into())));

        // Dialect-specific boolean (SQL Server BIT -> 1/0) and MySQL unsigned integers
        assert!(is_int_type("bigint unsigned"));
        assert!(is_int_type("int(11) unsigned"));
        assert!(is_numeric_type("decimal(10,2) unsigned"));
        let mssql_insert = format_rows_as_insert_sql(
            DbDriver::Sqlserver,
            "dbo",
            "flags",
            &["id".into(), "enabled".into()],
            Some(&["bigint unsigned".into(), "bit".into()]),
            &[&vec![Some("99".into()), Some("true".into())]],
        );
        assert_eq!(
            mssql_insert,
            "INSERT INTO [dbo].[flags] ([id], [enabled]) VALUES (99, 1);"
        );

        // Auto-increment PK metadata (MySQL AUTO_INCREMENT / SQLite INTEGER PK / PG IDENTITY)
        let mut auto_pk = col("id", "bigint", true, None);
        auto_pk.is_auto_increment = true;
        let auto_cols = vec![auto_pk, col("name", "varchar(64)", false, None)];
        let (_, auto_map) = build_duplicated_row(&auto_cols, &[Some("7".into()), Some("Bob".into())]);
        assert!(!auto_map.contains_key("id"));
        assert_eq!(auto_map.get("name"), Some(&Some("Bob".into())));

        // ClickHouse Nullable(Bool) & ALTER TABLE ... UPDATE syntax
        assert!(is_bool_type("Nullable(Bool)"));
        let ch_update = format_rows_as_update_sql(
            DbDriver::Clickhouse,
            "analytics",
            "users",
            &auto_cols,
            &[&vec![Some("7".into()), Some("Bob".into())]],
        );
        assert_eq!(
            ch_update,
            "ALTER TABLE `analytics`.`users` UPDATE `name` = 'Bob' WHERE `id` = 7;"
        );
    }

    #[test]
    fn three_state_sort_limit_step_autofit_and_grid_search_work() {
        // 3-state sort cycle: None -> ASC -> DESC -> None
        let (c1, a1) = next_sort_state(None, true, "id");
        assert_eq!((c1.as_deref(), a1), (Some("id"), true));
        let (c2, a2) = next_sort_state(c1.as_deref(), a1, "id");
        assert_eq!((c2.as_deref(), a2), (Some("id"), false));
        let (c3, a3) = next_sort_state(c2.as_deref(), a2, "id");
        assert_eq!((c3.as_deref(), a3), (None, true));
        let (c4, a4) = next_sort_state(Some("id"), false, "name");
        assert_eq!((c4.as_deref(), a4), (Some("name"), true));

        // Limit steps
        assert_eq!(next_limit_step(50), 100);
        assert_eq!(next_limit_step(100), 200);
        assert_eq!(next_limit_step(200), 500);
        assert_eq!(next_limit_step(500), 1000);
        assert_eq!(next_limit_step(1000), 2000);
        assert_eq!(next_limit_step(2000), 50);

        // Auto-fit width & in-grid search
        let rows = crate::adapter::RowStore::from_vecs(vec![
            vec![Some("1".into()), Some("alice@example.com".into())],
            vec![Some("2".into()), None],
            vec![Some("3".into()), Some("ALICE_ADMIN".into())],
        ]);
        let w_short = compute_auto_fit_col_width("id", "int", &rows, 0);
        let w_email = compute_auto_fit_col_width("email", "text", &rows, 1);
        assert!(w_email > w_short);
        assert!((90.0..=460.0).contains(&w_email));

        assert_eq!(
            collect_grid_search_matches(&rows, &[0, 1], "alice"),
            vec![(0, 1), (2, 1)]
        );
        assert_eq!(
            collect_grid_search_matches(&rows, &[0, 1], "NULL"),
            vec![(1, 1)]
        );
    }

    #[test]
    fn grid_search_preserves_ascii_unicode_and_null_matching() {
        let cells = [
            None,
            Some(""),
            Some("a"),
            Some("ship"),
            Some("SHIPped"),
            Some("xShIPPeD"),
            Some("xNULL"),
            Some("你好 SHIPPED"),
            Some("İstanbul"),
            Some("ÉCOLE"),
            Some("ΟΣ"),
            Some("KELVIN"),
            Some("Kelvin"),
        ];
        for query in [
            "", "  ", "a", "shipped", "NULL", "你好", "i\u{307}", "école", "ΟΣ", "οσ", "K",
        ] {
            let lower = query.trim().to_lowercase();
            let needle = GridSearchNeedle::new(query);
            for cell in cells {
                let expected = !lower.is_empty()
                    && match cell {
                        None => lower == "null",
                        Some(value) if lower.is_ascii() => {
                            value.to_ascii_lowercase().contains(&lower)
                        }
                        Some(value) => value.to_lowercase().contains(&lower),
                    };
                assert_eq!(
                    needle.as_ref().is_some_and(|needle| needle.matches(cell)),
                    expected,
                    "query={query:?}, cell={cell:?}",
                );
            }
        }
    }

    #[test]
    fn boolean_toggle_and_tsv_paste_parsing() {
        assert!(is_boolean_col_type("boolean"));
        assert!(is_boolean_col_type("tinyint(1)"));
        assert!(!is_boolean_col_type("varchar(10)"));

        assert_eq!(next_boolean_value(Some("true"), true), Some("false".into()));
        assert_eq!(next_boolean_value(Some("false"), true), None);
        assert_eq!(next_boolean_value(Some("false"), false), Some("true".into()));
        assert_eq!(next_boolean_value(None, true), Some("true".into()));

        let parsed = parse_tsv_clipboard_rows("1\tAlice\tNULL\n2\tBob\tadmin\n", 3);
        assert_eq!(
            parsed,
            vec![
                vec![Some("1".into()), Some("Alice".into()), None],
                vec![Some("2".into()), Some("Bob".into()), Some("admin".into())],
            ]
        );
        assert!(parse_tsv_clipboard_rows("single_word", 3).is_empty());
        assert!(parse_tsv_clipboard_rows("line one\nline two", 3).is_empty());
        assert_eq!(parse_tsv_clipboard_rows("a\nb", 1).len(), 2);
    }

    #[test]
    fn added_rows_pin_to_top_pick_initial_column_and_survive_page_reload() {
        let added: HashSet<usize> = [5, 3].into_iter().collect();
        let cancelled: HashSet<usize> = [4].into_iter().collect();
        // Added rows appear first in ascending order, cancelled rows are omitted.
        assert_eq!(
            build_displayed_table_rows(6, &added, &cancelled, None),
            vec![3, 5, 0, 1, 2]
        );
        // Search filter keeps added rows at the top and excludes cancelled rows.
        assert_eq!(
            build_displayed_table_rows(6, &added, &cancelled, Some(&[2, 4, 0])),
            vec![3, 5, 0, 2]
        );

        let col = |name: &str, data_type: &str, is_pk: bool, nullable: bool, default: Option<&str>| ColumnDef {
            name: name.into(),
            data_type: data_type.into(),
            is_pk,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable,
            default_expr: default.map(str::to_string),
            comment: None,
            enum_values: Vec::new(),
        };
        let cols = vec![
            col("id", "uuid", true, false, Some("gen_random_uuid()")),
            col("email", "text", false, false, None),
            col("username", "text", false, false, None),
            col("plan", "text", false, false, Some("'free'::text")),
            col("note", "text", false, true, None),
        ];
        let mut hidden = HashSet::new();
        assert_eq!(pick_initial_insert_col(&cols, &hidden, None), 1);
        let mut edited = BTreeMap::new();
        edited.insert("email".to_string(), Some("a@b.com".to_string()));
        assert_eq!(pick_initial_insert_col(&cols, &hidden, Some(&edited)), 2);
        hidden.insert("username".to_string());
        assert_eq!(pick_initial_insert_col(&cols, &hidden, Some(&edited)), 4);

        let insert_change = StagedChange {
            tab_id: "t1".into(),
            schema: "public".into(),
            table: "users".into(),
            row_idx: 10,
            pk_col: "id".into(),
            pk_val: None,
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Insert {
                values: edited.clone(),
            },
        };
        let (summary, detail, locate) = format_staged_bar_labels(std::slice::from_ref(&insert_change));
        assert_eq!(summary, "● 1 行待提交新增");
        assert!(detail.is_empty());
        assert_eq!(locate, "定位新增行");

        let update_change = StagedChange {
            tab_id: "t1".into(),
            schema: "public".into(),
            table: "users".into(),
            row_idx: 0,
            pk_col: "id".into(),
            pk_val: Some("1".into()),
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Update {
                col: "plan".into(),
                old_val: Some("free".into()),
                new_val: Some("pro".into()),
            },
        };
        let other_tab_change = StagedChange {
            tab_id: "t2".into(),
            schema: "public".into(),
            table: "orders".into(),
            row_idx: 0,
            pk_col: "id".into(),
            pk_val: Some("9".into()),
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Delete,
        };
        let (summary2, detail2, locate2) = format_staged_bar_labels(&[
            insert_change.clone(),
            update_change.clone(),
            other_tab_change.clone(),
        ]);
        assert_eq!(summary2, "● 3 项待提交修改");
        assert_eq!(detail2, "新增 1 · 修改 1 · 删除 1");
        assert_eq!(locate2, "定位修改");

        // Rebind preserves t1's Insert row across page reload, drops t1's Update, leaves t2 alone.
        let mut rows = crate::adapter::RowStore::from_vecs(vec![
            vec![
                Some("u1".into()),
                Some("u1@ex.com".into()),
                Some("u1".into()),
                Some("free".into()),
                None,
            ],
            vec![
                Some("u2".into()),
                Some("u2@ex.com".into()),
                Some("u2".into()),
                Some("pro".into()),
                None,
            ],
        ]);
        let mut added_rows = HashSet::new();
        let mut staged = vec![insert_change, update_change, other_tab_change];
        let (preserved, had_non_insert) = rebind_preserved_inserts(
            "t1",
            "public",
            "users",
            &cols,
            &mut rows,
            &mut added_rows,
            &mut staged,
        );
        assert_eq!(preserved, 1);
        assert!(had_non_insert);
        assert_eq!(rows.len(), 3);
        assert!(added_rows.contains(&2));
        assert_eq!(rows.cell(2, 0), Some("gen_random_uuid()"));
        assert_eq!(rows.cell(2, 1), Some("a@b.com"));
        assert_eq!(rows.cell(2, 3), Some("'free'::text"));
        assert_eq!(staged.len(), 2);
        assert_eq!(staged[0].row_idx, 2);
        assert_eq!(staged[1].tab_id, "t2");
    }

    #[test]
    fn compact_type_badge_label_shortens_verbose_types() {
        assert_eq!(
            compact_type_badge_label("enum('free','pro','enterprise')"),
            "enum(3)"
        );
        assert_eq!(
            compact_type_badge_label("enum('active','pending','suspended')"),
            "enum(3)"
        );
        assert_eq!(
            compact_type_badge_label("ENUM('a,b', 'c''d', 'e)f')"),
            "enum(3)"
        );
        assert_eq!(
            compact_type_badge_label("set('read','write','admin')"),
            "set(3)"
        );
        assert_eq!(
            compact_type_badge_label("Enum8('active' = 1, 'pending' = 2)"),
            "Enum8(2)"
        );
        assert_eq!(
            compact_type_badge_label("Nullable(Enum8('active' = 1, 'pending' = 2))"),
            "Nullable(Enum8(2))"
        );
        assert_eq!(
            compact_type_badge_label("character varying(255)"),
            "varchar(255)"
        );
        assert_eq!(
            compact_type_badge_label("timestamp without time zone"),
            "timestamp"
        );
        assert_eq!(
            compact_type_badge_label("timestamp(6) with time zone"),
            "timestamptz(6)"
        );
        assert_eq!(compact_type_badge_label("double precision"), "double");
        // Standard concise types stay intact
        assert_eq!(compact_type_badge_label("bigint"), "bigint");
        assert_eq!(compact_type_badge_label("varchar(191)"), "varchar(191)");
        assert_eq!(compact_type_badge_label("char(2)"), "char(2)");
        assert_eq!(compact_type_badge_label("json"), "json");
        assert_eq!(compact_type_badge_label("datetime"), "datetime");
        assert_eq!(compact_type_badge_label("  "), "");
        // Idempotence
        assert_eq!(compact_type_badge_label("enum(3)"), "enum(3)");
    }

    #[test]
    fn header_badge_layout_preserves_column_name_and_prevents_overflow() {
        // Very narrow column hides badge so column name gets full width
        assert!(header_badge_layout(64.0, "status", false, false, 12.0).is_none());
        assert!(header_badge_layout(92.0, "is_active", false, false, 12.0).is_none());

        // Default width column reserves room for both name and badge within inner width
        let (min_name, max_badge) =
            header_badge_layout(155.0, "full_name", false, false, 12.0).unwrap();
        assert!(min_name >= 60.0);
        assert!(max_badge >= 36.0);
        assert!(min_name + max_badge + 6.0 <= 155.0 - 20.0 + 0.01);

        // Short column name gives badge more room while keeping name readable
        let (short_name_min, short_badge_max) =
            header_badge_layout(155.0, "plan", false, false, 12.0).unwrap();
        assert!(short_badge_max > max_badge);
        assert!(short_name_min + short_badge_max + 6.0 <= 155.0 - 20.0 + 0.01);
    }
}
