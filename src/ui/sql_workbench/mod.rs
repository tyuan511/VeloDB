use crate::adapter::postgres::format_sql;
use crate::config::save_settings;
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::data_grid::{
    compact_type_badge_label, default_column_width_for, grid_rows, grid_viewport,
    header_badge_layout, render_typed_cell_content, GridColumns, VisibleColumns, ROW_NUMBER_WIDTH,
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

pub use velodb_sql::workbench::{
    compute_sql_result_row_order, detect_dangerous_sql, extract_sql_parameters,
    format_markdown_table, select_sql_to_run, split_sql_statements,
    split_sql_statements_with_escapes, sql_preview, statement_at_cursor,
    substitute_sql_parameters, summarize_column, SqlStatementSpan,
};

impl SqlTabState {
    pub(in crate::ui) fn refresh_col_summary(&mut self) {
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

    pub(crate) fn column_width_for(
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

impl VeloDbApp {
    pub(in crate::ui) fn format_active_sql(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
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
                self.show_toast(
                    tr(
                        "纯文本 Redis CLI 命令无需 JSON 格式化",
                        "Plain-text Redis CLI commands don't need JSON formatting",
                    ),
                    cx,
                );
                return;
            }
            match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(v) => editor.update(cx, |s, cx| s.set_value(serde_json::to_string_pretty(&v).unwrap(), window, cx)),
                Err(e) => self.show_toast(tf!("JSON 格式错误：{e}", "Invalid JSON: {e}"), cx),
            }
            return;
        }
        let formatted = format_sql(
            &editor.read(cx).text().to_string(),
            self.data.settings.auto_uppercase,
            self.data.settings.tab_size,
        );
        editor.update(cx, |state, cx| state.set_value(formatted, window, cx));
        self.show_toast(tr("SQL 已格式化", "SQL formatted"), cx);
    }

    pub(super) fn sql_header_cells(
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
            let badge_label = col_type.map(compact_type_badge_label).unwrap_or_default();
            let badge_layout = if badge_label.is_empty() {
                None
            } else {
                header_badge_layout(
                    f32::from(width),
                    name,
                    false,
                    !sort_arrow.is_empty(),
                    t.font_size,
                )
            };
            header_cells.push(
                div()
                    .id(("sql-th", ci))
                    .relative()
                    .w(width)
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
                            .when_some(badge_layout, |d, (min_name_w, _)| {
                                d.min_w(px(min_name_w))
                            })
                            .when(badge_layout.is_none(), |d| d.min_w_0())
                            .truncate()
                            .child(format!("{name}{sort_arrow}")),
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
                                .font_weight(gpui::FontWeight::NORMAL)
                                .text_color(t.text_3)
                                .truncate()
                                .child(badge_label),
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
                                    this.notify_workspace(cx);
                                }),
                            )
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

    pub(super) fn render_sql_row(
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

}

mod result_pane;
mod workbench;
