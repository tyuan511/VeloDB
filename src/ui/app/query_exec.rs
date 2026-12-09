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

        self.run_or_confirm_sql_statements(tab_id, statements, uses_json, cx);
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
            cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
                match ev {
                    InputEvent::Change => cx.notify(),
                    InputEvent::PressEnter { .. } => {
                        this.confirm_sql_parameters(cx);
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

    pub fn confirm_sql_parameters(&mut self, cx: &mut Context<Self>) {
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
        self.run_or_confirm_sql_statements(state.tab_id, substituted, uses_json, cx);
    }

    pub(in crate::ui) fn run_or_confirm_sql_statements(
        &mut self,
        tab_id: String,
        statements: Vec<String>,
        uses_json: bool,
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
                self.data.pending_dangerous_sql = Some(crate::ui::state::PendingDangerousSql {
                    tab_id,
                    statements,
                    reasons,
                    is_prod,
                    conn_name,
                    database: self.data.current_db.clone(),
                });
                self.data.active_modal = ActiveModal::ConfirmDangerousSql;
                cx.notify();
                return;
            }
        }

        self.execute_sql_statements(tab_id, statements, cx);
    }

    pub fn confirm_dangerous_sql(&mut self, cx: &mut Context<Self>) {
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

        let (history_sql, run_gen) = {
            let Some(ss) = self
                .data
                .tabs
                .iter_mut()
                .find(|t| t.id == tab_id)
                .and_then(|tab| tab.sql_state.as_mut())
            else {
                return;
            };
            if ss.is_loading {
                return;
            }
            let history_sql = statements.join(";\n");
            ss.query_generation = ss.query_generation.wrapping_add(1);
            let run_gen = ss.query_generation;
            ss.is_loading = true;
            (history_sql, run_gen)
        };

        let history_sql_for_err = Arc::<str>::from(history_sql.clone());
        crate::crash::record_sql(Some(adapter.driver()), &history_sql);
        let task_started = std::time::Instant::now();
        let task = rt.spawn(async move {
            let started = std::time::Instant::now();
            let mut structure_cache: std::collections::HashMap<
                (String, String),
                Option<Arc<crate::adapter::TableStructure>>,
            > = std::collections::HashMap::new();
            let mut session_schema = default_schema;
            let batch_future = async {
                let mut all_results = Vec::new();
                let mut msgs = Vec::new();
                for stmt in &statements {
                    if let Some(db) = parse_use_database_stmt(stmt) {
                        session_schema = db;
                    }
                    let res = adapter.execute_sql(stmt, read_only).await?;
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
                Ok::<_, crate::adapter::AdapterError>((all_results, msgs))
            };
            let (mut all_results, msgs) = if timeout_secs > 0 {
                match tokio::time::timeout(std::time::Duration::from_secs(timeout_secs), batch_future)
                    .await
                {
                    Ok(res) => res?,
                    Err(_) => {
                        let _ = adapter.cancel_active_queries().await;
                        return Err(crate::adapter::AdapterError::Query(tf!(
                            "查询超时（超过 {timeout_secs} 秒）",
                            "Query timed out (exceeded {timeout_secs}s)"
                        )));
                    }
                }
            } else {
                batch_future.await?
            };

            let total_elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            // If multiple statements ran and some returned tabular results, prioritize tabular results.
            if all_results.len() > 1 && all_results.iter().any(|(r, _)| !r.columns.is_empty()) {
                all_results.retain(|(r, _)| !r.columns.is_empty());
            } else if all_results.len() > 1 {
                if let Some(last) = all_results.pop() {
                    all_results = vec![last];
                }
            }
            let (results, result_metas): (Vec<_>, Vec<_>) = all_results.into_iter().unzip();
            let fetched_structures: Vec<Arc<crate::adapter::TableStructure>> = structure_cache
                .into_values()
                .flatten()
                .collect();
            let explainable = statements.len() == 1
                && adapter.driver().supports_explain()
                && crate::adapter::postgres::is_explainable_read_only_sql(&history_sql);
            Ok::<_, crate::adapter::AdapterError>((
                results,
                result_metas,
                fetched_structures,
                msgs,
                total_elapsed_ms,
                Arc::<str>::from(history_sql),
                explainable,
            ))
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
                    }
                }
                match res {
                    Ok(Ok((results, result_metas, fetched_structures, msgs, total_elapsed_ms, sql, explainable))) => {
                        let ms_str = format!("{total_elapsed_ms:.1} ms");
                        let explainable_sql = explainable.then(|| Arc::clone(&sql));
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
                        app.data.staged_changes.retain(|c| c.tab_id != tab_id);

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
                                ss.results = results;
                                ss.result_metas = result_metas;
                                ss.active_result_idx = 0;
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
                                ss.col_widths.clear();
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
                    Ok(Err(e)) => {
                        let elapsed_ms = task_started.elapsed().as_secs_f64() * 1000.0;
                        let err_msg = e.to_string();
                        app.record_execution_log(
                            ExecutionLogSource::SqlWorkbench,
                            history_sql_for_err,
                            elapsed_ms,
                            None,
                            None,
                            Some(err_msg.clone()),
                        );
                        if let Some(t) = app.data.tabs.iter_mut().find(|t| t.id == tab_id) {
                            if let Some(ss) = t.sql_state.as_mut() {
                                let ts_now = chrono::Local::now().format("%H:%M:%S").to_string();
                                ss.messages.push(format!("[{ts_now}] ERROR: {e}"));
                                if ss.messages.len() > 500 {
                                    let drain = ss.messages.len() - 500;
                                    ss.messages.drain(0..drain);
                                }
                                ss.result_tab = SqlResultTab::Messages;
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
