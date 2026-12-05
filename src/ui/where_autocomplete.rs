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
use std::ops::Range;

const POPUP_MAX_HEIGHT: f32 = 252.0;
const POPUP_ROW_HEIGHT: f32 = 28.0;
const POPUP_WIDTH: f32 = 340.0;

pub use velodb_sql::where_ac::{
    build_where_completions, format_where_completion, WhereCompletionItem,
};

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

