use crate::adapter::{create_adapter_async, DatabaseAdapter, TableDataQuery};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::{checkbox_control, checkbox_only};
use crate::ui::icons::hgi;
use crate::ui::kit::alert_banner;
use crate::ui::modals::dialog_button;
use crate::ui::state::ActiveModal;
use crate::ui::syntax_highlighter::highlight_sql_styled_text;
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    div, prelude::*, px, AnyElement, Context, InteractiveElement, ParentElement, Styled, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::ActiveTheme as _;
use std::sync::Arc;
use velodb_sql::data_diff::{
    build_matched_table_entry, build_unmatched_table_entries, compute_data_diff_with_truncation,
    generate_data_sync_script, generate_data_sync_statements, generate_database_sync_script,
    generate_database_sync_statements, match_database_tables, sort_database_diff_entries,
    DataDiffReport, DataDiffRowStatus, DatabaseDataDiffEntry, DatabaseDataDiffStatus,
};
use velodb_sql::schema_diff::extract_tables;

pub struct DataDiffModalState {
    pub source_conn_id: String,
    pub target_conn_id: String,
    pub source_table_input: gpui::Entity<InputState>,
    pub target_table_input: gpui::Entity<InputState>,
    pub max_rows: usize,
    pub full_db_mode: bool,
    pub db_tables: Vec<DatabaseDataDiffEntry>,
    pub selected_db_table: Option<usize>,
    pub show_unchanged_tables: bool,
    pub busy: bool,
    pub applying: bool,
    pub error: Option<String>,
    pub status: Option<String>,
    pub report: Option<DataDiffReport>,
    pub selected_diff_idx: Option<usize>,
    pub target_adapter: Option<Arc<dyn DatabaseAdapter>>,
    pub target_schema: String,
    pub target_table: String,
    pub req_id: u64,
}

fn split_schema_table(raw: &str, default_schema: &str) -> (String, String) {
    let trimmed = raw.trim();
    if let Some((s, t)) = trimmed.split_once('.') {
        (s.trim().to_string(), t.trim().to_string())
    } else {
        (default_schema.to_string(), trimmed.to_string())
    }
}

async fn compare_single_table_pair(
    src_adapter: &Arc<dyn DatabaseAdapter>,
    src_schema: &str,
    src_table: &str,
    dst_adapter: &Arc<dyn DatabaseAdapter>,
    dst_schema: &str,
    dst_table: &str,
    max_rows: usize,
) -> Result<DataDiffReport, String> {
    let (src_struct, dst_struct) = tokio::try_join!(
        src_adapter.get_table_structure(src_schema, src_table),
        dst_adapter.get_table_structure(dst_schema, dst_table)
    )
    .map_err(|e| e.to_string())?;

    let pk_cols: Vec<String> = src_struct
        .columns
        .iter()
        .filter(|c| c.is_pk)
        .map(|c| c.name.clone())
        .collect();

    let src_q = TableDataQuery {
        schema: src_schema.to_string(),
        table: src_table.to_string(),
        where_clause: None,
        sort_col: pk_cols.first().cloned(),
        sort_asc: true,
        limit: max_rows,
        offset: 0,
    };
    let dst_q = TableDataQuery {
        schema: dst_schema.to_string(),
        table: dst_table.to_string(),
        where_clause: None,
        sort_col: pk_cols.first().cloned(),
        sort_asc: true,
        limit: max_rows,
        offset: 0,
    };
    let (src_page, dst_page) = tokio::try_join!(
        src_adapter.query_table_page(&src_q, &src_struct.columns),
        dst_adapter.query_table_page(&dst_q, &dst_struct.columns)
    )
    .map_err(|e| e.to_string())?;

    let src_col_names: Vec<String> = src_struct.columns.iter().map(|c| c.name.clone()).collect();
    let dst_col_names: Vec<String> = dst_struct.columns.iter().map(|c| c.name.clone()).collect();
    let truncated = src_page.has_more || dst_page.has_more;
    compute_data_diff_with_truncation(
        &src_col_names,
        &src_page.rows,
        &dst_col_names,
        &dst_page.rows,
        &pk_cols,
        truncated,
    )
}

impl VeloDbApp {
    pub fn open_data_diff_modal(
        &mut self,
        initial_table: Option<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active_conn) = self.data.active_conn.clone() else {
            self.show_toast(tr("请先连接数据库", "Connect to a database first"), cx);
            return;
        };
        let default_tbl = initial_table
            .or_else(|| {
                self.active_tab()
                    .and_then(|t| t.table_state.as_ref())
                    .map(|ts| (ts.schema.clone(), ts.table.clone()))
            })
            .map(|(s, t)| if s.is_empty() { t } else { format!("{s}.{t}") })
            .unwrap_or_default();

        let target_conn_id = self
            .data
            .connections
            .iter()
            .find(|c| c.id != active_conn.id && !c.driver.uses_json())
            .map(|c| c.id.clone())
            .unwrap_or_else(|| active_conn.id.clone());

        let src_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr(
                    "源表 (如 public.orders)",
                    "Source table (e.g. public.orders)",
                ))
                .default_value(default_tbl.clone())
        });
        let dst_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr(
                    "目标表 (如 public.orders)",
                    "Target table (e.g. public.orders)",
                ))
                .default_value(default_tbl)
        });
        cx.subscribe(&src_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                if let Some(st) = this.data_diff_state.as_mut() {
                    st.report = None;
                    st.target_adapter = None;
                    st.selected_diff_idx = None;
                    st.status = None;
                }
                cx.notify();
            }
        })
        .detach();
        cx.subscribe(&dst_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                if let Some(st) = this.data_diff_state.as_mut() {
                    st.report = None;
                    st.target_adapter = None;
                    st.selected_diff_idx = None;
                    st.status = None;
                }
                cx.notify();
            }
        })
        .detach();

        self.data_diff_state = Some(DataDiffModalState {
            source_conn_id: active_conn.id,
            target_conn_id,
            source_table_input: src_input,
            target_table_input: dst_input,
            max_rows: 100_000,
            full_db_mode: false,
            db_tables: Vec::new(),
            selected_db_table: None,
            show_unchanged_tables: false,
            busy: false,
            applying: false,
            error: None,
            status: None,
            report: None,
            selected_diff_idx: None,
            target_adapter: None,
            target_schema: self.data.current_schema.clone(),
            target_table: String::new(),
            req_id: 0,
        });
        self.data.active_modal = ActiveModal::DataDiff;
        cx.notify();
    }

    pub fn run_data_diff_compare(&mut self, cx: &mut Context<Self>) {
        if self
            .data_diff_state
            .as_ref()
            .is_some_and(|st| st.full_db_mode)
        {
            self.run_full_database_data_diff(cx);
            return;
        }

        let Some(st) = self.data_diff_state.as_mut() else {
            return;
        };
        if st.busy || st.applying {
            return;
        }
        let src_raw = st.source_table_input.read(cx).value().to_string();
        let dst_raw = st.target_table_input.read(cx).value().to_string();
        if src_raw.trim().is_empty() || dst_raw.trim().is_empty() {
            st.error = Some(
                tr(
                    "请输入源表与目标表名",
                    "Enter both source and target table names",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        let src_conn_id = st.source_conn_id.clone();
        let dst_conn_id = st.target_conn_id.clone();
        let max_rows = st.max_rows;

        let active_adapter = self.data.adapter.clone();
        let active_conn_id = self.data.active_conn.as_ref().map(|c| c.id.clone());
        let src_cfg = self
            .data
            .connections
            .iter()
            .find(|c| c.id == src_conn_id)
            .cloned();
        let dst_cfg = self
            .data
            .connections
            .iter()
            .find(|c| c.id == dst_conn_id)
            .cloned();

        let default_schema_for_cfg =
            |cfg: Option<&crate::adapter::ConnectionConfig>, fallback: &str| -> String {
                let Some(c) = cfg else {
                    return fallback.to_string();
                };
                if c.driver.is_postgres() {
                    "public".to_string()
                } else if c.driver == crate::adapter::DbDriver::Sqlserver {
                    "dbo".to_string()
                } else if c.driver == crate::adapter::DbDriver::Sqlite {
                    "main".to_string()
                } else if !c.database.is_empty() {
                    c.database.clone()
                } else {
                    fallback.to_string()
                }
            };
        let src_default_schema = if active_conn_id.as_deref() == Some(src_conn_id.as_str()) {
            self.data.current_schema.clone()
        } else {
            default_schema_for_cfg(src_cfg.as_ref(), &self.data.current_schema)
        };
        let dst_default_schema = if active_conn_id.as_deref() == Some(dst_conn_id.as_str()) {
            self.data.current_schema.clone()
        } else {
            default_schema_for_cfg(dst_cfg.as_ref(), &self.data.current_schema)
        };
        let (src_schema, src_table) = split_schema_table(&src_raw, &src_default_schema);
        let (dst_schema, dst_table) = split_schema_table(&dst_raw, &dst_default_schema);

        st.req_id = st.req_id.wrapping_add(1);
        let req_id = st.req_id;
        st.busy = true;
        st.error = None;
        st.status = None;
        st.report = None;
        st.selected_diff_idx = None;
        st.target_schema = dst_schema.clone();
        st.target_table = dst_table.clone();
        cx.notify();

        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let src_adapter: Arc<dyn DatabaseAdapter> =
                        if active_conn_id.as_deref() == Some(src_conn_id.as_str()) {
                            active_adapter
                                .clone()
                                .ok_or_else(|| "No active connection".to_string())?
                        } else {
                            let cfg =
                                src_cfg.ok_or_else(|| "Source connection not found".to_string())?;
                            create_adapter_async(cfg).await.map_err(|e| e.to_string())?
                        };
                    let dst_adapter: Arc<dyn DatabaseAdapter> =
                        if active_conn_id.as_deref() == Some(dst_conn_id.as_str()) {
                            active_adapter.ok_or_else(|| "No active connection".to_string())?
                        } else {
                            let cfg =
                                dst_cfg.ok_or_else(|| "Target connection not found".to_string())?;
                            create_adapter_async(cfg).await.map_err(|e| e.to_string())?
                        };

                    let report = compare_single_table_pair(
                        &src_adapter,
                        &src_schema,
                        &src_table,
                        &dst_adapter,
                        &dst_schema,
                        &dst_table,
                        max_rows,
                    )
                    .await?;
                    Ok::<(DataDiffReport, Arc<dyn DatabaseAdapter>), String>((report, dst_adapter))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let Some(st) = app.data_diff_state.as_mut() else {
                    return;
                };
                if st.req_id != req_id {
                    return;
                }
                st.busy = false;
                match res {
                    Ok(Ok((report, dst_adapter))) => {
                        st.selected_diff_idx = (!report.rows.is_empty()).then_some(0);
                        st.target_adapter = Some(dst_adapter);
                        st.report = Some(report);
                    }
                    Ok(Err(e)) => st.error = Some(e),
                    Err(e) => st.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn run_full_database_data_diff(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.data_diff_state.as_mut() else {
            return;
        };
        if st.busy || st.applying {
            return;
        }
        let src_conn_id = st.source_conn_id.clone();
        let dst_conn_id = st.target_conn_id.clone();
        let max_rows = st.max_rows;

        if src_conn_id == dst_conn_id {
            st.error = Some(
                tr(
                    "整库数据对比需要选择两个不同的连接（请点击“切换连接”）",
                    "Full database data diff requires two different connections (click Switch)",
                )
                .into(),
            );
            cx.notify();
            return;
        }

        let active_adapter = self.data.adapter.clone();
        let active_conn_id = self.data.active_conn.as_ref().map(|c| c.id.clone());
        let active_tables = extract_tables(&self.data.schema_objects);
        let src_cfg = self
            .data
            .connections
            .iter()
            .find(|c| c.id == src_conn_id)
            .cloned();
        let dst_cfg = self
            .data
            .connections
            .iter()
            .find(|c| c.id == dst_conn_id)
            .cloned();

        st.req_id = st.req_id.wrapping_add(1);
        let req_id = st.req_id;
        st.busy = true;
        st.error = None;
        st.status = None;
        st.db_tables.clear();
        st.selected_db_table = None;
        st.selected_diff_idx = None;
        cx.notify();

        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let src_is_active = active_conn_id.as_deref() == Some(src_conn_id.as_str());
                    let dst_is_active = active_conn_id.as_deref() == Some(dst_conn_id.as_str());

                    let src_adapter: Arc<dyn DatabaseAdapter> = if src_is_active {
                        active_adapter
                            .clone()
                            .ok_or_else(|| "No active connection".to_string())?
                    } else {
                        let cfg =
                            src_cfg.ok_or_else(|| "Source connection not found".to_string())?;
                        create_adapter_async(cfg).await.map_err(|e| e.to_string())?
                    };
                    let dst_adapter: Arc<dyn DatabaseAdapter> = if dst_is_active {
                        active_adapter.ok_or_else(|| "No active connection".to_string())?
                    } else {
                        let cfg =
                            dst_cfg.ok_or_else(|| "Target connection not found".to_string())?;
                        create_adapter_async(cfg).await.map_err(|e| e.to_string())?
                    };

                    let list_tables_for = |adapter: Arc<dyn DatabaseAdapter>,
                                           cached: Option<Vec<(String, String)>>| async move {
                        if let Some(t) = cached.filter(|v| !v.is_empty()) {
                            return Ok::<Vec<(String, String)>, String>(t);
                        }
                        let schema = if adapter.driver().is_mysql_family() {
                            adapter.config().database.clone()
                        } else {
                            String::new()
                        };
                        let objs = adapter
                            .list_schema_objects(&schema)
                            .await
                            .map_err(|e| e.to_string())?;
                        Ok(extract_tables(&objs.groups))
                    };

                    let (src_tables, dst_tables) = tokio::try_join!(
                        list_tables_for(
                            Arc::clone(&src_adapter),
                            src_is_active.then(|| active_tables.clone()),
                        ),
                        list_tables_for(
                            Arc::clone(&dst_adapter),
                            dst_is_active.then_some(active_tables),
                        ),
                    )?;

                    let src_capped: Vec<_> = src_tables.into_iter().take(100).collect();
                    let dst_capped: Vec<_> = dst_tables.into_iter().take(100).collect();
                    let plan = match_database_tables(&src_capped, &dst_capped);

                    let sem = Arc::new(tokio::sync::Semaphore::new(4));
                    let mut js = tokio::task::JoinSet::new();
                    for pair in plan.matched.iter().cloned() {
                        let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                            break;
                        };
                        let sa = Arc::clone(&src_adapter);
                        let da = Arc::clone(&dst_adapter);
                        js.spawn(async move {
                            let _p = permit;
                            let outcome = compare_single_table_pair(
                                &sa,
                                &pair.source_schema,
                                &pair.source_table,
                                &da,
                                &pair.target_schema,
                                &pair.target_table,
                                max_rows,
                            )
                            .await;
                            build_matched_table_entry(pair, outcome)
                        });
                    }

                    let mut entries = Vec::with_capacity(
                        plan.matched.len() + plan.source_only.len() + plan.target_only.len(),
                    );
                    while let Some(joined) = js.join_next().await {
                        if let Ok(entry) = joined {
                            entries.push(entry);
                        }
                    }
                    entries.extend(build_unmatched_table_entries(&plan));
                    sort_database_diff_entries(&mut entries);
                    Ok::<(Vec<DatabaseDataDiffEntry>, Arc<dyn DatabaseAdapter>), String>((
                        entries,
                        dst_adapter,
                    ))
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let Some(st) = app.data_diff_state.as_mut() else {
                    return;
                };
                if st.req_id != req_id {
                    return;
                }
                st.busy = false;
                match res {
                    Ok(Ok((entries, dst_adapter))) => {
                        let first_sel = entries
                            .iter()
                            .position(|e| e.status == DatabaseDataDiffStatus::Diff)
                            .or_else(|| (!entries.is_empty()).then_some(0));
                        st.selected_diff_idx = first_sel
                            .and_then(|i| entries.get(i))
                            .and_then(|e| e.report.as_ref())
                            .and_then(|r| (!r.rows.is_empty()).then_some(0));
                        st.db_tables = entries;
                        st.selected_db_table = first_sel;
                        st.target_adapter = Some(dst_adapter);
                    }
                    Ok(Err(e)) => st.error = Some(e),
                    Err(e) => st.error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn apply_data_diff_sync(&mut self, cx: &mut Context<Self>) {
        let Some(st) = self.data_diff_state.as_mut() else {
            return;
        };
        if st.busy || st.applying {
            return;
        }
        let Some(adapter) = st.target_adapter.clone() else {
            return;
        };
        if adapter.config().id != st.target_conn_id {
            st.error = Some(
                tr(
                    "目标连接已变更，请先重新执行比对后再同步",
                    "Target connection changed; re-run compare before syncing",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        if adapter.config().read_only {
            st.error = Some(
                tr(
                    "目标连接处于只读模式，无法执行同步",
                    "Target connection is read-only",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        let driver = adapter.driver();
        if !driver.supports_grid_edit() {
            st.error = Some(
                tr(
                    "目标数据库不支持事务化行级 DML 同步，请复制 SQL 手动审核执行",
                    "Target driver does not support transactional row-level DML sync; copy SQL instead",
                )
                .into(),
            );
            cx.notify();
            return;
        }

        let (stmts, full_script) = if st.full_db_mode {
            (
                generate_database_sync_statements(driver, &st.db_tables),
                generate_database_sync_script(driver, &st.db_tables),
            )
        } else {
            let Some(report) = st.report.as_ref() else {
                return;
            };
            (
                generate_data_sync_statements(driver, &st.target_schema, &st.target_table, report),
                generate_data_sync_script(driver, &st.target_schema, &st.target_table, report),
            )
        };
        if stmts.is_empty() {
            st.error = Some(
                tr(
                    "没有勾选任何需要同步的差异行",
                    "No diff rows selected to sync",
                )
                .into(),
            );
            cx.notify();
            return;
        }

        let total = stmts.len();
        st.applying = true;
        st.error = None;
        st.status = None;
        cx.notify();

        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    if driver.supports_manual_tx() {
                        let sess = adapter
                            .open_sql_session()
                            .await
                            .map_err(|e| e.to_string())?;
                        sess.begin_tx().await.map_err(|e| e.to_string())?;
                        for stmt in &stmts {
                            if let Err(e) = sess.execute_sql(stmt, false).await {
                                let _ = sess.rollback_tx().await;
                                return Err(tf!(
                                    "同步失败并已整批回滚: {e}",
                                    "Sync failed and rolled back: {e}"
                                ));
                            }
                        }
                        sess.commit_tx().await.map_err(|e| e.to_string())?;
                    } else {
                        adapter
                            .execute_sql(&full_script, false)
                            .await
                            .map_err(|e| e.to_string())?;
                    }
                    Ok::<usize, String>(total)
                })
                .await;

            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                if let Some(st) = app.data_diff_state.as_mut() {
                    st.applying = false;
                    match res {
                        Ok(Ok(n)) => {
                            st.status = Some(tf!(
                                "✓ 已原子同步 {n} 条差异记录（如需再次同步请重新比对）",
                                "✓ Atomically synchronized {n} row changes (re-compare to refresh)"
                            ));
                            st.report = None;
                            st.db_tables.clear();
                            st.selected_db_table = None;
                            st.selected_diff_idx = None;
                        }
                        Ok(Err(e)) => st.error = Some(e),
                        Err(e) => st.error = Some(e.to_string()),
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(in crate::ui) fn modal_data_diff(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.data_diff_state.as_ref() else {
            return div().into_any_element();
        };
        let full_db_mode = st.full_db_mode;
        let sql_conns: Vec<_> = self
            .data
            .connections
            .iter()
            .filter(|c| !c.driver.uses_json())
            .collect();
        let src_name = sql_conns
            .iter()
            .find(|c| c.id == st.source_conn_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| tr("当前连接", "Current").into());
        let dst_name = sql_conns
            .iter()
            .find(|c| c.id == st.target_conn_id)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| tr("目标连接", "Target").into());

        let drv = st
            .target_adapter
            .as_ref()
            .map(|a| a.driver())
            .unwrap_or_else(|| self.active_driver());

        let active_report: Option<&DataDiffReport> = if full_db_mode {
            st.selected_db_table
                .and_then(|i| st.db_tables.get(i))
                .and_then(|e| e.report.as_ref())
        } else {
            st.report.as_ref()
        };
        let active_skip_reason: Option<String> = if full_db_mode {
            st.selected_db_table
                .and_then(|i| st.db_tables.get(i))
                .and_then(|e| e.skip_reason.clone())
        } else {
            None
        };

        // Cap per-frame SQL preview highlighting to 80 statements so large diffs never stall the UI.
        let sync_sql_preview = if full_db_mode {
            (!st.db_tables.is_empty()).then(|| {
                let all_stmts = generate_database_sync_statements(drv, &st.db_tables);
                if all_stmts.is_empty() {
                    "-- No selected row differences to synchronize.".to_string()
                } else if all_stmts.len() <= 80 {
                    generate_database_sync_script(drv, &st.db_tables)
                } else {
                    let mut lines: Vec<String> = all_stmts.iter().take(80).cloned().collect();
                    lines.push(format!(
                        "-- ... {} more statements omitted from preview (Copy/Sync uses all {})",
                        all_stmts.len() - 80,
                        all_stmts.len()
                    ));
                    lines.join("\n")
                }
            })
        } else {
            st.report.as_ref().map(|r| {
                let all_stmts =
                    generate_data_sync_statements(drv, &st.target_schema, &st.target_table, r);
                if all_stmts.is_empty() {
                    "-- No selected row differences to synchronize.".to_string()
                } else if all_stmts.len() <= 80 {
                    generate_data_sync_script(drv, &st.target_schema, &st.target_table, r)
                } else {
                    let mut lines: Vec<String> = all_stmts.iter().take(80).cloned().collect();
                    lines.push(format!(
                        "-- ... {} more statements omitted from preview (Copy/Sync uses all {})",
                        all_stmts.len() - 80,
                        all_stmts.len()
                    ));
                    lines.join("\n")
                }
            })
        };

        let has_results = if full_db_mode {
            !st.db_tables.is_empty()
        } else {
            st.report.is_some()
        };

        let checked_table_count = st
            .db_tables
            .iter()
            .filter(|e| e.checked && e.status == DatabaseDataDiffStatus::Diff)
            .count();

        let selected_count: usize = if full_db_mode {
            st.db_tables
                .iter()
                .filter(|e| e.checked && e.status == DatabaseDataDiffStatus::Diff)
                .filter_map(|e| e.report.as_ref())
                .map(|r| {
                    r.rows
                        .iter()
                        .filter(|row| {
                            row.selected
                                && !(r.truncated && row.status == DataDiffRowStatus::Removed)
                        })
                        .count()
                })
                .sum()
        } else {
            st.report
                .as_ref()
                .map(|r| {
                    r.rows
                        .iter()
                        .filter(|row| {
                            row.selected
                                && !(r.truncated && row.status == DataDiffRowStatus::Removed)
                        })
                        .count()
                })
                .unwrap_or(0)
        };

        let db_diff_cnt = st
            .db_tables
            .iter()
            .filter(|e| e.status == DatabaseDataDiffStatus::Diff)
            .count();
        let db_same_cnt = st
            .db_tables
            .iter()
            .filter(|e| e.status == DatabaseDataDiffStatus::Same)
            .count();
        let db_skip_cnt = st
            .db_tables
            .iter()
            .filter(|e| e.status == DatabaseDataDiffStatus::Skipped)
            .count();

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            // Mode switch bar
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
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
                                    .id("dd-mode-single")
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_xs())
                                    .cursor_pointer()
                                    .bg(if !full_db_mode {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if !full_db_mode { t.text_1 } else { t.text_3 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(st) = this.data_diff_state.as_mut() {
                                            if st.busy || st.applying || !st.full_db_mode {
                                                return;
                                            }
                                            st.full_db_mode = false;
                                            st.selected_diff_idx = st
                                                .report
                                                .as_ref()
                                                .and_then(|r| (!r.rows.is_empty()).then_some(0));
                                            st.error = None;
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr("单表对比", "Single Table")),
                            )
                            .child(
                                div()
                                    .id("dd-mode-full-db")
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_xs())
                                    .cursor_pointer()
                                    .bg(if full_db_mode {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if full_db_mode { t.text_1 } else { t.text_3 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(st) = this.data_diff_state.as_mut() {
                                            if st.busy || st.applying || st.full_db_mode {
                                                return;
                                            }
                                            st.full_db_mode = true;
                                            st.selected_diff_idx = st
                                                .selected_db_table
                                                .and_then(|i| st.db_tables.get(i))
                                                .and_then(|e| e.report.as_ref())
                                                .and_then(|r| (!r.rows.is_empty()).then_some(0));
                                            st.error = None;
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr("整库对比 (All Tables)", "Full Database")),
                            ),
                    )
                    .when(full_db_mode && !st.db_tables.is_empty(), |d| {
                        let toggle = if st.show_unchanged_tables {
                            tr("隐藏", "Hide")
                        } else {
                            tr("展开", "Show")
                        };
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .text_size(t.fs_xs())
                                .child(
                                    div()
                                        .text_color(t.amber)
                                        .child(tf!("~ 有差异 {db_diff_cnt}", "~ Diff {db_diff_cnt}")),
                                )
                                .child(
                                    div()
                                        .text_color(t.text_3)
                                        .child(tf!("! 跳过 {db_skip_cnt}", "! Skipped {db_skip_cnt}")),
                                )
                                .child(
                                    div()
                                        .id("dd-toggle-unchanged")
                                        .text_color(t.text_3)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(t.text_1))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(st) = this.data_diff_state.as_mut() {
                                                st.show_unchanged_tables =
                                                    !st.show_unchanged_tables;
                                            }
                                            cx.notify();
                                        }))
                                        .child(tf!(
                                            "= 一致 {db_same_cnt} ({toggle})",
                                            "= Same {db_same_cnt} ({toggle})"
                                        )),
                                ),
                        )
                    }),
            )
            // Source/target connection & table inputs
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tf!("源连接：{src_name}", "Source: {src_name}"))
                                    .child(
                                        div()
                                            .id("dd-cycle-src")
                                            .text_color(t.accent)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let ids: Vec<String> = this
                                                    .data
                                                    .connections
                                                    .iter()
                                                    .filter(|c| !c.driver.uses_json())
                                                    .map(|c| c.id.clone())
                                                    .collect();
                                                if let Some(st) = this.data_diff_state.as_mut() {
                                                    if st.busy || st.applying {
                                                        return;
                                                    }
                                                    if !ids.is_empty() {
                                                        let pos = ids
                                                            .iter()
                                                            .position(|id| id == &st.source_conn_id)
                                                            .unwrap_or(0);
                                                        st.source_conn_id =
                                                            ids[(pos + 1) % ids.len()].clone();
                                                        st.report = None;
                                                        st.db_tables.clear();
                                                        st.selected_db_table = None;
                                                        st.target_adapter = None;
                                                        st.selected_diff_idx = None;
                                                        st.status = None;
                                                        st.error = None;
                                                    }
                                                }
                                                cx.notify();
                                            }))
                                            .child(tr("切换连接", "Switch")),
                                    ),
                            )
                            .when(!full_db_mode, |col| {
                                col.child(
                                    div()
                                        .h(t.control_h())
                                        .px(px(8.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_1)
                                        .border_1()
                                        .border_color(t.border)
                                        .flex()
                                        .items_center()
                                        .child(
                                            Input::new(&st.source_table_input)
                                                .appearance(false)
                                                .px_0()
                                                .py_0()
                                                .h(px(24.0))
                                                .text_size(t.fs_sm()),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .pt(px(if full_db_mode { 0.0 } else { 14.0 }))
                            .text_color(t.text_3)
                            .child("→"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tf!("目标连接：{dst_name}", "Target: {dst_name}"))
                                    .child(
                                        div()
                                            .id("dd-cycle-dst")
                                            .text_color(t.accent)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                let ids: Vec<String> = this
                                                    .data
                                                    .connections
                                                    .iter()
                                                    .filter(|c| !c.driver.uses_json())
                                                    .map(|c| c.id.clone())
                                                    .collect();
                                                if let Some(st) = this.data_diff_state.as_mut() {
                                                    if st.busy || st.applying {
                                                        return;
                                                    }
                                                    if !ids.is_empty() {
                                                        let pos = ids
                                                            .iter()
                                                            .position(|id| id == &st.target_conn_id)
                                                            .unwrap_or(0);
                                                        st.target_conn_id =
                                                            ids[(pos + 1) % ids.len()].clone();
                                                        st.report = None;
                                                        st.db_tables.clear();
                                                        st.selected_db_table = None;
                                                        st.target_adapter = None;
                                                        st.selected_diff_idx = None;
                                                        st.status = None;
                                                        st.error = None;
                                                    }
                                                }
                                                cx.notify();
                                            }))
                                            .child(tr("切换连接", "Switch")),
                                    ),
                            )
                            .when(!full_db_mode, |col| {
                                col.child(
                                    div()
                                        .h(t.control_h())
                                        .px(px(8.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_1)
                                        .border_1()
                                        .border_color(t.border)
                                        .flex()
                                        .items_center()
                                        .child(
                                            Input::new(&st.target_table_input)
                                                .appearance(false)
                                                .px_0()
                                                .py_0()
                                                .h(px(24.0))
                                                .text_size(t.fs_sm()),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .pt(px(if full_db_mode { 0.0 } else { 16.0 }))
                            .child(
                                dialog_button(
                                    "dd-run-compare",
                                    if st.busy {
                                        tr("比对中…", "Comparing…")
                                    } else {
                                        tr("开始比对", "Compare")
                                    },
                                    true,
                                    t,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.run_data_diff_compare(cx);
                                })),
                            ),
                    ),
            )
            .when_some(st.error.as_ref(), |d, err| {
                d.child(alert_banner(true, err.clone(), t))
            })
            .when_some(st.status.as_ref(), |d, msg| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(t.green_soft)
                        .border_1()
                        .border_color(with_alpha(t.green, 0.35))
                        .text_size(t.fs_sm())
                        .text_color(t.green)
                        .child(msg.clone()),
                )
            })
            .when(has_results, |d| {
                let is_truncated = active_report.is_some_and(|r| r.truncated);
                let total_diff_rows = active_report.map(|r| r.rows.len()).unwrap_or(0);
                let detail_row = active_report
                    .zip(st.selected_diff_idx)
                    .and_then(|(r, i)| r.rows.get(i));

                d.when(is_truncated, |w| {
                    w.child(alert_banner(
                        false,
                        tr(
                            "当前表超过单次 100,000 行采样上限，为防止误删窗口外的目标库正常数据，已自动禁用 DELETE 语句。",
                            "Table exceeds the 100,000-row sample limit; DELETE statements are disabled automatically to protect rows outside the sample window.",
                        ),
                        t,
                    ))
                })
                .when(total_diff_rows > 500, |w| {
                    w.child(alert_banner(
                        false,
                        tf!(
                            "共检测到 {total_diff_rows} 条差异行，列表仅渲染前 500 条（勾选同步将作用于全部选中行）",
                            "Showing first 500 of {total_diff_rows} diff rows (Sync applies to all selected rows)"
                        ),
                        t,
                    ))
                })
                .when_some(active_report, |w, report| {
                    let added = report.added_count;
                    let changed = report.changed_count;
                    let removed = report.removed_count;
                    let same = report.identical_count;
                    let ms = report.elapsed_ms;
                    w.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .text_size(t.fs_xs())
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_color(t.green)
                                            .child(tf!("+ 新增 {added}", "+ Added {added}")),
                                    )
                                    .child(
                                        div()
                                            .text_color(t.amber)
                                            .child(tf!("~ 变更 {changed}", "~ Changed {changed}")),
                                    )
                                    .child(
                                        div()
                                            .text_color(t.red)
                                            .child(tf!("- 删除 {removed}", "- Removed {removed}")),
                                    )
                                    .child(div().text_color(t.text_3).child(tf!(
                                        "相同 {same} · {ms:.1} ms",
                                        "Identical {same} · {ms:.1} ms"
                                    ))),
                            )
                            .child(
                                div().flex().items_center().gap(px(6.0)).child(
                                    div()
                                        .id("dd-select-all")
                                        .text_color(t.accent)
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(st) = this.data_diff_state.as_mut() {
                                                if st.busy || st.applying {
                                                    return;
                                                }
                                                let target_rep = if st.full_db_mode {
                                                    st.selected_db_table
                                                        .and_then(|i| st.db_tables.get_mut(i))
                                                        .and_then(|e| e.report.as_mut())
                                                } else {
                                                    st.report.as_mut()
                                                };
                                                if let Some(r) = target_rep {
                                                    let all = r
                                                        .rows
                                                        .iter()
                                                        .filter(|row| {
                                                            !(r.truncated
                                                                && row.status
                                                                    == DataDiffRowStatus::Removed)
                                                        })
                                                        .all(|row| row.selected);
                                                    for row in &mut r.rows {
                                                        if r.truncated
                                                            && row.status
                                                                == DataDiffRowStatus::Removed
                                                        {
                                                            row.selected = false;
                                                        } else {
                                                            row.selected = !all;
                                                        }
                                                    }
                                                }
                                            }
                                            cx.notify();
                                        }))
                                        .child(tr("全选/反选", "Toggle All")),
                                ),
                            ),
                    )
                })
                .child(
                    div()
                        .h(px(290.0))
                        .flex()
                        .gap(px(10.0))
                        // Optional left table list in full-db mode
                        .when(full_db_mode, |row_area| {
                            let show_same = st.show_unchanged_tables;
                            let sel_tbl = st.selected_db_table;
                            row_area.child(
                                div()
                                    .w(px(210.0))
                                    .flex_shrink_0()
                                    .h_full()
                                    .rounded(px(6.0))
                                    .border_1()
                                    .border_color(t.border)
                                    .bg(t.surface_1)
                                    .p(px(6.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .px(px(4.0))
                                            .text_size(t.fs_xs())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text_3)
                                            .child(tf!(
                                                "表清单（已选 {checked_table_count} 张）",
                                                "Tables ({checked_table_count} selected)"
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id("dd-db-tables-list")
                                            .flex_1()
                                            .min_h_0()
                                            .overflow_y_scrollbar()
                                            .flex()
                                            .flex_col()
                                            .gap(px(3.0))
                                            .children(st.db_tables.iter().enumerate().filter_map(
                                                |(idx, entry)| {
                                                    if !show_same
                                                        && entry.status
                                                            == DatabaseDataDiffStatus::Same
                                                    {
                                                        return None;
                                                    }
                                                    let is_sel = sel_tbl == Some(idx);
                                                    let (sym, col) = match entry.status {
                                                        DatabaseDataDiffStatus::Diff => {
                                                            ("~", t.amber)
                                                        }
                                                        DatabaseDataDiffStatus::Same => {
                                                            ("=", t.green)
                                                        }
                                                        DatabaseDataDiffStatus::Skipped => {
                                                            ("!", t.text_3)
                                                        }
                                                    };
                                                    let can_check =
                                                        entry.status == DatabaseDataDiffStatus::Diff;
                                                    let diff_badge =
                                                        entry.report.as_ref().and_then(|r| {
                                                            let n = r.rows.len();
                                                            (n > 0).then(|| format!("{n}"))
                                                        });
                                                    Some(
                                                        div()
                                                            .id(("dd-db-tbl", idx))
                                                            .px(px(6.0))
                                                            .py(px(4.0))
                                                            .rounded(px(5.0))
                                                            .bg(if is_sel {
                                                                t.accent_soft
                                                            } else {
                                                                gpui::transparent_black()
                                                            })
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .cursor_pointer()
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    if let Some(st) = this
                                                                        .data_diff_state
                                                                        .as_mut()
                                                                    {
                                                                        st.selected_db_table =
                                                                            Some(idx);
                                                                        st.selected_diff_idx = st
                                                                            .db_tables
                                                                            .get(idx)
                                                                            .and_then(|e| {
                                                                                e.report.as_ref()
                                                                            })
                                                                            .and_then(|r| {
                                                                                (!r.rows.is_empty())
                                                                                    .then_some(0)
                                                                            });
                                                                    }
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .when(can_check, |r| {
                                                                r.child(checkbox_only(
                                                                    ("dd-db-chk", idx),
                                                                    entry.display_name.clone(),
                                                                    entry.checked,
                                                                    t,
                                                                    cx.listener(
                                                                        move |this,
                                                                              &checked,
                                                                              _,
                                                                              cx| {
                                                                            if let Some(st) = this
                                                                                .data_diff_state
                                                                                .as_mut()
                                                                            {
                                                                                if st.busy
                                                                                    || st.applying
                                                                                {
                                                                                    return;
                                                                                }
                                                                                if let Some(ent) =
                                                                                    st.db_tables
                                                                                        .get_mut(
                                                                                            idx,
                                                                                        )
                                                                                {
                                                                                    ent.checked =
                                                                                        checked;
                                                                                }
                                                                            }
                                                                            cx.notify();
                                                                        },
                                                                    ),
                                                                ))
                                                            })
                                                            .child(
                                                                div()
                                                                    .text_size(t.fs_xs())
                                                                    .font_weight(
                                                                        gpui::FontWeight::BOLD,
                                                                    )
                                                                    .text_color(col)
                                                                    .child(sym),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .text_size(t.fs_xs())
                                                                    .text_color(t.text_1)
                                                                    .child(
                                                                        entry.display_name.clone(),
                                                                    ),
                                                            )
                                                            .when_some(diff_badge, |r, b| {
                                                                r.child(
                                                                    div()
                                                                        .flex_shrink_0()
                                                                        .px(px(4.0))
                                                                        .rounded(px(3.0))
                                                                        .bg(t.amber_soft)
                                                                        .text_size(t.fs_xs())
                                                                        .text_color(t.amber)
                                                                        .child(b),
                                                                )
                                                            }),
                                                    )
                                                },
                                            )),
                                    ),
                            )
                        })
                        // Row list
                        .child(
                            div()
                                .id("dd-rows-list")
                                .w(px(if full_db_mode { 260.0 } else { 280.0 }))
                                .flex_shrink_0()
                                .h_full()
                                .overflow_y_scrollbar()
                                .rounded(px(6.0))
                                .border_1()
                                .border_color(t.border)
                                .bg(t.surface_1)
                                .p(px(6.0))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .when_some(active_skip_reason, |l, reason| {
                                    l.child(
                                        div()
                                            .py(px(20.0))
                                            .px(px(8.0))
                                            .text_size(t.fs_xs())
                                            .text_color(t.amber)
                                            .child(reason),
                                    )
                                })
                                .when(
                                    active_report.is_some_and(|r| r.rows.is_empty()),
                                    |l| {
                                        l.child(
                                            div()
                                                .py(px(24.0))
                                                .text_center()
                                                .text_size(t.fs_sm())
                                                .text_color(t.green)
                                                .child(tr(
                                                    "两表数据完全一致",
                                                    "Tables have identical data",
                                                )),
                                        )
                                    },
                                )
                                .children(
                                    active_report
                                        .map(|report| {
                                            report.rows.iter().enumerate().take(500).map(
                                                |(i, row)| {
                                                    let (badge, color, bg) = match row.status {
                                                        DataDiffRowStatus::Added => {
                                                            ("INS", t.green, t.green_soft)
                                                        }
                                                        DataDiffRowStatus::Changed => {
                                                            ("UPD", t.amber, t.amber_soft)
                                                        }
                                                        DataDiffRowStatus::Removed => {
                                                            ("DEL", t.red, t.red_soft)
                                                        }
                                                    };
                                                    let active = st.selected_diff_idx == Some(i);
                                                    div()
                                                        .id(("dd-row-item", i))
                                                        .px(px(6.0))
                                                        .py(px(5.0))
                                                        .rounded(px(5.0))
                                                        .bg(if active {
                                                            t.accent_soft
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .cursor_pointer()
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                if let Some(st) =
                                                                    this.data_diff_state.as_mut()
                                                                {
                                                                    st.selected_diff_idx = Some(i);
                                                                }
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(checkbox_control(
                                                            ("dd-row-chk", i),
                                                            row.pk_display.clone(),
                                                            row.selected,
                                                            t,
                                                            cx.listener(
                                                                move |this, &checked, _, cx| {
                                                                    if let Some(st) = this
                                                                        .data_diff_state
                                                                        .as_mut()
                                                                    {
                                                                        if st.busy || st.applying {
                                                                            return;
                                                                        }
                                                                        let target_rep =
                                                                            if st.full_db_mode {
                                                                                st.selected_db_table
                                                                                    .and_then(|ti| {
                                                                                        st.db_tables
                                                                                            .get_mut(
                                                                                                ti,
                                                                                            )
                                                                                    })
                                                                                    .and_then(|e| {
                                                                                        e.report
                                                                                            .as_mut(
                                                                                            )
                                                                                    })
                                                                            } else {
                                                                                st.report.as_mut()
                                                                            };
                                                                        if let Some(r) = target_rep
                                                                        {
                                                                            if let Some(item) =
                                                                                r.rows.get_mut(i)
                                                                            {
                                                                                if r.truncated
                                                                                    && item.status
                                                                                        == DataDiffRowStatus::Removed
                                                                                {
                                                                                    item.selected =
                                                                                        false;
                                                                                } else {
                                                                                    item.selected =
                                                                                        checked;
                                                                                }
                                                                            }
                                                                        }
                                                                    }
                                                                    cx.notify();
                                                                },
                                                            ),
                                                        ))
                                                        .child(
                                                            div()
                                                                .px(px(4.0))
                                                                .py(px(1.0))
                                                                .rounded(px(3.0))
                                                                .bg(bg)
                                                                .text_size(t.fs_xs())
                                                                .text_color(color)
                                                                .child(badge),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(t.fs_xs())
                                                                .text_color(t.text_1)
                                                                .child(row.pk_display.clone()),
                                                        )
                                                },
                                            )
                                        })
                                        .into_iter()
                                        .flatten(),
                                ),
                        )
                        // Right pane: field diffs + SQL preview
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .when_some(detail_row, |p, row| {
                                    p.child(
                                        div()
                                            .id("dd-field-diffs")
                                            .h(px(120.0))
                                            .overflow_y_scrollbar()
                                            .rounded(px(6.0))
                                            .border_1()
                                            .border_color(t.border)
                                            .bg(t.surface_1)
                                            .p(px(8.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .children(row.field_diffs.iter().map(|fd| {
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .text_size(t.fs_xs())
                                                    .child(
                                                        div()
                                                            .w(px(100.0))
                                                            .truncate()
                                                            .text_color(t.text_2)
                                                            .child(fd.column.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .px(px(4.0))
                                                            .rounded(px(3.0))
                                                            .bg(t.red_soft)
                                                            .text_color(t.red)
                                                            .truncate()
                                                            .max_w(px(150.0))
                                                            .child(
                                                                fd.target_val
                                                                    .clone()
                                                                    .unwrap_or_else(|| {
                                                                        "NULL".into()
                                                                    }),
                                                            ),
                                                    )
                                                    .child(div().text_color(t.text_3).child("→"))
                                                    .child(
                                                        div()
                                                            .px(px(4.0))
                                                            .rounded(px(3.0))
                                                            .bg(t.green_soft)
                                                            .text_color(t.green)
                                                            .truncate()
                                                            .max_w(px(150.0))
                                                            .child(
                                                                fd.source_val
                                                                    .clone()
                                                                    .unwrap_or_else(|| {
                                                                        "NULL".into()
                                                                    }),
                                                            ),
                                                    )
                                            })),
                                    )
                                })
                                .when_some(sync_sql_preview, |p, script| {
                                    p.child(
                                        div()
                                            .id("dd-sync-sql")
                                            .flex_1()
                                            .min_h_0()
                                            .overflow_y_scrollbar()
                                            .rounded(px(6.0))
                                            .border_1()
                                            .border_color(t.border)
                                            .bg(t.surface_1)
                                            .p(px(8.0))
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_1)
                                            .child(highlight_sql_styled_text(
                                                script,
                                                cx.theme().highlight_theme.as_ref(),
                                            )),
                                    )
                                }),
                        ),
                )
            })
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when(has_results, |d| {
                        d.child(
                            dialog_button(
                                "dd-copy-sql",
                                tr("复制同步 SQL", "Copy Sync SQL"),
                                false,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                let script = this.data_diff_state.as_ref().and_then(|st| {
                                    let drv = st
                                        .target_adapter
                                        .as_ref()
                                        .map(|a| a.driver())
                                        .unwrap_or_else(|| this.active_driver());
                                    if st.full_db_mode {
                                        (!st.db_tables.is_empty()).then(|| {
                                            generate_database_sync_script(drv, &st.db_tables)
                                        })
                                    } else {
                                        let r = st.report.as_ref()?;
                                        Some(generate_data_sync_script(
                                            drv,
                                            &st.target_schema,
                                            &st.target_table,
                                            r,
                                        ))
                                    }
                                });
                                if let Some(script) = script {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(script));
                                    this.show_toast(tr("已复制同步 SQL", "Sync SQL copied"), cx);
                                }
                            })),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        dialog_button("dd-close", tr("关闭", "Close"), false, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.data.active_modal = ActiveModal::None;
                                this.data_diff_state = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .when(selected_count > 0, |d| {
                        let label = if st.applying {
                            tr("同步中…", "Syncing…").to_string()
                        } else if full_db_mode {
                            tf!(
                                "同步选中 ({checked_table_count} 表 · {selected_count} 行)",
                                "Sync Selected ({checked_table_count} tables · {selected_count} rows)"
                            )
                        } else {
                            tf!(
                                "同步选中 ({selected_count} 行)",
                                "Sync Selected ({selected_count})"
                            )
                        };
                        d.child(
                            div()
                                .id("dd-apply-sync")
                                .h(px(28.0))
                                .px(px(12.0))
                                .rounded(px(6.0))
                                .bg(t.accent)
                                .text_color(gpui::white())
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.apply_data_diff_sync(cx);
                                }))
                                .child(hgi("play", 12.0, gpui::white()))
                                .child(label),
                        )
                    }),
            )
            .into_any_element();

        self.modal_shell(
            "data-diff-modal",
            if full_db_mode { 980.0 } else { 780.0 },
            tr("数据比对与行级同步 (Data Diff)", "Data Diff & Row Sync").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }
}
