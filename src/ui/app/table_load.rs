use super::*;

impl VeloDbApp {
    pub fn open_table_tab(
        &mut self,
        schema: &str,
        table: &str,
        where_filter: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_subview(
            schema,
            table,
            where_filter,
            TableSubview::Data,
            window,
            cx,
        );
    }

    pub fn open_table_tab_with_subview(
        &mut self,
        schema: &str,
        table: &str,
        where_filter: Option<String>,
        subview: TableSubview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_target(
            schema,
            table,
            where_filter,
            subview,
            StructTab::Columns,
            window,
            cx,
        );
    }

    pub fn open_table_ddl_tab(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_target(
            schema,
            table,
            None,
            TableSubview::Structure,
            StructTab::Ddl,
            window,
            cx,
        );
    }

    pub fn open_table_in_new_tab(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_target_inner(
            schema,
            table,
            None,
            TableSubview::Data,
            StructTab::Columns,
            true,
            window,
            cx,
        );
    }

    pub(in crate::ui) fn open_table_tab_with_target(
        &mut self,
        schema: &str,
        table: &str,
        where_filter: Option<String>,
        subview: TableSubview,
        struct_tab: StructTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_target_inner(
            schema,
            table,
            where_filter,
            subview,
            struct_tab,
            false,
            window,
            cx,
        );
    }

    pub(in crate::ui) fn open_table_tab_with_target_inner(
        &mut self,
        schema: &str,
        table: &str,
        where_filter: Option<String>,
        subview: TableSubview,
        struct_tab: StructTab,
        force_new: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_active_tab_inputs(cx);
        if !force_new {
            if let Some(existing_id) = self
                .data
                .tabs
                .iter()
                .find(|t| {
                    t.kind == TabKind::Table
                        && t.table_state
                            .as_ref()
                            .map(|ts| ts.schema == schema && ts.table == table)
                            .unwrap_or(false)
                })
                .map(|t| t.id.clone())
            {
                self.data.active_tab_id = existing_id;
                if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    if subview == TableSubview::Structure {
                        ts.struct_tab = struct_tab;
                    }
                    if let Some(w) = where_filter {
                        ts.applied_where_clause.clone_from(&w);
                        ts.where_clause = w;
                        ts.page = 0;
                        ts.vertical_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
                        ts.invalidate_page();
                    }
                }
                self.sync_inputs_for_active_tab(window, cx);
                self.select_table_subview(subview, window, cx);
                return;
            }
        }

        let tab_id = format!("tab-{schema}-{table}-{}", uuid::Uuid::new_v4().simple());
        let where_clause = where_filter.unwrap_or_default();
        let tab = TabItem {
            id: tab_id.clone(),
            title: table.to_string(),
            kind: TabKind::Table,
            table_state: Some(TableTabState {
                schema: schema.to_string(),
                table: table.to_string(),
                subview,
                struct_tab,
                columns: Arc::default(),
                rows: crate::adapter::RowStore::new(),
                structure: None,
                ddl_editor: None,
                ddl_formatted: true,
                ddl_needs_update: true,
                ddl_soft_wrap: false,
                pending_read: None,
                page_loaded: false,
                structure_error: None,
                total_estimate: 0,
                has_next_page: false,
                page_error: None,
                elapsed_ms: 0.0,
                applied_where_clause: where_clause.clone(),
                where_clause,
                filter_builder_open: false,
                filter_match_all: true,
                filter_conditions: Vec::new(),
                filter_dropdown: None,
                sort_col: None,
                sort_asc: true,
                limit: self.data.settings.default_limit.max(1),
                page: 0,
                hidden_cols: HashSet::new(),
                frozen_cols: Vec::new(),
                selected_row: 0,
                selected_col_idx: 0,
                selection_anchor: None,
                checked_rows: HashSet::new(),
                added_rows: HashSet::new(),
                cancelled_added_rows: HashSet::new(),
                deleted_rows: HashSet::new(),
                editing_cell: None,
                col_widths: std::collections::HashMap::new(),
                grid_search_open: false,
                grid_search_query: String::new(),
                grid_search_filter_rows: false,
                grid_search_match_idx: 0,
                page_jump_open: false,
                vertical_scroll: gpui::UniformListScrollHandle::new(),
                horizontal_scroll: gpui::ScrollHandle::new(),
                data_revision: 0,
                render_cache: Default::default(),
            }),
            sql_state: None,
        };
        self.data.tabs.push(tab);
        self.data.active_tab_id = tab_id;
        self.sync_inputs_for_active_tab(window, cx);
        self.query_active_table(cx);
    }

    pub(in crate::ui) fn apply_table_filter(&mut self, filter: String, cx: &mut Context<Self>) {
        self.where_autocomplete.close();
        if let Some(ts) = self.active_tab_mut().and_then(|tab| tab.table_state.as_mut()) {
            ts.where_clause.clone_from(&filter);
            ts.applied_where_clause = filter;
            ts.page = 0;
            ts.vertical_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
            self.query_active_table(cx);
        }
    }

    pub(in crate::ui) fn select_table_subview(
        &mut self,
        subview: TableSubview,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab_size = self.data.settings.tab_size;
        let show_lines = self.data.settings.show_line_numbers;
        let uses_json = self.active_driver().uses_json();
        let Some(ts) = self
            .active_tab_mut()
            .and_then(|tab| tab.table_state.as_mut())
        else {
            return;
        };
        ts.subview = subview;
        ts.sync_ddl_editor(tab_size, show_lines, uses_json, window, cx);
        if !ts.is_loading()
            && (ts.structure.is_none()
                || ts.structure_error.is_some()
                || (subview == TableSubview::Data && !ts.page_loaded))
        {
            self.query_active_table(cx);
        }
        cx.notify();
    }

    pub fn query_active_table(&mut self, cx: &mut Context<Self>) {
        self.load_table_content(self.data.active_tab_id.clone(), false, cx);
    }

    pub fn reload_active_table(&mut self, cx: &mut Context<Self>) {
        self.load_table_content(self.data.active_tab_id.clone(), true, cx);
    }

    pub(in crate::ui) fn load_table_content(
        &mut self,
        tab_id: String,
        reload_structure: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let Some(ts) = self
            .data
            .tabs
            .iter_mut()
            .find(|tab| tab.id == tab_id)
            .and_then(|tab| tab.table_state.as_mut())
        else {
            return;
        };
        ts.invalidate_page();
        // The metadata request is independent of filters, sorting, and the selected subview.
        // Its completion reads the latest tab state before deciding whether to fetch rows.
        if ts.is_loading() {
            return;
        }
        let structure = reload_structure || ts.structure.is_none() || ts.structure_error.is_some();
        let task = if structure {
            ts.structure_error = None;
            let schema = ts.schema.clone();
            let table = ts.table.clone();
            self.rt.spawn(async move {
                adapter
                    .get_table_structure(&schema, &table)
                    .await
                    .map(TableContent::Structure)
            })
        } else if ts.subview == TableSubview::Data {
            let query = TableDataQuery {
                schema: ts.schema.clone(),
                table: ts.table.clone(),
                where_clause: (!ts.applied_where_clause.trim().is_empty())
                    .then(|| ts.applied_where_clause.clone()),
                sort_col: ts.sort_col.clone(),
                sort_asc: ts.sort_asc,
                limit: ts.limit,
                offset: ts.page.saturating_mul(ts.limit),
            };
            let columns = Arc::clone(&ts.columns);
            let timeout_secs = self.data.settings.query_timeout_secs;
            let ctx_preview = match &query.where_clause {
                Some(w) => format!("BROWSE {}.{} WHERE {}", query.schema, query.table, w),
                None => format!("BROWSE {}.{}", query.schema, query.table),
            };
            crate::crash::record_sql(Some(adapter.driver()), &ctx_preview);
            self.rt.spawn(async move {
                if timeout_secs > 0 {
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(timeout_secs),
                        adapter.query_table_page(&query, &columns),
                    )
                    .await
                    {
                        Ok(res) => res.map(TableContent::Page),
                        Err(_) => {
                            let _ = adapter.cancel_active_queries().await;
                            Err(crate::adapter::AdapterError::Query(tf!(
                                "查询超时（超过 {timeout_secs} 秒，已取消）",
                                "Query timed out (exceeded {timeout_secs}s, cancelled)"
                            )))
                        }
                    }
                } else {
                    adapter
                        .query_table_page(&query, &columns)
                        .await
                        .map(TableContent::Page)
                }
            })
        } else {
            cx.notify();
            return;
        };
        let id = task.id();
        ts.pending_read = Some(Rc::new(TableRead {
            task: task.abort_handle(),
            structure,
        }));
        cx.notify();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let result = task
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r.map_err(|e| e.to_string()));
                let _ = this.update_in(cx, |app, window, cx| {
                    let Some(ts) = app
                        .data
                        .tabs
                        .iter_mut()
                        .find(|tab| tab.id == tab_id)
                        .and_then(|tab| tab.table_state.as_mut())
                    else {
                        return;
                    };
                    if ts
                        .pending_read
                        .take_if(|read| read.task.id() == id)
                        .is_none()
                    {
                        return;
                    }
                    match result {
                        Ok(TableContent::Structure(st)) => {
                            // Old rows may have a different column order after a schema refresh.
                            let old_rows_invalid = !ts.rows.is_empty()
                                && !ts
                                    .columns
                                    .iter()
                                    .map(|c| (&c.name, &c.data_type))
                                    .eq(st.columns.iter().map(|c| (&c.name, &c.data_type)));
                            if old_rows_invalid {
                                ts.rows.clear();
                                ts.data_revision = ts.data_revision.wrapping_add(1);
                                ts.checked_rows.clear();
                                ts.editing_cell = None;
                                ts.has_next_page = false;
                            }
                            ts.columns = Arc::clone(&st.columns);
                            if ts.schema == app.data.current_schema {
                                if let Ok(mut cat) = app.sql_lsp_catalog.write() {
                                    cat.update_table_columns(&ts.table, Arc::clone(&ts.columns));
                                }
                            }
                            ts.structure = Some(Arc::new(st));
                            ts.ddl_needs_update = true;
                            let show_lines = app.data.settings.show_line_numbers;
                            let uses_json = app.data.active_conn.as_ref().is_some_and(|c| c.driver.uses_json());
                            ts.sync_ddl_editor(app.data.settings.tab_size, show_lines, uses_json, window, cx);
                            let loaded_cols = Arc::clone(&ts.columns);
                            let needs_page = ts.subview == TableSubview::Data;
                            if app.data.active_tab_id == tab_id
                                && matches!(
                                    app.data.active_modal,
                                    ActiveModal::ExportImport { is_import: true }
                                )
                                && !app.data.import_state.source_headers.is_empty()
                                && app
                                    .data
                                    .import_state
                                    .mappings
                                    .iter()
                                    .all(|m| m.target_col.is_none())
                            {
                                app.data.import_state.mappings =
                                    crate::ui::export_import::auto_map_columns(
                                        &app.data.import_state.source_headers,
                                        &loaded_cols,
                                    );
                            }
                            if old_rows_invalid && app.data.active_tab_id == tab_id {
                                app.sync_inspector_for_active_cell(window, cx);
                            }
                            if needs_page {
                                app.load_table_content(tab_id, false, cx);
                            }
                        }
                        Ok(TableContent::Page(page)) => {
                            let was_on_added = ts.added_rows.contains(&ts.selected_row);
                            ts.rows = page.rows;
                            ts.data_revision = ts.data_revision.wrapping_add(1);
                            ts.has_next_page = page.has_more;
                            ts.checked_rows.clear();
                            ts.added_rows.clear();
                            ts.cancelled_added_rows.clear();
                            ts.deleted_rows.clear();
                            ts.selection_anchor = None;
                            ts.editing_cell = None;
                            app.staged_redo_stack.retain(|c| c.tab_id != tab_id);
                            ts.total_estimate = page.total_estimate;
                            ts.elapsed_ms = page.elapsed_ms;
                            ts.page_loaded = true;
                            let (preserved_inserts, had_non_insert_staged) =
                                crate::ui::data_grid::rebind_preserved_inserts(
                                    &tab_id,
                                    &ts.schema,
                                    &ts.table,
                                    &ts.columns,
                                    &mut ts.rows,
                                    &mut ts.added_rows,
                                    &mut app.data.staged_changes,
                                );
                            if was_on_added && preserved_inserts > 0 {
                                if let Some(&first_added) = ts.added_rows.iter().min() {
                                    ts.selected_row = first_added;
                                }
                            } else {
                                ts.selected_row =
                                    ts.selected_row.min(ts.rows.len().saturating_sub(1));
                            }
                            ts.selected_col_idx =
                                ts.selected_col_idx.min(ts.columns.len().saturating_sub(1));
                            if had_non_insert_staged && preserved_inserts > 0 {
                                app.show_toast(
                                    tf!(
                                        "已重新加载页面，未提交的修改/删除已清空（保留 {preserved_inserts} 行待提交新增）",
                                        "Page reloaded; uncommitted edits/deletes cleared ({preserved_inserts} staged inserts preserved)"
                                    ),
                                    cx,
                                );
                            } else if had_non_insert_staged {
                                app.show_toast(
                                    tr(
                                        "已重新加载页面，该标签页未提交的暂存修改已清空",
                                        "Page reloaded; uncommitted staged changes for this tab were cleared",
                                    ),
                                    cx,
                                );
                            }
                            if app.data.active_tab_id == tab_id {
                                app.sync_inspector_for_active_cell(window, cx);
                            }
                        }
                        Err(e) if structure => ts.structure_error = Some(e),
                        Err(e) => ts.page_error = Some(e),
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn persist_sql_drafts(&self, cx: &App) {
        let Some(conn_id) = self.data.active_conn.as_ref().map(|c| c.id.as_str()) else {
            return;
        };
        let drafts: Vec<SqlDraftTab> = self
            .data
            .tabs
            .iter()
            .filter_map(|tab| {
                let ss = tab.sql_state.as_ref()?;
                let sql = ss.editor.read(cx).text().to_string();
                let file_path = ss.file_path.as_ref().map(|p| p.display().to_string());
                if sql.trim().is_empty() && file_path.is_none() {
                    return None;
                }
                Some(SqlDraftTab {
                    title: tab.title.clone(),
                    sql,
                    file_path,
                })
            })
            .collect();
        save_sql_drafts_for(conn_id, &drafts);
        let current_db = self.data.current_db.clone();
        let saved_tables: Vec<crate::config::SavedTableTab> = self
            .data
            .tabs
            .iter()
            .filter_map(|tab| {
                let ts = tab.table_state.as_ref()?;
                Some(crate::config::SavedTableTab {
                    database: current_db.clone(),
                    schema: ts.schema.clone(),
                    table: ts.table.clone(),
                    where_clause: ts.applied_where_clause.clone(),
                    sort_col: ts.sort_col.clone(),
                    sort_asc: ts.sort_asc,
                    frozen_cols: ts.frozen_cols.clone(),
                })
            })
            .collect();
        crate::config::save_workspace_tabs_for(conn_id, &saved_tables);
    }

    pub(in crate::ui) fn restore_sql_drafts(&mut self, conn_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let saved_tables = crate::config::load_workspace_tabs_for(conn_id);
        let active_db = self.data.current_db.clone();
        let mut first_id = None;
        let mut seen_tables = std::collections::HashSet::new();
        for saved in saved_tables {
            if !saved.database.is_empty() && !active_db.is_empty() && saved.database != active_db {
                continue;
            }
            if !seen_tables.insert((saved.schema.clone(), saved.table.clone())) {
                continue;
            }
            let where_opt = (!saved.where_clause.trim().is_empty()).then_some(saved.where_clause);
            self.open_table_tab(&saved.schema, &saved.table, where_opt, window, cx);
            if let Some(tab) = self.data.tabs.iter_mut().find(|t| {
                t.table_state
                    .as_ref()
                    .is_some_and(|ts| ts.schema == saved.schema && ts.table == saved.table)
            }) {
                if first_id.is_none() {
                    first_id = Some(tab.id.clone());
                }
                if let Some(ts) = tab.table_state.as_mut() {
                    ts.sort_col = saved.sort_col;
                    ts.sort_asc = saved.sort_asc;
                    ts.frozen_cols = saved.frozen_cols;
                }
            }
        }
        let drafts = load_sql_drafts_for(conn_id);
        for draft in drafts {
            let path = draft.file_path.map(std::path::PathBuf::from);
            let id = self.add_sql_tab_inner(Some(draft.title), draft.sql, path, window, cx);
            if first_id.is_none() {
                first_id = Some(id);
            }
        }
        if let Some(id) = first_id {
            self.data.active_tab_id = id;
            self.sync_inputs_for_active_tab(window, cx);
            cx.notify();
        }
    }

    pub(in crate::ui) fn execution_log_context(&self) -> ExecutionLogContext {
        let (conn_id, conn_name, driver) = self
            .data
            .active_conn
            .as_ref()
            .map(|c| {
                (
                    Some(c.id.clone()),
                    Some(c.name.clone()),
                    Some(c.driver.display_name().to_string()),
                )
            })
            .unwrap_or((None, None, None));
        let database = (!self.data.current_db.is_empty()).then(|| self.data.current_db.clone());
        ExecutionLogContext {
            conn_id,
            conn_name,
            driver,
            database,
        }
    }

    pub(in crate::ui) fn record_execution_log(
        &mut self,
        source: ExecutionLogSource,
        sql: impl Into<Arc<str>>,
        elapsed_ms: f64,
        row_count: Option<usize>,
        affected_rows: Option<u64>,
        error_message: Option<String>,
    ) {
        let ctx = self.execution_log_context();
        let entry = ctx.build_entry(source, sql, elapsed_ms, row_count, affected_rows, error_message);
        self.data.execution_logs = append_execution_log(entry);
    }

    pub(in crate::ui) fn record_execution_log_batch(&mut self, entries: Vec<ExecutionLogEntry>) {
        if !entries.is_empty() {
            self.data.execution_logs = append_execution_logs(entries);
        }
    }

    pub fn open_execution_log_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_execution_log_with_source(ExecutionLogSourceFilter::All, window, cx);
    }

    pub fn open_sql_history_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.open_execution_log_with_source(ExecutionLogSourceFilter::SqlWorkbench, window, cx);
    }

    pub(in crate::ui) fn open_execution_log_with_source(
        &mut self,
        source_filter: ExecutionLogSourceFilter,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.execution_logs = load_execution_logs();
        self.data.exec_log_conn_filter = if self.data.is_connected {
            if let Some(conn) = &self.data.active_conn {
                ExecutionLogConnFilter::Connection {
                    id: Some(conn.id.clone()),
                    name: conn.name.clone(),
                }
            } else {
                ExecutionLogConnFilter::All
            }
        } else {
            ExecutionLogConnFilter::All
        };
        self.data.exec_log_source_filter = source_filter;
        self.data.exec_log_expanded_idx = None;
        self.data.open_dropdown = None;
        self.data.active_modal = ActiveModal::ExecutionLog;
        self.exec_log_search_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn clear_all_execution_logs(&mut self, cx: &mut Context<Self>) {
        self.data.execution_logs = clear_execution_logs();
        self.data.exec_log_source_filter = ExecutionLogSourceFilter::All;
        self.data.exec_log_expanded_idx = None;
        self.show_toast(tr("已清空全局执行日志", "Global execution logs cleared"), cx);
        cx.notify();
    }

}
