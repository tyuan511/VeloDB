use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn render_redis_workspace(
        &self,
        _ts: &TableTabState,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_ro = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
        self.render_redis_detail_pane(self.redis_browser.keys.len(), is_ro, t, cx)
    }

    pub(in crate::ui) fn render_redis_detail_pane(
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

    pub(in crate::ui) fn start_rename_redis_key(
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

    pub(in crate::ui) fn confirm_rename_redis_key(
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

    pub(in crate::ui) fn remove_redis_collection_item(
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
