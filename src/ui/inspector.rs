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

#[derive(Debug, Clone, PartialEq, Eq)]
struct TimestampPreview {
    utc: String,
    local: String,
    relative: String,
    unix_secs: i64,
    is_unix_millis: bool,
    is_unix_secs: bool,
}

fn is_datetime_col_type(col_type: &str) -> bool {
    let lower = col_type.trim().to_ascii_lowercase();
    lower.contains("timestamp") || lower.contains("datetime") || lower == "date"
}

fn format_relative_time(target: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let diff = now.signed_duration_since(target);
    let secs = diff.num_seconds();
    let abs = secs.unsigned_abs();
    if is_en() {
        if abs < 5 {
            return "just now".into();
        }
        let (n, unit) = if abs < 60 {
            (abs, "s")
        } else if abs < 3600 {
            (abs / 60, "m")
        } else if abs < 86_400 {
            (abs / 3600, "h")
        } else if abs < 86_400 * 30 {
            (abs / 86_400, "d")
        } else if abs < 86_400 * 365 {
            (abs / (86_400 * 30), "mo")
        } else {
            (abs / (86_400 * 365), "y")
        };
        return if secs >= 0 {
            format!("{n}{unit} ago")
        } else {
            format!("in {n}{unit}")
        };
    }
    let suffix = if secs >= 0 { "前" } else { "后" };
    if abs < 5 {
        "刚刚".into()
    } else if abs < 60 {
        format!("{abs} 秒{suffix}")
    } else if abs < 3600 {
        format!("{} 分钟{suffix}", abs / 60)
    } else if abs < 86_400 {
        format!("{} 小时{suffix}", abs / 3600)
    } else if abs < 86_400 * 30 {
        format!("{} 天{suffix}", abs / 86_400)
    } else if abs < 86_400 * 365 {
        format!("{} 个月{suffix}", abs / (86_400 * 30))
    } else {
        format!("{} 年{suffix}", abs / (86_400 * 365))
    }
}

fn parse_timestamp_preview_at(
    col_type: &str,
    raw: &str,
    now: DateTime<Utc>,
) -> Option<TimestampPreview> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // 1. Unix seconds (10 digits, 1970-01-02..2100-01-01) or millis (13 digits)
    if trimmed.bytes().all(|b| b.is_ascii_digit()) {
        if trimmed.len() == 10 {
            let secs: i64 = trimmed.parse().ok()?;
            if (86_400..=4_102_444_800).contains(&secs) {
                let dt = Utc.timestamp_opt(secs, 0).single()?;
                let local = dt.with_timezone(&Local);
                return Some(TimestampPreview {
                    utc: dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                    local: local.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
                    relative: format_relative_time(dt, now),
                    unix_secs: secs,
                    is_unix_millis: false,
                    is_unix_secs: true,
                });
            }
        } else if trimmed.len() == 13 {
            let ms: i64 = trimmed.parse().ok()?;
            let secs = ms / 1000;
            if (86_400..=4_102_444_800).contains(&secs) {
                let dt = Utc.timestamp_millis_opt(ms).single()?;
                let local = dt.with_timezone(&Local);
                return Some(TimestampPreview {
                    utc: dt.format("%Y-%m-%d %H:%M:%S%.3f UTC").to_string(),
                    local: local.format("%Y-%m-%d %H:%M:%S%.3f %:z").to_string(),
                    relative: format_relative_time(dt, now),
                    unix_secs: secs,
                    is_unix_millis: true,
                    is_unix_secs: false,
                });
            }
        }
        return None;
    }

    // 2. RFC 3339 / ISO-8601 with timezone offset or Z
    if let Ok(fixed) = DateTime::parse_from_rfc3339(trimmed) {
        let dt = fixed.with_timezone(&Utc);
        let local = dt.with_timezone(&Local);
        return Some(TimestampPreview {
            utc: dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
            local: local.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
            relative: format_relative_time(dt, now),
            unix_secs: dt.timestamp(),
            is_unix_millis: false,
            is_unix_secs: false,
        });
    }

    // 3. Database formatted timestamps with offset (e.g. `2026-12-04 13:53:27+08:00` or `+08`)
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f%:z",
        "%Y-%m-%d %H:%M:%S%:z",
        "%Y-%m-%d %H:%M:%S%.f%#z",
        "%Y-%m-%d %H:%M:%S%#z",
        "%Y-%m-%dT%H:%M:%S%.f%:z",
        "%Y-%m-%dT%H:%M:%S%:z",
    ] {
        if let Ok(fixed) = DateTime::parse_from_str(trimmed, fmt) {
            let dt = fixed.with_timezone(&Utc);
            let local = dt.with_timezone(&Local);
            return Some(TimestampPreview {
                utc: dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                local: local.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
                relative: format_relative_time(dt, now),
                unix_secs: dt.timestamp(),
                is_unix_millis: false,
                is_unix_secs: false,
            });
        }
    }

    // 4. Naive datetime strings (assumed UTC for display conversion if datetime column or full timestamp)
    for fmt in [
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S",
    ] {
        if let Ok(naive) = NaiveDateTime::parse_from_str(trimmed, fmt) {
            let dt = Utc.from_utc_datetime(&naive);
            let local = dt.with_timezone(&Local);
            return Some(TimestampPreview {
                utc: dt.format("%Y-%m-%d %H:%M:%S UTC").to_string(),
                local: local.format("%Y-%m-%d %H:%M:%S %:z").to_string(),
                relative: format_relative_time(dt, now),
                unix_secs: dt.timestamp(),
                is_unix_millis: false,
                is_unix_secs: false,
            });
        }
    }

    let _ = is_datetime_col_type(col_type);
    None
}

fn format_now_for_cell(col_type: &str, preview: Option<&TimestampPreview>) -> String {
    let now = Utc::now();
    if let Some(p) = preview {
        if p.is_unix_millis {
            return now.timestamp_millis().to_string();
        }
        if p.is_unix_secs {
            return now.timestamp().to_string();
        }
    }
    let lower = col_type.trim().to_ascii_lowercase();
    if lower == "date" {
        Local::now().format("%Y-%m-%d").to_string()
    } else if lower.contains("timestamptz") || lower.contains("with time zone") {
        now.to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    } else {
        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    }
}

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
                    let col_name = res
                        .columns
                        .get(sel_c)
                        .map(|c| format!("{} (row #{})", c, sel_r + 1))
                        .unwrap_or_else(|| tr("未选中单元格", "No cell selected").into());
                    let orig = active_tab.cell_value(sel_r, sel_c);
                    let row_num = sel_r + 1;
                    let title = &active_tab.title;

                    (
                        col_name,
                        res.column_types.get(sel_c).cloned().unwrap_or_else(|| "SQL".into()),
                        sel_r,
                        sel_c,
                        false,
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
            let is_null = self.data.inspector_is_null;
            let snapshot = self.inspector_cache.snapshot(
                inspector_editor.read(cx).text(),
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
                    .child(tr("当前值为 SQL NULL", "Value is SQL NULL"))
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
                            .child(tf!("✓ 合法 JSON · {summary}", "✓ Valid JSON · {summary}")),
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
                                .child(tf!(
                                    "✗ JSON 错误 (L{line}:C{col}): {message}",
                                    "✗ JSON Error (L{line}:C{col}): {message}"
                                )),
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
                    .child(tf!(
                        "纯文本 · {chars} 字符 · {lines} 行",
                        "Plain text · {chars} chars · {lines} lines"
                    ))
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
                                    .child(tr(
                                        "仅展示前 800 个节点，请折叠节点或切换到源码查看全部",
                                        "Showing first 800 nodes; collapse nodes or switch to Source to view all",
                                    )),
                            )
                        })
                        .into_any_element()
                }
                _ => render_code_editor_box(
                    &inspector_editor,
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
                                .child(if can_stage {
                                    tr("当前单元格", "Current Cell")
                                } else {
                                    tr("只读预览", "Read-only Preview")
                                }),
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
                                            .child(tr("已修改", "Modified")),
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
                                            .child(tr("源码", "Source")),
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
                                            .child(tr("树形", "Tree")),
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
                                                tr("格式化", "Format"),
                                                false,
                                                format_disabled,
                                            )
                                            .when(!format_disabled, |b| {
                                                b.on_click(cx.listener(|this, _, window, cx| {
                                                    let Some(ed) = this.inspector_editor_input.clone() else {
                                                        return;
                                                    };
                                                    let raw = ed.read(cx).text().to_string();
                                                    match serde_json::from_str::<serde_json::Value>(
                                                        &raw,
                                                    )
                                                    .and_then(|v| serde_json::to_string_pretty(&v))
                                                    {
                                                        Ok(pretty) => {
                                                            this.data.inspector_is_null = false;
                                                            ed.update(cx, |s, cx| {
                                                                s.set_highlighter("json", cx);
                                                                s.set_value(pretty, window, cx);
                                                            });
                                                            this.refresh_inspector_diagnostics(cx);
                                                            this.show_toast(
                                                                tr("JSON 已格式化", "JSON formatted"),
                                                                cx,
                                                            );
                                                        }
                                                        Err(_) => this.show_toast(
                                                            tr(
                                                                "当前内容不是合法 JSON",
                                                                "Content is not valid JSON",
                                                            ),
                                                            cx,
                                                        ),
                                                    }
                                                }))
                                            }),
                                        )
                                        .child(
                                            mini_btn(
                                                "minify-json-btn",
                                                tr("压缩", "Minify"),
                                                false,
                                                minify_disabled,
                                            )
                                            .when(!minify_disabled, |b| {
                                                b.on_click(cx.listener(|this, _, window, cx| {
                                                    let Some(ed) = this.inspector_editor_input.clone() else {
                                                        return;
                                                    };
                                                    let raw = ed.read(cx).text().to_string();
                                                    match serde_json::from_str::<serde_json::Value>(
                                                        &raw,
                                                    )
                                                    .and_then(|v| serde_json::to_string(&v))
                                                    {
                                                        Ok(compact) => {
                                                            this.data.inspector_is_null = false;
                                                            ed.update(cx, |s, cx| {
                                                                s.set_highlighter("json", cx);
                                                                s.set_value(compact, window, cx);
                                                            });
                                                            this.refresh_inspector_diagnostics(cx);
                                                            this.show_toast(
                                                                tr("JSON 已压缩", "JSON minified"),
                                                                cx,
                                                            );
                                                        }
                                                        Err(_) => this.show_toast(
                                                            tr(
                                                                "当前内容不是合法 JSON",
                                                                "Content is not valid JSON",
                                                            ),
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
                                            mini_btn(
                                                "insp-wrap-btn",
                                                tr("换行", "Wrap"),
                                                soft_wrap,
                                                false,
                                            )
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.data.inspector_soft_wrap =
                                                        !this.data.inspector_soft_wrap;
                                                    let wrap = this.data.inspector_soft_wrap;
                                                    if let Some(ed) = this.inspector_editor_input.as_ref() {
                                                        ed.update(cx, |ed, cx| {
                                                            ed.set_soft_wrap(wrap, window, cx)
                                                        });
                                                    }
                                                    this.notify_inspector(cx);
                                                })),
                                        )
                                    },
                                )
                                .when(
                                    toolbar.show_json_controls
                                        && view_mode == InspectorViewMode::Tree,
                                    |d| {
                                        d.child(
                                            mini_btn(
                                                "tree-expand-all-btn",
                                                tr("展开", "Expand"),
                                                false,
                                                false,
                                            )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.inspector_tree.reset(false);
                                                    this.notify_inspector(cx);
                                                })),
                                        )
                                        .child(
                                            mini_btn(
                                                "tree-collapse-all-btn",
                                                tr("折叠", "Collapse"),
                                                false,
                                                false,
                                            )
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.inspector_tree.reset(true);
                                                    this.notify_inspector(cx);
                                                })),
                                        )
                                    },
                                )
                                .child(
                                    mini_btn("copy-insp-btn", tr("复制", "Copy"), false, false)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            let val = if this.data.inspector_is_null {
                                                "NULL".to_string()
                                            } else {
                                                this.inspector_editor_input
                                                    .as_ref()
                                                    .map(|ed| ed.read(cx).text().to_string())
                                                    .unwrap_or_default()
                                            };
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                val,
                                            ));
                                            this.show_toast(
                                                tr("已复制检视器内容", "Inspector content copied"),
                                                cx,
                                            );
                                        })),
                                ),
                        ),
                )
                .child(main_viewer)
                .when(can_stage, |d| {
                    let meta_opt = active_tab
                        .table_state
                        .as_ref()
                        .and_then(|ts| ts.columns.get(sel_c))
                        .map(|c| (c.enum_values.clone(), c.data_type.clone()));
                    let Some((enum_vals, dt)) = meta_opt else {
                        return d;
                    };
                    let is_bool = crate::ui::data_grid::is_boolean_col_type(&dt);
                    if enum_vals.is_empty() && !is_bool {
                        return d;
                    }
                    let choices: Vec<(&'static str, String, Option<String>)> = if !enum_vals.is_empty() {
                        enum_vals
                            .into_iter()
                            .take(24)
                            .map(|v| ("enum", v.clone(), Some(v)))
                            .collect()
                    } else {
                        vec![
                            ("bool", "true".into(), Some("true".into())),
                            ("bool", "false".into(), Some("false".into())),
                            ("bool", "NULL".into(), None),
                        ]
                    };
                    let label = if is_bool {
                        tr("布尔快捷切换", "Boolean Quick Set")
                    } else {
                        tr("枚举候选值", "Enum Values")
                    };
                    d.child(
                        div()
                            .flex_shrink_0()
                            .px(px(9.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(label),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(5.0))
                                    .children(choices.into_iter().enumerate().map(
                                        |(idx, (_, text, next_opt))| {
                                            div()
                                                .id(("insp-meta-choice", idx))
                                                .px(px(8.0))
                                                .py(px(2.5))
                                                .rounded(px(5.0))
                                                .bg(t.surface_2)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_1)
                                                .cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(t.accent_soft)
                                                        .border_color(t.accent)
                                                        .text_color(t.accent)
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.stage_cell_update(
                                                            sel_r,
                                                            sel_c,
                                                            next_opt.clone(),
                                                            cx,
                                                        );
                                                        this.sync_inspector_for_active_cell(
                                                            window, cx,
                                                        );
                                                        this.show_toast(
                                                            tr("已写入暂存区", "Change staged"),
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(text)
                                        },
                                    )),
                            ),
                    )
                })
                .when_some(
                    {
                        let ts_preview = if is_null {
                            None
                        } else {
                            let ed = inspector_editor.read(cx);
                            let rope = ed.text();
                            if rope.len() <= 64 {
                                let short_text = rope.to_string();
                                parse_timestamp_preview_at(&col_type, &short_text, Utc::now())
                            } else {
                                None
                            }
                        };
                        if ts_preview.is_some() || (can_stage && is_datetime_col_type(&col_type)) {
                            Some((ts_preview, col_type.clone()))
                        } else {
                            None
                        }
                    },
                    |d, (ts_preview, ts_col_type)| {
                        let now_val = format_now_for_cell(&ts_col_type, ts_preview.as_ref());
                        d.child(
                            div()
                                .flex_shrink_0()
                                .px(px(9.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(t.surface_1)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(5.0))
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_2)
                                                .child(tr("时间换算", "Timestamp"))
                                                .when_some(
                                                    ts_preview.as_ref().map(|p| p.relative.clone()),
                                                    |d, rel| {
                                                        d.child(
                                                            div()
                                                                .px(px(5.0))
                                                                .py(px(0.5))
                                                                .rounded(px(4.0))
                                                                .bg(t.accent_soft)
                                                                .text_color(t.accent)
                                                                .child(rel),
                                                        )
                                                    },
                                                ),
                                        )
                                        .when(can_stage, |d| {
                                            d.child(
                                                div()
                                                    .id("insp-fill-now-btn")
                                                    .px(px(6.0))
                                                    .py(px(1.5))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .cursor_pointer()
                                                    .hover(|s| {
                                                        s.bg(t.accent_soft)
                                                            .border_color(t.accent)
                                                            .text_color(t.accent)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.data.inspector_is_null = false;
                                                            let v = now_val.clone();
                                                            if let Some(ed) = this.inspector_editor_input.as_ref() {
                                                                ed.update(cx, |ed, cx| {
                                                                    ed.set_value(v, window, cx);
                                                                });
                                                            }
                                                            this.show_toast(
                                                                tr(
                                                                    "已填入当前时间，点击「应用到暂存区」生效",
                                                                    "Filled current time; click Stage to apply",
                                                                ),
                                                                cx,
                                                            );
                                                            cx.notify();
                                                        },
                                                    ))
                                                    .child(tr("填入 NOW()", "Fill NOW()")),
                                            )
                                        }),
                                )
                                .when_some(ts_preview, |d, p| {
                                    d.child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_3)
                                            .child(format!("UTC:   {}", p.utc))
                                            .child(format!("Local: {}", p.local))
                                            .child(format!("Unix:  {}", p.unix_secs)),
                                    )
                                }),
                        )
                    },
                )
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
                                            this.show_toast(
                                                tr("已设为 NULL 并加入暂存区", "Set to NULL and staged"),
                                                cx,
                                            );
                                            return;
                                        }
                                        let val = this
                                            .inspector_editor_input
                                            .as_ref()
                                            .map(|ed| ed.read(cx).text().to_string())
                                            .unwrap_or_default();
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
                                                    this.show_toast(
                                                        tr("单元格修改已加入暂存区", "Cell edit staged"),
                                                        cx,
                                                    );
                                                }
                                                Err(_) => {
                                                    this.show_toast(
                                                        tr(
                                                            "JSON 语法有误，请先修正后再应用",
                                                            "Invalid JSON syntax; fix before staging",
                                                        ),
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
                                            this.show_toast(
                                                tr("单元格修改已加入暂存区", "Cell edit staged"),
                                                cx,
                                            );
                                        }
                                    }))
                                    .child(tr("应用到暂存区", "Stage Change")),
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
                                            this.show_toast(
                                                tr("已设为 NULL 并加入暂存区", "Set to NULL and staged"),
                                                cx,
                                            );
                                        }))
                                        .child(tr("设为 NULL", "Set NULL")),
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
                                            this.show_toast(
                                                tr("已还原为当前单元格内容", "Reverted to cell value"),
                                                cx,
                                            );
                                        }))
                                        .child(tr("还原", "Revert")),
                                )
                            }),
                    )
                })
                .into_any_element()
        } else {
            let row_search = self.row_form_search_input.read(cx).value().trim().to_ascii_lowercase();
            let only_modified = self.data.row_form_only_modified;
            let hide_null = self.data.row_form_hide_null;
            let editing_col = self.data.row_form_editing_col;

            let table_tab_id = active_tab.id.clone();
            let row_staged_cols: HashSet<String> = self
                .data
                .staged_changes
                .iter()
                .filter(|ch| ch.tab_id == table_tab_id && ch.row_idx == sel_r)
                .filter_map(|ch| match &ch.kind {
                    crate::adapter::StagedChangeKind::Update { col, .. } => Some(col.clone()),
                    _ => None,
                })
                .collect();

            let fields: Vec<AnyElement> = (0..column_count)
                .filter_map(|ci| {
                    let (fname, ftype) = if let Some(ts) = &active_tab.table_state {
                        let col = ts.columns.get(ci)?;
                        (col.name.clone(), col.data_type.clone())
                    } else {
                        let res = active_tab.sql_state.as_ref()?.active_result()?;
                        (res.columns.get(ci)?.clone(), "result".to_owned())
                    };
                    let raw = active_tab.cell_value(sel_r, ci);
                    let is_null = raw.is_none();
                    let is_field_modified = row_staged_cols.contains(&fname);

                    if only_modified && !is_field_modified {
                        return None;
                    }
                    if hide_null && is_null {
                        return None;
                    }
                    if !row_search.is_empty()
                        && !fname.to_ascii_lowercase().contains(&row_search)
                        && !raw.is_some_and(|v| v.to_ascii_lowercase().contains(&row_search))
                    {
                        return None;
                    }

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
                    let is_editing = can_stage && editing_col == Some(ci);
                    let raw_owned = raw.unwrap_or_default().to_owned();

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
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(div().truncate().child(fname))
                                            .when(is_field_modified, |d| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px(px(4.0))
                                                        .py(px(0.5))
                                                        .rounded(px(3.0))
                                                        .bg(t.amber_soft)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.amber)
                                                        .child(tr("已改", "Mod")),
                                                )
                                            }),
                                    )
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
                                                    .id(("row-form-detail", ci))
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(3.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .cursor_pointer()
                                                    .hover(|s| {
                                                        s.bg(t.surface_3).text_color(t.text_1)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            if is_table {
                                                                if let Some(ts) = this
                                                                    .active_tab_mut()
                                                                    .and_then(|t| {
                                                                        t.table_state.as_mut()
                                                                    })
                                                                {
                                                                    ts.selected_col_idx = ci;
                                                                }
                                                            } else if let Some(ss) = this
                                                                .active_tab_mut()
                                                                .and_then(|t| t.sql_state.as_mut())
                                                            {
                                                                ss.selected_col_idx = Some(ci);
                                                            }
                                                            this.sync_inspector_for_active_cell(
                                                                window, cx,
                                                            );
                                                            this.data.drawer_tab = DrawerTab::Cell;
                                                            cx.notify();
                                                        },
                                                    ))
                                                    .child(tr("详情", "View")),
                                            )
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
                                                    .hover(|s| {
                                                        s.bg(t.surface_3).text_color(t.text_1)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            let value = this
                                                                .active_tab()
                                                                .and_then(|tab| {
                                                                    tab.cell_value(sel_r, ci)
                                                                })
                                                                .unwrap_or("NULL");
                                                            cx.write_to_clipboard(
                                                                gpui::ClipboardItem::new_string(
                                                                    value.to_owned(),
                                                                ),
                                                            );
                                                            this.show_toast(
                                                                tr("已复制字段值", "Field value copied"),
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(tr("复制", "Copy")),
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
                                                        .hover(|s| {
                                                            s.bg(t.red_soft).text_color(t.red)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                cx.stop_propagation();
                                                                this.stage_cell_update(
                                                                    sel_r, ci, None, cx,
                                                                );
                                                                this.sync_inspector_for_active_cell(
                                                                    window, cx,
                                                                );
                                                            },
                                                        ))
                                                        .child("NULL"),
                                                )
                                            }),
                                    ),
                            )
                            .child(if is_editing {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(6.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.accent)
                                            .child(
                                                gpui_component::input::Input::new(
                                                    &self.row_form_edit_input,
                                                )
                                                .appearance(false)
                                                .px_0()
                                                .py_0()
                                                .h(px(22.0))
                                                .text_size(t.fs_md()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(("row-form-save", ci))
                                            .px(px(8.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .bg(t.accent)
                                            .text_size(t.fs_xs())
                                            .text_color(gpui::white())
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.commit_row_form_edit(window, cx);
                                            }))
                                            .child(tr("暂存", "Stage")),
                                    )
                                    .child(
                                        div()
                                            .id(("row-form-cancel", ci))
                                            .px(px(6.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .bg(t.surface_2)
                                            .border_1()
                                            .border_color(t.border)
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_2)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.data.row_form_editing_col = None;
                                                cx.notify();
                                            }))
                                            .child(tr("取消", "Cancel")),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .id(("row-form-val", ci))
                                    .w_full()
                                    .min_w_0()
                                    .px(px(9.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(if is_field_modified {
                                        t.amber
                                    } else if is_cur_col {
                                        t.accent
                                    } else {
                                        t.border
                                    })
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
                                        if can_stage && !is_json && !raw_owned.contains('\n') {
                                            this.data.row_form_editing_col = Some(ci);
                                            let initial = raw_owned.clone();
                                            this.row_form_edit_input.update(cx, |inp, cx| {
                                                inp.set_value(initial, window, cx);
                                                inp.focus(window, cx);
                                            });
                                            cx.notify();
                                        } else {
                                            this.sync_inspector_for_active_cell(window, cx);
                                            this.data.drawer_tab = DrawerTab::Cell;
                                            cx.notify();
                                        }
                                    }))
                                    .child(div().w_full().min_w_0().truncate().child(preview))
                                    .into_any_element()
                            })
                            .into_any_element(),
                    )
                })
                .collect();

            div()
                .flex_1()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .pt(px(10.0))
                        .pb(px(8.0))
                        .border_b_1()
                        .border_color(t.border)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(t.fs_sm())
                                        .text_color(t.text_3)
                                        .child(row_title),
                                )
                                .child(
                                    div()
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child({
                                            let shown = fields.len();
                                            tf!("{shown} / {column_count} 列", "{shown} / {column_count} cols")
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .h(px(28.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(hgi("search", 12.0, t.text_3))
                                .child(
                                    div().flex_1().min_w_0().child(
                                        gpui_component::input::Input::new(
                                            &self.row_form_search_input,
                                        )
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
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when(can_stage, |d| {
                                    d.child(
                                        div()
                                            .id("row-form-filter-mod")
                                            .px(px(7.0))
                                            .py(px(2.5))
                                            .rounded(px(5.0))
                                            .text_size(t.fs_xs())
                                            .cursor_pointer()
                                            .bg(if only_modified {
                                                t.amber_soft
                                            } else {
                                                t.surface_2
                                            })
                                            .border_1()
                                            .border_color(if only_modified {
                                                t.amber
                                            } else {
                                                t.border
                                            })
                                            .text_color(if only_modified {
                                                t.amber
                                            } else {
                                                t.text_2
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.data.row_form_only_modified =
                                                    !this.data.row_form_only_modified;
                                                cx.notify();
                                            }))
                                            .child(tr("仅看已修改", "Modified only")),
                                    )
                                })
                                .child(
                                    div()
                                        .id("row-form-filter-null")
                                        .px(px(7.0))
                                        .py(px(2.5))
                                        .rounded(px(5.0))
                                        .text_size(t.fs_xs())
                                        .cursor_pointer()
                                        .bg(if hide_null {
                                            t.accent_soft
                                        } else {
                                            t.surface_2
                                        })
                                        .border_1()
                                        .border_color(if hide_null { t.accent } else { t.border })
                                        .text_color(if hide_null { t.accent } else { t.text_2 })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.data.row_form_hide_null =
                                                !this.data.row_form_hide_null;
                                            cx.notify();
                                        }))
                                        .child(tr("隐藏 NULL", "Hide NULL")),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("row-form-scroll")
                        .flex_1()
                        .w_full()
                        .min_w_0()
                        .overflow_y_scrollbar()
                        .p(px(12.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .when(fields.is_empty(), |d| {
                            d.child(
                                div()
                                    .py(px(20.0))
                                    .text_center()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(tr("没有匹配的字段", "No matching fields")),
                            )
                        })
                        .children(fields)
                        .when_some(
                            active_tab
                                .table_state
                                .as_ref()
                                .map(|ts| self.find_incoming_references(&ts.table))
                                .filter(|v| !v.is_empty()),
                            |d, fks| {
                                d.child(
                                    div()
                                        .mt(px(6.0))
                                        .pt(px(10.0))
                                        .border_t_1()
                                        .border_color(t.border)
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(t.fs_xs())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.text_2)
                                                .child({
                                                    let count = fks.len();
                                                    tf!(
                                                        "关联子表记录 (Referenced By · {count})",
                                                        "Referenced By ({count})"
                                                    )
                                                }),
                                        )
                                        .children(fks.into_iter().take(10).enumerate().map(
                                            |(fi, fk)| {
                                                let lbl = format!(
                                                    "{}.{}  →  {}",
                                                    fk.child_table, fk.child_col, fk.parent_col
                                                );
                                                div()
                                                    .id(("row-form-rev-fk", fi))
                                                    .px(px(8.0))
                                                    .py(px(5.0))
                                                    .rounded(px(6.0))
                                                    .bg(t.panel_bg)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_sm())
                                                    .text_color(t.cyan)
                                                    .cursor_pointer()
                                                    .hover(|s| {
                                                        s.border_color(t.accent).bg(t.surface_2)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.jump_to_incoming_fk(
                                                                sel_r, &fk, window, cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(format!("{lbl} ↗"))
                                            },
                                        )),
                                )
                            },
                        ),
                )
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
                                    .child(tr("单元格检视", "Cell")),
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
                                    .child(tr("行表单", "Row Form")),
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
                                this.close_inspector();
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

    #[test]
    fn timestamp_preview_parses_iso_and_unix_epochs() {
        let now = Utc.with_ymd_and_hms(2026, 12, 4, 12, 0, 0).unwrap();
        let iso = parse_timestamp_preview_at("timestamptz", "2026-12-04T11:57:00Z", now).unwrap();
        assert_eq!(iso.utc, "2026-12-04 11:57:00 UTC");
        assert_eq!(iso.relative, "3 分钟前");

        let unix_s = parse_timestamp_preview_at("bigint", "1764849600", now).unwrap();
        assert!(unix_s.is_unix_secs);
        assert_eq!(unix_s.unix_secs, 1764849600);

        let unix_ms = parse_timestamp_preview_at("bigint", "1764849600123", now).unwrap();
        assert!(unix_ms.is_unix_millis);
        assert_eq!(unix_ms.unix_secs, 1764849600);

        assert!(parse_timestamp_preview_at("int", "42", now).is_none());
    }
}
