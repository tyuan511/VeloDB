use chrono::{DateTime, Local, NaiveDateTime, TimeZone, Utc};
use crate::config::save_settings;
use crate::i18n::{is_en, tr};
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::code_editor::{
    apply_json_editor_state, looks_like_json, render_code_editor_box, CodeEditorBoxOptions,
    JsonDiagnostic,
};
use crate::ui::data_grid::compact_cell_preview;
use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{DrawerTab, InspectorViewMode, TabKind};
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, InteractiveElement, MouseButton, ParentElement,
    Styled,
};
use gpui_component::input::Rope;
use gpui_component::scroll::ScrollableElement;
use gpui_component::scroll::Scrollbar;
use serde_json::Value;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::{Rc, Weak};


mod cache;
mod cell_view;
mod cell_viewer;
mod row_form;
#[allow(unused_imports)]
pub(in crate::ui) use cache::*;

impl VeloDbApp {
    pub(in crate::ui) fn release_inspector_cache(&mut self) {
        self.inspector_cache.0.get_mut().take();
        self.inspector_tree.layout.get_mut().take();
    }

    pub(super) fn active_inspector_col_type(&self) -> &str {
        let Some(tab) = self.active_tab() else {
            return "text";
        };
        match tab.kind {
            TabKind::Table => tab.table_state.as_ref().and_then(|ts| {
                ts.columns
                    .get(ts.selected_col_idx)
                    .map(|col| col.data_type.as_str())
            }),
            TabKind::Sql => tab.sql_state.as_ref().and_then(|ss| {
                ss.active_result_col_type(ss.selected_col_idx?)
            }),
            TabKind::Monitor | TabKind::ErDiagram => None,
        }
        .unwrap_or("text")
    }

    pub fn commit_row_form_edit(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(col_idx) = self.data.row_form_editing_col.take() else {
            return;
        };
        let Some(sel_r) = self.active_tab().and_then(|tab| match tab.kind {
            TabKind::Table => tab.table_state.as_ref().map(|ts| ts.selected_row),
            TabKind::Sql => tab.sql_state.as_ref().and_then(|ss| ss.selected_row),
            _ => None,
        }) else {
            cx.notify();
            return;
        };
        let val = self.row_form_edit_input.read(cx).value().to_string();
        self.stage_cell_update(sel_r, col_idx, Some(val), cx);
        self.sync_inspector_for_active_cell(window, cx);
        self.show_toast(
            tr("行表单字段修改已加入暂存区", "Field edit staged"),
            cx,
        );
        cx.notify();
    }

    pub fn sync_inspector_for_active_cell(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.data.row_form_editing_col = None;
        if !self.data.drawer_open {
            self.inspector_editor_input = None;
            self.inspector_cache = InspectorCache::default();
            self.inspector_tree.reset(false);
            return;
        }
        self.inspector_tree.reset(false);
        let json_column = is_json_col_type(self.active_inspector_col_type());
        let raw = self.active_tab().and_then(|tab| {
            let (row, column) = match tab.kind {
                TabKind::Table => {
                    let ts = tab.table_state.as_ref()?;
                    (ts.selected_row, ts.selected_col_idx)
                }
                TabKind::Sql => {
                    let ss = tab.sql_state.as_ref()?;
                    (ss.selected_row?, ss.selected_col_idx?)
                }
                TabKind::Monitor | TabKind::ErDiagram => return None,
            };
            tab.cell_value(row, column)
        });
        let is_null = raw.is_none();
        let raw = raw.unwrap_or_default();
        let mut content = if is_null {
            InspectorContentState::Null
        } else {
            analyze_inspector_content(raw, json_column)
        };
        let display = match &mut content {
            InspectorContentState::ValidJson {
                value, byte_len, ..
            } => {
                let pretty =
                    serde_json::to_string_pretty(value.as_ref()).expect("JSON values can be serialized");
                *byte_len = pretty.len();
                pretty
            }
            _ => raw.to_owned(),
        };
        if !matches!(content, InspectorContentState::ValidJson { .. }) {
            self.data.inspector_view_mode = InspectorViewMode::Editor;
        }
        self.data.inspector_is_null = is_null;
        let editor = self.ensure_inspector_editor(window, cx);
        editor.update(cx, |ed, cx| {
            ed.set_placeholder(
                if is_null {
                    "NULL"
                } else {
                    tr("输入文本或 JSON 内容...", "Enter text or JSON...")
                },
                window,
                cx,
            );
            ed.set_value(display, window, cx);
        });
        // Pretty-printing only changes whitespace. Reuse the analysis for this editor snapshot.
        *self.inspector_cache.0.get_mut() = Some(Rc::new(InspectorSnapshot {
            text: editor.read(cx).text().clone(),
            json_column,
            is_null,
            content,
            modified: Default::default(),
        }));
        self.refresh_inspector_diagnostics(cx);
    }

    pub fn refresh_inspector_diagnostics(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.inspector_editor_input.clone() else {
            return;
        };
        let json_column = is_json_col_type(self.active_inspector_col_type());
        let snapshot = self.inspector_cache.snapshot(
            editor.read(cx).text(),
            json_column,
            self.data.inspector_is_null,
        );
        let json = json_column
            || matches!(
                &snapshot.content,
                InspectorContentState::ValidJson { .. } | InspectorContentState::InvalidJson { .. }
            );
        let diagnostic = match &snapshot.content {
            InspectorContentState::InvalidJson {
                line, col, message, ..
            } => Some(JsonDiagnostic {
                line: *line,
                col: *col,
                message: message.clone(),
            }),
            _ => None,
        };
        editor.update(cx, |ed, cx| {
            apply_json_editor_state(ed, json, diagnostic.as_ref(), cx);
        });
    }

    fn render_tree_row(
        row: &JsonTreeRow,
        ix: usize,
        root: &Rc<Value>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let value = root
            .pointer(&row.path)
            .expect("tree paths belong to this JSON value");
        let is_container = value.is_array() || value.is_object();
        let path_for_toggle = row.path.clone();
        let copy_path = row.path.clone();
        let source = Rc::clone(root);
        let indent_px = (row.depth as f32) * 14.0;

        let value_el: AnyElement = match value {
            Value::Object(map) => div()
                .text_color(t.text_3)
                .child(format!("{{ {} keys }}", map.len()))
                .into_any_element(),
            Value::Array(arr) => div()
                .text_color(t.text_3)
                .child(format!("[ {} items ]", arr.len()))
                .into_any_element(),
            Value::String(s) => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(t.green)
                .child(format!("\"{}\"", compact_cell_preview(s, 180)))
                .into_any_element(),
            Value::Number(n) => div()
                .text_color(t.amber)
                .child(n.to_string())
                .into_any_element(),
            Value::Bool(b) => div()
                .text_color(t.cyan)
                .child(if *b { "true" } else { "false" })
                .into_any_element(),
            Value::Null => div().text_color(t.text_3).child("null").into_any_element(),
        };

        div()
            .id(("json-tree-row", ix))
            .group("json-tree-row")
            .w_full()
            .h(t.fs_md().max(px(13.0)) + px(10.0))
            .pl(px(4.0 + indent_px))
            .pr(px(4.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .text_size(t.fs_md())
            .hover(|s| s.bg(t.row_hover))
            .when(is_container, |d| {
                d.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.inspector_tree.toggle(&path_for_toggle);
                        this.notify_inspector(cx);
                    }))
            })
            .child(if is_container {
                div()
                    .w(px(14.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hgi(
                        if row.collapsed {
                            "arrow-right"
                        } else {
                            "arrow-down"
                        },
                        10.0,
                        t.text_3,
                    ))
                    .into_any_element()
            } else {
                div().w(px(14.0)).flex_shrink_0().into_any_element()
            })
            .when_some(row.key.as_ref(), |d, k| {
                d.child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(160.0))
                        .truncate()
                        .text_color(t.purple)
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .child(k.clone()),
                )
                .child(div().flex_shrink_0().text_color(t.text_3).child(":"))
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .child(value_el),
            )
            .child(
                div()
                    .id(("json-tree-copy", ix))
                    .opacity(0.0)
                    .group_hover("json-tree-row", |s| s.opacity(1.0))
                    .flex_shrink_0()
                    .px(px(5.0))
                    .py(px(1.0))
                    .rounded(px(3.0))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_xs())
                    .text_color(t.text_2)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(node_copy_text(
                            source.pointer(&copy_path).expect("tree node exists"),
                        )));
                        this.show_toast(tr("已复制节点值", "Node value copied"), cx);
                    }))
                    .child(tr("复制", "Copy")),
            )
            .into_any_element()
    }

    pub fn render_inspector(
        &mut self,
        t: &VeloTheme,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let inspector_editor = self.ensure_inspector_editor(window, cx);
        let Some(active_tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let is_table = active_tab.kind == TabKind::Table;
        let is_sql = active_tab.kind == TabKind::Sql;
        if !is_table && !is_sql {
            return div().into_any_element();
        }

        let is_cell = self.data.drawer_tab == DrawerTab::Cell;
        let resizing = self.data.inspector_resizing;
        let conn_read_only = self.data.active_conn.as_ref().is_some_and(|c| c.read_only || !c.driver.supports_grid_edit());

        let (header_label, col_type, sel_r, sel_c, can_stage, row_title, column_count, orig_val) =
            if is_table {
                let Some(ts) = active_tab.table_state.as_ref() else {
                    return div().into_any_element();
                };
                let col_def = ts.columns.get(ts.selected_col_idx);
                let col_type = col_def
                    .map(|c| c.data_type.clone())
                    .unwrap_or_else(|| "text".into());
                let col_name = col_def
                    .map(|c| format!("{}.{} (row #{})", ts.table, c.name, ts.selected_row + 1))
                    .unwrap_or_else(|| "-".into());
                let orig = active_tab.cell_value(ts.selected_row, ts.selected_col_idx);

                let row_num = ts.selected_row + 1;
                let table_name = &ts.table;
                (
                    col_name,
                    col_type,
                    ts.selected_row,
                    ts.selected_col_idx,
                    !ts.rows.is_empty() && !ts.columns.is_empty() && !conn_read_only,
                    tf!("{table_name} · 第 {row_num} 行", "{table_name} · Row {row_num}"),
                    ts.columns.len(),
                    orig,
                )
            } else {
                let Some(ss) = active_tab.sql_state.as_ref() else {
                    return div().into_any_element();
                };
                let sel_r = ss.selected_row.unwrap_or(0);
                let sel_c = ss.selected_col_idx.unwrap_or(0);
                if let Some(res) = ss.active_result() {
                    let meta = ss.active_result_meta();
                    let col_name = res
                        .columns
                        .get(sel_c)
                        .map(|c| match meta {
                            Some(m) => format!("{}.{c} (row #{})", m.table, sel_r + 1),
                            None => format!("{c} (row #{})", sel_r + 1),
                        })
                        .unwrap_or_else(|| tr("未选中单元格", "No cell selected").into());
                    let orig = active_tab.cell_value(sel_r, sel_c);
                    let row_num = sel_r + 1;
                    let title = meta
                        .map(|m| m.table.as_str())
                        .unwrap_or(active_tab.title.as_str());
                    let col_type = ss
                        .active_result_col_type(sel_c)
                        .unwrap_or("SQL")
                        .to_string();
                    let can_stage = !conn_read_only
                        && !res.rows.is_empty()
                        && if is_cell {
                            ss.is_active_col_writable(sel_c)
                        } else {
                            meta.is_some_and(|m| m.is_editable())
                        };

                    (
                        col_name,
                        col_type,
                        sel_r,
                        sel_c,
                        can_stage,
                        tf!("{title} · 第 {row_num} 行", "{title} · Row {row_num}"),
                        res.columns.len(),
                        orig,
                    )
                } else {
                    (
                        tr("暂无查询结果", "No query results").into(),
                        "SQL".into(),
                        0,
                        0,
                        false,
                        tr("暂无查询结果", "No query results").into(),
                        0,
                        None,
                    )
                }
            };

        let body: AnyElement = if is_cell {
            self.render_inspector_cell_body(active_tab, &header_label, &inspector_editor, &col_type, sel_r, sel_c, can_stage, orig_val, t, cx)
        } else {
            self.render_inspector_row_form_body(active_tab, is_table, column_count, sel_r, sel_c, can_stage, row_title, t, cx)
        };

        div()
            .id("inspector-panel")
            .size_full()
            .occlude()
            .rounded(px(16.0))
            .bg(t.popover_bg())
            .border_1()
            .border_color(t.glass_rim_strong())
            .shadow(t.glass_shadow())
            .overflow_hidden()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .border_b_1()
                    .border_color(t.hairline())
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .p(px(2.5))
                            .rounded_full()
                            .bg(t.glass_capsule_bg())
                            .border_1()
                            .border_color(t.glass_rim())
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id("drawer-cell-tab")
                                    .px(px(11.0))
                                    .py(px(3.5))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if is_cell {
                                        t.glass_rim()
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_size(t.fs_sm())
                                    .font_weight(if is_cell {
                                        gpui::FontWeight::MEDIUM
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .cursor_pointer()
                                    .bg(if is_cell {
                                        t.glass_active_pill()
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if is_cell { t.text_1 } else { t.text_2 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.drawer_tab = DrawerTab::Cell;
                                        cx.notify();
                                    }))
                                    .child(tr("单元格检视", "Cell")),
                            )
                            .child(
                                div()
                                    .id("drawer-row-tab")
                                    .px(px(11.0))
                                    .py(px(3.5))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if !is_cell {
                                        t.glass_rim()
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_size(t.fs_sm())
                                    .font_weight(if !is_cell {
                                        gpui::FontWeight::MEDIUM
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .cursor_pointer()
                                    .bg(if !is_cell {
                                        t.glass_active_pill()
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if !is_cell { t.text_1 } else { t.text_2 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.drawer_tab = DrawerTab::Row;
                                        cx.notify();
                                    }))
                                    .child(tr("行表单", "Row Form")),
                            ),
                    )
                    .child(
                        div()
                            .id("close-drawer-btn")
                            .size(px(26.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(t.text_2)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.glass_hover_pill()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.close_inspector();
                                cx.notify();
                            }))
                            .child(hgi("cancel", 13.5, t.text_2)),
                    ),
            )
            .child(body)
            // Left-edge draggable resize handle (double-click to reset width)
            .child(
                div()
                    .id("inspector-resize-handle")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(-3.0))
                    .w(px(6.0))
                    .cursor_col_resize()
                    .flex()
                    .justify_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if ev.click_count >= 2 {
                                this.data.inspector_resizing = false;
                                this.data.settings.inspector_width = 360.0;
                                save_settings(&this.data.settings);
                            } else {
                                this.data.inspector_resizing = true;
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .w(px(2.0))
                            .h_full()
                            .bg(if resizing {
                                t.accent
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|s| s.bg(t.accent)),
                    ),
            )
            .into_any_element()
    }
}


#[cfg(test)]
mod tests;
