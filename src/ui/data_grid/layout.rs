use super::*;

pub const ROW_NUMBER_WIDTH: f32 = 44.0;

pub fn hash_visible_cols(visible_cols: &[usize]) -> u64 {
    pub(in crate::ui) use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    visible_cols.hash(&mut h);
    h.finish()
}

pub fn build_displayed_table_rows(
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

pub fn cached_grid_search_and_rows(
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

pub fn cached_table_col_summary(ts: &TableTabState) -> Option<String> {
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
            crate::ui::sql_workbench::summarize_column(&col.name, &ts.rows, ts.selected_col_idx);
    }
    cache.summary_text.clone()
}

pub fn build_mongo_doc_json(ts: &TableTabState, row_idx: usize, include_id: bool) -> String {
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

pub struct TableRowLayout {
    pub height: Pixels,
    pub font_size: Pixels,
    pub updated_columns: HashMap<usize, HashSet<String>>,
    pub inserted_columns: HashMap<usize, HashSet<String>>,
    pub search_needle: Option<GridSearchNeedle>,
    pub active_search_cell: Option<(usize, usize)>,
}

pub struct GridColumn {
    pub index: usize,
    pub width: Pixels,
    left: Pixels,
}

pub struct GridColumns {
    gutter: Pixels,
    columns: Vec<GridColumn>,
    pub width: Pixels,
}

#[derive(Clone, Copy)]
pub struct VisibleColumns<'a> {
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

    pub(in crate::ui) fn all(&self) -> VisibleColumns<'_> {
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

pub fn grid_rows(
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

pub fn is_json_type(data_type: &str) -> bool {
    let dt = data_type.trim();
    dt.eq_ignore_ascii_case("json")
        || dt.eq_ignore_ascii_case("jsonb")
        || dt.eq_ignore_ascii_case("array")
}

pub fn default_column_width_for(col_name: &str, data_type: &str) -> f32 {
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

pub fn default_column_width(col: &crate::adapter::ColumnDef) -> f32 {
    default_column_width_for(&col.name, &col.data_type)
}

pub fn column_width(ts: &TableTabState, col: &crate::adapter::ColumnDef) -> f32 {
    ts.col_widths
        .get(&col.name)
        .copied()
        .unwrap_or_else(|| default_column_width(col))
}

pub fn find_matching_paren(s: &str, open_idx: usize) -> Option<usize> {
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

pub fn count_top_level_csv_items(inner: &str) -> usize {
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
pub fn compact_type_badge_label(raw: &str) -> String {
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
pub fn header_badge_layout(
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

pub fn compact_cell_preview(s: &str, max_chars: usize) -> String {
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

pub fn reveal_grid_cell(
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
pub fn grid_viewport(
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

