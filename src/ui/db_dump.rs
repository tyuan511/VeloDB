use crate::adapter::{ColumnDef, DatabaseAdapter, DbDriver, SchemaObjectType, TableDataQuery};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::{checkbox_control, checkbox_row, checkbox_size};
use crate::ui::icons::hgi;
use crate::ui::modals::dialog_button;
use crate::ui::sidebar::matches_search_query;
use crate::ui::sql_workbench::split_sql_statements_with_escapes;
use crate::ui::state::{ActiveModal, DbDumpMode, DbDumpState};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    div, prelude::*, px, AnyElement, Context, InteractiveElement, ParentElement, Styled, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

const DUMP_PAGE_SIZE: usize = 2000;

pub(super) fn format_qualified_table(driver: DbDriver, schema: &str, table: &str) -> String {
    if schema.is_empty() || driver == DbDriver::Sqlite {
        driver.quote_ident(table)
    } else {
        format!(
            "{}.{}",
            driver.quote_ident(schema),
            driver.quote_ident(table)
        )
    }
}

pub(super) fn format_dump_ddl(driver: DbDriver, schema: &str, table: &str, raw_ddl: &str, include_drop: bool) -> String {
    let mut out = String::new();
    let q_tbl = format_qualified_table(driver, schema, table);
    out.push_str(&format!("-- ----------------------------\n-- Table: {q_tbl}\n-- ----------------------------\n"));
    if include_drop {
        out.push_str(&format!("DROP TABLE IF EXISTS {q_tbl};\n"));
    }
    let ddl = raw_ddl.trim();
    if !ddl.is_empty() {
        out.push_str(ddl);
        if !ddl.ends_with(';') {
            out.push(';');
        }
        out.push('\n');
    }
    out
}

fn is_dump_numeric_type(data_type: &str) -> bool {
    let dt = data_type.to_ascii_lowercase();
    dt.contains("int")
        || dt.contains("float")
        || dt.contains("double")
        || dt.contains("decimal")
        || dt.contains("numeric")
        || dt.contains("real")
        || dt.contains("serial")
}

pub(super) fn format_dump_inserts(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[ColumnDef],
    rows: &crate::adapter::RowStore,
) -> String {
    if columns.is_empty() || rows.is_empty() {
        return String::new();
    }
    let q_tbl = format_qualified_table(driver, schema, table);
    let q_cols = columns
        .iter()
        .map(|c| driver.quote_ident(&c.name))
        .collect::<Vec<_>>()
        .join(", ");
    let num_flags: Vec<bool> = columns
        .iter()
        .map(|c| is_dump_numeric_type(&c.data_type))
        .collect();
    let mut out = String::new();
    let mut start = 0usize;
    while start < rows.len() {
        let end = (start + 50).min(rows.len());
        let value_tuples: Vec<String> = (start..end)
            .filter_map(|ri| rows.get(ri))
            .map(|row| {
                let vals = (0..columns.len())
                    .map(|ci| {
                        let cell = row.cell(ci);
                        if let Some(raw) = cell {
                            let trimmed = raw.trim();
                            if num_flags[ci]
                                && !trimmed.is_empty()
                                && trimmed.parse::<f64>().is_ok_and(f64::is_finite)
                            {
                                return trimmed.to_string();
                            }
                        }
                        driver.sql_literal(&cell.map(str::to_owned))
                    })
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("({vals})")
            })
            .collect();
        out.push_str(&format!(
            "INSERT INTO {q_tbl} ({q_cols}) VALUES\n  {};\n",
            value_tuples.join(",\n  ")
        ));
        start = end;
    }
    out
}

enum DumpProgressEvent {
    ExportStep {
        done_tables: usize,
        total_rows: usize,
        label: String,
    },
    ExportDone {
        tables: usize,
        rows: usize,
        dest: PathBuf,
    },
    ImportStep {
        done_stmts: usize,
        errors: usize,
        last_error: Option<String>,
    },
    ImportDone {
        executed: usize,
        errors: usize,
    },
    Failed(String),
}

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

    pub(super) fn cancel_db_dump(&mut self, cx: &mut Context<Self>) {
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

    fn pick_sql_script_for_import(&mut self, cx: &mut Context<Self>) {
        let driver = self.active_driver();
        let backslash_escapes = driver.is_mysql_family();
        let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                tr(
                    "选择要导入执行的 .sql 脚本文件",
                    "Select a .sql script file to import",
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
                    async move { tokio::fs::read_to_string(&path).await }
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

    fn start_sql_dump_export(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let (targets, include_schema, include_data, include_drop) = {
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
            (targets, st.include_schema, st.include_data, st.include_drop)
        };

        let db_name = if self.data.current_db.is_empty() {
            "database".to_string()
        } else {
            self.data.current_db.clone()
        };
        let date_tag = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let suggested = format!("{db_name}_dump_{date_tag}.sql");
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

    fn start_sql_script_import(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn modal_database_dump(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.db_dump_state.as_ref() else {
            return div().into_any_element();
        };
        let mode = st.mode;
        let busy = st.busy;
        let read_only = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
        let progress_ratio = if st.progress_total > 0 {
            (st.progress_done as f32 / st.progress_total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let tab_btn = |id: &'static str, label: &'static str, tab_mode: DbDumpMode| {
            let active = mode == tab_mode;
            div()
                .id(id)
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .bg(if active { t.accent_soft } else { t.surface_1 })
                .border_1()
                .border_color(if active { t.accent } else { t.border })
                .text_size(t.fs_sm())
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if active { t.accent } else { t.text_2 })
                .hover(|s| s.border_color(t.border_strong))
                .when(!busy, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(st) = this.db_dump_state.as_mut() {
                            st.mode = tab_mode;
                            st.error = None;
                            st.status_message = None;
                        }
                        cx.notify();
                    }))
                })
                .child(label)
        };

        let content = match mode {
            DbDumpMode::Export => {
                let query = st.table_search_input.read(cx).value();
                let filtered: Vec<(String, String)> = st
                    .tables
                    .iter()
                    .filter(|(sch, tbl)| matches_search_query(sch, tbl, &query))
                    .cloned()
                    .collect();
                let total_tables = st.tables.len();
                let selected_count = st.selected_tables.len();
                let filtered_all = filtered.clone();
                let filtered_none = filtered.clone();
                let multi_schema = st
                    .tables
                    .first()
                    .is_some_and(|first| st.tables.iter().any(|(s, _)| s != &first.0));

                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(hgi("search", 12.0, t.text_3))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            Input::new(&st.table_search_input)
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
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tf!(
                                        "已选 {selected_count} / {total_tables} 张表",
                                        "Selected {selected_count} / {total_tables}"
                                    )),
                            )
                            .child(
                                div()
                                    .id("dump-sel-all")
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            for tbl in &filtered_all {
                                                st.selected_tables.insert(tbl.clone());
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr("全选", "All")),
                            )
                            .child(
                                div()
                                    .id("dump-sel-none")
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            for tbl in &filtered_none {
                                                st.selected_tables.remove(tbl);
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr("清空", "None")),
                            ),
                    )
                    .child(
                        div()
                            .id("dump-tables-scroll")
                            .h(px(210.0))
                            .rounded(px(7.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .overflow_y_scrollbar()
                            .p(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .when(filtered.is_empty(), |d| {
                                d.child(
                                    div()
                                        .py(px(20.0))
                                        .text_center()
                                        .text_size(t.fs_sm())
                                        .text_color(t.text_3)
                                        .child(tr("没有匹配的数据表", "No matching tables")),
                                )
                            })
                            .children(filtered.into_iter().enumerate().map(|(i, tbl)| {
                                let checked = st.selected_tables.contains(&tbl);
                                let label = if multi_schema && !tbl.0.is_empty() {
                                    format!("{}.{}", tbl.0, tbl.1)
                                } else {
                                    tbl.1.clone()
                                };
                                checkbox_row(
                                    ("dump-tbl", i),
                                    label.clone(),
                                    checked,
                                    checkbox_size(t),
                                    t,
                                    cx.listener(move |this, &next_checked, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            if next_checked {
                                                st.selected_tables.insert(tbl.clone());
                                            } else {
                                                st.selected_tables.remove(&tbl);
                                            }
                                        }
                                        cx.notify();
                                    }),
                                )
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(5.0))
                                .gap(px(8.0))
                                .text_size(t.fs_sm())
                                .text_color(if checked { t.text_1 } else { t.text_2 })
                                .when(checked, |d| d.bg(t.row_selected))
                                .hover(|s| s.bg(t.surface_2))
                                .child(div().flex_1().min_w_0().truncate().child(label))
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(10.0))
                            .child(
                                checkbox_control(
                                    "dump-opt-schema",
                                    tr("包含表结构 (DDL)", "Include Schema (DDL)"),
                                    st.include_schema,
                                    t,
                                    cx.listener(|this, &checked, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            st.include_schema = checked;
                                        }
                                        cx.notify();
                                    }),
                                )
                                .text_size(t.fs_xs()),
                            )
                            .child(
                                checkbox_control(
                                    "dump-opt-data",
                                    tr("包含表数据 (INSERT)", "Include Data (INSERT)"),
                                    st.include_data,
                                    t,
                                    cx.listener(|this, &checked, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            st.include_data = checked;
                                        }
                                        cx.notify();
                                    }),
                                )
                                .text_size(t.fs_xs()),
                            )
                            .child(
                                checkbox_control(
                                    "dump-opt-drop",
                                    tr("添加 DROP TABLE IF EXISTS", "Add DROP TABLE IF EXISTS"),
                                    st.include_drop,
                                    t,
                                    cx.listener(|this, &checked, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            st.include_drop = checked;
                                        }
                                        cx.notify();
                                    }),
                                )
                                .text_size(t.fs_xs()),
                            ),
                    )
                    .into_any_element()
            }
            DbDumpMode::ImportScript => {
                let file_label = st
                    .script_path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or_else(|| tr("尚未选择 .sql 脚本文件", "No .sql file selected"));
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when(read_only, |d| {
                        d.child(
                            div()
                                .px(px(10.0))
                                .py(px(7.0))
                                .rounded(px(6.0))
                                .bg(t.amber_soft)
                                .text_color(t.amber)
                                .text_size(t.fs_sm())
                                .child(tr(
                                    "当前连接为只读模式，无法导入执行 SQL 脚本。",
                                    "This connection is read-only; SQL scripts cannot be imported.",
                                )),
                        )
                    })
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(8.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .truncate()
                                            .child(file_label.to_string()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_3)
                                            .child(if st.script_statements.is_empty() {
                                                tr(
                                                    "支持包含多条 DDL / INSERT / UPDATE 语句的标准 .sql 文件",
                                                    "Supports standard .sql files with multiple DDL / INSERT / UPDATE statements",
                                                )
                                                .to_string()
                                            } else {
                                                let count = st.script_statements.len();
                                                tf!(
                                                    "已解析出 {count} 条可执行 SQL 语句",
                                                    "Parsed {count} executable SQL statements"
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                dialog_button(
                                    "dump-pick-sql",
                                    tr("选择 .sql 文件", "Choose .sql File"),
                                    false,
                                    t,
                                )
                                    .when(busy, |b| b.opacity(0.45))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if !this
                                            .db_dump_state
                                            .as_ref()
                                            .is_some_and(|s| s.busy)
                                        {
                                            this.pick_sql_script_for_import(cx);
                                        }
                                    })),
                            ),
                    )
                    .when(!st.script_preview.is_empty(), |d| {
                        d.child(
                            div()
                                .max_h(px(150.0))
                                .overflow_y_scrollbar()
                                .p(px(10.0))
                                .rounded(px(6.0))
                                .bg(t.surface_1)
                                .border_1()
                                .border_color(t.border)
                                .text_size(t.fs_xs())
                                .text_color(t.text_2)
                                .child(st.script_preview.clone()),
                        )
                    })
                    .child(
                        div().flex().items_center().gap(px(8.0)).child(
                            checkbox_control(
                                "dump-opt-continue",
                                tr("遇错继续执行后续语句", "Continue on error"),
                                st.continue_on_error,
                                t,
                                cx.listener(|this, &checked, _, cx| {
                                    if let Some(st) = this.db_dump_state.as_mut() {
                                        st.continue_on_error = checked;
                                    }
                                    cx.notify();
                                }),
                            )
                            .text_size(t.fs_xs()),
                        ),
                    )
                    .into_any_element()
            }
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
                    .gap(px(8.0))
                    .child(tab_btn(
                        "dump-tab-export",
                        tr("导出 SQL Dump", "Export SQL Dump"),
                        DbDumpMode::Export,
                    ))
                    .child(tab_btn(
                        "dump-tab-import",
                        tr("导入执行 .sql 脚本", "Import .sql Script"),
                        DbDumpMode::ImportScript,
                    )),
            )
            .child(content)
            .when(st.busy || st.progress_done > 0, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_2)
                                .child(st.progress_label.clone()),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(4.0))
                                .rounded(px(2.0))
                                .bg(t.surface_2)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(progress_ratio))
                                        .bg(t.accent),
                                ),
                        ),
                )
            })
            .when_some(st.status_message.as_ref(), |d, msg| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(t.green_soft)
                        .border_1()
                        .border_color(with_alpha(t.green, 0.3))
                        .text_color(t.green)
                        .text_size(t.fs_sm())
                        .child(msg.clone()),
                )
            })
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

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("dump-close", tr("关闭", "Close"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.cancel_db_dump(cx);
                        this.data.active_modal = ActiveModal::None;
                        this.db_dump_state = None;
                        cx.notify();
                    },
                )),
            )
            .when(busy, |d| {
                d.child(
                    div()
                        .id("dump-stop")
                        .min_w(px(76.0))
                        .h(px(t.font_size + 23.0))
                        .px(px(16.0))
                        .rounded(px(8.0))
                        .bg(t.red)
                        .text_color(gpui::white())
                        .text_size(t.fs_lg())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.88))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_db_dump(cx);
                        }))
                        .child(tr("停止", "Stop")),
                )
            })
            .when(!busy && mode == DbDumpMode::Export, |d| {
                d.child(
                    dialog_button("dump-start-export", tr("导出为 .sql", "Export .sql"), true, t)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.start_sql_dump_export(cx);
                        })),
                )
            })
            .when(!busy && mode == DbDumpMode::ImportScript && !read_only, |d| {
                d.child(
                    dialog_button(
                        "dump-start-import",
                        tr("开始导入执行", "Run Import"),
                        true,
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.start_sql_script_import(cx);
                    })),
                )
            })
            .into_any_element();

        let cur_db = &self.data.current_db;
        self.modal_shell(
            "db-dump-modal",
            660.0,
            tf!(
                "数据库 SQL 备份与导入（{cur_db}）",
                "SQL Backup & Restore ({cur_db})"
            ),
            body,
            Some(footer),
            t,
            cx,
        )
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_dump_export_task(
    adapter: Arc<dyn DatabaseAdapter>,
    driver: DbDriver,
    db_name: &str,
    targets: Vec<(String, String)>,
    include_schema: bool,
    include_data: bool,
    include_drop: bool,
    dest: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: tokio::sync::mpsc::UnboundedSender<DumpProgressEvent>,
) -> Result<(), String> {
    let file = tokio::fs::File::create(&dest)
        .await
        .map_err(|e| tf!("无法创建导出文件：{e}", "Failed to create export file: {e}"))?;
    let mut writer = tokio::io::BufWriter::with_capacity(128 * 1024, file);

    let header = format!(
        "-- VeloDB SQL Dump\n-- Driver: {}\n-- Database: {db_name}\n-- Generated: {}\n\n",
        driver.display_name(),
        chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
    );
    writer
        .write_all(header.as_bytes())
        .await
        .map_err(|e| tf!("写入失败：{e}", "Write failed: {e}"))?;

    let mut total_rows = 0usize;
    for (idx, (sch, tbl)) in targets.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            drop(writer);
            let _ = tokio::fs::remove_file(&dest).await;
            return Ok(());
        }
        let _ = tx.send(DumpProgressEvent::ExportStep {
            done_tables: idx,
            total_rows,
            label: tbl.clone(),
        });

        // Fetch table structure at most once per table (reuse its columns across all
        // data pages instead of re-querying catalog metadata every 2000 rows).
        let structure = if include_data {
            Some(
                adapter
                    .get_table_structure(sch, tbl)
                    .await
                    .map_err(|e| {
                        tf!(
                            "读取表 {tbl} 结构失败：{e}",
                            "Failed to read structure of table {tbl}: {e}"
                        )
                    })?,
            )
        } else if include_schema {
            adapter.get_table_structure(sch, tbl).await.ok()
        } else {
            None
        };

        if include_schema || include_drop {
            let ddl = if include_schema {
                structure.as_ref().map(|s| s.ddl.clone()).unwrap_or_default()
            } else {
                String::new()
            };
            let block = format_dump_ddl(driver, sch, tbl, &ddl, include_drop);
            writer
                .write_all(block.as_bytes())
                .await
                .map_err(|e| tf!("写入 DDL 失败：{e}", "Failed to write DDL: {e}"))?;
        }

        if include_data {
            let cols = structure
                .as_ref()
                .map(|s| s.columns.clone())
                .unwrap_or_default();
            let mut offset = 0usize;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    drop(writer);
                    let _ = tokio::fs::remove_file(&dest).await;
                    return Ok(());
                }
                let page = adapter
                    .query_table_page(
                        &TableDataQuery {
                            schema: sch.clone(),
                            table: tbl.clone(),
                            limit: DUMP_PAGE_SIZE,
                            offset,
                            where_clause: None,
                            sort_col: None,
                            sort_asc: true,
                        },
                        &cols,
                    )
                    .await
                    .map_err(|e| {
                        tf!(
                            "读取表 {tbl} 数据失败：{e}",
                            "Failed to read data of table {tbl}: {e}"
                        )
                    })?;

                if page.rows.is_empty() {
                    break;
                }
                let inserts = format_dump_inserts(driver, sch, tbl, &cols, &page.rows);
                writer
                    .write_all(inserts.as_bytes())
                    .await
                    .map_err(|e| tf!("写入数据失败：{e}", "Failed to write data: {e}"))?;
                total_rows += page.rows.len();
                offset += page.rows.len();
                if !page.has_more || page.rows.len() < DUMP_PAGE_SIZE {
                    break;
                }
            }
        }

        writer
            .write_all(b"\n")
            .await
            .map_err(|e| tf!("写入失败：{e}", "Write failed: {e}"))?;
    }

    writer
        .flush()
        .await
        .map_err(|e| tf!("刷新导出文件失败：{e}", "Failed to flush export file: {e}"))?;

    let _ = tx.send(DumpProgressEvent::ExportDone {
        tables: targets.len(),
        rows: total_rows,
        dest,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_dump_ddl_and_batched_inserts() {
        let ddl = format_dump_ddl(
            DbDriver::Postgres,
            "public",
            "users",
            "CREATE TABLE public.users (id int)",
            true,
        );
        assert!(ddl.contains("DROP TABLE IF EXISTS \"public\".\"users\";"));
        assert!(ddl.contains("CREATE TABLE public.users (id int);"));

        let col = |name: &str, data_type: &str| ColumnDef {
            name: name.into(),
            data_type: data_type.into(),
            is_pk: name == "id",
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: true,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        };
        let cols = vec![col("id", "bigint"), col("name", "varchar(64)")];
        let rows = crate::adapter::RowStore::from_vecs(vec![
            vec![Some("1".to_string()), Some("Alice".to_string())],
            vec![Some("2".to_string()), None],
        ]);
        let sql = format_dump_inserts(DbDriver::Mysql, "shop", "users", &cols, &rows);
        assert!(sql.contains("INSERT INTO `shop`.`users` (`id`, `name`) VALUES"));
        assert!(sql.contains("(1, 'Alice')"));
        assert!(sql.contains("(2, NULL)"));
    }

    #[tokio::test]
    async fn sqlite_dump_export_and_script_reimport_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let src_db = dir.path().join("source.sqlite");
        let dst_db = dir.path().join("target.sqlite");
        let dump_file = dir.path().join("backup.sql");
        rusqlite::Connection::open(&src_db).unwrap();
        rusqlite::Connection::open(&dst_db).unwrap();

        let src_cfg = crate::adapter::ConnectionConfig::from_uri(&format!(
            "sqlite://{}",
            src_db.display()
        ))
        .unwrap();
        let src_adapter = crate::adapter::create_adapter(src_cfg).unwrap();
        src_adapter
            .execute_sql(
                "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, score REAL)",
                false,
            )
            .await
            .unwrap();
        src_adapter
            .execute_sql(
                "INSERT INTO users (id, name, score) VALUES (1, 'O''Brien', 98.5), (2, NULL, 75.0)",
                false,
            )
            .await
            .unwrap();

        let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
        run_dump_export_task(
            src_adapter,
            DbDriver::Sqlite,
            "main",
            vec![("main".into(), "users".into())],
            true,
            true,
            true,
            dump_file.clone(),
            Arc::new(AtomicBool::new(false)),
            tx,
        )
        .await
        .unwrap();

        let dump_text = std::fs::read_to_string(&dump_file).unwrap();
        let stmts = split_sql_statements_with_escapes(
            dump_text.trim_start_matches('\u{feff}'),
            false,
        );
        assert!(stmts.len() >= 3);

        let dst_cfg = crate::adapter::ConnectionConfig::from_uri(&format!(
            "sqlite://{}",
            dst_db.display()
        ))
        .unwrap();
        let dst_adapter = crate::adapter::create_adapter(dst_cfg).unwrap();
        for s in stmts {
            dst_adapter.execute_sql(&s.sql, false).await.unwrap();
        }
        let res = dst_adapter
            .execute_sql("SELECT id, name, score FROM users ORDER BY id", true)
            .await
            .unwrap();
        assert_eq!(res.rows.len(), 2);
        assert_eq!(res.rows.cell(0, 1), Some("O'Brien"));
        assert_eq!(res.rows.cell(1, 1), None);
    }
}
