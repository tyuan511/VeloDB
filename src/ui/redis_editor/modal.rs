use super::*;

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

    pub(super) fn save_redis_key(&mut self, cx: &mut Context<Self>) {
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

    pub(in crate::ui) fn modal_redis_key_editor(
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
                            .gap(px(5.0))
                            .child(crate::ui::kit::field_label(tr("键名 (Key)", "Key"), t))
                            .child(
                                div()
                                    .rounded(px(7.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border_strong)
                                    .px(px(10.0))
                                    .py(px(2.0))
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
                    .child(labeled_input(
                        tr("TTL（秒，-1 永久）", "TTL (sec, -1 persistent)"),
                        &st.ttl_input,
                        t,
                    )),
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
                d.child(alert_banner(true, err.clone(), t))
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

}
