use super::*;

impl VeloDbApp {
    pub fn add_sql_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let content = if self.active_driver().uses_json() {
            let table = self.data.schema_objects.values().flatten().next().map(|o| o.name.as_str()).unwrap_or("items");
            serde_json::to_string_pretty(&serde_json::json!({"collection": table, "limit": 100})).unwrap()
        } else { String::new() };
        self.add_sql_tab_with_sql(content, window, cx);
    }

    pub fn add_sql_tab_with_sql(
        &mut self,
        initial_sql: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.add_sql_tab_inner(None, initial_sql, None, window, cx);
    }

    pub(in crate::ui) fn add_sql_tab_inner(
        &mut self,
        title_override: Option<String>,
        initial_sql: String,
        file_path: Option<std::path::PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> String {
        self.save_active_tab_inputs(cx);
        let count = self
            .data
            .tabs
            .iter()
            .filter(|t| t.kind == TabKind::Sql)
            .count()
            + 1;
        let id = format!("tab-sql-{}", uuid::Uuid::new_v4().simple());
        let json = self.active_driver().uses_json();
        let provider = Rc::new(SqlLspProvider::new(Arc::clone(&self.sql_lsp_catalog)));
        let show_lines = self.data.settings.show_line_numbers;
        let editor = cx.new(|cx| {
            let mut state = build_code_editor_state(
                CodeEditorOptions::json(show_lines)
                    .language(if json { "json" } else { "sql" })
                    .folding(json)
                    .soft_wrap(false)
                    .default_value(initial_sql),
                window,
                cx,
            );
            if !json {
                state.lsp_mut().completion_provider = Some(provider.clone());
                state.lsp_mut().hover_provider = Some(provider);
            }
            state
        });
        cx.subscribe(&editor, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Blur) {
                this.persist_sql_drafts(cx);
            }
        })
        .detach();
        self.data.tabs.push(TabItem {
            id: id.clone(),
            title: title_override.unwrap_or_else(|| format!("Query {count}")),
            kind: TabKind::Sql,
            table_state: None,
            sql_state: Some(SqlTabState {
                editor,
                result_tab: SqlResultTab::Result,
                results: Vec::new(),
                result_metas: Vec::new(),
                active_result_idx: 0,
                pinned_results: Vec::new(),
                active_pinned_idx: None,
                chart_config: crate::ui::state::SqlChartConfig::default(),
                file_path,
                explainable_sql: None,
                explain: None,
                messages: vec!["Ready.".to_string()],
                last_error: None,
                pane_maximize: crate::ui::state::SqlPaneMaximize::None,
                sql_session: None,
                manual_tx: false,
                in_tx: false,
                tx_stmt_count: 0,
                tx_busy: false,
                show_snippets_menu: false,
                is_loading: false,
                loading_started_at: None,
                pending_query: None,
                query_generation: 0,
                selected_row: None,
                selected_col_idx: None,
                selection_anchor: None,
                editing_cell: None,
                col_summary_cache: None,
                col_widths: std::collections::HashMap::new(),
                sort_col_idx: None,
                sort_asc: true,
                result_search_query: String::new(),
                vertical_scroll: gpui::UniformListScrollHandle::new(),
                horizontal_scroll: gpui::ScrollHandle::new(),
                row_order_cache: Default::default(),
            }),
        });
        self.data.active_tab_id = id.clone();
        self.sync_inputs_for_active_tab(window, cx);
        cx.notify();
        id
    }

    pub fn set_monitor_refresh_interval(&mut self, secs: Option<u64>, cx: &mut Context<Self>) {
        self.data.monitor_refresh_secs = secs;
        self.monitor_timer = None;
        if let Some(interval) = secs {
            let session = self.session_generation;
            self.monitor_timer = Some(cx.spawn(async move |this, cx| loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(interval))
                    .await;
                let keep_going = this
                    .update(cx, |app, cx| {
                        if app.session_generation != session
                            || !app.data.is_connected
                            || app.data.monitor_refresh_secs != Some(interval)
                        {
                            return false;
                        }
                        if app.active_tab().is_some_and(|t| t.kind == TabKind::Monitor)
                            && !app.monitor_refresh_in_flight
                        {
                            app.refresh_monitor(cx);
                        }
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }));
            self.show_toast(
                tf!(
                    "已开启每 {interval} 秒自动刷新监控",
                    "Auto-refresh enabled ({interval}s)"
                ),
                cx,
            );
        } else {
            self.show_toast(tr("已切换为手动刷新监控", "Switched monitor to manual refresh"), cx);
        }
        cx.notify();
    }

    pub fn open_monitor_tab(&mut self, cx: &mut Context<Self>) {
        if !self.active_driver().supports_monitor() {
            self.show_toast(
                tr(
                    "当前数据库没有服务器会话监控",
                    "Server session monitor is not available for this driver",
                ),
                cx,
            );
            return;
        }
        if let Some(existing) = self.data.tabs.iter().find(|t| t.kind == TabKind::Monitor) {
            self.data.active_tab_id = existing.id.clone();
            self.refresh_monitor(cx);
            return;
        }
        let id = "tab-monitor".to_string();
        self.data.tabs.push(TabItem {
            id: id.clone(),
            title: "Server Monitor".to_string(),
            kind: TabKind::Monitor,
            table_state: None,
            sql_state: None,
        });
        self.data.active_tab_id = id;
        self.refresh_monitor(cx);
    }

    pub fn refresh_monitor(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        self.monitor_refresh_in_flight = true;
        self.monitor_req_id = self.monitor_req_id.wrapping_add(1);
        let req_id = self.monitor_req_id;
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt.spawn(async move { adapter.get_server_metrics().await }).await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session || app.monitor_req_id != req_id {
                    return;
                }
                app.monitor_refresh_in_flight = false;
                match res {
                    Ok(Ok(metrics)) => {
                        if let Some(armed) = app.data.monitor_armed_terminate_pid {
                            if !metrics.sessions.iter().any(|s| s.pid == armed) {
                                app.data.monitor_armed_terminate_pid = None;
                            }
                        }
                        app.data.monitor_metrics = Some(metrics);
                    }
                    Ok(Err(e)) => app.show_toast(
                        tf!("监控刷新失败: {e}", "Failed to refresh monitor: {e}"),
                        cx,
                    ),
                    Err(e) => app.show_toast(tf!("错误: {e}", "Error: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn cancel_session(&mut self, pid: i32, terminate: bool, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，无法终止会话", "Connection is read-only; cannot terminate session"),
                cx,
            );
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.cancel_session(pid, terminate).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(_)) => {
                        app.show_toast(tf!("已终止会话 {pid}", "Terminated session {pid}"), cx);
                        app.refresh_monitor(cx);
                    }
                    Ok(Err(e)) => app.show_toast(tf!("终止失败: {e}", "Terminate failed: {e}"), cx),
                    Err(e) => app.show_toast(tf!("错误: {e}", "Error: {e}"), cx),
                }
            });
        })
        .detach();
    }

    pub fn select_sql_result_tab(&mut self, target: SqlResultTab, cx: &mut Context<Self>) {
        let Some(ss) = self.active_tab_mut().and_then(|tab| tab.sql_state.as_mut()) else {
            return;
        };
        ss.result_tab = target;
        if target == SqlResultTab::Explain && ss.explain.is_none() && !ss.is_loading {
            if let Some(sql) = ss.explainable_sql.clone() {
                self.request_explain(sql, cx);
            }
        }
        cx.notify();
    }

    pub fn open_snippets_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.snippet_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.data.active_modal = ActiveModal::SnippetsManager;
        self.snippet_search_input
            .focus_handle(cx)
            .focus(window, cx);
        cx.notify();
    }

    pub fn explain_active_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let driver = self.active_driver();
        if !driver.supports_explain() {
            self.show_toast(
                tr(
                    "当前数据库驱动不支持 EXPLAIN 执行计划分析",
                    "EXPLAIN is not supported for this driver",
                ),
                cx,
            );
            return;
        }
        let uses_json = driver.uses_json();
        let backslash_escapes = driver.uses_backslash_escapes();
        let tab_id = self.data.active_tab_id.clone();
        let Some(ss) = self.active_tab().and_then(|tab| tab.sql_state.as_ref()) else {
            return;
        };
        if ss.is_loading {
            return;
        }
        let editor = ss.editor.clone();
        let (full_text, selection, cursor) = {
            let ed = editor.read(cx);
            (ed.text().to_string(), ed.selected_range(), ed.cursor())
        };
        // Always resolve the statement at the cursor (or selection) rather than `run_behavior == "all"`.
        let stmts = crate::ui::sql_workbench::select_sql_to_run(
            &full_text,
            selection,
            cursor,
            "statement",
            uses_json,
            backslash_escapes,
        );
        let Some(target) = stmts.into_iter().next() else {
            self.show_toast(tr("没有可分析的 SQL 语句", "No SQL statement to explain"), cx);
            return;
        };
        if !uses_json {
            let params = crate::ui::sql_workbench::extract_sql_parameters(
                std::slice::from_ref(&target),
                backslash_escapes,
            );
            if !params.is_empty() {
                self.open_sql_params_modal(tab_id, vec![target], params, true, window, cx);
                return;
            }
        }
        self.request_explain(target.trim().trim_end_matches(';').trim().into(), cx);
    }

    pub(in crate::ui) fn request_explain(&mut self, sql: Arc<str>, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            self.show_toast(tr("请先连接数据库", "Please connect to a database first"), cx);
            return;
        };
        let tab_id = self.data.active_tab_id.clone();
        let Some(ss) = self.active_tab_mut().and_then(|tab| tab.sql_state.as_mut()) else {
            return;
        };
        if ss.is_loading {
            return;
        }
        ss.result_tab = SqlResultTab::Explain;
        ss.is_loading = true;
        ss.loading_started_at = Some(std::time::Instant::now());
        ss.last_error = None;
        self.start_sql_loading_timer(cx);
        cx.notify();
        let log_ctx = self.execution_log_context();
        let sql_log = format!("EXPLAIN {sql}");
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.explain_sql(&sql).await })
                .await;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if let Some(ss) = t.sql_state.as_mut() {
                        ss.is_loading = false;
                        ss.loading_started_at = None;
                    }
                }
                match res {
                    Ok(Ok(plan)) => {
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::SqlWorkbench,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            None,
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                            if let Some(ss) = t.sql_state.as_mut() {
                                ss.explain = Some(plan);
                            }
                        }
                        app.show_toast(tr("执行计划已生成", "Execution plan generated"), cx);
                    }
                    Ok(Err(e)) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::SqlWorkbench,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("EXPLAIN 失败: {msg}", "EXPLAIN failed: {msg}"), cx);
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::SqlWorkbench,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("错误: {msg}", "Error: {msg}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_sql_file(&mut self, cx: &mut Context<Self>) {
        let tab_id = self.data.active_tab_id.clone();
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(tr("打开 SQL 脚本文件", "Open SQL Script File").into()),
        });
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let read_res = rt
                .spawn({
                    let path = path.clone();
                    async move { tokio::fs::read_to_string(&path).await }
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| match read_res {
                Ok(Ok(raw_content)) => {
                    let content = raw_content.trim_start_matches('\u{feff}').to_string();
                    let file_name = path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("script.sql")
                        .to_string();
                    if let Some(tab) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                        if let Some(ss) = tab.sql_state.as_mut() {
                            ss.editor.update(cx, |ed, cx| ed.set_value(content, window, cx));
                            ss.file_path = Some(path);
                            tab.title = file_name.clone();
                            app.persist_sql_drafts(cx);
                            app.show_toast(tf!("已打开 {file_name}", "Opened {file_name}"), cx);
                            cx.notify();
                            return;
                        }
                    }
                    app.add_sql_tab_inner(Some(file_name.clone()), content, Some(path), window, cx);
                    app.persist_sql_drafts(cx);
                    app.show_toast(tf!("已打开 {file_name}", "Opened {file_name}"), cx);
                }
                Ok(Err(e)) => app.show_toast(tf!("打开文件失败：{e}", "Failed to open file: {e}"), cx),
                Err(e) => app.show_toast(tf!("打开文件失败：{e}", "Failed to open file: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn save_sql_file(&mut self, cx: &mut Context<Self>) {
        let tab_id = self.data.active_tab_id.clone();
        let (text, existing_path, fallback_name) = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let Some(ss) = tab.sql_state.as_ref() else {
                return;
            };
            let base = if tab.title.ends_with(".sql") {
                tab.title.clone()
            } else {
                format!("{}.sql", tab.title.replace(' ', "_").to_lowercase())
            };
            (
                ss.editor.read(cx).text().to_string(),
                ss.file_path.clone(),
                base,
            )
        };

        let rt = self.rt.clone();
        if let Some(path) = existing_path {
            cx.spawn(async move |this, cx| {
                let write_res = rt
                    .spawn({
                        let path = path.clone();
                        async move { tokio::fs::write(&path, text).await }
                    })
                    .await;
                let _ = this.update(cx, |app, cx| match write_res {
                    Ok(Ok(())) => {
                        let name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("script.sql");
                        app.persist_sql_drafts(cx);
                        app.show_toast(tf!("已保存到 {name}", "Saved to {name}"), cx);
                    }
                    Ok(Err(e)) => app.show_toast(tf!("保存失败：{e}", "Save failed: {e}"), cx),
                    Err(e) => app.show_toast(tf!("保存失败：{e}", "Save failed: {e}"), cx),
                });
            })
            .detach();
            return;
        }

        let start_dir = dirs::document_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&start_dir, Some(&fallback_name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest))) = picker.await else {
                return;
            };
            let write_res = rt
                .spawn({
                    let dest = dest.clone();
                    async move { tokio::fs::write(&dest, text).await }
                })
                .await;
            let _ = this.update(cx, |app, cx| match write_res {
                Ok(Ok(())) => {
                    let name = dest
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("script.sql")
                        .to_string();
                    if let Some(tab) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                        if let Some(ss) = tab.sql_state.as_mut() {
                            ss.file_path = Some(dest);
                        }
                        tab.title = name.clone();
                    }
                    app.persist_sql_drafts(cx);
                    app.show_toast(tf!("已保存为 {name}", "Saved as {name}"), cx);
                    cx.notify();
                }
                Ok(Err(e)) => app.show_toast(tf!("保存失败：{e}", "Save failed: {e}"), cx),
                Err(e) => app.show_toast(tf!("保存失败：{e}", "Save failed: {e}"), cx),
            });
        })
        .detach();
    }

    pub fn start_sql_loading_timer(&mut self, cx: &mut Context<Self>) {
        if self.sql_progress_bar.is_none() {
            self.sql_progress_bar = Some(cx.new(|_| ConnectionProgressBar { height: 2.0 }));
        }
        if self.sql_timer.is_some() {
            return;
        }
        let session = self.session_generation;
        self.sql_timer = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(100))
                .await;
            let keep_going = this
                .update(cx, |app, cx| {
                    if app.session_generation != session {
                        app.sql_timer = None;
                        return false;
                    }
                    let any_loading = app
                        .data
                        .tabs
                        .iter()
                        .any(|t| t.sql_state.as_ref().is_some_and(|s| s.is_loading));
                    if any_loading {
                        app.notify_workspace(cx);
                        true
                    } else {
                        app.sql_timer = None;
                        false
                    }
                })
                .unwrap_or(false);
            if !keep_going {
                break;
            }
        }));
    }

    pub fn toggle_sql_pane_maximize(
        &mut self,
        target: crate::ui::state::SqlPaneMaximize,
        cx: &mut Context<Self>,
    ) {
        if let Some(ss) = self.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
            ss.pane_maximize = if ss.pane_maximize == target {
                crate::ui::state::SqlPaneMaximize::None
            } else {
                target
            };
            self.notify_workspace(cx);
        }
    }

    pub fn toggle_manual_tx(&mut self, cx: &mut Context<Self>) {
        if !self.active_driver().supports_manual_tx() {
            return;
        }
        let read_only = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
        if read_only {
            self.show_toast(
                tr("只读连接不支持手动事务", "Read-only connection cannot start a manual transaction"),
                cx,
            );
            return;
        }
        let tab_id = self.data.active_tab_id.clone();
        let (manual_tx, in_tx, existing_session, busy) = {
            let Some(ss) = self.active_tab().and_then(|t| t.sql_state.as_ref()) else {
                return;
            };
            (
                ss.manual_tx,
                ss.in_tx,
                ss.sql_session.as_ref().map(|h| Arc::clone(&h.0)),
                ss.is_loading || ss.tx_busy,
            )
        };
        if busy {
            return;
        }
        if !manual_tx {
            // Turning ON manual tx: open a dedicated session & issue BEGIN right away for clear feedback.
            let Some(adapter) = self.data.adapter.clone() else {
                return;
            };
            if let Some(ss) = self.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
                ss.tx_busy = true;
            }
            cx.notify();
            let session_gen = self.session_generation;
            let rt = self.rt.clone();
            cx.spawn(async move |this, cx| {
                let res = rt
                    .spawn(async move {
                        let s = match existing_session {
                            Some(s) => s,
                            None => adapter.open_sql_session().await?,
                        };
                        if !s.in_transaction() {
                            s.begin_tx().await?;
                        }
                        Ok::<_, crate::adapter::AdapterError>(s)
                    })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.session_generation != session_gen {
                        return;
                    }
                    if let Some(ss) = app
                        .data
                        .tabs
                        .iter_mut()
                        .find(|t| t.id == tab_id)
                        .and_then(|t| t.sql_state.as_mut())
                    {
                        ss.tx_busy = false;
                        match res {
                            Ok(Ok(s)) => {
                                ss.sql_session = Some(crate::ui::state::SqlSessionHandle(s));
                                ss.manual_tx = true;
                                ss.in_tx = true;
                                ss.tx_stmt_count = 0;
                                let ts_now = chrono::Local::now().format("%H:%M:%S").to_string();
                                ss.messages.push(format!("[{ts_now}] ✓ BEGIN (Manual transaction started)"));
                                app.show_toast(
                                    tr("已开启手动事务（BEGIN）", "Manual transaction started (BEGIN)"),
                                    cx,
                                );
                            }
                            Ok(Err(e)) => {
                                app.show_toast(tf!("开启事务失败: {e}", "Failed to begin transaction: {e}"), cx);
                            }
                            Err(e) => {
                                app.show_toast(tf!("开启事务失败: {e}", "Failed to begin transaction: {e}"), cx);
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
        } else if in_tx {
            // Remind user to commit or rollback before returning to auto-commit.
            self.show_toast(
                tr(
                    "请先 COMMIT 或 ROLLBACK 当前未提交事务",
                    "Please COMMIT or ROLLBACK the open transaction first",
                ),
                cx,
            );
        } else {
            if let Some(ss) = self.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
                ss.manual_tx = false;
            }
            self.show_toast(tr("已切回自动提交模式", "Switched to Auto-commit mode"), cx);
            cx.notify();
        }
    }

    pub fn commit_tab_tx(&mut self, tab_id: String, cx: &mut Context<Self>) {
        self.finish_tab_tx(tab_id, true, cx);
    }

    pub fn rollback_tab_tx(&mut self, tab_id: String, cx: &mut Context<Self>) {
        self.finish_tab_tx(tab_id, false, cx);
    }

    pub(in crate::ui) fn finish_tab_tx(
        &mut self,
        tab_id: String,
        commit: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(ss) = self
            .data
            .tabs
            .iter_mut()
            .find(|t| t.id == tab_id)
            .and_then(|t| t.sql_state.as_mut())
        else {
            return;
        };
        if ss.is_loading || ss.tx_busy {
            return;
        }
        let Some(handle) = ss.sql_session.as_ref().map(|h| Arc::clone(&h.0)) else {
            ss.in_tx = false;
            ss.tx_stmt_count = 0;
            cx.notify();
            return;
        };
        ss.tx_busy = true;
        cx.notify();
        let session_gen = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    if commit {
                        handle.commit_tx().await
                    } else {
                        handle.rollback_tx().await
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session_gen {
                    return;
                }
                if let Some(ss) = app
                    .data
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == tab_id)
                    .and_then(|t| t.sql_state.as_mut())
                {
                    ss.tx_busy = false;
                    match res {
                        Ok(Ok(())) => {
                            ss.in_tx = false;
                            ss.tx_stmt_count = 0;
                            let ts_now = chrono::Local::now().format("%H:%M:%S").to_string();
                            if commit {
                                ss.messages.push(format!("[{ts_now}] ✓ COMMIT"));
                                app.show_toast(tr("事务已提交（COMMIT）", "Transaction committed"), cx);
                            } else {
                                ss.messages.push(format!("[{ts_now}] ✓ ROLLBACK"));
                                app.show_toast(tr("事务已回滚（ROLLBACK）", "Transaction rolled back"), cx);
                            }
                        }
                        Ok(Err(e)) => {
                            let act = if commit { "COMMIT" } else { "ROLLBACK" };
                            let ts_now = chrono::Local::now().format("%H:%M:%S").to_string();
                            ss.messages.push(format!("[{ts_now}] ERROR: {act}: {e}"));
                            app.show_toast(tf!("{act} 失败: {e}", "{act} failed: {e}"), cx);
                        }
                        Err(e) => {
                            let act = if commit { "COMMIT" } else { "ROLLBACK" };
                            app.show_toast(tf!("{act} 失败: {e}", "{act} failed: {e}"), cx);
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn cancel_active_sql(&mut self, cx: &mut Context<Self>) {
        let (session_opt, can_cancel) = {
            let Some(ss) = self.active_tab_mut().and_then(|tab| tab.sql_state.as_mut()) else {
                return;
            };
            if !ss.is_loading && ss.pending_query.is_none() {
                return;
            }
            ss.pending_query = None;
            ss.is_loading = false;
            ss.loading_started_at = None;
            ss.messages.push(tr("CANCELLED: 查询已取消", "CANCELLED: Query cancelled").to_string());
            if ss.messages.len() > 500 {
                let drain = ss.messages.len() - 500;
                ss.messages.drain(0..drain);
            }
            (ss.sql_session.as_ref().map(|h| Arc::clone(&h.0)), true)
        };
        if !can_cancel {
            return;
        }
        if let Some(session) = session_opt {
            self.rt.spawn(async move {
                let _ = session.cancel_active().await;
            });
        } else if let Some(adapter) = self.data.adapter.clone() {
            self.rt.spawn(async move {
                let _ = adapter.cancel_active_queries().await;
            });
        }
        self.show_toast(tr("已取消当前查询", "Query cancelled"), cx);
        cx.notify();
    }

}
