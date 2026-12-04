use crate::adapter::TableDataQuery;
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::code_editor::{
    new_code_editor_state, render_code_editor_box, sync_json_editor, CodeEditorBoxOptions,
    CodeEditorOptions,
};
use crate::ui::icons::hgi;
use crate::ui::modals::dialog_button;
use crate::ui::state::{ActiveModal, RedisKeyItem, RedisKeyModalState, TableTabState};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, Context, Focusable, Hsla, InteractiveElement,
    ParentElement, Styled, UniformListScrollHandle, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;

fn redis_type_requires_json(key_type: &str) -> bool {
    matches!(key_type, "hash" | "list" | "set" | "zset")
}

pub(super) fn build_redis_save_commands(
    key: &str,
    key_type: &str,
    raw_value: &str,
    ttl_secs: Option<i64>,
    keep_ttl_if_empty: bool,
) -> Result<Vec<Vec<Value>>, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err(tr("键名不能为空", "Key name cannot be empty").into());
    }
    let mut cmds = Vec::new();
    match key_type {
        "string" => {
            if keep_ttl_if_empty && ttl_secs.is_none() {
                cmds.push(vec![
                    json!("SET"),
                    json!(key),
                    json!(raw_value),
                    json!("KEEPTTL"),
                ]);
            } else {
                cmds.push(vec![json!("SET"), json!(key), json!(raw_value)]);
            }
        }
        "hash" => {
            let parsed: Value = serde_json::from_str(raw_value.trim()).map_err(|e| {
                tf!(
                    "Hash 值需要 JSON 对象，如 {{\"field\":\"val\"}}：{e}",
                    "Hash value must be a JSON object, e.g. {{\"field\":\"val\"}}: {e}"
                )
            })?;
            let Value::Object(map) = parsed else {
                return Err(tr("Hash 值必须为 JSON 对象", "Hash value must be a JSON object").into());
            };
            if map.is_empty() {
                return Err(tr("Hash 至少需要一个字段", "Hash requires at least one field").into());
            }
            cmds.push(vec![json!("DEL"), json!(key)]);
            let mut argv = vec![json!("HSET"), json!(key)];
            for (k, v) in map {
                let val_str = match v {
                    Value::String(s) => s,
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                argv.push(json!(k));
                argv.push(json!(val_str));
            }
            cmds.push(argv);
        }
        "list" | "set" => {
            let parsed: Value = serde_json::from_str(raw_value.trim()).map_err(|e| {
                tf!(
                    "列表/集合需要 JSON 数组，如 [\"a\",\"b\"]：{e}",
                    "List/Set value must be a JSON array, e.g. [\"a\",\"b\"]: {e}"
                )
            })?;
            let Value::Array(items) = parsed else {
                return Err(
                    tr(
                        "列表/集合值必须为 JSON 数组",
                        "List/Set value must be a JSON array",
                    )
                    .into(),
                );
            };
            if items.is_empty() {
                return Err(tr("至少需要一个元素", "At least one element is required").into());
            }
            cmds.push(vec![json!("DEL"), json!(key)]);
            let op = if key_type == "list" { "RPUSH" } else { "SADD" };
            let mut argv = vec![json!(op), json!(key)];
            for item in items {
                let s = match item {
                    Value::String(s) => s,
                    Value::Null => String::new(),
                    other => other.to_string(),
                };
                argv.push(json!(s));
            }
            cmds.push(argv);
        }
        "zset" => {
            let parsed: Value = serde_json::from_str(raw_value.trim()).map_err(|e| {
                tf!(
                    "ZSet 需要二维数组 [[\"member\", score], ...]：{e}",
                    "ZSet value must be a 2D array [[\"member\", score], ...]: {e}"
                )
            })?;
            let Value::Array(items) = parsed else {
                return Err(tr("ZSet 值必须为 JSON 数组", "ZSet value must be a JSON array").into());
            };
            if items.is_empty() {
                return Err(tr("ZSet 至少需要一个成员", "ZSet requires at least one member").into());
            }
            cmds.push(vec![json!("DEL"), json!(key)]);
            let mut argv = vec![json!("ZADD"), json!(key)];
            for item in items {
                let Value::Array(pair) = item else {
                    return Err(
                        tr(
                            "ZSet 每项必须是 [\"member\", score]",
                            "Each ZSet entry must be [\"member\", score]",
                        )
                        .into(),
                    );
                };
                if pair.len() != 2 {
                    return Err(
                        tr(
                            "ZSet 每项必须是 [\"member\", score]",
                            "Each ZSet entry must be [\"member\", score]",
                        )
                        .into(),
                    );
                }
                let member = match &pair[0] {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                let score = pair[1]
                    .as_f64()
                    .or_else(|| pair[1].as_str().and_then(|s| s.parse::<f64>().ok()))
                    .ok_or_else(|| {
                        let raw_score = &pair[1];
                        tf!("ZSet 分数无效：{raw_score:?}", "Invalid ZSet score: {raw_score:?}")
                    })?;
                argv.push(json!(score));
                argv.push(json!(member));
            }
            cmds.push(argv);
        }
        other => {
            return Err(tf!(
                "暂不支持编辑 {other} 类型的键",
                "Editing keys of type '{other}' is not supported"
            ));
        }
    }

    if let Some(ttl) = ttl_secs {
        if ttl > 0 {
            cmds.push(vec![json!("EXPIRE"), json!(key), json!(ttl)]);
        } else {
            cmds.push(vec![json!("PERSIST"), json!(key)]);
        }
    }
    Ok(cmds)
}

fn format_loaded_redis_value(key_type: &str, raw_json_result: &str) -> String {
    let Ok(val) = serde_json::from_str::<Value>(raw_json_result) else {
        return raw_json_result.to_string();
    };
    match key_type {
        "string" => match val {
            Value::String(s) => s,
            Value::Null => String::new(),
            other => other.to_string(),
        },
        "hash" => {
            if let Value::Array(items) = val {
                let mut map = serde_json::Map::new();
                // HGETALL in RESP2/3 may come as flat [k, v, ...] or [[k, v], ...]
                if items.first().is_some_and(Value::is_array) {
                    for pair in items {
                        if let Value::Array(kv) = pair {
                            if kv.len() >= 2 {
                                let k = kv[0].as_str().map(str::to_string).unwrap_or_else(|| kv[0].to_string());
                                map.insert(k, kv[1].clone());
                            }
                        }
                    }
                } else {
                    for chunk in items.chunks(2) {
                        if chunk.len() == 2 {
                            let k = chunk[0]
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| chunk[0].to_string());
                            map.insert(k, chunk[1].clone());
                        }
                    }
                }
                return serde_json::to_string_pretty(&Value::Object(map))
                    .unwrap_or_else(|_| "{}".into());
            }
            serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw_json_result.to_string())
        }
        "zset" => {
            if let Value::Array(items) = val {
                let pairs: Vec<Value> = if items.first().is_some_and(Value::is_array) {
                    items
                } else {
                    items
                        .chunks(2)
                        .filter(|c| c.len() == 2)
                        .map(|c| {
                            let score = c[1]
                                .as_str()
                                .and_then(|s| s.parse::<f64>().ok())
                                .map(|n| json!(n))
                                .unwrap_or_else(|| c[1].clone());
                            json!([c[0], score])
                        })
                        .collect()
                };
                return serde_json::to_string_pretty(&Value::Array(pairs))
                    .unwrap_or_else(|_| "[]".into());
            }
            serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw_json_result.to_string())
        }
        _ => serde_json::to_string_pretty(&val).unwrap_or_else(|_| raw_json_result.to_string()),
    }
}

impl VeloDbApp {
    pub fn open_redis_new_key_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr(
                    "当前连接为只读模式，无法新增键",
                    "Cannot create key in read-only mode",
                ),
                cx,
            );
            return;
        }
        let key_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("例如 session:user:1", "e.g. session:user:1"))
        });
        let ttl_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("-1（永不过期）", "-1 (No expiry)"))
        });
        let value_input = new_code_editor_state(
            CodeEditorOptions::json(self.data.settings.show_line_numbers).language("text"),
            window,
            cx,
        );
        cx.subscribe_in(&value_input, window, |this, ed, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let force_json = this
                    .redis_key_state
                    .as_ref()
                    .is_some_and(|st| redis_type_requires_json(&st.key_type));
                sync_json_editor(&ed, force_json, cx);
            }
        })
        .detach();
        self.redis_key_state = Some(RedisKeyModalState {
            is_new: true,
            key_type: "string".to_string(),
            key_input: key_input.clone(),
            ttl_input,
            value_input,
            loading: false,
            busy: false,
            error: None,
        });
        self.data.active_modal = ActiveModal::RedisKeyEditor;
        key_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn open_redis_edit_key_modal(
        &mut self,
        key: String,
        key_type: String,
        ttl: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr(
                    "当前连接为只读模式，无法编辑键",
                    "Cannot edit key in read-only mode",
                ),
                cx,
            );
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let normalized_type = match key_type.trim().to_ascii_lowercase().as_str() {
            "string" | "hash" | "list" | "set" | "zset" => key_type.trim().to_ascii_lowercase(),
            other => other.to_string(),
        };
        let key_input = cx.new(|cx| InputState::new(window, cx).default_value(key.clone()));
        let ttl_input = cx.new(|cx| InputState::new(window, cx).default_value(ttl));
        let force_json = redis_type_requires_json(&normalized_type);
        let value_input = new_code_editor_state(
            CodeEditorOptions::json(self.data.settings.show_line_numbers)
                .language(if force_json { "json" } else { "text" }),
            window,
            cx,
        );
        cx.subscribe_in(&value_input, window, |this, ed, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                let force_json = this
                    .redis_key_state
                    .as_ref()
                    .is_some_and(|st| redis_type_requires_json(&st.key_type));
                sync_json_editor(&ed, force_json, cx);
            }
        })
        .detach();

        let read_cmd = match normalized_type.as_str() {
            "string" => json!({ "command": ["GET", key] }),
            "hash" => json!({ "command": ["HGETALL", key] }),
            "list" => json!({ "command": ["LRANGE", key, "0", "-1"] }),
            "set" => json!({ "command": ["SMEMBERS", key] }),
            "zset" => json!({ "command": ["ZRANGE", key, "0", "-1", "WITHSCORES"] }),
            _ => json!({ "command": ["TYPE", key] }),
        };

        self.redis_key_state = Some(RedisKeyModalState {
            is_new: false,
            key_type: normalized_type.clone(),
            key_input,
            ttl_input,
            value_input: value_input.clone(),
            loading: true,
            busy: false,
            error: None,
        });
        self.data.active_modal = ActiveModal::RedisKeyEditor;
        cx.notify();

        let session = self.session_generation;
        let rt = self.rt.clone();
        let payload = read_cmd.to_string();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { adapter.execute_sql(&payload, true).await })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    let Some(st) = app.redis_key_state.as_mut() else {
                        return;
                    };
                    if st.value_input != value_input {
                        return;
                    }
                    st.loading = false;
                    match res {
                        Ok(Ok(qres)) => {
                            let raw = qres.rows.cell(0, 0).unwrap_or("");
                            let formatted = format_loaded_redis_value(&normalized_type, raw);
                            value_input.update(cx, |ed, cx| ed.set_value(formatted, window, cx));
                            sync_json_editor(
                                &value_input,
                                redis_type_requires_json(&normalized_type),
                                cx,
                            );
                        }
                        Ok(Err(e)) => {
                            st.error = Some(tf!("读取键值失败：{e}", "Failed to load key value: {e}"))
                        }
                        Err(e) => {
                            st.error = Some(tf!("读取键值失败：{e}", "Failed to load key value: {e}"))
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn delete_redis_key(&mut self, key: String, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr(
                    "当前连接为只读模式，无法删除键",
                    "Cannot delete key in read-only mode",
                ),
                cx,
            );
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let payload = json!({ "command": ["DEL", key] }).to_string();
        let log_ctx = self.execution_log_context();
        let payload_log = payload.clone();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.execute_sql(&payload, false).await })
                .await;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(_)) => {
                        app.data.execution_logs = crate::config::append_execution_log(
                            log_ctx.build_entry(
                                crate::config::ExecutionLogSource::RedisEditor,
                                payload_log,
                                elapsed_ms,
                                None,
                                None,
                                None,
                            ),
                        );
                        app.data.active_modal = ActiveModal::None;
                        app.redis_key_state = None;
                        app.reload_active_table(cx);
                        app.load_redis_keys(cx);
                        app.show_toast(tf!("已删除键 {key}", "Deleted key {key}"), cx);
                    }
                    Ok(Err(e)) => {
                        let msg = e.to_string();
                        app.data.execution_logs = crate::config::append_execution_log(
                            log_ctx.build_entry(
                                crate::config::ExecutionLogSource::RedisEditor,
                                payload_log,
                                elapsed_ms,
                                None,
                                None,
                                Some(msg.clone()),
                            ),
                        );
                        app.show_toast(tf!("删除失败：{msg}", "Delete failed: {msg}"), cx);
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        app.data.execution_logs = crate::config::append_execution_log(
                            log_ctx.build_entry(
                                crate::config::ExecutionLogSource::RedisEditor,
                                payload_log,
                                elapsed_ms,
                                None,
                                None,
                                Some(msg.clone()),
                            ),
                        );
                        app.show_toast(tf!("删除失败：{msg}", "Delete failed: {msg}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_redis_key(&mut self, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr(
                    "当前连接为只读模式，无法保存键",
                    "Cannot save key in read-only mode",
                ),
                cx,
            );
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let cmds = {
            let Some(st) = self.redis_key_state.as_ref() else {
                return;
            };
            if st.busy || st.loading {
                return;
            }
            let key = st.key_input.read(cx).value().to_string();
            let ttl_raw = st.ttl_input.read(cx).value().trim().to_string();
            let ttl_secs = if ttl_raw.is_empty() {
                None
            } else {
                match ttl_raw.parse::<i64>() {
                    Ok(v) => Some(v),
                    Err(_) => {
                        if let Some(st) = self.redis_key_state.as_mut() {
                            st.error = Some(
                                tr(
                                    "TTL 必须为整数（秒），-1 表示永不过期",
                                    "TTL must be an integer in seconds (-1 for no expiry)",
                                )
                                .into(),
                            );
                        }
                        cx.notify();
                        return;
                    }
                }
            };
            let val_text = st.value_input.read(cx).text().to_string();
            match build_redis_save_commands(&key, &st.key_type, &val_text, ttl_secs, !st.is_new) {
                Ok(c) => c,
                Err(err) => {
                    if let Some(st) = self.redis_key_state.as_mut() {
                        st.error = Some(err);
                    }
                    cx.notify();
                    return;
                }
            }
        };

        if let Some(st) = self.redis_key_state.as_mut() {
            if st.busy || st.loading {
                return;
            }
            st.busy = true;
            st.error = None;
        }
        cx.notify();

        let log_ctx = self.execution_log_context();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let payload = if cmds.len() == 1 {
            json!({ "command": cmds[0] }).to_string()
        } else {
            json!({ "commands": cmds }).to_string()
        };
        let payload_log = payload.clone();
        let started = std::time::Instant::now();
        cx.spawn(async move |this, cx| {
            let res: Result<(), String> = rt
                .spawn(async move {
                    adapter
                        .execute_sql(&payload, false)
                        .await
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r);
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;

            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                if let Some(st) = app.redis_key_state.as_mut() {
                    st.busy = false;
                }
                match res {
                    Ok(()) => {
                        app.data.execution_logs = crate::config::append_execution_log(
                            log_ctx.build_entry(
                                crate::config::ExecutionLogSource::RedisEditor,
                                payload_log,
                                elapsed_ms,
                                None,
                                None,
                                None,
                            ),
                        );
                        app.data.active_modal = ActiveModal::None;
                        app.redis_key_state = None;
                        app.reload_active_table(cx);
                        app.load_redis_keys(cx);
                        app.show_toast(tr("Redis 键值已保存", "Redis key saved"), cx);
                    }
                    Err(e) => {
                        app.data.execution_logs = crate::config::append_execution_log(
                            log_ctx.build_entry(
                                crate::config::ExecutionLogSource::RedisEditor,
                                payload_log,
                                elapsed_ms,
                                None,
                                None,
                                Some(e.clone()),
                            ),
                        );
                        if let Some(st) = app.redis_key_state.as_mut() {
                            st.error = Some(tf!("保存失败：{e}", "Save failed: {e}"));
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn modal_redis_key_editor(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.redis_key_state.as_ref() else {
            return div().into_any_element();
        };
        let is_new = st.is_new;
        let current_key = st.key_input.read(cx).value().to_string();

        let type_btn = |ty: &'static str| {
            let active = st.key_type == ty;
            div()
                .id(gpui::SharedString::from(format!("redis-type-{ty}")))
                .px(px(9.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .text_size(t.fs_xs())
                .cursor_pointer()
                .bg(if active { t.panel_bg } else { gpui::transparent_black() })
                .text_color(if active { t.text_1 } else { t.text_3 })
                .on_click(cx.listener(move |this, _, _, cx| {
                    let editor_to_sync = if let Some(s) = this.redis_key_state.as_mut() {
                        if s.is_new {
                            s.key_type = ty.to_string();
                            Some(s.value_input.clone())
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    if let Some(ed) = editor_to_sync {
                        sync_json_editor(&ed, redis_type_requires_json(ty), cx);
                    }
                    cx.notify();
                }))
                .child(ty)
        };

        let hint = match st.key_type.as_str() {
            "hash" => tr(
                "输入 JSON 对象，例如：{\"name\":\"alice\",\"role\":\"admin\"}",
                "Enter a JSON object, e.g. {\"name\":\"alice\",\"role\":\"admin\"}",
            ),
            "list" | "set" => tr(
                "输入 JSON 数组，例如：[\"item1\",\"item2\"]",
                "Enter a JSON array, e.g. [\"item1\",\"item2\"]",
            ),
            "zset" => tr(
                "输入二维 JSON 数组，例如：[[\"alice\",100],[\"bob\",80]]",
                "Enter a 2D JSON array, e.g. [[\"alice\",100],[\"bob\",80]]",
            ),
            _ => tr(
                "输入字符串内容（支持多行文本或 JSON 字符串）",
                "Enter string content (multi-line text or JSON supported)",
            ),
        };

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.text_2)
                            .child(tr("数据类型", "Data Type")),
                    )
                    .child(
                        div()
                            .flex()
                            .p(px(2.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .child(type_btn("string"))
                            .child(type_btn("hash"))
                            .child(type_btn("list"))
                            .child(type_btn("set"))
                            .child(type_btn("zset")),
                    ),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(3)
                    .gap(px(10.0))
                    .child(
                        div()
                            .col_span(2)
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tr("键名 (Key)", "Key")),
                            )
                            .child(
                                div()
                                    .h(t.control_h())
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .child(
                                        Input::new(&st.key_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(t.control_h())
                                            .text_size(t.fs_md())
                                            .disabled(!is_new),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tr("TTL（秒，-1 永久）", "TTL (sec, -1 persistent)")),
                            )
                            .child(
                                div()
                                    .h(t.control_h())
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .child(
                                        Input::new(&st.ttl_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(t.control_h())
                                            .text_size(t.fs_md()),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(div().text_size(t.fs_xs()).text_color(t.text_3).child(hint))
                    .child(if st.loading {
                        div()
                            .h(px(210.0))
                            .rounded(px(6.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border)
                            .overflow_hidden()
                            .p(px(12.0))
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child(tr("正在读取键值…", "Loading key value…"))
                            .into_any_element()
                    } else {
                        render_code_editor_box(
                            &st.value_input,
                            CodeEditorBoxOptions::from_theme(t)
                                .bg(t.panel_bg)
                                .radius(px(6.0))
                                .font_size(t.fs_sm())
                                .fixed_height(px(210.0)),
                        )
                    }),
            )
            .when_some(st.error.as_ref(), |d, err| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(t.red_soft)
                        .text_color(t.red)
                        .text_size(t.fs_sm())
                        .child(err.clone()),
                )
            })
            .into_any_element();

        let busy = st.busy;
        let loading = st.loading;
        let disabled = busy || loading;
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(div().when(!is_new, |d| {
                d.child(
                    dialog_button("redis-del-btn", tr("删除此键", "Delete Key"), false, t)
                        .when(disabled, |b| b.opacity(0.45).cursor_default())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !disabled {
                                this.delete_redis_key(current_key.clone(), cx);
                            }
                        })),
                )
            }))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        dialog_button("redis-cancel-btn", tr("取消", "Cancel"), false, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.data.active_modal = ActiveModal::None;
                                this.redis_key_state = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .child(
                        dialog_button(
                            "redis-save-btn",
                            if loading {
                                tr("读取中…", "Loading…")
                            } else if busy {
                                tr("保存中…", "Saving…")
                            } else {
                                tr("保存键值", "Save")
                            },
                            true,
                            t,
                        )
                        .when(disabled, |b| b.opacity(0.45).cursor_default())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !disabled {
                                this.save_redis_key(cx);
                            }
                        })),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "redis-key-modal",
            640.0,
            if is_new {
                tr("新增 Redis / Valkey 键", "New Redis / Valkey Key").into()
            } else {
                tr("编辑 Redis / Valkey 键", "Edit Redis / Valkey Key").into()
            },
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub fn apply_redis_scan_pattern(
        &mut self,
        raw: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = raw.trim();
        let pattern = if trimmed.is_empty() {
            String::new()
        } else if trimmed.contains('*') || trimmed.contains('?') || trimmed.contains('[') {
            trimmed.to_string()
        } else {
            format!("*{trimmed}*")
        };
        self.redis_browser.scan_pattern = pattern;
        self.redis_browser.scan_limit = 500;
        // Clear the local substring filter so glob patterns like `user:*` returned by
        // server-side SCAN MATCH aren't hidden by a literal `.contains("user:*")` check.
        self.data.sidebar_filter.clear();
        self.sidebar_filter_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.load_redis_keys(cx);
    }

    pub fn load_redis_keys(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        self.redis_browser.keys_req_id = self.redis_browser.keys_req_id.wrapping_add(1);
        let req_id = self.redis_browser.keys_req_id;
        self.redis_browser.loading_keys = true;
        self.redis_browser.keys_error = None;
        let schema = self.data.current_db.clone();
        let scan_pattern = self.redis_browser.scan_pattern.trim().to_string();
        let limit = self.redis_browser.scan_limit.max(500);
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let where_clause = (!scan_pattern.is_empty())
                .then(|| json!({ "match": scan_pattern }).to_string());
            let query = TableDataQuery {
                schema,
                table: "keys".to_string(),
                where_clause,
                sort_col: None,
                sort_asc: true,
                limit,
                offset: 0,
            };
            let res = rt
                .spawn(async move { adapter.query_table_page(&query, &[]).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session || app.redis_browser.keys_req_id != req_id {
                    return;
                }
                app.redis_browser.loading_keys = false;
                match res {
                    Ok(Ok(page)) => {
                        app.redis_browser.has_more_keys = page.has_more;
                        app.redis_browser.keys_elapsed_ms = page.elapsed_ms;
                        app.redis_browser.keys = page
                            .rows
                            .iter()
                            .filter_map(|row| {
                                let key = row.cell(0)?.to_string();
                                if key.is_empty() {
                                    return None;
                                }
                                let key_type = row
                                    .cell(1)
                                    .unwrap_or("string")
                                    .to_ascii_lowercase();
                                let preview = row.cell(2).unwrap_or_default().to_string();
                                let ttl = row.cell(3).unwrap_or("-1").to_string();
                                Some(RedisKeyItem {
                                    key,
                                    key_type,
                                    preview,
                                    ttl,
                                })
                            })
                            .collect();
                    }
                    Ok(Err(e)) => {
                        app.redis_browser.keys_error =
                            Some(tf!("加载键列表失败：{e}", "Failed to load keys: {e}"));
                    }
                    Err(e) => {
                        app.redis_browser.keys_error =
                            Some(tf!("加载键列表失败：{e}", "Failed to load keys: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn select_redis_key(
        &mut self,
        key: String,
        key_type: String,
        ttl: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        // Switch main workspace back to the Redis Key Detail view if currently on a SQL/Monitor tab
        if self.active_tab().is_some() {
            self.data.active_tab_id.clear();
        }
        let normalized_type = key_type.trim().to_ascii_lowercase();
        self.redis_browser.type_dropdown_open = false;
        self.redis_browser.detail_req_id = self.redis_browser.detail_req_id.wrapping_add(1);
        let req_id = self.redis_browser.detail_req_id;
        self.redis_browser.selected_key = Some(key.clone());
        self.redis_browser.selected_type = normalized_type.clone();
        self.redis_browser.selected_ttl = ttl.clone();
        self.redis_browser.renaming_key = false;
        self.redis_browser.loading_detail = true;
        self.redis_browser.saving_detail = false;
        self.redis_browser.detail_error = None;
        self.redis_browser.edit_mode = normalized_type == "string";
        self.redis_browser.parsed_hash.clear();
        self.redis_browser.parsed_list.clear();
        self.redis_browser.parsed_zset.clear();
        self.redis_browser.raw_value.clear();

        let ttl_input = match self.redis_browser.ttl_input.clone() {
            Some(inp) => {
                inp.update(cx, |s, cx| s.set_value(ttl.clone(), window, cx));
                inp
            }
            None => {
                let inp = cx.new(|cx| InputState::new(window, cx).default_value(ttl.clone()));
                self.redis_browser.ttl_input = Some(inp.clone());
                inp
            }
        };
        let _ = ttl_input;

        let force_json = redis_type_requires_json(&normalized_type);
        let value_editor = match self.redis_browser.value_editor.clone() {
            Some(ed) => {
                ed.update(cx, |e, cx| e.set_value(String::new(), window, cx));
                sync_json_editor(&ed, force_json, cx);
                ed
            }
            None => {
                let ed = new_code_editor_state(
                    CodeEditorOptions::json(self.data.settings.show_line_numbers)
                        .language(if force_json { "json" } else { "text" }),
                    window,
                    cx,
                );
                cx.subscribe_in(&ed, window, |this, ed, ev: &InputEvent, _, cx| {
                    if matches!(ev, InputEvent::Change) {
                        let force_json =
                            redis_type_requires_json(&this.redis_browser.selected_type);
                        sync_json_editor(&ed, force_json, cx);
                    }
                })
                .detach();
                self.redis_browser.value_editor = Some(ed.clone());
                ed
            }
        };
        cx.notify();

        let read_cmd = match normalized_type.as_str() {
            "string" => json!({ "command": ["GET", key] }),
            "hash" => json!({ "command": ["HGETALL", key] }),
            "list" => json!({ "command": ["LRANGE", key, "0", "-1"] }),
            "set" => json!({ "command": ["SMEMBERS", key] }),
            "zset" => json!({ "command": ["ZRANGE", key, "0", "-1", "WITHSCORES"] }),
            _ => json!({ "command": ["TYPE", key] }),
        };
        let ttl_cmd = json!({ "command": ["TTL", key] }).to_string();
        let payload = read_cmd.to_string();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move {
                        let val_res = adapter.execute_sql(&payload, true).await;
                        let ttl_res = adapter.execute_sql(&ttl_cmd, true).await.ok();
                        (val_res, ttl_res)
                    })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session || app.redis_browser.detail_req_id != req_id {
                        return;
                    }
                    app.redis_browser.loading_detail = false;
                    match res {
                        Ok((Ok(qres), ttl_res)) => {
                            if let Some(tq) = ttl_res {
                                if let Some(t_str) = tq.rows.cell(0, 0) {
                                    app.redis_browser.selected_ttl = t_str.to_string();
                                    if let Some(inp) = app.redis_browser.ttl_input.clone() {
                                        inp.update(cx, |s, cx| {
                                            s.set_value(t_str.to_string(), window, cx)
                                        });
                                    }
                                }
                            }
                            let raw = qres.rows.cell(0, 0).unwrap_or("");
                            let formatted = format_loaded_redis_value(&normalized_type, raw);
                            app.redis_browser.raw_value = formatted.clone();
                            populate_parsed_redis_structures(
                                &normalized_type,
                                &formatted,
                                &mut app.redis_browser.parsed_hash,
                                &mut app.redis_browser.parsed_list,
                                &mut app.redis_browser.parsed_zset,
                            );
                            let editor_text = if normalized_type == "string"
                                && app.redis_browser.string_pretty_json
                            {
                                serde_json::from_str::<Value>(&formatted)
                                    .ok()
                                    .and_then(|v| serde_json::to_string_pretty(&v).ok())
                                    .unwrap_or(formatted)
                            } else {
                                formatted
                            };
                            value_editor.update(cx, |ed, cx| ed.set_value(editor_text, window, cx));
                            sync_json_editor(
                                &value_editor,
                                redis_type_requires_json(&normalized_type),
                                cx,
                            );
                        }
                        Ok((Err(e), _)) => {
                            app.redis_browser.detail_error =
                                Some(tf!("读取键值失败：{e}", "Failed to load key value: {e}"));
                        }
                        Err(e) => {
                            app.redis_browser.detail_error =
                                Some(tf!("读取键值失败：{e}", "Failed to load key value: {e}"));
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    fn save_redis_browser_detail(&mut self, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，无法保存", "Cannot save in read-only mode"),
                cx,
            );
            return;
        }
        if self.redis_browser.loading_detail || self.redis_browser.saving_detail {
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let Some(key) = self.redis_browser.selected_key.clone() else {
            return;
        };
        let key_type = self.redis_browser.selected_type.clone();
        let ttl_raw = self
            .redis_browser
            .ttl_input
            .as_ref()
            .map(|i| i.read(cx).value().trim().to_string())
            .unwrap_or_default();
        let ttl_secs = if ttl_raw.is_empty() {
            None
        } else {
            match ttl_raw.parse::<i64>() {
                Ok(v) => Some(v),
                Err(_) => {
                    self.redis_browser.detail_error = Some(
                        tr(
                            "TTL 必须为整数（秒），-1 表示永不过期",
                            "TTL must be an integer in seconds (-1 for no expiry)",
                        )
                        .into(),
                    );
                    cx.notify();
                    return;
                }
            }
        };
        let val_text = self
            .redis_browser
            .value_editor
            .as_ref()
            .map(|e| e.read(cx).text().to_string())
            .unwrap_or_else(|| self.redis_browser.raw_value.clone());
        let cmds = match build_redis_save_commands(&key, &key_type, &val_text, ttl_secs, true) {
            Ok(c) => c,
            Err(err) => {
                self.redis_browser.detail_error = Some(err);
                cx.notify();
                return;
            }
        };
        self.redis_browser.saving_detail = true;
        self.redis_browser.detail_error = None;
        cx.notify();

        let log_ctx = self.execution_log_context();
        let payload = if cmds.len() == 1 {
            json!({ "command": cmds[0] }).to_string()
        } else {
            json!({ "commands": cmds }).to_string()
        };
        let payload_log = payload.clone();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let val_clone = val_text.clone();
        let ttl_clone = ttl_raw.clone();
        cx.spawn(async move |this, cx| {
            let res: Result<(), String> = rt
                .spawn(async move {
                    adapter
                        .execute_sql(&payload, false)
                        .await
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r);
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                app.redis_browser.saving_detail = false;
                match res {
                    Ok(()) => {
                        app.data.execution_logs = crate::config::append_execution_log(
                            log_ctx.build_entry(
                                crate::config::ExecutionLogSource::RedisEditor,
                                payload_log,
                                elapsed_ms,
                                None,
                                None,
                                None,
                            ),
                        );
                        app.redis_browser.raw_value = val_clone.clone();
                        if !ttl_clone.is_empty() {
                            app.redis_browser.selected_ttl = ttl_clone;
                        }
                        populate_parsed_redis_structures(
                            &key_type,
                            &val_clone,
                            &mut app.redis_browser.parsed_hash,
                            &mut app.redis_browser.parsed_list,
                            &mut app.redis_browser.parsed_zset,
                        );
                        app.reload_active_table(cx);
                        app.load_redis_keys(cx);
                        app.show_toast(tf!("已保存键 {key}", "Saved key {key}"), cx);
                    }
                    Err(e) => {
                        app.data.execution_logs = crate::config::append_execution_log(
                            log_ctx.build_entry(
                                crate::config::ExecutionLogSource::RedisEditor,
                                payload_log,
                                elapsed_ms,
                                None,
                                None,
                                Some(e.clone()),
                            ),
                        );
                        app.redis_browser.detail_error =
                            Some(tf!("保存失败：{e}", "Save failed: {e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn render_redis_sidebar_body(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rb = &self.redis_browser;
        let query = self.data.sidebar_filter.trim().to_ascii_lowercase();

        let mut type_counts: BTreeMap<String, usize> = BTreeMap::new();
        for item in &rb.keys {
            *type_counts.entry(item.key_type.clone()).or_insert(0) += 1;
        }
        let total_loaded = rb.keys.len();
        let filtered_keys: Vec<RedisKeyItem> = rb
            .keys
            .iter()
            .filter(|k| {
                let type_ok = rb
                    .type_filter
                    .as_deref()
                    .is_none_or(|tf| k.key_type == tf);
                let text_ok = query.is_empty()
                    || k.key.to_ascii_lowercase().contains(&query)
                    || k.key_type.contains(&query);
                type_ok && text_ok
            })
            .cloned()
            .collect();

        let current_type_label = match rb.type_filter.as_deref() {
            None => tf!("全部类型 ({total_loaded})", "All Types ({total_loaded})"),
            Some(ty) => {
                let cnt = type_counts.get(ty).copied().unwrap_or(0);
                format!("{} ({cnt})", ty.to_ascii_uppercase())
            }
        };
        let mut type_options: Vec<(Option<String>, String, usize)> = vec![(
            None,
            tr("全部类型", "All Types").to_string(),
            total_loaded,
        )];
        for (ty, cnt) in &type_counts {
            type_options.push((Some(ty.clone()), ty.to_ascii_uppercase(), *cnt));
        }

        let filtered_count = filtered_keys.len();
        let tree_nodes = Rc::new(if rb.tree_mode {
            build_redis_key_tree(&filtered_keys, &rb.collapsed_prefixes)
        } else {
            filtered_keys
                .into_iter()
                .map(|item| RedisTreeRow::Leaf {
                    depth: 0,
                    label: item.key.clone(),
                    item,
                })
                .collect()
        });
        let row_count = tree_nodes.len();
        let theme = *t;
        let nodes_for_list = Rc::clone(&tree_nodes);
        let key_list = div()
            .flex_1()
            .min_h_0()
            .p(px(6.0))
            .child(
                uniform_list(
                    "redis-key-list",
                    row_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let sel_key = this.redis_browser.selected_key.as_deref();
                        range
                            .filter_map(|idx| {
                                let node = nodes_for_list.get(idx)?;
                                Some(match node {
                                    RedisTreeRow::Folder {
                                        depth,
                                        prefix,
                                        label,
                                        count,
                                        collapsed,
                                    } => {
                                        let prefix_click = prefix.clone();
                                        div()
                                            .h(px(30.0))
                                            .pb(px(2.0))
                                            .child(
                                                div()
                                                    .id(("rd-folder", idx))
                                                    .h(px(28.0))
                                                    .pl(px(6.0 + *depth as f32 * 13.0))
                                                    .pr(px(6.0))
                                                    .rounded(px(6.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(theme.row_hover))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if !this
                                                            .redis_browser
                                                            .collapsed_prefixes
                                                            .remove(&prefix_click)
                                                        {
                                                            this.redis_browser
                                                                .collapsed_prefixes
                                                                .insert(prefix_click.clone());
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .child(
                                                                div()
                                                                    .text_size(theme.fs_xs())
                                                                    .text_color(theme.text_3)
                                                                    .child(if *collapsed {
                                                                        "▸"
                                                                    } else {
                                                                        "▾"
                                                                    }),
                                                            )
                                                            .child(hgi("folder", 13.0, theme.amber))
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .text_size(theme.fs_sm())
                                                                    .font_weight(
                                                                        gpui::FontWeight::MEDIUM,
                                                                    )
                                                                    .text_color(theme.text_1)
                                                                    .child(label.clone()),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(99.0))
                                                            .bg(theme.surface_2)
                                                            .text_size(theme.fs_xs())
                                                            .text_color(theme.text_3)
                                                            .child(count.to_string()),
                                                    ),
                                            )
                                            .into_any_element()
                                    }
                                    RedisTreeRow::Leaf { depth, label, item } => {
                                        let is_sel = sel_key == Some(item.key.as_str());
                                        let (short_ty, bg, fg) =
                                            redis_type_badge(&item.key_type, &theme);
                                        let ttl_badge = format_short_ttl(&item.ttl);
                                        let k_click = item.key.clone();
                                        let ty_click = item.key_type.clone();
                                        let ttl_click = item.ttl.clone();
                                        div()
                                            .h(px(30.0))
                                            .pb(px(2.0))
                                            .child(
                                                div()
                                                    .id(("rd-leaf", idx))
                                                    .h(px(28.0))
                                                    .pl(px(6.0 + *depth as f32 * 13.0))
                                                    .pr(px(6.0))
                                                    .rounded(px(6.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(px(5.0))
                                                    .cursor_pointer()
                                                    .bg(if is_sel {
                                                        theme.row_selected
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .hover(move |s| {
                                                        s.bg(if is_sel {
                                                            theme.row_selected
                                                        } else {
                                                            theme.row_hover
                                                        })
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.select_redis_key(
                                                                k_click.clone(),
                                                                ty_click.clone(),
                                                                ttl_click.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .w(px(32.0))
                                                                    .py(px(1.0))
                                                                    .rounded(px(4.0))
                                                                    .bg(bg)
                                                                    .text_color(fg)
                                                                    .text_size(px(9.0))
                                                                    .font_weight(
                                                                        gpui::FontWeight::SEMIBOLD,
                                                                    )
                                                                    .flex()
                                                                    .justify_center()
                                                                    .child(short_ty),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .text_size(theme.fs_sm())
                                                                    .text_color(if is_sel {
                                                                        theme.text_1
                                                                    } else {
                                                                        theme.text_2
                                                                    })
                                                                    .font_weight(if is_sel {
                                                                        gpui::FontWeight::MEDIUM
                                                                    } else {
                                                                        gpui::FontWeight::NORMAL
                                                                    })
                                                                    .child(label.clone()),
                                                            ),
                                                    )
                                                    .when_some(ttl_badge, |d, tb| {
                                                        d.child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .text_size(theme.fs_xs())
                                                                .text_color(theme.amber)
                                                                .child(tb),
                                                        )
                                                    }),
                                            )
                                            .into_any_element()
                                    }
                                })
                            })
                            .collect()
                    }),
                )
                .size_full()
                .track_scroll(&rb.key_list_scroll),
            );

        div()
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(t.border)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w_full()
                            .h(t.control_h())
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(if !query.is_empty() { t.accent } else { t.border })
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(hgi("search", 13.0, t.text_3))
                            .child(
                                div().flex_1().min_w_0().h_full().flex().items_center().child(
                                    Input::new(&self.sidebar_filter_input)
                                        .appearance(false)
                                        .cleanable(true)
                                        .px_0()
                                        .py_0()
                                        .h_full()
                                        .text_size(t.fs_sm()),
                                ),
                            )
                            .when(!query.is_empty(), |d| {
                                // Preserve exact case for Redis SCAN MATCH (which is case-sensitive).
                                let scan_q = self.data.sidebar_filter.trim().to_string();
                                d.child(
                                    div()
                                        .id("rd-server-scan-btn")
                                        .flex_shrink_0()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(t.accent_soft)
                                        .text_color(t.accent)
                                        .text_size(t.fs_xs())
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.apply_redis_scan_pattern(&scan_q, window, cx);
                                        }))
                                        .child("SCAN"),
                                )
                            }),
                    )
                    .when(!rb.scan_pattern.is_empty(), |d| {
                        let pat = rb.scan_pattern.clone();
                        d.child(
                            div()
                                .px(px(7.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(t.accent_soft)
                                .border_1()
                                .border_color(with_alpha(t.accent, 0.35))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .text_size(t.fs_xs())
                                .text_color(t.accent)
                                .child(div().truncate().child(format!("SCAN MATCH {pat}")))
                                .child(
                                    div()
                                        .id("rd-clear-scan-pat")
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(t.red))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.apply_redis_scan_pattern("", window, cx);
                                        }))
                                        .child("×"),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("rd-type-select-btn")
                                    .flex_1()
                                    .min_w_0()
                                    .h(t.control_h())
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(if rb.type_dropdown_open || rb.type_filter.is_some() {
                                        t.accent
                                    } else {
                                        t.border
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.redis_browser.type_dropdown_open =
                                            !this.redis_browser.type_dropdown_open;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(t.fs_xs())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(if rb.type_filter.is_some() {
                                                t.accent
                                            } else {
                                                t.text_2
                                            })
                                            .child(current_type_label),
                                    )
                                    .child(hgi("arrow-down", 11.0, t.text_3)),
                            )
                            .child({
                                let tree_tip_theme = *t;
                                let is_tree = rb.tree_mode;
                                div()
                                    .id("rd-tree-toggle")
                                    .flex_shrink_0()
                                    .h(t.control_h())
                                    .w(t.control_h())
                                    .rounded(px(6.0))
                                    .bg(if is_tree { t.surface_2 } else { t.accent_soft })
                                    .border_1()
                                    .border_color(if is_tree { t.border } else { t.accent })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3))
                                    .tooltip_show_delay(crate::ui::sidebar::SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        crate::ui::sidebar::build_sidebar_tooltip(
                                            if is_tree {
                                                tr("切换为扁平列表", "Switch to Flat List")
                                                    .to_string()
                                            } else {
                                                tr("切换为命名空间树", "Switch to Namespace Tree")
                                                    .to_string()
                                            },
                                            tree_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.redis_browser.tree_mode = !this.redis_browser.tree_mode;
                                        cx.notify();
                                    }))
                                    .child(hgi(
                                        if is_tree { "folder" } else { "table" },
                                        13.0,
                                        if is_tree { t.text_2 } else { t.accent },
                                    ))
                            }),
                    ),
            )
            .when(rb.type_dropdown_open, |d| {
                d.child(
                    gpui::deferred(
                        div()
                            .id("rd-type-select-popover")
                            .absolute()
                            .top(t.control_h() * 2.0 + px(22.0))
                            .left(px(10.0))
                            .right(px(10.0))
                            .occlude()
                            .p(px(4.0))
                            .rounded(px(8.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(type_options.into_iter().enumerate().map(
                                |(idx, (opt_val, opt_label, opt_cnt))| {
                                    let is_cur = rb.type_filter == opt_val;
                                    let opt_click = opt_val.clone();
                                    let badge = opt_val.as_deref().map(|ty| redis_type_badge(ty, t));
                                    div()
                                        .id(("rd-type-opt", idx))
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .rounded(px(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .cursor_pointer()
                                        .bg(if is_cur {
                                            t.accent_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(|s| {
                                            s.bg(if is_cur {
                                                t.accent_soft
                                            } else {
                                                t.row_hover
                                            })
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.redis_browser.type_filter = opt_click.clone();
                                            this.redis_browser.type_dropdown_open = false;
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .when_some(badge, |b, (short, bg, fg)| {
                                                    b.child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(bg)
                                                            .text_color(fg)
                                                            .text_size(px(9.5))
                                                            .font_weight(
                                                                gpui::FontWeight::SEMIBOLD,
                                                            )
                                                            .child(short),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .text_size(t.fs_sm())
                                                        .text_color(if is_cur {
                                                            t.accent
                                                        } else {
                                                            t.text_1
                                                        })
                                                        .child(opt_label),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(opt_cnt.to_string()),
                                        )
                                },
                            )),
                    )
                    .with_priority(10),
                )
            })
            .when(rb.loading_keys, |d| {
                d.child(
                    div()
                        .w_full()
                        .h(px(2.0))
                        .bg(t.accent_soft)
                        .child(div().w(px(90.0)).h_full().bg(t.accent)),
                )
            })
            .when_some(rb.keys_error.as_ref(), |d, err| {
                d.child(
                    div()
                        .px(px(8.0))
                        .py(px(6.0))
                        .bg(t.red_soft)
                        .text_color(t.red)
                        .text_size(t.fs_xs())
                        .child(err.clone()),
                )
            })
            .child(key_list)
            .child(
                div()
                    .h(px(28.0))
                    .px(px(10.0))
                    .border_t_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(tf!(
                        "{filtered_count} / {total_loaded} 键",
                        "{filtered_count} / {total_loaded} keys"
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(rb.has_more_keys, |d| {
                                let cur_lim = rb.scan_limit.max(500);
                                let next_lim = match cur_lim {
                                    0..=999 => 1000,
                                    1000..=1999 => 2000,
                                    2000..=4999 => 5000,
                                    _ => cur_lim + 2000,
                                };
                                d.child(
                                    div()
                                        .id("rd-load-more-keys")
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(t.accent_soft)
                                        .text_color(t.accent)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.redis_browser.scan_limit = next_lim;
                                            this.load_redis_keys(cx);
                                        }))
                                        .child(tf!("加载至 {next_lim}", "Load {next_lim}")),
                                )
                            })
                            .child(format!("{:.0} ms", rb.keys_elapsed_ms)),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_redis_workspace(
        &self,
        _ts: &TableTabState,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_ro = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
        self.render_redis_detail_pane(self.redis_browser.keys.len(), is_ro, t, cx)
    }

    pub(super) fn render_redis_detail_pane(
        &self,
        total_keys: usize,
        is_ro: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rb = &self.redis_browser;
        let Some(key) = rb.selected_key.as_ref() else {
            return div()
                .flex_1()
                .min_w_0()
                .h_full()
                .bg(t.panel_bg)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(46.0))
                        .h(px(46.0))
                        .rounded(px(12.0))
                        .bg(t.red_soft)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(hgi("database", 22.0, t.red)),
                )
                .child(
                    div()
                        .text_size(t.fs_md())
                        .text_color(t.text_2)
                        .child(tf!(
                            "共加载 {total_keys} 个键，在左侧点击任意键查看详情",
                            "Loaded {total_keys} keys. Select a key on the left to inspect."
                        )),
                )
                .when(!is_ro, |d| {
                    d.child(
                        redis_detail_btn(
                            "rd-empty-new-key",
                            tr("+ 新增 Redis 键", "+ New Redis Key"),
                            t.control_h(),
                            px(6.0),
                            t.fs_sm(),
                            RedisBtnTone::Accent,
                            true,
                            t,
                        )
                        .px(px(12.0))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_redis_new_key_modal(window, cx);
                        })),
                    )
                })
                .into_any_element();
        };

        let key_owned = key.clone();
        let key_type = rb.selected_type.clone();
        let (short_ty, badge_bg, badge_fg) = redis_type_badge(&key_type, t);
        let is_string = key_type == "string";
        let can_save = !is_ro && !rb.loading_detail && !rb.saving_detail && (is_string || rb.edit_mode);
        let size_meta = match key_type.as_str() {
            "string" => format!("{} B", rb.raw_value.len()),
            "hash" => format!("{} fields", rb.parsed_hash.len()),
            "list" => format!("{} items", rb.parsed_list.len()),
            "set" => format!("{} members", rb.parsed_list.len()),
            "zset" => format!("{} entries", rb.parsed_zset.len()),
            _ => String::new(),
        };

        let key_copy = key_owned.clone();
        let key_reload = key_owned.clone();
        let ty_reload = key_type.clone();
        let ttl_reload = rb.selected_ttl.clone();
        let key_del = key_owned.clone();
        let compact_h = (t.control_h() - px(4.0)).max(px(24.0));

        let header = div()
            .px(px(14.0))
            .py(px(10.0))
            .bg(t.surface_1)
            .border_b_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .gap(px(8.0))
            // Row 1: Type + Key Name + Copy + Refresh + Delete
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded(px(5.0))
                                    .bg(badge_bg)
                                    .text_color(badge_fg)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(short_ty),
                            )
                            .child(if rb.renaming_key {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when_some(rb.rename_input.as_ref(), |d, inp| {
                                        d.child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .h(t.control_h())
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(t.accent)
                                                .flex()
                                                .items_center()
                                                .child(
                                                    Input::new(inp)
                                                        .appearance(false)
                                                        .px_0()
                                                        .py_0()
                                                        .h_full()
                                                        .text_size(t.fs_md()),
                                                ),
                                        )
                                    })
                                    .child(
                                        redis_detail_btn(
                                            "rd-rename-confirm",
                                            tr("确定", "OK"),
                                            t.control_h(),
                                            px(6.0),
                                            t.fs_sm(),
                                            RedisBtnTone::Primary,
                                            true,
                                            t,
                                        )
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.confirm_rename_redis_key(window, cx);
                                        })),
                                    )
                                    .child(
                                        redis_detail_btn(
                                            "rd-rename-cancel",
                                            tr("取消", "Cancel"),
                                            t.control_h(),
                                            px(6.0),
                                            t.fs_sm(),
                                            RedisBtnTone::Neutral,
                                            true,
                                            t,
                                        )
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.redis_browser.renaming_key = false;
                                            cx.notify();
                                        })),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.fs_lg())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_1)
                                    .child(key_owned.clone())
                                    .into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                redis_detail_btn(
                                    "rd-copy-key-name",
                                    tr("复制键名", "Copy Key"),
                                    t.control_h(),
                                    px(6.0),
                                    t.fs_sm(),
                                    RedisBtnTone::Neutral,
                                    true,
                                    t,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        key_copy.clone(),
                                    ));
                                    this.show_toast(tr("已复制键名", "Key name copied"), cx);
                                })),
                            )
                            .child({
                                let raw_val_copy = rb.raw_value.clone();
                                let loading_detail = rb.loading_detail;
                                redis_detail_btn(
                                    "rd-copy-key-val",
                                    tr("复制值", "Copy Value"),
                                    t.control_h(),
                                    px(6.0),
                                    t.fs_sm(),
                                    RedisBtnTone::Neutral,
                                    !loading_detail,
                                    t,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if loading_detail {
                                        return;
                                    }
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        raw_val_copy.clone(),
                                    ));
                                    this.show_toast(tr("已复制键值", "Value copied"), cx);
                                }))
                            })
                            .when(!is_ro && !rb.renaming_key, |d| {
                                let key_for_rename = key_owned.clone();
                                d.child(
                                    redis_detail_btn(
                                        "rd-rename-key-btn",
                                        tr("重命名", "Rename"),
                                        t.control_h(),
                                        px(6.0),
                                        t.fs_sm(),
                                        RedisBtnTone::Neutral,
                                        true,
                                        t,
                                    )
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.start_rename_redis_key(
                                            key_for_rename.clone(),
                                            window,
                                            cx,
                                        );
                                    })),
                                )
                            })
                            .child(
                                redis_detail_btn(
                                    "rd-detail-reload",
                                    tr("刷新", "Refresh"),
                                    t.control_h(),
                                    px(6.0),
                                    t.fs_sm(),
                                    RedisBtnTone::Neutral,
                                    true,
                                    t,
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.select_redis_key(
                                        key_reload.clone(),
                                        ty_reload.clone(),
                                        ttl_reload.clone(),
                                        window,
                                        cx,
                                    );
                                })),
                            )
                            .when(!is_ro, |d| {
                                d.child(
                                    redis_detail_btn(
                                        "rd-detail-delete",
                                        tr("删除键", "Delete"),
                                        t.control_h(),
                                        px(6.0),
                                        t.fs_sm(),
                                        RedisBtnTone::Danger,
                                        true,
                                        t,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.redis_browser.selected_key = None;
                                        this.delete_redis_key(key_del.clone(), cx);
                                    })),
                                )
                            }),
                    ),
            )
            // Row 2: TTL + Size + Mode Toggle + Save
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
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tr("TTL (秒)", "TTL (s)")),
                            )
                            .when_some(rb.ttl_input.as_ref(), |d, inp| {
                                d.child(
                                    div()
                                        .w(px(90.0))
                                        .h(compact_h)
                                        .px(px(7.0))
                                        .rounded(px(5.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.border)
                                        .flex()
                                        .items_center()
                                        .child(
                                            Input::new(inp)
                                                .appearance(false)
                                                .px_0()
                                                .py_0()
                                                .h_full()
                                                .text_size(t.fs_sm())
                                                .disabled(is_ro),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(if rb.selected_ttl == "-1" {
                                        t.text_3
                                    } else {
                                        t.amber
                                    })
                                    .child(
                                        format_short_ttl(&rb.selected_ttl)
                                            .unwrap_or_else(|| tr("永久", "Persistent").into()),
                                    ),
                            )
                            .when(!size_meta.is_empty(), |d| {
                                d.child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong)).child(
                                    div()
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(size_meta),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(is_string, |d| {
                                d.child(
                                    redis_detail_btn(
                                        "rd-toggle-json-pretty",
                                        if rb.string_pretty_json {
                                            tr("JSON 美化", "Pretty JSON")
                                        } else {
                                            tr("原始文本", "Raw Text")
                                        },
                                        compact_h,
                                        px(5.0),
                                        t.fs_sm(),
                                        if rb.string_pretty_json {
                                            RedisBtnTone::Purple
                                        } else {
                                            RedisBtnTone::Neutral
                                        },
                                        true,
                                        t,
                                    )
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.redis_browser.string_pretty_json =
                                            !this.redis_browser.string_pretty_json;
                                        if let Some(ed) =
                                            this.redis_browser.value_editor.clone()
                                        {
                                            let raw = this.redis_browser.raw_value.clone();
                                            let next = if this.redis_browser.string_pretty_json
                                            {
                                                serde_json::from_str::<Value>(&raw)
                                                    .ok()
                                                    .and_then(|v| {
                                                        serde_json::to_string_pretty(&v).ok()
                                                    })
                                                    .unwrap_or(raw)
                                            } else {
                                                raw
                                            };
                                            ed.update(cx, |e, cx| {
                                                e.set_value(next, window, cx)
                                            });
                                            sync_json_editor(&ed, false, cx);
                                        }
                                        cx.notify();
                                    })),
                                )
                            })
                            .when(!is_string, |d| {
                                d.child(
                                    redis_detail_btn(
                                        "rd-toggle-edit-mode",
                                        if rb.edit_mode {
                                            tr("切换表格视图", "Table View")
                                        } else {
                                            tr("编辑 JSON", "Edit JSON")
                                        },
                                        compact_h,
                                        px(5.0),
                                        t.fs_sm(),
                                        if rb.edit_mode {
                                            RedisBtnTone::Accent
                                        } else {
                                            RedisBtnTone::Neutral
                                        },
                                        true,
                                        t,
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.redis_browser.edit_mode =
                                            !this.redis_browser.edit_mode;
                                        cx.notify();
                                    })),
                                )
                            })
                            .when(!is_ro && (is_string || rb.edit_mode), |d| {
                                d.child(
                                    redis_detail_btn(
                                        "rd-detail-save",
                                        if rb.saving_detail {
                                            tr("保存中…", "Saving…")
                                        } else {
                                            tr("保存修改", "Save")
                                        },
                                        compact_h,
                                        px(5.0),
                                        t.fs_sm(),
                                        RedisBtnTone::Primary,
                                        can_save,
                                        t,
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if can_save {
                                            this.save_redis_browser_detail(cx);
                                        }
                                    })),
                                )
                            }),
                    ),
            );

        let body: AnyElement = if rb.loading_detail {
            div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(t.fs_sm())
                .text_color(t.text_3)
                .child(tr("正在读取键值…", "Loading key value…"))
                .into_any_element()
        } else if is_string || rb.edit_mode {
            let hint = match key_type.as_str() {
                "hash" => tr(
                    "编辑 JSON 对象后点击「保存修改」（原子事务提交）",
                    "Edit the JSON object and click Save (atomic transaction)",
                ),
                "list" | "set" => tr(
                    "编辑 JSON 数组后点击「保存修改」（原子事务提交）",
                    "Edit the JSON array and click Save (atomic transaction)",
                ),
                "zset" => tr(
                    "编辑二维数组 [[\"member\", score], ...] 后点击「保存修改」",
                    "Edit the 2D array [[\"member\", score], ...] and click Save",
                ),
                _ => tr(
                    "直接编辑文本或 JSON，留空 TTL 将保留原过期时间 (KEEPTTL)",
                    "Edit text or JSON directly. Leave TTL empty to preserve expiry (KEEPTTL)",
                ),
            };
            div()
                .flex_1()
                .min_h_0()
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(div().text_size(t.fs_xs()).text_color(t.text_3).child(hint))
                .when_some(rb.value_editor.as_ref(), |d, ed| {
                    d.child(render_code_editor_box(
                        ed,
                        CodeEditorBoxOptions::from_theme(t),
                    ))
                })
                .into_any_element()
        } else {
            match key_type.as_str() {
                "hash" => render_redis_kv_table(
                    "Field",
                    "Value",
                    &key_owned,
                    "hash",
                    rb.parsed_hash.len(),
                    false,
                    !is_ro,
                    &rb.kv_list_scroll,
                    t,
                    cx,
                ),
                "zset" => render_redis_kv_table(
                    "Member",
                    "Score",
                    &key_owned,
                    "zset",
                    rb.parsed_zset.len(),
                    true,
                    !is_ro,
                    &rb.kv_list_scroll,
                    t,
                    cx,
                ),
                "list" | "set" => render_redis_list_table(
                    &key_owned,
                    key_type == "list",
                    rb.parsed_list.len(),
                    !is_ro,
                    &rb.list_scroll,
                    t,
                    cx,
                ),
                _ => div()
                    .p(px(14.0))
                    .text_size(t.fs_sm())
                    .text_color(t.text_2)
                    .child(rb.raw_value.clone())
                    .into_any_element(),
            }
        };

        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .bg(t.panel_bg)
            .flex()
            .flex_col()
            .child(header)
            .when_some(rb.detail_error.as_ref(), |d, err| {
                d.child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .bg(t.red_soft)
                        .text_color(t.red)
                        .text_size(t.fs_sm())
                        .child(err.clone()),
                )
            })
            .child(body)
            .into_any_element()
    }

    pub(super) fn start_rename_redis_key(
        &mut self,
        current_key: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            return;
        }
        self.redis_browser.renaming_key = true;
        let inp = match self.redis_browser.rename_input.clone() {
            Some(inp) => {
                inp.update(cx, |s, cx| s.set_value(current_key, window, cx));
                inp
            }
            None => {
                let inp = cx.new(|cx| InputState::new(window, cx).default_value(current_key));
                cx.subscribe_in(&inp, window, |this, _, ev: &InputEvent, window, cx| {
                    if matches!(ev, InputEvent::PressEnter { .. }) {
                        this.confirm_rename_redis_key(window, cx);
                    }
                })
                .detach();
                self.redis_browser.rename_input = Some(inp.clone());
                inp
            }
        };
        inp.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn confirm_rename_redis_key(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(old_key) = self.redis_browser.selected_key.clone() else {
            return;
        };
        let new_key = self
            .redis_browser
            .rename_input
            .as_ref()
            .map(|inp| inp.read(cx).value().trim().to_string())
            .unwrap_or_default();
        self.redis_browser.renaming_key = false;
        if new_key.is_empty() || new_key == old_key {
            cx.notify();
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let key_type = self.redis_browser.selected_type.clone();
        let ttl = self.redis_browser.selected_ttl.clone();
        // Use RENAMENX so we never silently overwrite an existing target key.
        let log_ctx = self.execution_log_context();
        let payload = json!({ "command": ["RENAMENX", old_key, new_key] }).to_string();
        let payload_log = payload.clone();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        let _ = window;
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { adapter.execute_sql(&payload, false).await })
                    .await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    match res {
                        Ok(Ok(qres)) => {
                            app.data.execution_logs = crate::config::append_execution_log(
                                log_ctx.build_entry(
                                    crate::config::ExecutionLogSource::RedisEditor,
                                    payload_log,
                                    elapsed_ms,
                                    None,
                                    None,
                                    None,
                                ),
                            );
                            let renamed = qres
                                .rows
                                .cell(0, 0)
                                .is_some_and(|v| v.trim() == "1" || v.trim().eq_ignore_ascii_case("true"));
                            if renamed {
                                app.show_toast(
                                    tf!("已重命名为 {new_key}", "Renamed to {new_key}"),
                                    cx,
                                );
                                app.load_redis_keys(cx);
                                if app.redis_browser.selected_key.as_deref() == Some(old_key.as_str())
                                {
                                    app.select_redis_key(new_key, key_type, ttl, window, cx);
                                }
                            } else {
                                app.show_toast(
                                    tf!(
                                        "目标键名 {new_key} 已存在，未覆盖",
                                        "Key '{new_key}' already exists; not overwritten"
                                    ),
                                    cx,
                                );
                            }
                        }
                        Ok(Err(e)) => {
                            let msg = e.to_string();
                            app.data.execution_logs = crate::config::append_execution_log(
                                log_ctx.build_entry(
                                    crate::config::ExecutionLogSource::RedisEditor,
                                    payload_log,
                                    elapsed_ms,
                                    None,
                                    None,
                                    Some(msg.clone()),
                                ),
                            );
                            app.show_toast(tf!("重命名失败：{msg}", "Rename failed: {msg}"), cx);
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            app.data.execution_logs = crate::config::append_execution_log(
                                log_ctx.build_entry(
                                    crate::config::ExecutionLogSource::RedisEditor,
                                    payload_log,
                                    elapsed_ms,
                                    None,
                                    None,
                                    Some(msg.clone()),
                                ),
                            );
                            app.show_toast(tf!("重命名失败：{msg}", "Rename failed: {msg}"), cx);
                        }
                    }
                });
            })
            .detach();
    }

    pub(super) fn remove_redis_collection_item(
        &mut self,
        key: String,
        key_type: String,
        member: String,
        list_index: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(tr("当前连接为只读模式", "Connection is read-only"), cx);
            return;
        }
        if self.redis_browser.saving_detail {
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let cmd = match key_type.as_str() {
            "hash" => json!({ "command": ["HDEL", key, member] }),
            "zset" => json!({ "command": ["ZREM", key, member] }),
            "set" => json!({ "command": ["SREM", key, member] }),
            "list" => {
                if let Some(idx) = list_index {
                    // Atomically delete exact list index via unique sentinel (LSET + LREM in MULTI/EXEC)
                    // so duplicate elements at earlier indices are not mistakenly removed.
                    let sentinel = format!("__VELODB_DEL_{}__", uuid::Uuid::new_v4());
                    json!({
                        "commands": [
                            ["LSET", key, idx.to_string(), sentinel],
                            ["LREM", key, "1", sentinel]
                        ]
                    })
                } else {
                    json!({ "command": ["LREM", key, "1", member] })
                }
            }
            _ => return,
        };
        self.redis_browser.saving_detail = true;
        cx.notify();
        let log_ctx = self.execution_log_context();
        let payload = cmd.to_string();
        let payload_log = payload.clone();
        let started = std::time::Instant::now();
        let ttl = self.redis_browser.selected_ttl.clone();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        let _ = window;
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { adapter.execute_sql(&payload, false).await })
                    .await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    app.redis_browser.saving_detail = false;
                    match res {
                        Ok(Ok(_)) => {
                            app.data.execution_logs = crate::config::append_execution_log(
                                log_ctx.build_entry(
                                    crate::config::ExecutionLogSource::RedisEditor,
                                    payload_log,
                                    elapsed_ms,
                                    None,
                                    None,
                                    None,
                                ),
                            );
                            app.show_toast(tr("已移除该项", "Item removed"), cx);
                            // Refresh sidebar keys because removing the last element auto-deletes the key in Redis.
                            app.load_redis_keys(cx);
                            if app.redis_browser.selected_key.as_deref() == Some(key.as_str()) {
                                app.select_redis_key(key, key_type, ttl, window, cx);
                            }
                        }
                        Ok(Err(e)) => {
                            let msg = e.to_string();
                            app.data.execution_logs = crate::config::append_execution_log(
                                log_ctx.build_entry(
                                    crate::config::ExecutionLogSource::RedisEditor,
                                    payload_log,
                                    elapsed_ms,
                                    None,
                                    None,
                                    Some(msg.clone()),
                                ),
                            );
                            app.show_toast(tf!("移除失败：{msg}", "Failed to remove item: {msg}"), cx);
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            app.data.execution_logs = crate::config::append_execution_log(
                                log_ctx.build_entry(
                                    crate::config::ExecutionLogSource::RedisEditor,
                                    payload_log,
                                    elapsed_ms,
                                    None,
                                    None,
                                    Some(msg.clone()),
                                ),
                            );
                            app.show_toast(tf!("移除失败：{msg}", "Failed to remove item: {msg}"), cx);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }
}

#[derive(Clone, Copy)]
enum RedisBtnTone {
    Neutral,
    Accent,
    Purple,
    Primary,
    Danger,
}

/// Shared pill button builder for the Redis detail pane so action buttons keep
/// uniform height, border, padding, and alignment across rows.
#[allow(clippy::too_many_arguments)]
fn redis_detail_btn(
    id: &'static str,
    label: &'static str,
    height: gpui::Pixels,
    radius: gpui::Pixels,
    font_size: gpui::Pixels,
    tone: RedisBtnTone,
    enabled: bool,
    t: &VeloTheme,
) -> gpui::Stateful<gpui::Div> {
    let (bg, border, text, hover_bg, hover_border, hover_text) = match tone {
        RedisBtnTone::Neutral => (
            t.surface_2,
            t.border,
            t.text_2,
            t.surface_3,
            t.border_strong,
            t.text_1,
        ),
        RedisBtnTone::Accent => (
            t.accent_soft,
            with_alpha(t.accent, 0.35),
            t.accent,
            with_alpha(t.accent, 0.18),
            with_alpha(t.accent, 0.45),
            t.accent,
        ),
        RedisBtnTone::Purple => (
            t.purple_soft,
            with_alpha(t.purple, 0.35),
            t.purple,
            with_alpha(t.purple, 0.18),
            with_alpha(t.purple, 0.45),
            t.purple,
        ),
        RedisBtnTone::Primary => (
            t.accent,
            t.accent,
            gpui::white(),
            with_alpha(t.accent, 0.88),
            t.accent,
            gpui::white(),
        ),
        RedisBtnTone::Danger => (
            t.red_soft,
            with_alpha(t.red, 0.3),
            t.red,
            with_alpha(t.red, 0.16),
            with_alpha(t.red, 0.45),
            t.red,
        ),
    };

    let mut d = div()
        .id(id)
        .flex_shrink_0()
        .h(height)
        .px(px(10.0))
        .rounded(radius)
        .bg(bg)
        .border_1()
        .border_color(border)
        .text_size(font_size)
        .text_color(text)
        .flex()
        .items_center()
        .justify_center();

    if matches!(tone, RedisBtnTone::Primary) {
        d = d.font_weight(gpui::FontWeight::MEDIUM);
    }

    d.when(!enabled, |b| b.opacity(0.45).cursor_default())
        .when(enabled, |b| {
            b.cursor_pointer().hover(move |s| {
                s.bg(hover_bg)
                    .border_color(hover_border)
                    .text_color(hover_text)
            })
        })
        .child(label)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum RedisTreeRow {
    Folder {
        depth: usize,
        prefix: String,
        label: String,
        count: usize,
        collapsed: bool,
    },
    Leaf {
        depth: usize,
        label: String,
        item: RedisKeyItem,
    },
}

#[derive(Default)]
struct PrefixNode {
    children: BTreeMap<String, PrefixNode>,
    leaves: Vec<(String, RedisKeyItem)>,
}

impl PrefixNode {
    fn total_count(&self) -> usize {
        self.leaves.len()
            + self
                .children
                .values()
                .map(PrefixNode::total_count)
                .sum::<usize>()
    }

    fn flatten(
        &self,
        depth: usize,
        parent_prefix: &str,
        collapsed_prefixes: &HashSet<String>,
        out: &mut Vec<RedisTreeRow>,
    ) {
        for (seg, child) in &self.children {
            let prefix = if parent_prefix.is_empty() {
                seg.clone()
            } else {
                format!("{parent_prefix}:{seg}")
            };
            let collapsed = collapsed_prefixes.contains(&prefix);
            out.push(RedisTreeRow::Folder {
                depth,
                prefix: prefix.clone(),
                label: seg.clone(),
                count: child.total_count(),
                collapsed,
            });
            if !collapsed {
                child.flatten(depth + 1, &prefix, collapsed_prefixes, out);
            }
        }
        for (label, item) in &self.leaves {
            out.push(RedisTreeRow::Leaf {
                depth,
                label: label.clone(),
                item: item.clone(),
            });
        }
    }
}

fn build_redis_key_tree(
    items: &[RedisKeyItem],
    collapsed_prefixes: &HashSet<String>,
) -> Vec<RedisTreeRow> {
    let mut root = PrefixNode::default();
    let mut sorted = items.to_vec();
    sorted.sort_by(|a, b| a.key.cmp(&b.key));
    for item in sorted {
        let parts: Vec<&str> = item.key.split(':').collect();
        if parts.len() <= 1 {
            root.leaves.push((item.key.clone(), item));
        } else {
            let mut cur = &mut root;
            for seg in &parts[..parts.len() - 1] {
                cur = cur.children.entry((*seg).to_string()).or_default();
            }
            let leaf_label = parts.last().copied().unwrap_or(&item.key).to_string();
            cur.leaves.push((leaf_label, item));
        }
    }
    let mut out = Vec::new();
    root.flatten(0, "", collapsed_prefixes, &mut out);
    out
}

fn redis_type_badge(ty: &str, t: &VeloTheme) -> (&'static str, Hsla, Hsla) {
    match ty {
        "string" => ("STR", t.cyan_soft, t.cyan),
        "hash" => ("HASH", t.purple_soft, t.purple),
        "list" => ("LIST", t.amber_soft, t.amber),
        "set" => ("SET", t.green_soft, t.green),
        "zset" => ("ZSET", t.accent_soft, t.accent),
        _ => ("KEY", t.surface_2, t.text_2),
    }
}

fn format_short_ttl(raw: &str) -> Option<String> {
    let secs = raw.trim().parse::<i64>().ok()?;
    if secs < 0 {
        return None;
    }
    if secs < 60 {
        Some(format!("{secs}s"))
    } else if secs < 3600 {
        Some(format!("{}m", secs / 60))
    } else if secs < 86400 {
        Some(format!("{}h", secs / 3600))
    } else {
        Some(format!("{}d", secs / 86400))
    }
}

fn populate_parsed_redis_structures(
    key_type: &str,
    formatted_json: &str,
    hash_out: &mut Vec<(String, String)>,
    list_out: &mut Vec<String>,
    zset_out: &mut Vec<(String, String)>,
) {
    hash_out.clear();
    list_out.clear();
    zset_out.clear();
    let Ok(val) = serde_json::from_str::<Value>(formatted_json) else {
        return;
    };
    match key_type {
        "hash" => {
            if let Value::Object(map) = val {
                for (k, v) in map {
                    let s = v.as_str().map(str::to_string).unwrap_or_else(|| v.to_string());
                    hash_out.push((k, s));
                }
            }
        }
        "list" | "set" => {
            if let Value::Array(items) = val {
                for item in items {
                    let s = item
                        .as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| item.to_string());
                    list_out.push(s);
                }
            }
        }
        "zset" => {
            if let Value::Array(items) = val {
                for pair in items {
                    if let Value::Array(p) = pair {
                        if p.len() >= 2 {
                            let member = p[0]
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| p[0].to_string());
                            let score = p[1]
                                .as_str()
                                .map(str::to_string)
                                .unwrap_or_else(|| p[1].to_string());
                            zset_out.push((member, score));
                        }
                    }
                }
            }
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
fn render_redis_kv_table(
    col1: &'static str,
    col2: &'static str,
    key_name: &str,
    key_type: &'static str,
    row_count: usize,
    right_align_val: bool,
    writable: bool,
    scroll: &UniformListScrollHandle,
    t: &VeloTheme,
    cx: &mut Context<VeloDbApp>,
) -> AnyElement {
    let key_owned = key_name.to_string();
    let theme = *t;
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(30.0))
                .px(px(14.0))
                .bg(t.titlebar_bg)
                .border_b_1()
                .border_color(t.border_strong)
                .flex()
                .items_center()
                .gap(px(12.0))
                .text_size(t.fs_xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.text_3)
                .child(div().w(px(40.0)).child("#"))
                .child(div().w(px(200.0)).child(col1))
                .child(
                    div()
                        .flex_1()
                        .when(right_align_val, |d| d.flex().justify_end())
                        .child(col2),
                )
                .when(writable, |d| d.child(div().w(px(28.0)))),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(
                    uniform_list(
                        ("redis-kv-rows", if right_align_val { 1usize } else { 0usize }),
                        row_count,
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            let rows = if right_align_val {
                                &this.redis_browser.parsed_zset
                            } else {
                                &this.redis_browser.parsed_hash
                            };
                            range
                                .filter_map(|i| {
                                    let (k, v) = rows.get(i)?;
                                    let copy_val = v.clone();
                                    let del_key = key_owned.clone();
                                    let del_member = k.clone();
                                    Some(
                                        div()
                                            .id(("rd-kv-row", i))
                                            .h(px(34.0))
                                            .px(px(14.0))
                                            .border_b_1()
                                            .border_color(theme.border)
                                            .bg(if i % 2 == 1 {
                                                theme.zebra_row
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(move |s| s.bg(theme.row_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(12.0))
                                            .text_size(theme.fs_sm())
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(
                                                    gpui::ClipboardItem::new_string(
                                                        copy_val.clone(),
                                                    ),
                                                );
                                                this.show_toast(
                                                    tr("已复制该字段值", "Field value copied"),
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .w(px(40.0))
                                                    .text_color(theme.text_3)
                                                    .child((i + 1).to_string()),
                                            )
                                            .child(
                                                div()
                                                    .w(px(200.0))
                                                    .truncate()
                                                    .text_color(theme.accent)
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .child(k.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .when(right_align_val, |d| {
                                                        d.flex()
                                                            .justify_end()
                                                            .text_color(theme.amber)
                                                    })
                                                    .when(!right_align_val, |d| {
                                                        d.text_color(theme.text_1)
                                                    })
                                                    .child(v.clone()),
                                            )
                                            .when(writable, |d| {
                                                d.child(
                                                    div()
                                                        .id(("rd-kv-del", i))
                                                        .w(px(24.0))
                                                        .h(px(24.0))
                                                        .rounded(px(5.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(theme.red_soft))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                cx.stop_propagation();
                                                                this.remove_redis_collection_item(
                                                                    del_key.clone(),
                                                                    key_type.to_string(),
                                                                    del_member.clone(),
                                                                    None,
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(hgi("trash", 12.0, theme.text_3)),
                                                )
                                            })
                                            .into_any_element(),
                                    )
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(scroll),
                ),
        )
        .into_any_element()
}

fn render_redis_list_table(
    key_name: &str,
    is_list: bool,
    item_count: usize,
    writable: bool,
    scroll: &UniformListScrollHandle,
    t: &VeloTheme,
    cx: &mut Context<VeloDbApp>,
) -> AnyElement {
    let key_owned = key_name.to_string();
    let key_type = if is_list { "list" } else { "set" };
    let theme = *t;
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .h(px(30.0))
                .px(px(14.0))
                .bg(t.titlebar_bg)
                .border_b_1()
                .border_color(t.border_strong)
                .flex()
                .items_center()
                .gap(px(12.0))
                .text_size(t.fs_xs())
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(t.text_3)
                .child(div().w(px(56.0)).child(if is_list { "Index" } else { "#" }))
                .child(div().flex_1().child(if is_list { "Element" } else { "Member" }))
                .when(writable, |d| d.child(div().w(px(28.0)))),
        )
        .child(
            div()
                .flex_1()
                .min_h_0()
                .child(
                    uniform_list(
                        ("redis-list-rows", if is_list { 1usize } else { 0usize }),
                        item_count,
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            let items = &this.redis_browser.parsed_list;
                            range
                                .filter_map(|i| {
                                    let item = items.get(i)?;
                                    let copy_val = item.clone();
                                    let del_key = key_owned.clone();
                                    let del_member = item.clone();
                                    Some(
                                        div()
                                            .id(("rd-list-row", i))
                                            .h(px(34.0))
                                            .px(px(14.0))
                                            .border_b_1()
                                            .border_color(theme.border)
                                            .bg(if i % 2 == 1 {
                                                theme.zebra_row
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(move |s| s.bg(theme.row_hover))
                                            .flex()
                                            .items_center()
                                            .gap(px(12.0))
                                            .text_size(theme.fs_sm())
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.write_to_clipboard(
                                                    gpui::ClipboardItem::new_string(
                                                        copy_val.clone(),
                                                    ),
                                                );
                                                this.show_toast(
                                                    tr("已复制元素值", "Element copied"),
                                                    cx,
                                                );
                                            }))
                                            .child(
                                                div()
                                                    .w(px(56.0))
                                                    .text_color(theme.text_3)
                                                    .child(if is_list {
                                                        format!("[{i}]")
                                                    } else {
                                                        (i + 1).to_string()
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_color(theme.text_1)
                                                    .child(item.clone()),
                                            )
                                            .when(writable, |d| {
                                                d.child(
                                                    div()
                                                        .id(("rd-list-del", i))
                                                        .w(px(24.0))
                                                        .h(px(24.0))
                                                        .rounded(px(5.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(theme.red_soft))
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                cx.stop_propagation();
                                                                this.remove_redis_collection_item(
                                                                    del_key.clone(),
                                                                    key_type.to_string(),
                                                                    del_member.clone(),
                                                                    is_list.then_some(i),
                                                                    window,
                                                                    cx,
                                                                );
                                                            },
                                                        ))
                                                        .child(hgi("trash", 12.0, theme.text_3)),
                                                )
                                            })
                                            .into_any_element(),
                                    )
                                })
                                .collect()
                        }),
                    )
                    .size_full()
                    .track_scroll(scroll),
                ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_redis_write_commands_for_string_hash_zset_and_ttl() {
        let str_cmds =
            build_redis_save_commands("k1", "string", "hello", Some(60), false).unwrap();
        assert_eq!(str_cmds[0], vec![json!("SET"), json!("k1"), json!("hello")]);
        assert_eq!(str_cmds[1], vec![json!("EXPIRE"), json!("k1"), json!(60)]);

        let keep_ttl_cmds =
            build_redis_save_commands("k1", "string", "updated", None, true).unwrap();
        assert_eq!(
            keep_ttl_cmds[0],
            vec![json!("SET"), json!("k1"), json!("updated"), json!("KEEPTTL")]
        );

        let hash_cmds =
            build_redis_save_commands("user:1", "hash", r#"{"name":"alice"}"#, Some(-1), true)
                .unwrap();
        assert_eq!(hash_cmds[0], vec![json!("DEL"), json!("user:1")]);
        assert_eq!(
            hash_cmds[1],
            vec![json!("HSET"), json!("user:1"), json!("name"), json!("alice")]
        );
        assert_eq!(hash_cmds[2], vec![json!("PERSIST"), json!("user:1")]);

        let zset_cmds =
            build_redis_save_commands("rank", "zset", r#"[["alice", 10.5]]"#, None, false)
                .unwrap();
        assert_eq!(zset_cmds[0], vec![json!("DEL"), json!("rank")]);
        assert_eq!(
            zset_cmds[1],
            vec![json!("ZADD"), json!("rank"), json!(10.5), json!("alice")]
        );
    }

    #[test]
    fn builds_redis_namespace_tree_by_colon() {
        let items = vec![
            RedisKeyItem {
                key: "user:session:1001".into(),
                key_type: "hash".into(),
                preview: "4 fields".into(),
                ttl: "1800".into(),
            },
            RedisKeyItem {
                key: "user:session:1002".into(),
                key_type: "hash".into(),
                preview: "4 fields".into(),
                ttl: "-1".into(),
            },
            RedisKeyItem {
                key: "standalone".into(),
                key_type: "string".into(),
                preview: "ok".into(),
                ttl: "-1".into(),
            },
        ];
        let rows = build_redis_key_tree(&items, &HashSet::new());
        assert_eq!(rows.len(), 5); // folder user -> folder session -> 2 leaves + 1 standalone leaf
        assert!(matches!(
            &rows[0],
            RedisTreeRow::Folder {
                label,
                count: 2,
                depth: 0,
                ..
            } if label == "user"
        ));
        let mut collapsed = HashSet::new();
        collapsed.insert("user".to_string());
        let rows_collapsed = build_redis_key_tree(&items, &collapsed);
        assert_eq!(rows_collapsed.len(), 2); // collapsed folder user + standalone leaf
    }
}
