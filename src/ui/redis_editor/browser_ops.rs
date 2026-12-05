use super::*;

impl VeloDbApp {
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

    pub(super) fn save_redis_browser_detail(&mut self, cx: &mut Context<Self>) {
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

}
