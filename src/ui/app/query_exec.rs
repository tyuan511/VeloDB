use super::*;

impl VeloDbApp {
    pub fn run_active_sql(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.adapter.is_none() {
            self.show_toast(tr("请先连接数据库", "Please connect to a database first"), cx);
            return;
        }
        let tab_id = self.data.active_tab_id.clone();
        self.persist_sql_drafts(cx);
        let run_behavior = self.data.settings.run_behavior.clone();
        let uses_json = self.active_driver().uses_json();
        let backslash_escapes = self.active_driver().uses_backslash_escapes();

        let statements = {
            let Some(ss) = self.active_tab().and_then(|tab| tab.sql_state.as_ref()) else {
                return;
            };
            if ss.is_loading {
                return;
            }
            let (full_text, selection, cursor) = {
                let ed = ss.editor.read(cx);
                (ed.text().to_string(), ed.selected_range(), ed.cursor())
            };
            let stmts = crate::ui::sql_workbench::select_sql_to_run(
                &full_text,
                selection,
                cursor,
                &run_behavior,
                uses_json,
                backslash_escapes,
            );
            if stmts.is_empty() {
                self.show_toast(tr("没有可执行的 SQL 语句", "No SQL statement to execute"), cx);
                return;
            }
            stmts
        };

        if !uses_json {
            let params = crate::ui::sql_workbench::extract_sql_parameters(
                &statements,
                backslash_escapes,
            );
            if !params.is_empty() {
                self.open_sql_params_modal(tab_id, statements, params, false, window, cx);
                return;
            }
        }

        self.run_or_confirm_sql_statements(tab_id, statements, uses_json, window, cx);
    }

    pub(in crate::ui) fn open_sql_params_modal(
        &mut self,
        tab_id: String,
        statements: Vec<String>,
        params: Vec<(String, String)>,
        is_explain: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut fields = Vec::with_capacity(params.len());
        for (token, name) in params {
            let prev = self
                .last_sql_param_values
                .get(&token)
                .or_else(|| self.last_sql_param_values.get(&name))
                .cloned()
                .unwrap_or_default();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tf!(
                        "输入 {token} 的值（如 42、text 或 NULL）",
                        "Enter value for {token} (e.g. 42, text, or NULL)"
                    ))
                    .default_value(prev)
            });
            cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, window, cx| {
                match ev {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => {
                        this.confirm_sql_parameters(window, cx);
                    }
                    _ => {}
                }
            })
            .detach();
            fields.push(crate::ui::state::SqlParamField {
                token,
                name,
                input,
                as_raw: false,
            });
        }
        if let Some(first) = fields.first() {
            first.input.focus_handle(cx).focus(window, cx);
        }
        self.sql_param_state = Some(crate::ui::state::SqlParamModalState {
            tab_id,
            statements,
            fields,
            is_explain,
        });
        self.data.active_modal = ActiveModal::SqlParameters;
        cx.notify();
    }

    pub fn confirm_sql_parameters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(state) = self.sql_param_state.take() else {
            self.data.active_modal = ActiveModal::None;
            cx.notify();
            return;
        };
        let driver = self.active_driver();
        let uses_json = driver.uses_json();
        let backslash_escapes = driver.uses_backslash_escapes();
        let mut bindings = Vec::with_capacity(state.fields.len());
        for f in &state.fields {
            let val = f.input.read(cx).value().to_string();
            self.last_sql_param_values.insert(f.token.clone(), val.clone());
            self.last_sql_param_values.insert(f.name.clone(), val.clone());
            bindings.push((f.token.clone(), val, f.as_raw));
        }
        let substituted = crate::ui::sql_workbench::substitute_sql_parameters(
            &state.statements,
            &bindings,
            driver,
            backslash_escapes,
        );
        self.data.active_modal = ActiveModal::None;
        if state.is_explain {
            if let Some(stmt) = substituted.into_iter().next() {
                self.request_explain(stmt.trim().trim_end_matches(';').trim().into(), cx);
            }
            return;
        }
        self.run_or_confirm_sql_statements(state.tab_id, substituted, uses_json, window, cx);
    }

    pub(in crate::ui) fn run_or_confirm_sql_statements(
        &mut self,
        tab_id: String,
        statements: Vec<String>,
        uses_json: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let read_only = self.data.active_conn.as_ref().map(|c| c.read_only).unwrap_or(false);
        if !read_only && self.data.settings.safe_mode {
            let reasons = crate::ui::sql_workbench::detect_dangerous_sql(&statements, uses_json);
            if !reasons.is_empty() {
                let is_prod = self
                    .data
                    .active_conn
                    .as_ref()
                    .is_some_and(|c| c.env == "prod");
                let conn_name = self
                    .data
                    .active_conn
                    .as_ref()
                    .map(|c| c.name.clone())
                    .unwrap_or_else(|| tr("当前连接", "Current Connection").to_string());
                let confirm_target = if !self.data.current_db.trim().is_empty() {
                    self.data.current_db.clone()
                } else {
                    "CONFIRM".to_string()
                };
                let confirm_input = if is_prod {
                    let target_ph = confirm_target.clone();
                    let inp = cx.new(|cx| {
                        InputState::new(window, cx).placeholder(tf!(
                            "输入 {target_ph} 确认执行…",
                            "Type {target_ph} to confirm…"
                        ))
                    });
                    cx.subscribe(&inp, |_, _, ev: &InputEvent, cx| {
                        if matches!(ev, InputEvent::Change) {
                            cx.notify();
                        }
                    })
                    .detach();
                    inp.focus_handle(cx).focus(window, cx);
                    Some(inp)
                } else {
                    None
                };
                let target_table = if !uses_json {
                    statements.iter().find_map(|s| {
                        let single = std::slice::from_ref(s);
                        if crate::ui::sql_workbench::detect_dangerous_sql(single, false).is_empty()
                        {
                            return None;
                        }
                        crate::ui::sql_workbench::extract_dangerous_target_table(s)
                    })
                } else {
                    None
                };
                static NEXT_DANGEROUS_REQ_ID: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(1);
                let request_id =
                    NEXT_DANGEROUS_REQ_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.data.pending_dangerous_sql = Some(crate::ui::state::PendingDangerousSql {
                    request_id,
                    tab_id,
                    statements,
                    reasons,
                    is_prod,
                    conn_name,
                    database: self.data.current_db.clone(),
                    confirm_target,
                    confirm_input,
                    estimated_rows: target_table.as_ref().map(|_| {
                        tr("正在估算受影响行数…", "Estimating affected rows…").to_string()
                    }),
                });
                self.data.active_modal = ActiveModal::ConfirmDangerousSql;
                cx.notify();

                if let (Some(tbl), Some(adapter)) = (target_table, self.data.adapter.clone()) {
                    let count_sql = format!("SELECT COUNT(*) FROM {tbl}");
                    let rt = self.rt.clone();
                    let session = self.session_generation;
                    cx.spawn(async move |this, cx| {
                        let res = rt
                            .spawn(async move {
                                match tokio::time::timeout(
                                    std::time::Duration::from_secs(2),
                                    adapter.execute_sql(&count_sql, true),
                                )
                                .await
                                {
                                    Ok(r) => r,
                                    Err(_) => {
                                        let _ = adapter.cancel_active_queries().await;
                                        Err(crate::adapter::AdapterError::Query(
                                            "estimate timeout".into(),
                                        ))
                                    }
                                }
                            })
                            .await;
                        let _ = this.update(cx, |app, cx| {
                            if app.session_generation != session {
                                return;
                            }
                            if let Some(pending) = app.data.pending_dangerous_sql.as_mut() {
                                if pending.request_id != request_id {
                                    return;
                                }
                                pending.estimated_rows = match res {
                                    Ok(Ok(qr)) => qr
                                        .rows
                                        .cell(0, 0)
                                        .map(|cnt| {
                                            tf!(
                                                "目标表 {tbl} 当前约 {cnt} 行",
                                                "Target table {tbl} currently has {cnt} rows"
                                            )
                                        }),
                                    _ => None,
                                };
                                cx.notify();
                            }
                        });
                    })
                    .detach();
                }
                return;
            }
        }

        self.execute_sql_statements(tab_id, statements, cx);
    }

    pub fn confirm_dangerous_sql(&mut self, cx: &mut Context<Self>) {
        if let Some(pending) = self.data.pending_dangerous_sql.as_ref() {
            if pending.is_prod {
                let typed = pending
                    .confirm_input
                    .as_ref()
                    .map(|inp| inp.read(cx).value().trim().to_string())
                    .unwrap_or_default();
                if typed != pending.confirm_target {
                    self.show_toast(
                        tf!(
                            "生产环境确认不匹配，请输入 {}",
                            "Production confirmation mismatch; type {}",
                            pending.confirm_target
                        ),
                        cx,
                    );
                    return;
                }
            }
        }
        let Some(pending) = self.data.pending_dangerous_sql.take() else {
            self.data.active_modal = ActiveModal::None;
            cx.notify();
            return;
        };
        self.data.active_modal = ActiveModal::None;
        self.execute_sql_statements(pending.tab_id, pending.statements, cx);
    }

    pub(in crate::ui) fn execute_sql_statements(
        &mut self,
        tab_id: String,
        statements: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(adapter) = self.data.adapter.clone() else {
            self.show_toast(tr("请先连接数据库", "Please connect to a database first"), cx);
            return;
        };
        self.persist_sql_drafts(cx);
        let read_only = self.data.active_conn.as_ref().map(|c| c.read_only).unwrap_or(false);
        let timeout_secs = self.data.settings.query_timeout_secs;
        let session = self.session_generation;
        let rt = self.rt.clone();
        let default_schema = if !self.data.current_schema.is_empty() {
            self.data.current_schema.clone()
        } else {
            self.data.current_db.clone()
        };

        let (history_sql, run_gen, existing_session, manual_tx) = {
            let Some(ss) = self
                .data
                .tabs
                .iter_mut()
                .find(|t| t.id == tab_id)
                .and_then(|tab| tab.sql_state.as_mut())
            else {
                return;
            };
            if ss.is_loading || ss.tx_busy {
                return;
            }
            let history_sql = statements.join(";\n");
            ss.query_generation = ss.query_generation.wrapping_add(1);
            let run_gen = ss.query_generation;
            ss.is_loading = true;
            ss.loading_started_at = Some(std::time::Instant::now());
            ss.last_error = None;
            let editor = ss.editor.clone();
            editor.update(cx, |ed, _| {
                if let Some(diags) = ed.diagnostics_mut() {
                    diags.clear();
                }
            });
            (
                history_sql,
                run_gen,
                ss.sql_session.as_ref().map(|h| Arc::clone(&h.0)),
                ss.manual_tx,
            )
        };
        self.start_sql_loading_timer(cx);

        let history_sql_for_err = Arc::<str>::from(history_sql.clone());
        crate::crash::record_sql(Some(adapter.driver()), &history_sql);
        let task_started = std::time::Instant::now();
        let total_stmts = statements.len();
        let supports_session = adapter.driver().supports_manual_tx();
        let task = rt.spawn(async move {
            let started = std::time::Instant::now();
            let mut structure_cache: std::collections::HashMap<
                (String, String),
                Option<Arc<crate::adapter::TableStructure>>,
            > = std::collections::HashMap::new();
            let mut session_schema = default_schema;
            let mut all_results: Vec<(
                crate::adapter::QueryResult,
                Option<crate::ui::state::SqlResultTableMeta>,
            )> = Vec::new();
            let mut msgs: Vec<String> = Vec::new();
            let mut failed_stmt: Option<(usize, String, crate::adapter::AdapterError)> = None;
            let mut used_session: Option<Arc<dyn crate::adapter::SqlSession>> = existing_session;
            let mut executed_in_tx: usize = 0;
            let mut in_tx_after = false;

            let batch_future = async {
                if supports_session && used_session.is_none() {
                    if let Ok(s) = adapter.open_sql_session().await {
                        used_session = Some(s);
                    }
                }
                if let Some(sess) = used_session.as_ref() {
                    if manual_tx && !sess.in_transaction() && !read_only {
                        let first_is_tx = statements
                            .first()
                            .and_then(|s| crate::ui::sql_workbench::classify_tx_statement(s))
                            .is_some();
                        if !first_is_tx {
                            if let Err(e) = sess.begin_tx().await {
                                failed_stmt = Some((0, "BEGIN".to_string(), e));
                                return;
                            }
                        }
                    }
                }
                for (idx, stmt) in statements.iter().enumerate() {
                    if let Some(db) = parse_use_database_stmt(stmt) {
                        session_schema = db;
                    }
                    let tx_kind = crate::ui::sql_workbench::classify_tx_statement(stmt);
                    let res = match used_session.as_ref() {
                        Some(sess) => match sess.execute_sql(stmt, read_only).await {
                            Ok(r) => {
                                if sess.in_transaction() && tx_kind.is_none() {
                                    executed_in_tx += 1;
                                }
                                r
                            }
                            Err(e) => {
                                failed_stmt = Some((idx, stmt.clone(), e));
                                break;
                            }
                        },
                        None => match adapter.execute_sql(stmt, read_only).await {
                            Ok(r) => r,
                            Err(e) => {
                                failed_stmt = Some((idx, stmt.clone(), e));
                                break;
                            }
                        },
                    };
                    msgs.push(res.message.clone());
                    let meta = if !res.columns.is_empty() && adapter.driver().supports_grid_edit() {
                        resolve_sql_result_table_meta(
                            &adapter,
                            stmt,
                            &res,
                            &session_schema,
                            &mut structure_cache,
                        )
                        .await
                    } else {
                        None
                    };
                    all_results.push((res, meta));
                }
                if let Some(sess) = used_session.as_ref() {
                    in_tx_after = sess.in_transaction();
                }
            };
            let timed_out = if timeout_secs > 0 {
                match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), batch_future)
                    .await
                {
                    Ok(()) => false,
                    Err(_) => {
                        if let Some(sess) = used_session.as_ref() {
                            let _ = sess.cancel_active().await;
                        } else {
                            let _ = adapter.cancel_active_queries().await;
                        }
                        true
                    }
                }
            } else {
                batch_future.await;
                false
            };

            let total_elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let (results, result_metas): (Vec<_>, Vec<_>) = all_results.into_iter().unzip();
            let fetched_structures: Vec<Arc<crate::adapter::TableStructure>> = structure_cache
                .into_values()
                .flatten()
                .collect();
            if timed_out {
                let msg = tf!(
                    "查询超时（超过 {timeout_secs} 秒）",
                    "Query timed out (exceeded {timeout_secs}s)"
                );
                return (
                    results,
                    result_metas,
                    fetched_structures,
                    msgs,
                    total_elapsed_ms,
                    Arc::<str>::from(history_sql),
                    false,
                    used_session,
                    in_tx_after,
                    executed_in_tx,
                    Some((
                        msg,
                        statements.last().cloned().unwrap_or_default(),
                        None,
                        total_stmts,
                    )),
                );
            }
            if let Some((idx, stmt, err)) = failed_stmt {
                if let Some(sess) = used_session.as_ref() {
                    in_tx_after = sess.in_transaction();
                }
                return (
                    results,
                    result_metas,
                    fetched_structures,
                    msgs,
                    total_elapsed_ms,
                    Arc::<str>::from(history_sql),
                    false,
                    used_session,
                    in_tx_after,
                    executed_in_tx,
                    Some((err.to_string(), stmt, Some(idx + 1), total_stmts)),
                );
            }
            let explainable = total_stmts == 1
                && adapter.driver().supports_explain()
                && crate::adapter::postgres::is_explainable_read_only_sql(&history_sql);
            (
                results,
                result_metas,
                fetched_structures,
                msgs,
                total_elapsed_ms,
                Arc::<str>::from(history_sql),
                explainable,
                used_session,
                in_tx_after,
                executed_in_tx,
                None,
            )
        });

        if let Some(ss) = self
            .data
            .tabs
            .iter_mut()
            .find(|t| t.id == tab_id)
            .and_then(|tab| tab.sql_state.as_mut())
        {
            ss.pending_query = Some(std::rc::Rc::new(crate::ui::state::SqlExecution {
                task: task.abort_handle(),
                generation: run_gen,
            }));
        }
        cx.notify();

        let this = cx.weak_entity();
        self.window_cx.spawn(async move |cx| {
            let res = task.await;

            let _ = this.update_in(cx, |app, window, cx| {
                if app.session_generation != session {
                    return;
                }
                let is_current = app
                    .data
                    .tabs
                    .iter()
                    .find(|t| t.id == tab_id)
                    .and_then(|t| t.sql_state.as_ref())
                    .and_then(|ss| ss.pending_query.as_ref())
                    .is_some_and(|p| p.generation == run_gen);
                if !is_current {
                    return;
                }
                if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                    if let Some(ss) = t.sql_state.as_mut() {
                        ss.pending_query = None;
                        ss.is_loading = false;
                        ss.loading_started_at = None;
                    }
                }
                match res {
                    Ok((results, result_metas, fetched_structures, msgs, total_elapsed_ms, sql, explainable, used_session, in_tx_after, executed_in_tx, err_opt)) => {
                        if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                            if let Some(ss) = t.sql_state.as_mut() {
                                if let Some(s) = used_session {
                                    ss.sql_session = Some(crate::ui::state::SqlSessionHandle(s));
                                }
                                ss.in_tx = in_tx_after;
                                if in_tx_after {
                                    ss.tx_stmt_count = ss.tx_stmt_count.saturating_add(executed_in_tx);
                                } else {
                                    ss.tx_stmt_count = 0;
                                }
                            }
                        }
                        let ms_str = format!("{total_elapsed_ms:.1} ms");
                        let explainable_sql = explainable.then(|| Arc::clone(&sql));
                        if !fetched_structures.is_empty() {
                            if let Ok(mut cat) = app.sql_lsp_catalog.write() {
                                for st in fetched_structures {
                                    cat.update_schema_table_columns(
                                        &st.schema,
                                        &st.table,
                                        Arc::clone(&st.columns),
                                    );
                                }
                            }
                        }
                        if let Some((err_msg, failed_sql, stmt_index, total_stmts)) = err_opt {
                            let elapsed_ms = task_started.elapsed().as_secs_f64() * 1000.0;
                            app.record_execution_log(
                                ExecutionLogSource::SqlWorkbench,
                                history_sql_for_err,
                                elapsed_ms,
                                None,
                                None,
                                Some(err_msg.clone()),
                            );
                            let line_col = crate::ui::sql_workbench::parse_sql_error_location(&err_msg);
                            let sql_snippet = crate::ui::sql_workbench::sql_preview(&failed_sql);
                            if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                                if let Some(ss) = t.sql_state.as_mut() {
                                    let ts_now = chrono::Local::now().format("%H:%M:%S").to_string();
                                    for m in msgs {
                                        ss.messages.push(format!("[{ts_now}] ✓ {m}"));
                                    }
                                    ss.messages.push(format!("[{ts_now}] ERROR: {err_msg}"));
                                    if ss.messages.len() > 500 {
                                        let drain = ss.messages.len() - 500;
                                        ss.messages.drain(0..drain);
                                    }
                                    if !results.is_empty() {
                                        let default_idx = results
                                            .iter()
                                            .position(|r| !r.columns.is_empty())
                                            .unwrap_or(results.len() - 1);
                                        ss.results = results;
                                        ss.result_metas = result_metas;
                                        ss.active_result_idx = default_idx;
                                        ss.editing_cell = None;
                                        ss.sort_col_idx = None;
                                        ss.sort_asc = true;
                                        let (sel_row, sel_col) = ss
                                            .active_result()
                                            .map(|r| {
                                                (
                                                    (!r.rows.is_empty()).then_some(0),
                                                    (!r.columns.is_empty()).then_some(0),
                                                )
                                            })
                                            .unwrap_or((None, None));
                                        ss.selected_row = sel_row;
                                        ss.selected_col_idx = sel_col;
                                        ss.col_summary_cache = None;
                                        ss.refresh_col_summary();
                                    }
                                    let editor_full_text = ss.editor.read(cx).text().to_string();
                                    let stmt_start_line = if !failed_sql.trim().is_empty() {
                                        editor_full_text
                                            .find(failed_sql.trim())
                                            .map(|byte_idx| {
                                                editor_full_text[..byte_idx]
                                                    .bytes()
                                                    .filter(|&b| b == b'\n')
                                                    .count()
                                            })
                                            .unwrap_or(0)
                                    } else {
                                        0
                                    };
                                    let full_sql: String = failed_sql.chars().take(8000).collect();
                                    ss.last_error = Some(crate::ui::state::SqlQueryError {
                                        message: err_msg.clone(),
                                        sql_snippet,
                                        full_sql,
                                        stmt_index,
                                        total_stmts,
                                        line_col,
                                        stmt_start_line,
                                        elapsed_ms,
                                    });
                                    let editor = ss.editor.clone();
                                    let diag_msg = err_msg.clone();
                                    editor.update(cx, |ed, _| {
                                        if let Some(diags) = ed.diagnostics_mut() {
                                            diags.clear();
                                            if let Some((ln, col_opt)) = line_col {
                                                let l0 = stmt_start_line.saturating_add(ln.saturating_sub(1)) as u32;
                                                let c0 = col_opt.unwrap_or(1).saturating_sub(1) as u32;
                                                diags.push(lsp_types::Diagnostic {
                                                    range: lsp_types::Range::new(
                                                        lsp_types::Position::new(l0, c0),
                                                        lsp_types::Position::new(l0, c0.saturating_add(8)),
                                                    ),
                                                    severity: Some(lsp_types::DiagnosticSeverity::ERROR),
                                                    source: Some("sql".to_owned()),
                                                    message: diag_msg,
                                                    ..Default::default()
                                                });
                                            }
                                        }
                                    });
                                    if ss.results.is_empty() {
                                        ss.result_tab = SqlResultTab::Messages;
                                    }
                                }
                            }
                            if crate::adapter::ssh_tunnel::is_likely_disconnect_error(&err_msg) {
                                app.show_toast(
                                    tr(
                                        "连接似乎已断开，正在自动重建连接与隧道…",
                                        "Connection dropped; automatically reconnecting…",
                                    ),
                                    cx,
                                );
                                app.reconnect_active_connection(cx);
                            } else {
                                app.show_toast(
                                    tf!("SQL 执行失败: {err_msg}", "SQL execution failed: {err_msg}"),
                                    cx,
                                );
                            }
                        } else {
                            let total_rows: usize = results.iter().map(|r| r.rows.len()).sum();
                            let total_affected: u64 = results.iter().map(|r| r.affected_rows).sum();
                            app.record_execution_log(
                                ExecutionLogSource::SqlWorkbench,
                                sql,
                                total_elapsed_ms,
                                Some(total_rows),
                                (total_affected > 0).then_some(total_affected),
                                None,
                            );
                            app.data.staged_changes.retain(|c| c.tab_id != tab_id);
                            app.staged_redo_stack.retain(|c| c.tab_id != tab_id);

                            let default_idx = results
                                .iter()
                                .position(|r| !r.columns.is_empty())
                                .unwrap_or_else(|| results.len().saturating_sub(1));

                            if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                                if let Some(ss) = t.sql_state.as_mut() {
                                    let ts_now = chrono::Local::now().format("%H:%M:%S").to_string();
                                    for m in msgs {
                                        ss.messages.push(format!("[{ts_now}] ✓ {m}"));
                                    }
                                    if ss.messages.len() > 500 {
                                        let drain = ss.messages.len() - 500;
                                        ss.messages.drain(0..drain);
                                    }
                                    ss.last_error = None;
                                    ss.results = results;
                                    ss.result_metas = result_metas;
                                    ss.active_result_idx = default_idx;
                                    ss.active_pinned_idx = None;
                                    ss.selection_anchor = None;
                                    ss.chart_config.x_col = None;
                                    ss.chart_config.y_col = None;
                                    ss.editing_cell = None;
                                    ss.sort_col_idx = None;
                                    ss.sort_asc = true;
                                    ss.result_search_query.clear();
                                    let (sel_row, sel_col) = ss
                                        .active_result()
                                        .map(|first| {
                                            (
                                                (!first.rows.is_empty()).then_some(0),
                                                (!first.columns.is_empty()).then_some(0),
                                            )
                                        })
                                        .unwrap_or((None, None));
                                    ss.selected_row = sel_row;
                                    ss.selected_col_idx = sel_col;
                                    ss.col_summary_cache = None;
                                    ss.refresh_col_summary();
                                    ss.explain = None;
                                    ss.explainable_sql = explainable_sql;
                                    ss.result_tab = SqlResultTab::Result;
                                }
                            }
                            if app.data.active_tab_id == tab_id {
                                app.sql_result_search_input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                app.sync_inspector_for_active_cell(window, cx);
                            }
                            app.show_toast(tf!("查询完成 ({ms_str})", "Query finished ({ms_str})"), cx);
                        }
                    }
                    Err(e) if e.is_cancelled() => {}
                    Err(e) => app.show_toast(tf!("错误: {e}", "Error: {e}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

}

fn parse_use_database_stmt(stmt: &str) -> Option<String> {
    let trimmed = stmt.trim().trim_end_matches(';').trim();
    let rest = trimmed
        .strip_prefix("USE ")
        .or_else(|| trimmed.strip_prefix("use "))
        .or_else(|| {
            trimmed
                .get(..4)
                .filter(|p| p.eq_ignore_ascii_case("USE "))
                .map(|_| &trimmed[4..])
        })?;
    let ident = rest.trim().trim_matches(|c| matches!(c, '`' | '"' | '[' | ']'));
    (!ident.is_empty() && !ident.contains(char::is_whitespace)).then(|| ident.to_string())
}

async fn resolve_sql_result_table_meta(
    adapter: &Arc<dyn crate::adapter::DatabaseAdapter>,
    stmt: &str,
    res: &crate::adapter::QueryResult,
    session_schema: &str,
    structure_cache: &mut std::collections::HashMap<
        (String, String),
        Option<Arc<crate::adapter::TableStructure>>,
    >,
) -> Option<crate::ui::state::SqlResultTableMeta> {
    let info = crate::ui::sql_workbench::analyze_single_table_select(stmt)?;
    let driver = adapter.driver();
    let schema = match info.schema.as_deref() {
        Some(s) if !s.is_empty() => {
            if !info.schema_quoted && driver.is_postgres() {
                s.to_ascii_lowercase()
            } else {
                s.to_string()
            }
        }
        _ => {
            if driver == DbDriver::Sqlite {
                "main".to_string()
            } else {
                session_schema.to_string()
            }
        }
    };
    if schema.is_empty() && driver != DbDriver::Sqlite {
        return None;
    }
    let table = if !info.table_quoted && driver.is_postgres() {
        info.table.to_ascii_lowercase()
    } else {
        info.table.clone()
    };
    let key = (schema.to_ascii_lowercase(), table.to_ascii_lowercase());
    let structure = if let Some(cached) = structure_cache.get(&key) {
        cached.clone()
    } else {
        let fetched = adapter
            .get_table_structure(&schema, &table)
            .await
            .ok()
            .filter(|st| !st.columns.is_empty())
            .map(Arc::new);
        structure_cache.insert(key, fetched.clone());
        fetched
    }?;

    crate::ui::sql_workbench::build_sql_result_table_meta(&info, &structure, &res.columns)
}
