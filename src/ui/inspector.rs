use crate::config::save_settings;
use crate::ui::app::VeloDbApp;
use crate::ui::code_editor::{
    apply_json_editor_state, looks_like_json, render_code_editor_box, CodeEditorBoxOptions,
    JsonDiagnostic,
};
use crate::ui::data_grid::compact_cell_preview;
use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{DrawerTab, InspectorViewMode, TabKind};
use crate::ui::theme::{with_alpha, VeloTheme};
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

fn is_json_col_type(col_type: &str) -> bool {
    let dt = col_type.trim();
    dt.eq_ignore_ascii_case("json") || dt.eq_ignore_ascii_case("jsonb")
}

fn is_compact_scalar_col_type(col_type: &str) -> bool {
    let base = col_type
        .trim()
        .split(['(', ' '])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        base.as_str(),
        "tinyint"
            | "smallint"
            | "mediumint"
            | "int"
            | "integer"
            | "bigint"
            | "int2"
            | "int4"
            | "int8"
            | "float"
            | "float4"
            | "float8"
            | "double"
            | "real"
            | "decimal"
            | "numeric"
            | "number"
            | "money"
            | "smallmoney"
            | "serial"
            | "bigserial"
            | "smallserial"
            | "bit"
            | "bool"
            | "boolean"
            | "date"
            | "time"
            | "timetz"
            | "datetime"
            | "datetime2"
            | "smalldatetime"
            | "datetimeoffset"
            | "timestamp"
            | "timestamptz"
            | "year"
            | "interval"
            | "uuid"
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct InspectorToolbarCapabilities {
    show_json_controls: bool,
    show_wrap_toggle: bool,
}

fn inspector_toolbar_capabilities(
    col_type: &str,
    content: &InspectorContentState,
) -> InspectorToolbarCapabilities {
    let show_json_controls = is_json_col_type(col_type)
        || matches!(
            content,
            InspectorContentState::ValidJson { .. } | InspectorContentState::InvalidJson { .. }
        );
    let is_short_single_line = match content {
        InspectorContentState::Null => true,
        InspectorContentState::PlainText { chars, lines } => *lines <= 1 && *chars <= 64,
        InspectorContentState::ValidJson { .. } | InspectorContentState::InvalidJson { .. } => {
            false
        }
    };
    let show_wrap_toggle =
        show_json_controls || !(is_compact_scalar_col_type(col_type) && is_short_single_line);
    InspectorToolbarCapabilities {
        show_json_controls,
        show_wrap_toggle,
    }
}

#[derive(Debug)]
enum InspectorContentState {
    Null,
    ValidJson {
        value: Rc<Value>,
        summary: String,
        byte_len: usize,
    },
    InvalidJson {
        line: usize,
        col: usize,
        message: String,
        byte_len: usize,
    },
    PlainText {
        chars: usize,
        lines: usize,
    },
}

fn json_value_summary(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::Object(map) => format!("Object · {} keys", map.len()),
        serde_json::Value::Array(arr) => format!("Array · {} items", arr.len()),
        serde_json::Value::String(s) => format!("String · {} chars", s.chars().count()),
        serde_json::Value::Number(_) => "Number".to_string(),
        serde_json::Value::Bool(_) => "Boolean".to_string(),
        serde_json::Value::Null => "null".to_string(),
    }
}

fn analyze_inspector_content(raw: &str, is_json_col: bool) -> InspectorContentState {
    if (is_json_col || looks_like_json(raw)) && !raw.trim().is_empty() {
        match serde_json::from_str::<serde_json::Value>(raw) {
            Ok(value) => InspectorContentState::ValidJson {
                summary: json_value_summary(&value),
                value: Rc::new(value),
                byte_len: raw.len(),
            },
            Err(err) => InspectorContentState::InvalidJson {
                line: err.line(),
                col: err.column(),
                message: err.to_string(),
                byte_len: raw.len(),
            },
        }
    } else {
        InspectorContentState::PlainText {
            chars: raw.chars().count(),
            lines: raw.lines().count().max(1),
        }
    }
}

fn format_byte_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    }
}

struct InspectorSnapshot {
    text: Rope,
    json_column: bool,
    is_null: bool,
    content: InspectorContentState,
    modified: RefCell<Option<(Option<Box<str>>, bool)>>,
}

#[derive(Default)]
pub(super) struct InspectorCache(RefCell<Option<Rc<InspectorSnapshot>>>);

impl InspectorCache {
    fn snapshot(&self, text: &Rope, json_column: bool, is_null: bool) -> Rc<InspectorSnapshot> {
        let mut cache = self.0.borrow_mut();
        if let Some(s) = cache.as_ref() {
            if ropey::extra::esoterica::ropes_are_instances(&s.text, text)
                && s.json_column == json_column
                && s.is_null == is_null
            {
                return Rc::clone(s);
            }
        }
        let content = if is_null {
            InspectorContentState::Null
        } else {
            analyze_inspector_content(&text.to_string(), json_column)
        };
        let snapshot = Rc::new(InspectorSnapshot {
            text: text.clone(),
            json_column,
            is_null,
            content,
            modified: Default::default(),
        });
        *cache = Some(Rc::clone(&snapshot));
        snapshot
    }
}

impl InspectorSnapshot {
    fn is_modified(&self, original: Option<&str>) -> bool {
        let mut memo = self.modified.borrow_mut();
        if let Some((previous, modified)) = memo.as_ref() {
            if previous.as_deref() == original {
                return *modified;
            }
        }
        let modified = match original {
            None => !self.is_null,
            Some(_) if self.is_null => true,
            Some(s) if self.text == s => false,
            Some(s) => match &self.content {
                InspectorContentState::ValidJson { value, .. }
                    if value.is_object() || value.is_array() =>
                {
                    serde_json::from_str::<Value>(s).ok().as_ref() != Some(value.as_ref())
                }
                _ => true,
            },
        };
        *memo = Some((original.map(Box::from), modified));
        modified
    }
}

struct JsonTreeRow {
    path: String,
    depth: usize,
    key: Option<String>,
    collapsed: bool,
}

struct TreeLayout {
    source: Weak<Value>,
    rows: Vec<JsonTreeRow>,
    truncated: bool,
}

#[derive(Default)]
pub(super) struct InspectorTree {
    collapsed_by_default: bool,
    toggled: HashSet<String>,
    layout: RefCell<Option<Rc<TreeLayout>>>,
    scroll: gpui::UniformListScrollHandle,
}

impl InspectorTree {
    pub(super) fn reset(&mut self, collapsed: bool) {
        self.collapsed_by_default = collapsed;
        self.toggled.clear();
        self.layout.get_mut().take();
        self.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
    }

    fn toggle(&mut self, path: &str) {
        if !self.toggled.remove(path) {
            self.toggled.insert(path.to_owned());
        }
        self.layout.get_mut().take();
    }

    fn rows(&self, value: &Rc<Value>) -> Rc<TreeLayout> {
        let source = Rc::downgrade(value);
        let mut cached = self.layout.borrow_mut();
        if let Some(layout) = cached.as_ref() {
            if layout.source.ptr_eq(&source) {
                return Rc::clone(layout);
            }
        }
        let mut layout = TreeLayout {
            source,
            rows: Vec::new(),
            truncated: false,
        };
        self.visit(value, String::new(), 0, None, &mut layout);
        let layout = Rc::new(layout);
        *cached = Some(Rc::clone(&layout));
        layout
    }

    fn visit(
        &self,
        value: &Value,
        path: String,
        depth: usize,
        key: Option<String>,
        layout: &mut TreeLayout,
    ) {
        if layout.rows.len() == 800 {
            layout.truncated = true;
            return;
        }
        let collapsed =
            (!path.is_empty() && self.collapsed_by_default) ^ self.toggled.contains(&path);
        layout.rows.push(JsonTreeRow {
            path: path.clone(),
            depth,
            key,
            collapsed,
        });
        if collapsed {
            return;
        }
        match value {
            Value::Object(map) => {
                for (key, child) in map {
                    let token = key.replace('~', "~0").replace('/', "~1");
                    self.visit(
                        child,
                        format!("{path}/{token}"),
                        depth + 1,
                        Some(key.clone()),
                        layout,
                    );
                    if layout.truncated {
                        break;
                    }
                }
            }
            Value::Array(array) => {
                for (i, child) in array.iter().enumerate() {
                    self.visit(
                        child,
                        format!("{path}/{i}"),
                        depth + 1,
                        Some(format!("[{i}]")),
                        layout,
                    );
                    if layout.truncated {
                        break;
                    }
                }
            }
            _ => {}
        }
    }
}

fn node_copy_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        _ => serde_json::to_string_pretty(value).expect("JSON values can be serialized"),
    }
}

impl VeloDbApp {
    pub(super) fn release_inspector_cache(&mut self) {
        self.inspector_cache.0.get_mut().take();
        self.inspector_tree.layout.get_mut().take();
    }

    fn active_inspector_col_type(&self) -> &str {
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
                ss.active_result()?
                    .column_types
                    .get(ss.selected_col_idx?)
                    .map(String::as_str)
            }),
            TabKind::Monitor | TabKind::ErDiagram => None,
        }
        .unwrap_or("text")
    }

    pub fn sync_inspector_for_active_cell(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.data.drawer_open {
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
        self.inspector_editor_input.update(cx, |ed, cx| {
            ed.set_placeholder(
                if is_null {
                    "NULL"
                } else {
                    "输入文本或 JSON 内容..."
                },
                window,
                cx,
            );
            ed.set_value(display, window, cx);
        });
        // Pretty-printing only changes whitespace. Reuse the analysis for this editor snapshot.
        *self.inspector_cache.0.get_mut() = Some(Rc::new(InspectorSnapshot {
            text: self.inspector_editor_input.read(cx).text().clone(),
            json_column,
            is_null,
            content,
            modified: Default::default(),
        }));
        self.refresh_inspector_diagnostics(cx);
    }

    pub fn refresh_inspector_diagnostics(&mut self, cx: &mut Context<Self>) {
        let json_column = is_json_col_type(self.active_inspector_col_type());
        let snapshot = self.inspector_cache.snapshot(
            self.inspector_editor_input.read(cx).text(),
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
        self.inspector_editor_input.update(cx, |ed, cx| {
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
                        cx.notify();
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
                        this.show_toast("已复制节点值", cx);
                    }))
                    .child("复制"),
            )
            .into_any_element()
    }

    pub fn render_inspector(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(active_tab) = self.active_tab() else {
            return div().into_any_element();
        };
        let is_table = active_tab.kind == TabKind::Table;
        let is_sql = active_tab.kind == TabKind::Sql;
        if !is_table && !is_sql {
            return div().into_any_element();
        }

        let is_cell = self.data.drawer_tab == DrawerTab::Cell;
        let inspector_w = self.data.settings.inspector_width.clamp(260.0, 900.0);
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

                (
                    col_name,
                    col_type,
                    ts.selected_row,
                    ts.selected_col_idx,
                    !ts.rows.is_empty() && !ts.columns.is_empty() && !conn_read_only,
                    format!("{} · 第 {} 行", ts.table, ts.selected_row + 1),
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
                    let col_name = res
                        .columns
                        .get(sel_c)
                        .map(|c| format!("{} (row #{})", c, sel_r + 1))
                        .unwrap_or_else(|| "未选中单元格".into());
                    let orig = active_tab.cell_value(sel_r, sel_c);

                    (
                        col_name,
                        res.column_types.get(sel_c).cloned().unwrap_or_else(|| "SQL".into()),
                        sel_r,
                        sel_c,
                        false,
                        format!("{} · 第 {} 行", active_tab.title, sel_r + 1),
                        res.columns.len(),
                        orig,
                    )
                } else {
                    (
                        "暂无查询结果".into(),
                        "SQL".into(),
                        0,
                        0,
                        false,
                        "暂无查询结果".into(),
                        0,
                        None,
                    )
                }
            };

        let body: AnyElement = if is_cell {
            let is_null = self.data.inspector_is_null;
            let snapshot = self.inspector_cache.snapshot(
                self.inspector_editor_input.read(cx).text(),
                is_json_col_type(self.active_inspector_col_type()),
                is_null,
            );
            let content_state = &snapshot.content;
            let is_valid_json = matches!(content_state, InspectorContentState::ValidJson { .. });
            let toolbar = inspector_toolbar_capabilities(&col_type, content_state);
            let is_modified = can_stage && snapshot.is_modified(orig_val);
            let view_mode = if is_valid_json {
                self.data.inspector_view_mode
            } else {
                InspectorViewMode::Editor
            };
            let soft_wrap = self.data.inspector_soft_wrap;

            let mini_btn = |id: &'static str,
                            label: &'static str,
                            active: bool,
                            disabled: bool| {
                div()
                    .id(id)
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .bg(if active { t.accent_soft } else { t.surface_2 })
                    .border_1()
                    .border_color(if active { t.accent } else { t.border })
                    .text_size(t.fs_sm())
                    .text_color(if disabled {
                        t.text_3
                    } else if active {
                        t.accent
                    } else {
                        t.text_2
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(!disabled, |d| {
                        d.cursor_pointer().hover(move |s| {
                            if active {
                                s.bg(t.accent_soft)
                            } else {
                                s.bg(t.surface_3).text_color(t.text_1)
                            }
                        })
                    })
                    .child(label)
            };

            let status_bar = match content_state {
                InspectorContentState::Null => div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child("当前值为 SQL NULL")
                    .into_any_element(),
                InspectorContentState::ValidJson {
                    summary, byte_len, ..
                } => div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .text_size(t.fs_sm())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(t.green)
                            .child(format!("✓ 合法 JSON · {summary}")),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(t.text_3)
                            .child(format_byte_size(*byte_len)),
                    )
                    .into_any_element(),
                InspectorContentState::InvalidJson {
                    line,
                    col,
                    message,
                    byte_len,
                } => {
                    let tip = message.clone();
                    let tip_theme = *t;
                    div()
                        .id("insp-json-err-status")
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .px(px(7.0))
                        .py(px(3.0))
                        .rounded(px(5.0))
                        .bg(t.red_soft)
                        .text_size(t.fs_sm())
                        .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                        .tooltip(move |window, cx| {
                            build_sidebar_tooltip(tip.clone(), tip_theme, window, cx)
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(t.red)
                                .child(format!("✗ JSON 错误 (L{line}:C{col}): {message}")),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(t.text_3)
                                .child(format_byte_size(*byte_len)),
                        )
                        .into_any_element()
                }
                InspectorContentState::PlainText { chars, lines } => div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(format!("纯文本 · {chars} 字符 · {lines} 行"))
                    .into_any_element(),
            };

            let main_viewer: AnyElement = match (view_mode, content_state) {
                (InspectorViewMode::Tree, InspectorContentState::ValidJson { value, .. }) => {
                    let layout = self.inspector_tree.rows(value);
                    let truncated = layout.truncated;
                    let root = Rc::clone(value);
                    let theme = *t;
                    let list = gpui::uniform_list(
                        "inspector-tree",
                        layout.rows.len(),
                        cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                            range.map(|ix| Self::render_tree_row(&layout.rows[ix], ix, &root, &theme, cx))
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(&self.inspector_tree.scroll);
                    div()
                        .flex_1()
                        .min_h(px(160.0))
                        .rounded(px(9.0))
                        .bg(t.panel_bg)
                        .border_1()
                        .border_color(t.border)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(
                            div().flex_1().min_h_0().relative().py(px(6.0)).px(px(6.0))
                                .child(list)
                                .child(
                                    div().absolute().inset_0().child(
                                        Scrollbar::vertical(&self.inspector_tree.scroll).viewport_from_layout(),
                                    ),
                                ),
                        )
                        .when(truncated, |d| {
                            d.child(
                                div().px(px(8.0)).py(px(6.0))
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child("仅展示前 800 个节点，请折叠节点或切换到源码查看全部"),
                            )
                        })
                        .into_any_element()
                }
                _ => render_code_editor_box(
                    &self.inspector_editor_input,
                    CodeEditorBoxOptions::from_theme(t)
                        .bg(t.panel_bg)
                        .border_color(if matches!(
                            content_state,
                            InspectorContentState::InvalidJson { .. }
                        ) {
                            t.red
                        } else {
                            t.border
                        })
                        .radius(px(9.0))
                        .readonly(!can_stage)
                        .min_height(px(160.0)),
                ),
            };

            div()
                .flex_1()
                .min_h_0()
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .child(if can_stage { "当前单元格" } else { "只读预览" }),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .when(is_null, |d| {
                                    d.child(
                                        div()
                                            .px(px(5.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(t.surface_2)
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_3)
                                            .child("NULL"),
                                    )
                                })
                                .when(is_modified, |d| {
                                    d.child(
                                        div()
                                            .px(px(5.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(t.amber_soft)
                                            .text_size(t.fs_xs())
                                            .text_color(t.amber)
                                            .child("已修改"),
                                    )
                                })
                                .child(
                                    div()
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(t.surface_2)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(col_type.clone()),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(t.fs_md())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child(header_label),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .min_h(px(28.0))
                        .flex()
                        .items_center()
                        .when(toolbar.show_json_controls, |d| d.justify_between())
                        .when(!toolbar.show_json_controls, |d| d.justify_end())
                        .gap(px(6.0))
                        .when(toolbar.show_json_controls, |d| {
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
                                            .id("insp-mode-editor")
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .text_size(t.fs_sm())
                                            .cursor_pointer()
                                            .bg(if view_mode == InspectorViewMode::Editor {
                                                t.panel_bg
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .text_color(if view_mode == InspectorViewMode::Editor {
                                                t.text_1
                                            } else {
                                                t.text_2
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.data.inspector_view_mode =
                                                    InspectorViewMode::Editor;
                                                cx.notify();
                                            }))
                                            .child("源码"),
                                    )
                                    .child(
                                        div()
                                            .id("insp-mode-tree")
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .text_size(t.fs_sm())
                                            .bg(if view_mode == InspectorViewMode::Tree {
                                                t.panel_bg
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .text_color(if !is_valid_json {
                                                t.text_3
                                            } else if view_mode == InspectorViewMode::Tree {
                                                t.text_1
                                            } else {
                                                t.text_2
                                            })
                                            .when(is_valid_json, |d| {
                                                d.cursor_pointer().on_click(cx.listener(
                                                    |this, _, _, cx| {
                                                        this.data.inspector_view_mode =
                                                            InspectorViewMode::Tree;
                                                        cx.notify();
                                                    },
                                                ))
                                            })
                                            .child("树形"),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .when(
                                    toolbar.show_json_controls
                                        && view_mode == InspectorViewMode::Editor,
                                    |d| {
                                        let format_disabled = !is_valid_json;
                                        let minify_disabled = !can_stage || !is_valid_json;
                                        d.child(
                                            mini_btn(
                                                "format-json-btn",
                                                "格式化",
                                                false,
                                                format_disabled,
                                            )
                                            .when(!format_disabled, |b| {
                                                b.on_click(cx.listener(|this, _, window, cx| {
                                                    let raw = this
                                                        .inspector_editor_input
                                                        .read(cx)
                                                        .text()
                                                        .to_string();
                                                    match serde_json::from_str::<serde_json::Value>(
                                                        &raw,
                                                    )
                                                    .and_then(|v| serde_json::to_string_pretty(&v))
                                                    {
                                                        Ok(pretty) => {
                                                            this.data.inspector_is_null = false;
                                                            this.inspector_editor_input.update(
                                                                cx,
                                                                |s, cx| {
                                                                    s.set_highlighter("json", cx);
                                                                    s.set_value(pretty, window, cx);
                                                                },
                                                            );
                                                            this.refresh_inspector_diagnostics(cx);
                                                            this.show_toast("JSON 已格式化", cx);
                                                        }
                                                        Err(_) => this.show_toast(
                                                            "当前内容不是合法 JSON",
                                                            cx,
                                                        ),
                                                    }
                                                }))
                                            }),
                                        )
                                        .child(
                                            mini_btn(
                                                "minify-json-btn",
                                                "压缩",
                                                false,
                                                minify_disabled,
                                            )
                                            .when(!minify_disabled, |b| {
                                                b.on_click(cx.listener(|this, _, window, cx| {
                                                    let raw = this
                                                        .inspector_editor_input
                                                        .read(cx)
                                                        .text()
                                                        .to_string();
                                                    match serde_json::from_str::<serde_json::Value>(
                                                        &raw,
                                                    )
                                                    .and_then(|v| serde_json::to_string(&v))
                                                    {
                                                        Ok(compact) => {
                                                            this.data.inspector_is_null = false;
                                                            this.inspector_editor_input.update(
                                                                cx,
                                                                |s, cx| {
                                                                    s.set_highlighter("json", cx);
                                                                    s.set_value(
                                                                        compact, window, cx,
                                                                    );
                                                                },
                                                            );
                                                            this.refresh_inspector_diagnostics(cx);
                                                            this.show_toast("JSON 已压缩", cx);
                                                        }
                                                        Err(_) => this.show_toast(
                                                            "当前内容不是合法 JSON",
                                                            cx,
                                                        ),
                                                    }
                                                }))
                                            }),
                                        )
                                    },
                                )
                                .when(
                                    toolbar.show_wrap_toggle
                                        && view_mode == InspectorViewMode::Editor,
                                    |d| {
                                        d.child(
                                            mini_btn("insp-wrap-btn", "换行", soft_wrap, false)
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.data.inspector_soft_wrap =
                                                        !this.data.inspector_soft_wrap;
                                                    let wrap = this.data.inspector_soft_wrap;
                                                    this.inspector_editor_input.update(
                                                        cx,
                                                        |ed, cx| ed.set_soft_wrap(wrap, window, cx),
                                                    );
                                                    cx.notify();
                                                })),
                                        )
                                    },
                                )
                                .when(
                                    toolbar.show_json_controls
                                        && view_mode == InspectorViewMode::Tree,
                                    |d| {
                                        d.child(
                                            mini_btn("tree-expand-all-btn", "展开", false, false)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.inspector_tree.reset(false);
                                                    cx.notify();
                                                })),
                                        )
                                        .child(
                                            mini_btn("tree-collapse-all-btn", "折叠", false, false)
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.inspector_tree.reset(true);
                                                    cx.notify();
                                                })),
                                        )
                                    },
                                )
                                .child(mini_btn("copy-insp-btn", "复制", false, false).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        let val = if this.data.inspector_is_null {
                                            "NULL".to_string()
                                        } else {
                                            this.inspector_editor_input.read(cx).text().to_string()
                                        };
                                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(val));
                                        this.show_toast("已复制检视器内容", cx);
                                    }),
                                )),
                        ),
                )
                .child(main_viewer)
                .child(div().flex_shrink_0().child(status_bar))
                .when(can_stage, |d| {
                    let stage_col_type = col_type.clone();
                    d.child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("apply-insp-btn")
                                    .flex_1()
                                    .h(t.control_h())
                                    .rounded(px(6.0))
                                    .bg(t.accent)
                                    .text_color(gpui::white())
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if this.data.inspector_is_null {
                                            this.stage_cell_update(sel_r, sel_c, None, cx);
                                            this.show_toast("已设为 NULL 并加入暂存区", cx);
                                            return;
                                        }
                                        let val = this
                                            .inspector_editor_input
                                            .read(cx)
                                            .text()
                                            .to_string();
                                        if is_json_col_type(&stage_col_type) {
                                            match serde_json::from_str::<serde_json::Value>(&val)
                                                .and_then(|v| serde_json::to_string(&v))
                                            {
                                                Ok(compact) => {
                                                    this.stage_cell_update(
                                                        sel_r,
                                                        sel_c,
                                                        Some(compact),
                                                        cx,
                                                    );
                                                    this.show_toast("单元格修改已加入暂存区", cx);
                                                }
                                                Err(_) => {
                                                    this.show_toast(
                                                        "JSON 语法有误，请先修正后再应用",
                                                        cx,
                                                    );
                                                }
                                            }
                                        } else {
                                            let next = match serde_json::from_str::<serde_json::Value>(
                                                &val,
                                            ) {
                                                Ok(
                                                    v @ (serde_json::Value::Object(_)
                                                    | serde_json::Value::Array(_)),
                                                ) => serde_json::to_string(&v).unwrap_or(val),
                                                _ => val,
                                            };
                                            this.stage_cell_update(sel_r, sel_c, Some(next), cx);
                                            this.show_toast("单元格修改已加入暂存区", cx);
                                        }
                                    }))
                                    .child("应用到暂存区"),
                            )
                            .when(!is_null, |b| {
                                b.child(
                                    div()
                                        .id("insp-set-null-btn")
                                        .h(t.control_h())
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_2)
                                        .border_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_md())
                                        .text_color(t.text_2)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.stage_cell_update(sel_r, sel_c, None, cx);
                                            this.sync_inspector_for_active_cell(window, cx);
                                            this.show_toast("已设为 NULL 并加入暂存区", cx);
                                        }))
                                        .child("设为 NULL"),
                                )
                            })
                            .when(is_modified, |b| {
                                b.child(
                                    div()
                                        .id("insp-revert-btn")
                                        .h(t.control_h())
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_2)
                                        .border_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_md())
                                        .text_color(t.text_2)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.sync_inspector_for_active_cell(window, cx);
                                            this.show_toast("已还原为当前单元格内容", cx);
                                        }))
                                        .child("还原"),
                                )
                            }),
                    )
                })
                .into_any_element()
        } else {
            let fields = (0..column_count).filter_map(|ci| {
                let (fname, ftype) = if let Some(ts) = &active_tab.table_state {
                    let col = ts.columns.get(ci)?;
                    (col.name.clone(), col.data_type.clone())
                } else {
                    let res = active_tab.sql_state.as_ref()?.active_result()?;
                    (res.columns.get(ci)?.clone(), "result".to_owned())
                };
                let raw = active_tab.cell_value(sel_r, ci);
                let is_null = raw.is_none();
                let is_json = is_json_col_type(&ftype)
                    || raw.is_some_and(|s| {
                        let t = s.trim_start();
                        (t.starts_with('{') || t.starts_with('['))
                            && serde_json::from_str::<serde_json::Value>(s).is_ok()
                    });
                let preview = raw
                    .map(|s| compact_cell_preview(s, 140))
                    .unwrap_or_else(|| self.data.settings.null_label.clone());
                let is_cur_col = ci == sel_c;

                Some(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .text_size(t.fs_sm())
                                .text_color(t.text_2)
                                .child(div().flex_1().min_w_0().truncate().child(fname))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .when(is_json, |d| {
                                            d.child(
                                                div()
                                                    .px(px(4.0))
                                                    .py(px(0.5))
                                                    .rounded(px(3.0))
                                                    .bg(t.accent_soft)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.accent)
                                                    .child("JSON"),
                                            )
                                        })
                                        .child(div().text_color(t.text_3).child(ftype))
                                        .child(
                                            div()
                                                .id(("row-form-copy", ci))
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(3.0))
                                                .bg(t.surface_2)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    let value = this
                                                        .active_tab()
                                                        .and_then(|tab| tab.cell_value(sel_r, ci))
                                                        .unwrap_or("NULL");
                                                    cx.write_to_clipboard(
                                                        gpui::ClipboardItem::new_string(
                                                            value.to_owned(),
                                                        ),
                                                    );
                                                    this.show_toast("已复制字段值", cx);
                                                }))
                                                .child("复制"),
                                        )
                                        .when(can_stage, |d| {
                                            d.child(
                                                div()
                                                    .id(("row-form-null", ci))
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(3.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.stage_cell_update(sel_r, ci, None, cx);
                                                        this.sync_inspector_for_active_cell(
                                                            window, cx,
                                                        );
                                                    }))
                                                    .child("NULL"),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .id(("row-form-val", ci))
                                .w_full()
                                .min_w_0()
                                .px(px(9.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(if is_cur_col { t.accent } else { t.border })
                                .text_size(t.fs_md())
                                .text_color(if is_null { t.text_3 } else { t.text_1 })
                                .cursor_pointer()
                                .hover(|s| s.border_color(t.accent))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    if is_table {
                                        if let Some(ts) = this
                                            .active_tab_mut()
                                            .and_then(|t| t.table_state.as_mut())
                                        {
                                            ts.selected_col_idx = ci;
                                        }
                                    } else if let Some(ss) =
                                        this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                    {
                                        ss.selected_col_idx = Some(ci);
                                    }
                                    this.sync_inspector_for_active_cell(window, cx);
                                    this.data.drawer_tab = DrawerTab::Cell;
                                    cx.notify();
                                }))
                                .child(div().w_full().min_w_0().truncate().child(preview)),
                        )
                        .into_any_element(),
                )
            });

            div()
                .flex_1()
                .w_full()
                .min_w_0()
                .overflow_y_scrollbar()
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(row_title),
                )
                .children(fields)
                .into_any_element()
        };

        div()
            .id("inspector-panel")
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(inspector_w))
            .occlude()
            .bg(with_alpha(t.sidebar_bg, 1.0))
            .border_l_1()
            .border_color(t.border_strong)
            .shadow_lg()
            .flex()
            .flex_col()
            .min_h_0()
            .child(
                div()
                    .px(px(12.0))
                    .py(px(9.0))
                    .border_b_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .p(px(2.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .child(
                                div()
                                    .id("drawer-cell-tab")
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_sm())
                                    .cursor_pointer()
                                    .bg(if is_cell {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if is_cell { t.text_1 } else { t.text_2 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.drawer_tab = DrawerTab::Cell;
                                        cx.notify();
                                    }))
                                    .child("单元格检视"),
                            )
                            .child(
                                div()
                                    .id("drawer-row-tab")
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_sm())
                                    .cursor_pointer()
                                    .bg(if !is_cell {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if !is_cell { t.text_1 } else { t.text_2 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.drawer_tab = DrawerTab::Row;
                                        cx.notify();
                                    }))
                                    .child("行表单"),
                            ),
                    )
                    .child(
                        div()
                            .id("close-drawer-btn")
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(t.text_2)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_2))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.drawer_open = false;
                                cx.notify();
                            }))
                            .child(hgi("cancel", 14.0, t.text_2)),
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
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn cache_tracks_edits_column_type_null_and_staged_original() {
        let cache = InspectorCache::default();
        let text = Rope::from(r#"{"a":1}"#);
        let a = cache.snapshot(&text, true, false);
        assert!(Rc::ptr_eq(&a, &cache.snapshot(&text.clone(), true, false)));
        assert!(!a.is_modified(Some("{ \"a\": 1 }")));
        assert!(a.is_modified(Some("{\"a\":2}")));
        assert!(!a.is_modified(Some("{\"a\":1}")));
        let edited = Rope::from(r#"{"a":2}"#);
        let b = cache.snapshot(&edited, true, false);
        assert!(!Rc::ptr_eq(&a, &b));
        assert!(b.is_modified(Some(r#"{"a":1}"#)));
        let invalid = Rope::from("x");
        assert!(matches!(
            cache.snapshot(&invalid, true, false).content,
            InspectorContentState::InvalidJson { .. }
        ));
        assert!(matches!(
            cache.snapshot(&invalid, false, false).content,
            InspectorContentState::PlainText { .. }
        ));
        let null = cache.snapshot(&invalid, false, true);
        assert!(!null.is_modified(None));
        assert!(null.is_modified(Some("")));
        assert!(matches!(null.content, InspectorContentState::Null));
    }

    #[test]
    fn tree_actions_resolve_exact_keys_and_copy_complete_values() {
        let text = "中文".repeat(200);
        let root = Rc::new(json!({"a/b~": {"": text}, "a.b": [true, null]}));
        let mut tree = InspectorTree::default();
        let full = tree.rows(&root);
        assert!(Rc::ptr_eq(&full, &tree.rows(&root)));
        for row in &full.rows {
            assert!(root.pointer(&row.path).is_some());
        }
        assert_eq!(node_copy_text(root.pointer("/a~1b~0/").unwrap()), text);
        assert_eq!(
            node_copy_text(root.pointer("/a.b").unwrap()),
            "[\n  true,\n  null\n]"
        );
        tree.reset(true);
        assert_eq!(tree.rows(&root).rows.len(), 3);
        tree.toggle("/a~1b~0");
        assert!(tree.rows(&root).rows.iter().any(|r| r.path == "/a~1b~0/"));
        tree.toggle("");
        assert_eq!(tree.rows(&root).rows.len(), 1);
        tree.reset(false);
        assert_eq!(tree.rows(&root).rows.len(), full.rows.len());
        let wide = Rc::new(json!(vec![1; 800]));
        let rows = tree.rows(&wide);
        assert!(rows.truncated);
        assert_eq!(rows.rows.len(), 800);
        assert_eq!(node_copy_text(&wide).lines().count(), 802);
    }

    #[test]
    fn toolbar_capabilities_match_column_type_and_content() {
        let dt = analyze_inspector_content("2026-12-02 11:00:32", false);
        assert_eq!(
            inspector_toolbar_capabilities("datetime", &dt),
            InspectorToolbarCapabilities {
                show_json_controls: false,
                show_wrap_toggle: false,
            }
        );
        assert_eq!(
            inspector_toolbar_capabilities("timestamp with time zone", &dt),
            InspectorToolbarCapabilities {
                show_json_controls: false,
                show_wrap_toggle: false,
            }
        );
        assert_eq!(
            inspector_toolbar_capabilities("int(11) unsigned", &InspectorContentState::Null),
            InspectorToolbarCapabilities {
                show_json_controls: false,
                show_wrap_toggle: false,
            }
        );

        let plain_text = analyze_inspector_content("hello world", false);
        assert_eq!(
            inspector_toolbar_capabilities("varchar(255)", &plain_text),
            InspectorToolbarCapabilities {
                show_json_controls: false,
                show_wrap_toggle: true,
            }
        );

        let json_in_text = analyze_inspector_content(r#"{"a":1}"#, false);
        assert_eq!(
            inspector_toolbar_capabilities("text", &json_in_text),
            InspectorToolbarCapabilities {
                show_json_controls: true,
                show_wrap_toggle: true,
            }
        );

        assert_eq!(
            inspector_toolbar_capabilities("jsonb", &InspectorContentState::Null),
            InspectorToolbarCapabilities {
                show_json_controls: true,
                show_wrap_toggle: true,
            }
        );
    }
}
