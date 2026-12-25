use super::*;

impl VeloDbApp {
    pub fn open_db_dump_modal_for_table(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_db_dump_modal(DbDumpMode::Export, window, cx);
        if let Some(st) = self.db_dump_state.as_mut() {
            let key = (schema.to_string(), table.to_string());
            st.selected_tables.clear();
            st.selected_tables.insert(key.clone());
            if !st.tables.contains(&key) {
                st.tables.insert(0, key);
            }
        }
        cx.notify();
    }

    pub fn open_db_dump_modal(
        &mut self,
        mode: DbDumpMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_driver().uses_json() {
            self.show_toast(
                tr(
                    "当前文档/键值数据库暂不支持 SQL Dump 备份导入",
                    "SQL dump/import is not supported for this document/key-value database",
                ),
                cx,
            );
            return;
        }
        let tables: Vec<(String, String)> = self
            .data
            .schema_objects
            .values()
            .flat_map(|v| v.iter())
            .filter(|o| o.object_type == SchemaObjectType::Table)
            .map(|o| (o.schema.clone(), o.name.clone()))
            .collect();
        let selected_tables: HashSet<(String, String)> = tables.iter().cloned().collect();
        let table_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("搜索要导出的表…", "Search tables to export…"))
        });
        cx.subscribe(&table_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_modal(cx);
            }
        })
        .detach();

        self.data.db_dropdown_open = false;
        self.data.schema_dropdown_open = false;
        self.data.open_dropdown = None;
        self.db_dump_state = Some(DbDumpState {
            mode,
            tables,
            selected_tables,
            table_search_input,
            include_schema: true,
            include_data: true,
            include_drop: false,
            export_vbak: false,
            script_path: None,
            script_statements: Vec::new(),
            script_preview: String::new(),
            continue_on_error: false,
            busy: false,
            progress_done: 0,
            progress_total: 0,
            progress_label: String::new(),
            status_message: None,
            error: None,
            cancel_flag: None,
            task_abort: None,
            req_id: 0,
        });
        self.data.active_modal = ActiveModal::DatabaseDump;
        cx.notify();
    }

    pub(in crate::ui) fn cancel_db_dump(&mut self, cx: &mut Context<Self>) {
        let mut had_running = false;
        if let Some(st) = self.db_dump_state.as_mut() {
            if let Some(flag) = st.cancel_flag.take() {
                flag.store(true, Ordering::SeqCst);
            }
            if let Some(abort) = st.task_abort.take() {
                abort.abort();
                had_running = true;
            }
            if st.busy {
                st.busy = false;
                st.status_message = Some(tr("操作已取消", "Operation cancelled").into());
                had_running = true;
            }
        }
        if had_running {
            if let Some(adapter) = self.data.adapter.clone() {
                let rt = self.rt.clone();
                rt.spawn(async move {
                    let _ = adapter.cancel_active_queries().await;
                });
            }
            cx.notify();
        }
    }

    pub(super) fn pick_sql_script_for_import(&mut self, cx: &mut Context<Self>) {
        let driver = self.active_driver();
        let backslash_escapes = driver.is_mysql_family();
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                tr(
                    "选择要导入执行的 .sql 或 .vbak 备份文件",
                    "Select a .sql or .vbak backup file to import",
                )
                .into(),
            ),
        });
        let rt = self.rt.clone();
        let session = self.session_generation;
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
                    async move {
                        let is_vbak = path
                            .extension()
                            .and_then(|e| e.to_str())
                            .is_some_and(|e| e.eq_ignore_ascii_case("vbak"));
                        if is_vbak {
                            tokio::task::spawn_blocking(move || {
                                velodb_sql::vbak::extract_vbak_sql(&path, None)
                                    .map(|(_, sql)| sql)
                                    .map_err(std::io::Error::other)
                            })
                            .await
                            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
                        } else {
                            tokio::fs::read_to_string(&path).await
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let Some(st) = app.db_dump_state.as_mut() else {
                    return;
                };
                match read_res {
                    Ok(Ok(content)) => {
                        let cleaned = content.trim_start_matches('\u{feff}');
                        let stmts: Vec<String> =
                            split_sql_statements_with_escapes(cleaned, backslash_escapes)
                                .into_iter()
                                .map(|s| s.sql)
                                .collect();
                        let preview = stmts
                            .iter()
                            .take(4)
                            .map(|s| {
                                let trimmed = s.trim();
                                if trimmed.chars().count() > 140 {
                                    format!(
                                        "{}…;",
                                        trimmed.chars().take(140).collect::<String>()
                                    )
                                } else {
                                    format!("{trimmed};")
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n");
                        st.script_path = Some(path);
                        st.script_statements = stmts;
                        st.script_preview = preview;
                        st.error = None;
                        st.status_message = None;
                    }
                    Ok(Err(e)) => {
                        st.error = Some(tf!("读取 SQL 文件失败：{e}", "Failed to read SQL file: {e}"))
                    }
                    Err(e) => {
                        st.error = Some(tf!("读取 SQL 文件失败：{e}", "Failed to read SQL file: {e}"))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn start_sql_dump_export(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let (targets, include_schema, include_data, include_drop, export_vbak) = {
            let Some(st) = self.db_dump_state.as_mut() else {
                return;
            };
            if st.busy {
                return;
            }
            if !st.include_schema && !st.include_data {
                st.error = Some(
                    tr(
                        "请至少勾选「包含表结构」或「包含表数据」",
                        "Select at least \"Include Schema\" or \"Include Data\"",
                    )
                    .into(),
                );
                cx.notify();
                return;
            }
            let targets: Vec<(String, String)> = st
                .tables
                .iter()
                .filter(|t| st.selected_tables.contains(*t))
                .cloned()
                .collect();
            if targets.is_empty() {
                st.error = Some(
                    tr(
                        "请至少选择 1 张表进行导出",
                        "Select at least one table to export",
                    )
                    .into(),
                );
                cx.notify();
                return;
            }
            st.error = None;
            st.status_message = None;
            (
                targets,
                st.include_schema,
                st.include_data,
                st.include_drop,
                st.export_vbak,
            )
        };

        let db_name = if self.data.current_db.is_empty() {
            "database".to_string()
        } else {
            self.data.current_db.clone()
        };
        let date_tag = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let ext = if export_vbak { "vbak" } else { "sql" };
        let suggested = format!("{db_name}_dump_{date_tag}.{ext}");
        let start_dir = dirs::download_dir()
            .or_else(dirs::document_dir)
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&start_dir, Some(&suggested));
        let driver = self.active_driver();
        let session = self.session_generation;
        let rt = self.rt.clone();

        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest))) = picker.await else {
                return;
            };

            let cancel_flag = Arc::new(AtomicBool::new(false));
            let total_tables = targets.len();
            let req_id_opt = this
                .update(cx, |app, cx| {
                    if app.session_generation != session {
                        return None;
                    }
                    let st = app.db_dump_state.as_mut()?;
                    st.req_id = st.req_id.wrapping_add(1);
                    st.busy = true;
                    st.error = None;
                    st.status_message = None;
                    st.progress_done = 0;
                    st.progress_total = total_tables;
                    st.progress_label = tr("正在准备导出…", "Preparing export…").into();
                    st.cancel_flag = Some(Arc::clone(&cancel_flag));
                    cx.notify();
                    Some(st.req_id)
                })
                .ok()
                .flatten();
            let Some(req_id) = req_id_opt else {
                return;
            };

            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<DumpProgressEvent>();
            let bg_cancel = Arc::clone(&cancel_flag);
            let db_label = db_name.clone();
            let handle = rt.spawn(async move {
                let res = run_dump_export_task(
                    adapter,
                    driver,
                    &db_label,
                    targets,
                    include_schema,
                    include_data,
                    include_drop,
                    export_vbak,
                    dest,
                    bg_cancel,
                    tx.clone(),
                )
                .await;
                if let Err(err) = res {
                    let _ = tx.send(DumpProgressEvent::Failed(err));
                }
            });

            let _ = this.update(cx, |app, _| {
                if let Some(st) = app.db_dump_state.as_mut() {
                    if st.req_id == req_id {
                        st.task_abort = Some(handle.abort_handle());
                    }
                }
            });

            while let Some(ev) = rx.recv().await {
                let mut done = false;
                let updated = this.update(cx, |app, cx| {
                    if app.session_generation != session {
                        done = true;
                        return;
                    }
                    let Some(st) = app.db_dump_state.as_mut() else {
                        done = true;
                        return;
                    };
                    if st.req_id != req_id {
                        done = true;
                        return;
                    }
                    match ev {
                        DumpProgressEvent::ExportStep {
                            done_tables,
                            total_rows,
                            label,
                        } => {
                            st.progress_done = done_tables;
                            let total = st.progress_total;
                            st.progress_label = tf!(
                                "正在导出 {done_tables} / {total} 张表（{label}）· 已写入 {total_rows} 行",
                                "Exporting {done_tables} / {total} tables ({label}) · {total_rows} rows written"
                            );
                        }
                        DumpProgressEvent::ExportDone { tables, rows, dest } => {
                            st.busy = false;
                            st.progress_done = st.progress_total;
                            st.cancel_flag = None;
                            st.task_abort = None;
                            let fname = dest
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("dump.sql");
                            st.status_message = Some(tf!(
                                "导出完成：共 {tables} 张表、{rows} 行数据 → {fname}",
                                "Export complete: {tables} tables, {rows} rows → {fname}"
                            ));
                            app.show_toast(
                                tf!("已导出 SQL Dump：{fname}", "SQL dump exported: {fname}"),
                                cx,
                            );
                            done = true;
                        }
                        DumpProgressEvent::Failed(err) => {
                            app.data.execution_logs = crate::config::load_execution_logs();
                            st.busy = false;
                            st.cancel_flag = None;
                            st.task_abort = None;
                            st.error = Some(err);
                            done = true;
                        }
                        _ => {}
                    }
                    cx.notify();
                });
                if updated.is_err() || done {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn start_sql_script_import(&mut self, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr(
                    "只读连接不允许导入执行 SQL 脚本",
                    "Cannot import SQL script in read-only mode",
                ),
                cx,
            );
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let (statements, continue_on_error, req_id) = {
            let Some(st) = self.db_dump_state.as_mut() else {
                return;
            };
            if st.busy {
                return;
            }
            if st.script_statements.is_empty() {
                st.error = Some(
                    tr(
                        "请先选择包含可执行语句的 .sql 脚本文件",
                        "Select a .sql script file with executable statements first",
                    )
                    .into(),
                );
                cx.notify();
                return;
            }
            st.req_id = st.req_id.wrapping_add(1);
            st.busy = true;
            st.error = None;
            st.status_message = None;
            st.progress_done = 0;
            st.progress_total = st.script_statements.len();
            st.progress_label = tr("正在执行 SQL 脚本…", "Executing SQL script…").into();
            (
                st.script_statements.clone(),
                st.continue_on_error,
                st.req_id,
            )
        };

        let log_ctx = self.execution_log_context();
        let cancel_flag = Arc::new(AtomicBool::new(false));
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<DumpProgressEvent>();
        let bg_cancel = Arc::clone(&cancel_flag);
        let session = self.session_generation;
        let rt = self.rt.clone();

        let handle = rt.spawn(async move {
            const MAX_LOG_STMTS: usize = 100;
            let mut logs: Vec<crate::config::ExecutionLogEntry> = Vec::new();
            let mut omitted_stmts = 0usize;
            let mut executed = 0usize;
            let mut errors = 0usize;
            let mut first_err: Option<String> = None;
            for (idx, stmt) in statements.iter().enumerate() {
                if bg_cancel.load(Ordering::Relaxed) {
                    if omitted_stmts > 0 {
                        logs.push(log_ctx.build_entry(
                            crate::config::ExecutionLogSource::DumpRestore,
                            format!("-- [+{omitted_stmts} more script statements omitted]"),
                            0.0,
                            None,
                            None,
                            None,
                        ));
                    }
                    crate::config::append_execution_logs(logs);
                    return;
                }
                let t0 = std::time::Instant::now();
                match adapter.execute_sql(stmt, false).await {
                    Ok(q) => {
                        executed += 1;
                        if logs.len() < MAX_LOG_STMTS {
                            logs.push(log_ctx.build_entry(
                                crate::config::ExecutionLogSource::DumpRestore,
                                stmt.clone(),
                                t0.elapsed().as_secs_f64() * 1000.0,
                                None,
                                (q.affected_rows > 0).then_some(q.affected_rows),
                                None,
                            ));
                        } else {
                            omitted_stmts += 1;
                        }
                    }
                    Err(e) => {
                        errors += 1;
                        let err_str = e.to_string();
                        logs.push(log_ctx.build_entry(
                            crate::config::ExecutionLogSource::DumpRestore,
                            stmt.clone(),
                            t0.elapsed().as_secs_f64() * 1000.0,
                            None,
                            None,
                            Some(err_str.clone()),
                        ));
                        let stmt_num = idx + 1;
                        let msg = tf!(
                            "第 {stmt_num} 条语句执行失败：{err_str}",
                            "Statement #{stmt_num} failed: {err_str}"
                        );
                        if first_err.is_none() {
                            first_err = Some(msg.clone());
                        }
                        if !continue_on_error {
                            crate::config::append_execution_logs(logs);
                            let _ = tx.send(DumpProgressEvent::Failed(msg));
                            return;
                        }
                        let _ = tx.send(DumpProgressEvent::ImportStep {
                            done_stmts: idx + 1,
                            errors,
                            last_error: Some(msg),
                        });
                        continue;
                    }
                }
                if (idx + 1) % 5 == 0 || idx + 1 == statements.len() {
                    let _ = tx.send(DumpProgressEvent::ImportStep {
                        done_stmts: idx + 1,
                        errors,
                        last_error: first_err.clone(),
                    });
                }
            }
            if omitted_stmts > 0 {
                logs.push(log_ctx.build_entry(
                    crate::config::ExecutionLogSource::DumpRestore,
                    format!("-- [+{omitted_stmts} more script statements omitted]"),
                    0.0,
                    None,
                    None,
                    None,
                ));
            }
            crate::config::append_execution_logs(logs);
            let _ = tx.send(DumpProgressEvent::ImportDone { executed, errors });
        });

        if let Some(st) = self.db_dump_state.as_mut() {
            st.cancel_flag = Some(cancel_flag);
            st.task_abort = Some(handle.abort_handle());
        }
        cx.notify();

        cx.spawn(async move |this, cx| {
            while let Some(ev) = rx.recv().await {
                let mut done = false;
                let updated = this.update(cx, |app, cx| {
                    if app.session_generation != session {
                        done = true;
                        return;
                    }
                    let Some(st) = app.db_dump_state.as_mut() else {
                        done = true;
                        return;
                    };
                    if st.req_id != req_id {
                        done = true;
                        return;
                    }
                    match ev {
                        DumpProgressEvent::ImportStep {
                            done_stmts,
                            errors,
                            last_error,
                        } => {
                            st.progress_done = done_stmts;
                            let total = st.progress_total;
                            st.progress_label = if errors > 0 {
                                tf!(
                                    "已执行 {done_stmts} / {total} 条语句（失败 {errors} 条）",
                                    "Executed {done_stmts} / {total} statements ({errors} failed)"
                                )
                            } else {
                                tf!(
                                    "已执行 {done_stmts} / {total} 条语句…",
                                    "Executed {done_stmts} / {total} statements…"
                                )
                            };
                            if let Some(err) = last_error {
                                st.error = Some(err);
                            }
                        }
                        DumpProgressEvent::ImportDone { executed, errors } => {
                            app.data.execution_logs = crate::config::load_execution_logs();
                            st.busy = false;
                            st.progress_done = st.progress_total;
                            st.cancel_flag = None;
                            st.task_abort = None;
                            st.status_message = Some(if errors > 0 {
                                tf!(
                                    "脚本导入完成：成功 {executed} 条，失败 {errors} 条",
                                    "Import finished: {executed} succeeded, {errors} failed"
                                )
                            } else {
                                tf!(
                                    "脚本导入完成：成功执行 {executed} 条 SQL 语句",
                                    "Import complete: executed {executed} SQL statements"
                                )
                            });
                            app.show_toast(
                                tf!(
                                    "已导入执行 {executed} 条 SQL 语句",
                                    "Imported and executed {executed} SQL statements"
                                ),
                                cx,
                            );
                            let cur_schema = app.data.current_schema.clone();
                            app.refresh_schema(cur_schema, cx);
                            done = true;
                        }
                        DumpProgressEvent::Failed(err) => {
                            app.data.execution_logs = crate::config::load_execution_logs();
                            st.busy = false;
                            st.cancel_flag = None;
                            st.task_abort = None;
                            st.error = Some(err);
                            done = true;
                        }
                        _ => {}
                    }
                    cx.notify();
                });
                if updated.is_err() || done {
                    break;
                }
            }
        })
        .detach();
    }

}
