use crate::adapter::{ColumnDef, DbDriver};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::icons::hgi;
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    deferred, div, prelude::*, px, uniform_list, AnyElement, Context, MouseButton, Pixels,
    ScrollStrategy, UniformListScrollHandle, Window,
};
use std::ops::Range;

const POPUP_MAX_HEIGHT: f32 = 252.0;
const POPUP_ROW_HEIGHT: f32 = 28.0;
const POPUP_WIDTH: f32 = 340.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WhereTokenContext {
    /// Byte range in the input text replaced when accepting a completion
    /// (includes any opening quote and matching closing quote immediately after the cursor).
    pub replace_range: Range<usize>,
    /// Unquoted prefix typed before the cursor.
    pub prefix: String,
    /// Opening quote character if the user started typing a quoted identifier.
    pub leading_quote: Option<char>,
    /// True when completing a JSON field key (e.g. MongoDB FILTER).
    pub is_json_key: bool,
}

#[derive(Clone, Debug)]
pub struct WhereCompletionItem {
    pub column: ColumnDef,
    /// Optional byte range inside `column.name` to visually highlight.
    pub match_range: Option<Range<usize>>,
}

#[derive(Debug)]
pub struct WhereAutocompleteState {
    pub open: bool,
    pub replace_range: Range<usize>,
    pub leading_quote: Option<char>,
    pub is_json_key: bool,
    pub items: Vec<WhereCompletionItem>,
    pub selected_idx: usize,
    pub scroll_handle: UniformListScrollHandle,
    pub suppress_next_change: bool,
}

impl Default for WhereAutocompleteState {
    fn default() -> Self {
        Self {
            open: false,
            replace_range: 0..0,
            leading_quote: None,
            is_json_key: false,
            items: Vec::new(),
            selected_idx: 0,
            scroll_handle: UniformListScrollHandle::new(),
            suppress_next_change: false,
        }
    }
}

impl WhereAutocompleteState {
    pub fn close(&mut self) -> bool {
        if !self.open && self.items.is_empty() {
            return false;
        }
        self.open = false;
        self.items.clear();
        self.selected_idx = 0;
        true
    }

    pub fn move_selection(&mut self, delta: isize) {
        if !self.open || self.items.is_empty() {
            return;
        }
        let len = self.items.len() as isize;
        let next = (self.selected_idx as isize + delta).rem_euclid(len) as usize;
        self.selected_idx = next;
        self.scroll_handle
            .scroll_to_item(next, ScrollStrategy::Nearest);
    }
}

fn floor_char_boundary(s: &str, mut idx: usize) -> usize {
    idx = idx.min(s.len());
    while idx > 0 && !s.is_char_boundary(idx) {
        idx -= 1;
    }
    idx
}

fn driver_ident_quote(driver: DbDriver) -> (char, char) {
    match driver {
        DbDriver::Mysql | DbDriver::Mariadb | DbDriver::Clickhouse => ('`', '`'),
        DbDriver::Sqlserver => ('[', ']'),
        _ => ('"', '"'),
    }
}

fn is_suppressed_sql_literal(prefix: &str, columns: &[ColumnDef]) -> bool {
    let is_literal = prefix.eq_ignore_ascii_case("NULL")
        || prefix.eq_ignore_ascii_case("TRUE")
        || prefix.eq_ignore_ascii_case("FALSE");
    is_literal && !columns.iter().any(|c| c.name.eq_ignore_ascii_case(prefix))
}

fn is_sql_reserved_word(ident: &str) -> bool {
    matches!(
        ident.to_ascii_uppercase().as_str(),
        "ALL"
            | "ALTER"
            | "AND"
            | "ANY"
            | "AS"
            | "ASC"
            | "BETWEEN"
            | "BY"
            | "CASE"
            | "CHECK"
            | "CONSTRAINT"
            | "CREATE"
            | "DEFAULT"
            | "DELETE"
            | "DESC"
            | "DISTINCT"
            | "DROP"
            | "ELSE"
            | "END"
            | "EXISTS"
            | "FALSE"
            | "FOREIGN"
            | "FROM"
            | "GROUP"
            | "HAVING"
            | "IN"
            | "INDEX"
            | "INSERT"
            | "INTO"
            | "IS"
            | "JOIN"
            | "KEY"
            | "LIKE"
            | "LIMIT"
            | "NOT"
            | "NULL"
            | "OFFSET"
            | "ON"
            | "OR"
            | "ORDER"
            | "PRIMARY"
            | "REFERENCES"
            | "SELECT"
            | "SET"
            | "TABLE"
            | "THEN"
            | "TRUE"
            | "UNION"
            | "UPDATE"
            | "USER"
            | "VALUES"
            | "WHEN"
            | "WHERE"
    )
}

fn column_needs_quoting(driver: DbDriver, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap();
    if !(first.is_ascii_alphabetic() || first == '_') {
        return true;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return true;
    }
    if driver.is_postgres() && name.bytes().any(|b| b.is_ascii_uppercase()) {
        return true;
    }
    is_sql_reserved_word(name)
}

pub fn format_where_completion(
    col_name: &str,
    driver: DbDriver,
    leading_quote: Option<char>,
    is_json_key: bool,
) -> String {
    if is_json_key {
        let escaped = col_name.replace('\\', "\\\\").replace('"', "\\\"");
        return format!("\"{escaped}\"");
    }
    if leading_quote.is_some() || column_needs_quoting(driver, col_name) {
        driver.quote_ident(col_name)
    } else {
        col_name.to_string()
    }
}

fn extract_json_key_token(
    text: &str,
    cursor: usize,
    manual: bool,
) -> Option<WhereTokenContext> {
    let before = &text[..cursor];
    let after = &text[cursor..];
    let bytes = before.as_bytes();
    let mut i = 0;
    let mut in_string = false;
    let mut string_start = 0;
    let mut prev_structural: Option<u8> = None;
    let mut string_preceded_by_key_delim = false;

    while i < bytes.len() {
        let b = bytes[i];
        if in_string {
            if b == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if b == b'"' {
                in_string = false;
                prev_structural = Some(b'"');
            }
            i += 1;
            continue;
        }
        match b {
            b'"' => {
                in_string = true;
                string_start = i;
                string_preceded_by_key_delim = matches!(prev_structural, None | Some(b'{') | Some(b','));
                i += 1;
            }
            b'{' | b',' | b':' | b'[' | b']' | b'}' => {
                prev_structural = Some(b);
                i += 1;
            }
            b' ' | b'\t' | b'\r' | b'\n' => {
                i += 1;
            }
            _ => {
                prev_structural = Some(b);
                i += 1;
            }
        }
    }

    if in_string {
        if !string_preceded_by_key_delim {
            return None;
        }
        let prefix = before[string_start + 1..].to_string();
        if !manual && prefix.is_empty() {
            return None;
        }
        let replace_end = if after.starts_with('"') {
            cursor + 1
        } else {
            cursor
        };
        return Some(WhereTokenContext {
            replace_range: string_start..replace_end,
            prefix,
            leading_quote: Some('"'),
            is_json_key: true,
        });
    }

    // Outside a string: check if user is typing an unquoted key right after `{` or `,`
    let token_start = before
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))
        .last()
        .map(|(idx, _)| idx)
        .unwrap_or(cursor);
    let prefix = &before[token_start..];
    let preceding = before[..token_start].trim_end().as_bytes().last().copied();
    if !matches!(preceding, None | Some(b'{') | Some(b',')) {
        return None;
    }
    if prefix.is_empty() && !manual {
        return None;
    }
    if !manual && prefix.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    Some(WhereTokenContext {
        replace_range: token_start..cursor,
        prefix: prefix.to_string(),
        leading_quote: None,
        is_json_key: true,
    })
}

pub fn extract_where_token(
    text: &str,
    cursor_byte: usize,
    driver: DbDriver,
    manual: bool,
) -> Option<WhereTokenContext> {
    let cursor = floor_char_boundary(text, cursor_byte);
    if driver.uses_json() {
        return extract_json_key_token(text, cursor, manual);
    }

    let before = &text[..cursor];
    let after = &text[cursor..];
    let (open_q, close_q) = driver_ident_quote(driver);
    let backslash_escape = driver.uses_backslash_escapes();

    let mut chars = before.char_indices().peekable();
    let mut in_single = false;
    let mut in_line_comment = false;
    let mut in_block_comment = false;
    let mut in_double_string = false;
    let mut in_ident_quote: Option<(char, usize)> = None;

    while let Some((idx, ch)) = chars.next() {
        if in_line_comment {
            if ch == '\n' {
                in_line_comment = false;
            }
            continue;
        }
        if in_block_comment {
            if ch == '*' && chars.peek().is_some_and(|&(_, next)| next == '/') {
                chars.next();
                in_block_comment = false;
            }
            continue;
        }
        if in_single {
            if backslash_escape && ch == '\\' {
                chars.next();
            } else if ch == '\'' {
                if chars.peek().is_some_and(|&(_, next)| next == '\'') {
                    chars.next();
                } else {
                    in_single = false;
                }
            }
            continue;
        }
        if in_double_string {
            if backslash_escape && ch == '\\' {
                chars.next();
            } else if ch == '"' {
                if chars.peek().is_some_and(|&(_, next)| next == '"') {
                    chars.next();
                } else {
                    in_double_string = false;
                }
            }
            continue;
        }
        if let Some((oq, _)) = in_ident_quote {
            let expected_close = if oq == '[' { ']' } else { oq };
            if ch == expected_close {
                if chars
                    .peek()
                    .is_some_and(|&(_, next)| next == expected_close)
                {
                    chars.next();
                } else {
                    in_ident_quote = None;
                }
            }
            continue;
        }

        // Normal SQL lexical state
        if ch == '-' && chars.peek().is_some_and(|&(_, next)| next == '-') {
            chars.next();
            in_line_comment = true;
            continue;
        }
        if ch == '/' && chars.peek().is_some_and(|&(_, next)| next == '*') {
            chars.next();
            in_block_comment = true;
            continue;
        }
        if ch == '\'' {
            in_single = true;
            continue;
        }
        if ch == open_q {
            in_ident_quote = Some((open_q, idx));
            continue;
        }
        // On MySQL/MariaDB/ClickHouse, double quotes are string literals unless ANSI_QUOTES
        if ch == '"' && open_q != '"' {
            in_double_string = true;
            continue;
        }
    }

    if in_single || in_double_string || in_line_comment || in_block_comment {
        return None;
    }

    if let Some((oq, quote_start)) = in_ident_quote {
        let prefix = before[quote_start + oq.len_utf8()..].to_string();
        let replace_end = if after.starts_with(close_q) {
            cursor + close_q.len_utf8()
        } else {
            cursor
        };
        return Some(WhereTokenContext {
            replace_range: quote_start..replace_end,
            prefix,
            leading_quote: Some(oq),
            is_json_key: false,
        });
    }

    let token_start = before
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_alphanumeric() || c == '_')
        .last()
        .map(|(idx, _)| idx)
        .unwrap_or(cursor);
    let prefix = &before[token_start..];

    if prefix.is_empty() {
        return manual.then_some(WhereTokenContext {
            replace_range: cursor..cursor,
            prefix: String::new(),
            leading_quote: None,
            is_json_key: false,
        });
    }

    if !manual && prefix.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }

    Some(WhereTokenContext {
        replace_range: token_start..cursor,
        prefix: prefix.to_string(),
        leading_quote: None,
        is_json_key: false,
    })
}

fn safe_match_range(name: &str, start: usize, end: usize) -> Option<Range<usize>> {
    (start < end && end <= name.len() && name.is_char_boundary(start) && name.is_char_boundary(end))
        .then_some(start..end)
}

fn match_column(name: &str, prefix_lower: &str) -> Option<(u8, Option<Range<usize>>)> {
    if prefix_lower.is_empty() {
        return Some((0, None));
    }
    let name_lower = name.to_lowercase();
    let same_len = name_lower.len() == name.len();

    if name_lower == prefix_lower {
        return Some((0, Some(0..name.len())));
    }
    if name_lower.starts_with(prefix_lower) {
        let range = if same_len {
            safe_match_range(name, 0, prefix_lower.len())
        } else {
            None
        };
        return Some((1, range));
    }

    // Segment prefix match: after `_` / `-` / `.` or camelCase boundary
    let mut prev_ch: Option<char> = None;
    for (byte_idx, ch) in name.char_indices() {
        let is_boundary = byte_idx > 0
            && (matches!(prev_ch, Some('_' | '-' | '.' | ' '))
                || (ch.is_ascii_uppercase()
                    && prev_ch.is_some_and(|p| p.is_ascii_lowercase())));
        if is_boundary && name[byte_idx..].to_lowercase().starts_with(prefix_lower) {
            let range = if same_len {
                safe_match_range(name, byte_idx, byte_idx + prefix_lower.len())
            } else {
                None
            };
            return Some((2, range));
        }
        prev_ch = Some(ch);
    }

    // General substring match
    if let Some(pos) = name_lower.find(prefix_lower) {
        let range = if same_len {
            safe_match_range(name, pos, pos + prefix_lower.len())
        } else {
            None
        };
        return Some((3, range));
    }

    None
}

pub fn build_where_completions(
    text: &str,
    cursor_byte: usize,
    columns: &[ColumnDef],
    driver: DbDriver,
    manual: bool,
) -> Option<(WhereTokenContext, Vec<WhereCompletionItem>)> {
    if columns.is_empty() {
        return None;
    }
    let ctx = extract_where_token(text, cursor_byte, driver, manual)?;
    if !manual
        && !ctx.is_json_key
        && ctx.leading_quote.is_none()
        && is_suppressed_sql_literal(&ctx.prefix, columns)
    {
        return None;
    }

    let prefix_lower = ctx.prefix.to_lowercase();
    let mut ranked: Vec<(u8, usize, WhereCompletionItem)> = columns
        .iter()
        .enumerate()
        .filter_map(|(orig_idx, col)| {
            let (tier, match_range) = match_column(&col.name, &prefix_lower)?;
            Some((
                tier,
                orig_idx,
                WhereCompletionItem {
                    column: col.clone(),
                    match_range,
                },
            ))
        })
        .collect();

    if ranked.is_empty() {
        return None;
    }

    ranked.sort_by_key(|(tier, orig_idx, _)| (*tier, *orig_idx));
    let items: Vec<WhereCompletionItem> = ranked.into_iter().map(|(_, _, item)| item).collect();

    // If the user already typed the only matching column verbatim (unquoted or already matching),
    // avoid holding Enter hostage when they want to immediately apply the filter.
    if !manual
        && items.len() == 1
        && ctx.leading_quote.is_none()
        && !ctx.is_json_key
        && items[0].column.name.eq_ignore_ascii_case(&ctx.prefix)
    {
        return None;
    }

    Some((ctx, items))
}

impl VeloDbApp {
    pub(super) fn refresh_where_autocomplete(&mut self, manual: bool, cx: &mut Context<Self>) {
        let driver = self.active_driver();
        if matches!(driver, DbDriver::Redis | DbDriver::Valkey) {
            if self.where_autocomplete.close() {
                cx.notify();
            }
            return;
        }
        let columns = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .map(|ts| ts.columns.clone());
        let Some(columns) = columns else {
            if self.where_autocomplete.close() {
                cx.notify();
            }
            return;
        };

        let (text, cursor) = {
            let input = self.where_input.read(cx);
            (input.value().to_string(), input.cursor())
        };

        let prev_selected_name = self
            .where_autocomplete
            .items
            .get(self.where_autocomplete.selected_idx)
            .map(|it| it.column.name.clone());

        if let Some((ctx, items)) =
            build_where_completions(&text, cursor, &columns, driver, manual)
        {
            let selected_idx = prev_selected_name
                .as_deref()
                .and_then(|name| items.iter().position(|it| it.column.name == name))
                .unwrap_or(0);
            self.where_autocomplete.open = true;
            self.where_autocomplete.replace_range = ctx.replace_range;
            self.where_autocomplete.leading_quote = ctx.leading_quote;
            self.where_autocomplete.is_json_key = ctx.is_json_key;
            self.where_autocomplete.items = items;
            self.where_autocomplete.selected_idx = selected_idx;
            self.where_autocomplete
                .scroll_handle
                .scroll_to_item(selected_idx, ScrollStrategy::Nearest);
            cx.notify();
        } else if self.where_autocomplete.close() {
            cx.notify();
        }
    }

    pub(super) fn close_where_autocomplete(&mut self, cx: &mut Context<Self>) {
        if self.where_autocomplete.close() {
            cx.notify();
        }
    }

    pub(super) fn accept_where_completion(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(item) = self.where_autocomplete.items.get(idx).cloned() else {
            return;
        };
        let replace_range = self.where_autocomplete.replace_range.clone();
        let leading_quote = self.where_autocomplete.leading_quote;
        let is_json_key = self.where_autocomplete.is_json_key;
        let driver = self.active_driver();

        let replacement =
            format_where_completion(&item.column.name, driver, leading_quote, is_json_key);

        self.where_autocomplete.suppress_next_change = true;
        self.where_autocomplete.close();

        self.where_input.update(cx, |s, cx| {
            let text_len = s.text().len();
            let start = replace_range.start.min(text_len);
            let end = replace_range.end.min(text_len).max(start);
            s.set_selected_range(start..end, cx);
            s.replace(replacement, window, cx);
        });

        let updated = self.where_input.read(cx).value().to_string();
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.where_clause = updated;
        }
        cx.notify();
    }

    pub(super) fn render_where_autocomplete_popup(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.where_autocomplete.open || self.where_autocomplete.items.is_empty() {
            return None;
        }

        let item_count = self.where_autocomplete.items.len();
        let list_h = (item_count as f32 * POPUP_ROW_HEIGHT).min(POPUP_MAX_HEIGHT);
        let popup_w = px(POPUP_WIDTH);

        let left_offset: Pixels = self
            .where_input
            .read(cx)
            .prepaint_caret_geometry()
            .map(|geom| {
                let rel_x =
                    (geom.cursor_bounds().origin.x - geom.input_bounds().origin.x).max(px(0.0));
                let max_left = (geom.input_bounds().size.width - popup_w).max(px(0.0));
                (rel_x - px(8.0)).clamp(px(0.0), max_left)
            })
            .unwrap_or(px(0.0));

        let theme = *t;
        let list = uniform_list(
            "where-autocomplete-list",
            item_count,
            cx.processor(move |this, range: Range<usize>, _window, cx| {
                let selected_idx = this.where_autocomplete.selected_idx;
                range
                    .map(|idx| {
                        let Some(item) = this.where_autocomplete.items.get(idx) else {
                            return div().h(px(POPUP_ROW_HEIGHT)).into_any_element();
                        };
                        let selected = idx == selected_idx;
                        let col = &item.column;
                        let is_pk = col.is_pk;
                        let is_fk = col.fk_table.is_some();

                        let name_el: AnyElement = if let Some(ref mr) = item.match_range {
                            let pre = col.name[..mr.start].to_string();
                            let hit = col.name[mr.start..mr.end].to_string();
                            let post = col.name[mr.end..].to_string();
                            div()
                                .flex()
                                .items_center()
                                .min_w_0()
                                .truncate()
                                .text_size(theme.fs_sm())
                                .text_color(theme.text_1)
                                .when(!pre.is_empty(), |d| d.child(pre))
                                .child(
                                    div()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(theme.accent)
                                        .child(hit),
                                )
                                .when(!post.is_empty(), |d| d.child(post))
                                .into_any_element()
                        } else {
                            div()
                                .min_w_0()
                                .truncate()
                                .text_size(theme.fs_sm())
                                .font_weight(if selected {
                                    gpui::FontWeight::MEDIUM
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(theme.text_1)
                                .child(col.name.clone())
                                .into_any_element()
                        };

                        let comment = col
                            .comment
                            .as_deref()
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .map(str::to_string);

                        div()
                            .id(("where-ac-item", idx))
                            .h(px(POPUP_ROW_HEIGHT))
                            .px(px(8.0))
                            .rounded(px(5.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .bg(if selected {
                                theme.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| {
                                s.bg(if selected {
                                    theme.accent_soft
                                } else {
                                    theme.surface_2
                                })
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    window.prevent_default();
                                    cx.stop_propagation();
                                    this.accept_where_completion(idx, window, cx);
                                }),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(14.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(if is_pk {
                                                hgi("key", 11.0, theme.amber)
                                            } else if is_fk {
                                                hgi("link-up", 11.0, theme.accent)
                                            } else {
                                                hgi("columns", 11.0, theme.text_3)
                                            }),
                                    )
                                    .child(name_el)
                                    .when_some(comment, |d, cmt| {
                                        d.child(
                                            div()
                                                .max_w(px(110.0))
                                                .min_w_0()
                                                .truncate()
                                                .text_size(theme.fs_xs())
                                                .text_color(theme.text_3)
                                                .child(cmt),
                                        )
                                    }),
                            )
                            .when(!col.data_type.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex_shrink(1.0)
                                        .min_w_0()
                                        .max_w(px(120.0))
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(if selected {
                                            with_alpha(theme.accent, 0.14)
                                        } else {
                                            theme.surface_2
                                        })
                                        .text_size(theme.fs_xs())
                                        .text_color(if selected {
                                            theme.accent
                                        } else {
                                            theme.text_3
                                        })
                                        .truncate()
                                        .child(super::data_grid::compact_type_badge_label(
                                            &col.data_type,
                                        )),
                                )
                            })
                            .into_any_element()
                    })
                    .collect()
            }),
        )
        .h(px(list_h))
        .w_full()
        .track_scroll(&self.where_autocomplete.scroll_handle);

        Some(
            deferred(
                div()
                    .id("where-autocomplete-popup")
                    .absolute()
                    .top(t.control_h() + px(2.0))
                    .left(left_offset)
                    .w(popup_w)
                    .occlude()
                    .rounded(px(8.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(t.border_strong)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .child(div().p(px(4.0)).child(list))
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(4.0))
                            .border_t_1()
                            .border_color(t.border)
                            .bg(t.surface_1)
                            .rounded_b(px(7.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_size(px(10.0))
                            .text_color(t.text_3)
                            .child(tr(
                                "↑↓ 选择 · Tab / Enter 补全 · Esc 关闭",
                                "↑↓ Select · Tab / Enter Complete · Esc Close",
                            ))
                            .child(tf!("{item_count} 个字段", "{item_count} cols")),
                    ),
            )
            .with_priority(30)
            .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, data_type: &str) -> ColumnDef {
        ColumnDef {
            name: name.to_string(),
            data_type: data_type.to_string(),
            is_pk: name == "id",
            is_auto_increment: name == "id",
            fk_table: None,
            fk_column: None,
            nullable: name != "id",
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }
    }

    #[test]
    fn ranks_exact_prefix_segment_and_substring_matches() {
        let cols = vec![
            col("memo", "text"),
            col("user_mobile", "varchar(32)"),
            col("mobile", "varchar(128)"),
            col("email", "varchar(128)"),
            col("modified_at", "datetime"),
        ];

        let (ctx, items) =
            build_where_completions("mo", 2, &cols, DbDriver::Mysql, false).unwrap();
        assert_eq!(ctx.replace_range, 0..2);
        let names: Vec<&str> = items.iter().map(|i| i.column.name.as_str()).collect();
        // Prefix matches (`mobile`, `modified_at`), then segment prefix (`user_mobile`), then substring (`memo`)
        assert_eq!(names, vec!["mobile", "modified_at", "user_mobile", "memo"]);
        assert_eq!(items[0].match_range, Some(0..2));
        assert_eq!(items[2].match_range, Some(5..7));
        assert_eq!(items[3].match_range, Some(2..4));
    }

    #[test]
    fn completes_token_inside_multi_condition_where_and_middle_cursor() {
        let cols = vec![
            col("id", "bigint(20)"),
            col("mobile", "varchar(128)"),
            col("email", "varchar(128)"),
        ];

        let sql = "id = 79311 AND mo";
        let (ctx, items) =
            build_where_completions(sql, sql.len(), &cols, DbDriver::Mysql, false).unwrap();
        assert_eq!(ctx.replace_range, 15..17);
        assert_eq!(items[0].column.name, "mobile");

        // Cursor in the middle of the WHERE clause
        let mid = "em AND id = 1";
        let (ctx, items) = build_where_completions(mid, 2, &cols, DbDriver::Mysql, false).unwrap();
        assert_eq!(ctx.replace_range, 0..2);
        assert_eq!(items[0].column.name, "email");
    }

    #[test]
    fn suppresses_inside_strings_comments_numbers_and_null_literals() {
        let cols = vec![
            col("id", "bigint"),
            col("mobile", "varchar(128)"),
            col("nullable_at", "datetime"),
            col("col_1", "int"),
        ];

        // Inside single-quoted string
        assert!(build_where_completions("mobile = 'mo", 12, &cols, DbDriver::Mysql, false).is_none());
        // Inside escaped quote
        assert!(build_where_completions("mobile = 'a''mo", 15, &cols, DbDriver::Mysql, false).is_none());
        // Closed string followed by new condition
        let after_str = "mobile = '173' AND mo";
        assert!(build_where_completions(after_str, after_str.len(), &cols, DbDriver::Mysql, false).is_some());
        // Numeric literal should not trigger `col_1`
        assert!(build_where_completions("id = 1", 6, &cols, DbDriver::Mysql, false).is_none());
        // IS NULL should not hijack Enter with `nullable_at`
        let is_null = "nullable_at IS NULL";
        assert!(build_where_completions(is_null, is_null.len(), &cols, DbDriver::Mysql, false).is_none());
        // Inside SQL comment
        assert!(build_where_completions("-- mo", 5, &cols, DbDriver::Mysql, false).is_none());
        assert!(build_where_completions("/* mo", 5, &cols, DbDriver::Mysql, false).is_none());
    }

    #[test]
    fn skips_auto_popup_when_sole_match_is_already_typed_verbatim() {
        let cols = vec![col("id", "bigint"), col("mobile", "varchar(128)")];
        // Auto-trigger skips when `mobile` is already complete and unique
        assert!(build_where_completions("mobile", 6, &cols, DbDriver::Mysql, false).is_none());
        // Manual trigger (Down / Ctrl+Space) still opens
        let (_, items) =
            build_where_completions("mobile", 6, &cols, DbDriver::Mysql, true).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].column.name, "mobile");
    }

    #[test]
    fn supports_quoted_identifiers_and_driver_quoting_rules() {
        let cols = vec![
            col("mobile", "varchar(128)"),
            col("firstName", "varchar(64)"),
            col("order", "int"),
        ];

        // MySQL backtick quote with existing closing backtick
        let (ctx, items) =
            build_where_completions("`mo`", 3, &cols, DbDriver::Mysql, false).unwrap();
        assert_eq!(ctx.replace_range, 0..4);
        assert_eq!(ctx.leading_quote, Some('`'));
        assert_eq!(
            format_where_completion(&items[0].column.name, DbDriver::Mysql, ctx.leading_quote, false),
            "`mobile`"
        );

        // Postgres quotes camelCase and reserved words even without leading quote
        assert_eq!(
            format_where_completion("firstName", DbDriver::Postgres, None, false),
            "\"firstName\""
        );
        assert_eq!(
            format_where_completion("order", DbDriver::Mysql, None, false),
            "`order`"
        );
        assert_eq!(
            format_where_completion("mobile", DbDriver::Mysql, None, false),
            "mobile"
        );
    }

    #[test]
    fn supports_mongodb_json_filter_keys_only() {
        let cols = vec![col("mobile", "string"), col("status", "int")];

        let json_key = r#"{"mo"#;
        let (ctx, items) =
            build_where_completions(json_key, json_key.len(), &cols, DbDriver::Mongodb, false)
                .unwrap();
        assert!(ctx.is_json_key);
        assert_eq!(ctx.replace_range, 1..4);
        assert_eq!(
            format_where_completion(&items[0].column.name, DbDriver::Mongodb, ctx.leading_quote, true),
            "\"mobile\""
        );

        // Value position after `:` must not suggest field names
        let json_val = r#"{"status": "mo"#;
        assert!(build_where_completions(json_val, json_val.len(), &cols, DbDriver::Mongodb, false).is_none());
    }

    #[test]
    fn manual_trigger_lists_all_columns_on_empty_prefix() {
        let cols = vec![col("id", "bigint"), col("mobile", "varchar(128)")];
        assert!(build_where_completions("", 0, &cols, DbDriver::Mysql, false).is_none());
        let (ctx, items) = build_where_completions("", 0, &cols, DbDriver::Mysql, true).unwrap();
        assert_eq!(ctx.replace_range, 0..0);
        assert_eq!(items.len(), 2);
    }
}
