use crate::adapter::postgres::format_sql;
use crate::adapter::{ColumnDef, StagedChangeKind, TableStructure};
use crate::config::save_settings;
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::data_grid::{
    compact_cell_preview, compact_type_badge_label, default_column_width_for, grid_rows,
    grid_viewport, header_badge_layout, is_boolean_col_type, next_boolean_value,
    render_typed_cell_content, reveal_grid_cell, GridColumns, VisibleColumns, ROW_NUMBER_WIDTH,
};
use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{
    ColResizeState, ColResizeTarget, DrawerTab, SqlPaneMaximize, SqlResultTab, SqlResultTableMeta,
    SqlTabState,
};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement, KeyDownEvent,
    MouseButton, ParentElement, Styled,
};
use gpui_component::input::{Editor, Input};
use gpui_component::scroll::ScrollableElement;
use std::rc::Rc;
use std::sync::Arc;

pub use velodb_sql::workbench::{
    analyze_single_table_select, classify_tx_statement, compute_sql_result_row_order,
    cursor_statement_index, default_chart_columns, delete_lines, detect_dangerous_sql,
    duplicate_line_or_selection, extract_dangerous_target_table, extract_sql_parameters,
    format_elapsed_live, format_markdown_table, is_bare_term_filter, move_lines_down,
    move_lines_up, parse_chart_number, parse_sql_error_location, select_line_range,
    select_sql_to_run, split_sql_statements, split_sql_statements_with_escapes, sql_preview,
    statement_at_cursor, substitute_sql_parameters, summarize_column, toggle_block_comment,
    toggle_case, toggle_line_comments, EditorTextEdit, SelectColumnOrigin, SingleTableSelectInfo,
    SqlStatementSpan, TxStatementKind,
};

fn find_table_column(columns: &[ColumnDef], name: &str) -> Option<ColumnDef> {
    columns
        .iter()
        .find(|c| c.name == name)
        .or_else(|| columns.iter().find(|c| c.name.eq_ignore_ascii_case(name)))
        .cloned()
}

pub(in crate::ui) fn build_sql_result_table_meta(
    info: &SingleTableSelectInfo,
    st: &TableStructure,
    result_col_names: &[String],
) -> Option<SqlResultTableMeta> {
    if st.columns.is_empty() || result_col_names.is_empty() {
        return None;
    }
    let wildcard_count = info
        .columns
        .iter()
        .filter(|c| matches!(c, SelectColumnOrigin::Wildcard))
        .count();

    let result_columns: Vec<Option<ColumnDef>> = if wildcard_count == 0 {
        if info.columns.len() != result_col_names.len() {
            return None;
        }
        info.columns
            .iter()
            .map(|origin| match origin {
                SelectColumnOrigin::Column { source_col, .. } => {
                    find_table_column(&st.columns, source_col)
                }
                SelectColumnOrigin::Wildcard | SelectColumnOrigin::Computed => None,
            })
            .collect()
    } else if wildcard_count == 1 {
        let non_wc = info.columns.len() - 1;
        if result_col_names.len() == st.columns.len() + non_wc {
            let mut out = Vec::with_capacity(result_col_names.len());
            let mut res_i = 0usize;
            for origin in &info.columns {
                match origin {
                    SelectColumnOrigin::Wildcard => {
                        for table_col in st.columns.iter() {
                            let matched = result_col_names
                                .get(res_i)
                                .and_then(|n| find_table_column(&st.columns, n))
                                .or_else(|| Some(table_col.clone()));
                            out.push(matched);
                            res_i += 1;
                        }
                    }
                    SelectColumnOrigin::Column { source_col, .. } => {
                        out.push(find_table_column(&st.columns, source_col));
                        res_i += 1;
                    }
                    SelectColumnOrigin::Computed => {
                        out.push(None);
                        res_i += 1;
                    }
                }
            }
            out
        } else if non_wc == 0 {
            result_col_names
                .iter()
                .map(|name| find_table_column(&st.columns, name))
                .collect()
        } else {
            return None;
        }
    } else if wildcard_count == info.columns.len() {
        result_col_names
            .iter()
            .map(|name| find_table_column(&st.columns, name))
            .collect()
    } else {
        return None;
    };

    let table_pks: Vec<&ColumnDef> = st.columns.iter().filter(|c| c.is_pk).collect();
    let mut pk_result_cols = Vec::new();
    if !table_pks.is_empty() {
        let mut all_found = true;
        for pk in table_pks {
            if let Some(ci) = result_columns
                .iter()
                .position(|c| c.as_ref().is_some_and(|def| def.name == pk.name))
            {
                pk_result_cols.push((pk.name.clone(), ci));
            } else {
                all_found = false;
                break;
            }
        }
        if !all_found {
            pk_result_cols.clear();
        }
    }

    Some(SqlResultTableMeta {
        schema: st.schema.clone(),
        table: st.table.clone(),
        table_columns: Arc::clone(&st.columns),
        result_columns,
        pk_result_cols,
    })
}

pub(in crate::ui) fn reveal_sql_cell(
    ss: &SqlTabState,
    res: &crate::adapter::QueryResult,
    row_idx: usize,
    col_idx: usize,
) {
    let displayed_rows = compute_sql_result_row_order(
        &res.rows,
        ss.sort_col_idx,
        ss.sort_asc,
        &ss.result_search_query,
    );
    let vis_r = displayed_rows
        .iter()
        .position(|&ri| ri == row_idx)
        .unwrap_or(0);
    let left = (0..col_idx).fold(ROW_NUMBER_WIDTH, |x, i| x + ss.column_width_for(i, res));
    reveal_grid_cell(
        &ss.vertical_scroll,
        &ss.horizontal_scroll,
        vis_r,
        left,
        ss.column_width_for(col_idx, res),
    );
}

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
        let data_type = self.active_result_col_type(column).unwrap_or("");
        self.col_widths
            .get(name)
            .copied()
            .unwrap_or_else(|| default_column_width_for(name, data_type))
    }
}

impl VeloDbApp {
    pub(in crate::ui) fn is_sql_cell_dirty(
        &self,
        meta: Option<&SqlResultTableMeta>,
        row_idx: usize,
        row: crate::adapter::RowRef<'_>,
        col_name: &str,
        multi_result_set: bool,
    ) -> bool {
        let Some(meta) = meta else {
            return false;
        };
        let tab_id = &self.data.active_tab_id;
        self.data.staged_changes.iter().any(|ch| {
            if ch.tab_id != *tab_id
                || ch.schema != meta.schema
                || ch.table != meta.table
                || ch.row_idx != row_idx
            {
                return false;
            }
            if !matches!(&ch.kind, StagedChangeKind::Update { col, .. } if col == col_name) {
                return false;
            }
            if !multi_result_set || meta.pk_result_cols.is_empty() {
                return true;
            }
            // Disambiguate when multiple result sets in the same SQL tab come from the same table.
            meta.pk_result_cols.iter().enumerate().all(|(pi, (pk_col, pk_ci))| {
                let staged_pk = if pi == 0 {
                    ch.pk_val.as_deref()
                } else {
                    ch.extra_pk.get(pi - 1).and_then(|(_, v)| v.as_deref())
                };
                if row.cell(*pk_ci) == staged_pk {
                    return true;
                }
                self.data.staged_changes.iter().any(|other| {
                    other.tab_id == *tab_id
                        && other.schema == meta.schema
                        && other.table == meta.table
                        && other.row_idx == row_idx
                        && matches!(&other.kind, StagedChangeKind::Update { col, old_val, .. } if col == pk_col && old_val.as_deref() == staged_pk)
                })
            })
        })
    }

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

    fn apply_sql_editor_edit(
        &self,
        edit: EditorTextEdit,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_sql_editor() else {
            return;
        };
        editor.update(cx, |ed, cx| {
            ed.set_selected_range(edit.replace_range, cx);
            ed.replace(edit.replacement, window, cx);
            ed.set_selected_range_with_direction(edit.new_selection, edit.new_reversed, cx);
        });
    }

    fn read_sql_editor_selection(
        &self,
        cx: &gpui::App,
    ) -> Option<(String, std::ops::Range<usize>, bool)> {
        let editor = self.active_sql_editor()?;
        let ed = editor.read(cx);
        Some((
            ed.text().to_string(),
            ed.selected_range(),
            ed.is_selection_reversed(),
        ))
    }

    pub(in crate::ui) fn toggle_sql_line_comment(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some((text, range, reversed)) = self.read_sql_editor_selection(cx) else {
            return;
        };
        let prefix = match self.active_driver() {
            crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey => "# ",
            crate::adapter::DbDriver::Mongodb
            | crate::adapter::DbDriver::Elasticsearch
            | crate::adapter::DbDriver::Opensearch
            | crate::adapter::DbDriver::Neo4j => "// ",
            _ => "-- ",
        };
        if let Some(edit) = toggle_line_comments(&text, range.start, range.end, reversed, prefix) {
            self.apply_sql_editor_edit(edit, window, cx);
        }
    }

    pub(in crate::ui) fn toggle_sql_block_comment(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some((text, range, reversed)) = self.read_sql_editor_selection(cx) else {
            return;
        };
        let edit = toggle_block_comment(&text, range.start, range.end, reversed);
        self.apply_sql_editor_edit(edit, window, cx);
    }

    pub(in crate::ui) fn duplicate_sql_line_or_selection(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some((text, range, reversed)) = self.read_sql_editor_selection(cx) else {
            return;
        };
        let edit = duplicate_line_or_selection(&text, range.start, range.end, reversed);
        self.apply_sql_editor_edit(edit, window, cx);
    }

    pub(in crate::ui) fn delete_sql_lines(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some((text, range, _)) = self.read_sql_editor_selection(cx) else {
            return;
        };
        if let Some(edit) = delete_lines(&text, range.start, range.end) {
            self.apply_sql_editor_edit(edit, window, cx);
        }
    }

    pub(in crate::ui) fn move_sql_lines(
        &mut self,
        up: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some((text, range, reversed)) = self.read_sql_editor_selection(cx) else {
            return;
        };
        let edit = if up {
            move_lines_up(&text, range.start, range.end, reversed)
        } else {
            move_lines_down(&text, range.start, range.end, reversed)
        };
        if let Some(edit) = edit {
            self.apply_sql_editor_edit(edit, window, cx);
        }
    }

    pub(in crate::ui) fn select_sql_line(
        &mut self,
        _window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.active_sql_editor() else {
            return;
        };
        let (text, range) = {
            let ed = editor.read(cx);
            (ed.text().to_string(), ed.selected_range())
        };
        let new_range = select_line_range(&text, range.start, range.end);
        editor.update(cx, |ed, cx| {
            ed.set_selected_range(new_range, cx);
        });
    }

    pub(in crate::ui) fn toggle_sql_case(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some((text, range, reversed)) = self.read_sql_editor_selection(cx) else {
            return;
        };
        if let Some(edit) = toggle_case(&text, range.start, range.end, reversed) {
            self.apply_sql_editor_edit(edit, window, cx);
        }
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

        let meta = ss.active_result_meta();
        for column in visible.cells {
            let ci = column.index;
            let width = column.width;
            let name = &result.columns[ci];
            let col_def = meta.and_then(|m| m.col_def(ci));
            let col_type = ss.active_result_col_type(ci);
            let is_pk = col_def.is_some_and(|c| c.is_pk);
            let is_fk = col_def.is_some_and(|c| c.fk_table.is_some());
            let mut tip_parts = vec![match col_type {
                Some(ty) => format!("{name} ({ty})"),
                None => name.clone(),
            }];
            if is_pk {
                tip_parts.push("PK".to_string());
            }
            if let Some(fk) = col_def.and_then(|c| c.fk_table.as_deref()) {
                tip_parts.push(format!("FK → {fk}"));
            }
            if col_def.is_some_and(|c| !c.nullable) {
                tip_parts.push("NOT NULL".to_string());
            }
            let col_tip = tip_parts.join(" · ");
            let col_tip_theme = *t;
            let is_resizing_col = matches!(
                &self.data.col_resizing,
                Some(ColResizeState {
                    target: ColResizeTarget::Sql {
                        col_name: resizing_name
                    },
                    ..
                }) if resizing_name == name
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
                    is_pk || is_fk,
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
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.commit_inline_cell_edit(window, cx);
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
                            .flex()
                            .items_center()
                            .gap(px(4.0))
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
                                    .child(format!("{name}{sort_arrow}")),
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
                                .font_weight(gpui::FontWeight::NORMAL)
                                .text_color(t.text_3)
                                .truncate()
                                .child(badge_label),
                        )
                    })
                    .child({
                        let resize_name = name.clone();
                        let reset_name = name.clone();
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
                                            ss.col_widths.remove(&reset_name);
                                        }
                                    } else {
                                        this.data.col_resizing = Some(ColResizeState {
                                            target: ColResizeTarget::Sql {
                                                col_name: resize_name.clone(),
                                            },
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
                            )
                    })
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
        sql_range_bounds: Option<&(std::collections::HashSet<usize>, usize, usize)>,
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

        let meta = ss.active_result_meta();
        let multi_result_set = ss.results.len() > 1;
        let grid_writable = self.is_grid_writable();
        let font_size = t.fs_md();

        for column in visible.cells.iter().take_while(|c| c.index < row.len()) {
            let ci = column.index;
            let cell = row.cell(ci);
            let is_sel_cell = is_sel_row && ss.selected_col_idx == Some(ci);
            let is_editing = ss.editing_cell == Some((ri, ci));
            let col_def = meta.and_then(|m| m.col_def(ci));
            let col_name = col_def
                .map(|c| c.name.as_str())
                .or_else(|| res.columns.get(ci).map(String::as_str))
                .unwrap_or("");
            let data_type = ss.active_result_col_type(ci).unwrap_or("");
            let col_writable = grid_writable && meta.is_some_and(|m| m.is_col_writable(ci));
            let is_dirty = self.is_sql_cell_dirty(meta, ri, row, col_name, multi_result_set);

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
                                    .text_size(font_size),
                            ),
                    )
                    .into_any_element()
            } else if col_writable && is_boolean_col_type(data_type) {
                let nullable = col_def.is_some_and(|c| c.nullable);
                let cur_opt = cell.map(str::to_owned);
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
                    .id(("sql-bool-toggle-pill", ri * 10_000 + ci))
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
                        if let Some(ss) = this.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
                            ss.selected_row = Some(ri);
                            ss.selected_col_idx = Some(ci);
                            ss.refresh_col_summary();
                        }
                        let next = next_boolean_value(cur_opt.as_deref(), nullable);
                        this.stage_cell_update(ri, ci, next, cx);
                        this.sync_inspector_for_active_cell(window, cx);
                    }))
                    .child(badge_text.to_string())
                    .into_any_element()
            } else if let Some(s) = cell.filter(|_| {
                col_def.is_some_and(|c| c.fk_table.is_some()) && self.data.settings.show_fk_jump
            }) {
                let target = col_def
                    .and_then(|c| c.fk_table.clone())
                    .unwrap_or_default();
                let fk_col = col_def
                    .and_then(|c| c.fk_column.clone())
                    .unwrap_or_else(|| "id".into());
                div()
                    .id(("sql-fk-jump", ri * 100 + ci))
                    .max_w_full()
                    .min_w_0()
                    .truncate()
                    .text_color(t.cyan)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                        cx.stop_propagation();
                        let Some(value) = this
                            .active_tab()
                            .and_then(|tab| tab.sql_state.as_ref())
                            .and_then(|ss| ss.active_result())
                            .and_then(|res| res.rows.cell(ri, ci))
                            .map(str::to_owned)
                        else {
                            return;
                        };
                        let sch = this
                            .active_tab()
                            .and_then(|tab| tab.sql_state.as_ref())
                            .and_then(|ss| ss.active_result_meta())
                            .map(|m| m.schema.clone())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| this.data.current_schema.clone());
                        if ev.modifiers().alt {
                            let pos = ev.position();
                            this.trigger_fk_peek(
                                sch,
                                target.clone(),
                                fk_col.clone(),
                                value,
                                f32::from(pos.x),
                                f32::from(pos.y),
                                cx,
                            );
                            return;
                        }
                        let driver = this.active_driver();
                        let where_expr = format!(
                            "{} = {}",
                            driver.quote_ident(&fk_col),
                            driver.sql_literal(&Some(value.clone()))
                        );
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
                    col_name,
                    data_type,
                    cell,
                    &self.data.settings.null_label,
                    self.data.settings.thousand_sep,
                    t,
                )
            };
            let is_in_range = sql_range_bounds.as_ref().is_some_and(|(rows_set, c0, c1)| {
                rows_set.contains(&ri) && ci >= *c0 && ci <= *c1
            });
            cells.push(
                div()
                    .id(("sql-cell", ri * 10_000 + ci))
                    .relative()
                    .w(column.width)
                    .h(row_h)
                    .flex_shrink_0()
                    .px(if is_editing { px(0.0) } else { px(10.0) })
                    .border_r_1()
                    .border_color(if is_dirty { t.amber } else { t.border })
                    .bg(if is_dirty {
                        t.amber_soft
                    } else if is_in_range {
                        with_alpha(t.accent, 0.16)
                    } else {
                        gpui::transparent_black()
                    })
                    .flex()
                    .items_center()
                    .text_size(font_size)
                    .overflow_hidden()
                    .cursor_pointer()
                    .text_color(if cell.is_none() { t.text_3 } else { t.text_1 })
                    .on_click(cx.listener(
                        move |this, ev: &gpui::ClickEvent, window, cx| {
                            if is_editing {
                                return;
                            }
                            this.commit_inline_cell_edit(window, cx);
                            this.focus_handle.focus(window, cx);
                            if let Some(ss) =
                                this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                            {
                                if ev.modifiers().shift {
                                    if ss.selection_anchor.is_none() {
                                        ss.selection_anchor = Some((
                                            ss.selected_row.unwrap_or(ri),
                                            ss.selected_col_idx.unwrap_or(ci),
                                        ));
                                    }
                                } else {
                                    ss.selection_anchor = None;
                                }
                                ss.selected_row = Some(ri);
                                ss.selected_col_idx = Some(ci);
                                ss.refresh_col_summary();
                            }
                            if ev.click_count() >= 2 && !ev.modifiers().shift {
                                let has_table_meta = this
                                    .active_tab()
                                    .and_then(|t| t.sql_state.as_ref())
                                    .and_then(|ss| ss.active_result_meta())
                                    .is_some();
                                if this.is_grid_writable() && has_table_meta {
                                    this.start_inline_cell_edit(ri, ci, window, cx);
                                    return;
                                }
                                this.data.drawer_open = true;
                                this.data.drawer_tab = DrawerTab::Cell;
                            }
                            this.sync_inspector_for_active_cell(window, cx);
                            cx.notify();
                        },
                    ))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.commit_inline_cell_edit(window, cx);
                            if let Some(ss) =
                                this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                            {
                                ss.selected_row = Some(ri);
                                ss.selected_col_idx = Some(ci);
                                ss.selection_anchor = None;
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
            .when(!is_sel_row, |d| d.hover(|s| s.bg(t.row_hover)))
            .children(cells)
            .into_any_element()
    }

}

mod chart;
mod result_pane;
mod workbench;
