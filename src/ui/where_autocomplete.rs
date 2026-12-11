use crate::adapter::DbDriver;
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::icons::hgi;
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    deferred, div, prelude::*, px, uniform_list, AnyElement, Context, MouseButton, Pixels,
    ScrollStrategy, UniformListScrollHandle, Window,
};
use std::collections::HashMap;
use std::ops::Range;

const POPUP_MAX_HEIGHT: f32 = 252.0;
const POPUP_ROW_HEIGHT: f32 = 28.0;
const POPUP_WIDTH: f32 = 400.0;

pub use velodeck_sql::where_ac::{
    build_where_completions_with_json, extract_json_fields_for_columns, JsonFieldHint,
    WhereCompletionItem, WhereCompletionKind,
};

pub struct WhereAutocompleteState {
    pub open: bool,
    pub replace_range: Range<usize>,
    pub items: Vec<WhereCompletionItem>,
    pub selected_idx: usize,
    pub scroll_handle: UniformListScrollHandle,
    pub suppress_next_change: bool,
    pub json_cache_key: Option<(String, String, usize, usize)>,
    pub json_fields_by_col: HashMap<String, Vec<JsonFieldHint>>,
}

impl Default for WhereAutocompleteState {
    fn default() -> Self {
        Self {
            open: false,
            replace_range: 0..0,
            items: Vec::new(),
            selected_idx: 0,
            scroll_handle: UniformListScrollHandle::new(),
            suppress_next_change: false,
            json_cache_key: None,
            json_fields_by_col: HashMap::new(),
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

impl VeloDbApp {
    pub(super) fn refresh_where_autocomplete(&mut self, manual: bool, cx: &mut Context<Self>) {
        let driver = self.active_driver();
        if matches!(driver, DbDriver::Redis | DbDriver::Valkey) {
            if self.where_autocomplete.close() {
                cx.notify();
            }
            return;
        }
        let (columns, updated_cache) = {
            let Some(ts) = self.active_tab().and_then(|t| t.table_state.as_ref()) else {
                if self.where_autocomplete.close() {
                    cx.notify();
                }
                return;
            };
            let cache_key = (
                ts.schema.clone(),
                ts.table.clone(),
                ts.rows.cache_ptr(),
                ts.columns.len(),
            );
            let updated_cache = if self.where_autocomplete.json_cache_key.as_ref() != Some(&cache_key)
            {
                let fields = if driver.uses_json() {
                    HashMap::new()
                } else {
                    extract_json_fields_for_columns(&ts.columns, ts.rows.len(), |ri, ci| {
                        ts.rows.cell(ri, ci)
                    })
                };
                Some((cache_key, fields))
            } else {
                None
            };
            (ts.columns.clone(), updated_cache)
        };
        if let Some((cache_key, fields)) = updated_cache {
            self.where_autocomplete.json_fields_by_col = fields;
            self.where_autocomplete.json_cache_key = Some(cache_key);
        }

        let (text, cursor) = {
            let input = self.where_input.read(cx);
            (input.value().to_string(), input.cursor())
        };

        let prev_selected_label = self
            .where_autocomplete
            .items
            .get(self.where_autocomplete.selected_idx)
            .map(|it| it.label.clone());

        if let Some((ctx, items)) = build_where_completions_with_json(
            &text,
            cursor,
            &columns,
            &self.where_autocomplete.json_fields_by_col,
            driver,
            manual,
        ) {
            let selected_idx = prev_selected_label
                .as_deref()
                .and_then(|label| items.iter().position(|it| it.label == label))
                .unwrap_or(0);
            self.where_autocomplete.open = true;
            self.where_autocomplete.replace_range = ctx.replace_range;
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
        let replacement = item.insert_text.clone();
        let cursor_offset = item.cursor_offset;
        let auto_retrigger = item.auto_retrigger;

        self.where_autocomplete.suppress_next_change = true;
        self.where_autocomplete.close();

        self.where_input.update(cx, |s, cx| {
            let text_len = s.text().len();
            let start = replace_range.start.min(text_len);
            let end = replace_range.end.min(text_len).max(start);
            s.set_selected_range(start..end, cx);
            s.replace(replacement, window, cx);
            let new_len = s.text().len();
            let mut target_cursor = (start + cursor_offset).min(new_len);
            while target_cursor > 0 && !s.text().is_char_boundary(target_cursor) {
                target_cursor -= 1;
            }
            s.set_selected_range(target_cursor..target_cursor, cx);
        });

        let updated = self.where_input.read(cx).value().to_string();
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.where_clause = updated;
        }
        if auto_retrigger {
            self.refresh_where_autocomplete(true, cx);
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
        let all_cols = self
            .where_autocomplete
            .items
            .iter()
            .all(|it| it.kind == WhereCompletionKind::Column);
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

                        let icon_el = match item.kind {
                            WhereCompletionKind::Column => {
                                let is_pk = item.column.as_ref().is_some_and(|c| c.is_pk);
                                let is_fk = item
                                    .column
                                    .as_ref()
                                    .is_some_and(|c| c.fk_table.is_some());
                                if is_pk {
                                    hgi("key", 11.0, theme.amber)
                                } else if is_fk {
                                    hgi("link-up", 11.0, theme.accent)
                                } else {
                                    hgi("columns", 11.0, theme.text_3)
                                }
                            }
                            WhereCompletionKind::Function => hgi("func", 11.0, theme.purple),
                            WhereCompletionKind::JsonPath => hgi("code", 11.0, theme.cyan),
                        };

                        let name_el: AnyElement = if let Some(ref mr) = item.match_range {
                            let pre = item.label[..mr.start].to_string();
                            let hit = item.label[mr.start..mr.end].to_string();
                            let post = item.label[mr.end..].to_string();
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
                                .child(item.label.clone())
                                .into_any_element()
                        };

                        let doc = item.doc.clone();
                        let badge_bg = match item.kind {
                            WhereCompletionKind::Function if selected => {
                                with_alpha(theme.purple, 0.16)
                            }
                            WhereCompletionKind::Function => with_alpha(theme.purple, 0.10),
                            WhereCompletionKind::JsonPath if selected => {
                                with_alpha(theme.cyan, 0.16)
                            }
                            WhereCompletionKind::JsonPath => with_alpha(theme.cyan, 0.10),
                            WhereCompletionKind::Column if selected => {
                                with_alpha(theme.accent, 0.14)
                            }
                            WhereCompletionKind::Column => theme.surface_2,
                        };
                        let badge_fg = match item.kind {
                            WhereCompletionKind::Function => theme.purple,
                            WhereCompletionKind::JsonPath => theme.cyan,
                            WhereCompletionKind::Column if selected => theme.accent,
                            WhereCompletionKind::Column => theme.text_3,
                        };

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
                                            .child(icon_el),
                                    )
                                    .child(name_el)
                                    .when_some(doc, |d, cmt| {
                                        d.child(
                                            div()
                                                .max_w(px(120.0))
                                                .min_w_0()
                                                .truncate()
                                                .text_size(theme.fs_xs())
                                                .text_color(theme.text_3)
                                                .child(cmt),
                                        )
                                    }),
                            )
                            .when(!item.detail.is_empty(), |d| {
                                d.child(
                                    div()
                                        .flex_shrink(1.0)
                                        .min_w_0()
                                        .max_w(px(120.0))
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(badge_bg)
                                        .text_size(theme.fs_xs())
                                        .text_color(badge_fg)
                                        .truncate()
                                        .child(super::data_grid::compact_type_badge_label(
                                            &item.detail,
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
                            .child(if all_cols {
                                tf!("{item_count} 个字段", "{item_count} cols")
                            } else {
                                tf!("{item_count} 项补全", "{item_count} items")
                            }),
                    ),
            )
            .with_priority(30)
            .into_any_element(),
        )
    }
}
