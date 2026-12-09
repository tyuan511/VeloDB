use super::*;

impl VeloDbApp {
    pub fn open_create_database_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，无法新建数据库", "Connection is read-only; cannot create database"),
                cx,
            );
            return;
        }
        let driver = self.active_driver();
        if !driver.supports_ddl() || !driver.can_switch_database() {
            self.show_toast(
                tr("当前数据库不支持新建库", "Creating databases is not supported for this driver"),
                cx,
            );
            return;
        }
        self.data.db_dropdown_open = false;
        self.create_db_input
            .update(cx, |s, cx| s.set_value(String::new(), window, cx));
        self.data.active_modal = ActiveModal::CreateDatabase;
        self.create_db_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn confirm_create_database(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let db_name = self.create_db_input.read(cx).value().trim().to_string();
        if db_name.is_empty() {
            self.show_toast(tr("请输入数据库名称", "Please enter a database name"), cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，已阻止新建数据库", "Blocked in read-only mode"),
                cx,
            );
            return;
        }
        let driver = self.active_driver();
        let sql = format!("CREATE DATABASE {};", driver.quote_ident(&db_name));
        self.data.active_modal = ActiveModal::None;
        self.focus_handle.focus(window, cx);
        cx.notify();

        let log_ctx = self.execution_log_context();
        let sql_log = sql.clone();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.execute_sql(&sql, false).await })
                .await;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(qres)) => {
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql_log,
                            elapsed_ms,
                            None,
                            Some(qres.affected_rows),
                            None,
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        if !app.data.databases.iter().any(|d| d == &db_name) {
                            app.data.databases.push(db_name.clone());
                        }
                        app.switch_database(db_name.clone(), cx);
                        app.show_toast(
                            tf!("已创建并切换到数据库 {db_name}", "Created and switched to database {db_name}"),
                            cx,
                        );
                    }
                    Ok(Err(e)) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(
                            tf!("新建数据库失败: {msg}", "Failed to create database: {msg}"),
                            cx,
                        );
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(
                            tf!("新建数据库失败: {msg}", "Failed to create database: {msg}"),
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_rename_table_modal(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，无法重命名表", "Connection is read-only; cannot rename table"),
                cx,
            );
            return;
        }
        self.rename_table_input
            .update(cx, |s, cx| s.set_value(table.to_string(), window, cx));
        self.data.active_modal = ActiveModal::RenameTable {
            schema: schema.to_string(),
            table: table.to_string(),
        };
        self.rename_table_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn confirm_rename_table(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ActiveModal::RenameTable { schema, table } = self.data.active_modal.clone() else {
            return;
        };
        let new_name = self.rename_table_input.read(cx).value().trim().to_string();
        if new_name.is_empty() {
            self.show_toast(tr("请输入新的表名", "Please enter a new table name"), cx);
            return;
        }
        if new_name == table {
            self.data.active_modal = ActiveModal::None;
            cx.notify();
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let read_only = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
        if read_only {
            self.show_toast(
                tr("当前连接为只读模式，已阻止重命名操作", "Rename blocked in read-only mode"),
                cx,
            );
            return;
        }
        let sql = build_rename_table_sql(self.active_driver(), &schema, &table, &new_name);
        self.data.active_modal = ActiveModal::None;
        self.focus_handle.focus(window, cx);
        cx.notify();

        let log_ctx = self.execution_log_context();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let sql_run = sql.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.execute_sql(&sql_run, false).await })
                .await;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(qres)) => {
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql,
                            elapsed_ms,
                            None,
                            Some(qres.affected_rows),
                            None,
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        let old_key = app.favorite_key(&schema, &table);
                        if app.data.favorites.remove(&old_key) {
                            let new_key = app.favorite_key(&schema, &new_name);
                            app.data.favorites.insert(new_key);
                            save_favorites(&app.data.favorites);
                        }
                        for tab in &mut app.data.tabs {
                            if let Some(ts) = tab.table_state.as_mut() {
                                if ts.schema == schema && ts.table == table {
                                    ts.table = new_name.clone();
                                    tab.title = new_name.clone();
                                }
                            }
                        }
                        let cur_schema = app.data.current_schema.clone();
                        app.refresh_schema(cur_schema, cx);
                        app.show_toast(
                            tf!("已将表 {table} 重命名为 {new_name}", "Renamed table {table} to {new_name}"),
                            cx,
                        );
                    }
                    Ok(Err(e)) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("重命名失败: {msg}", "Rename failed: {msg}"), cx);
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::DatabaseAdmin,
                            sql,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("重命名失败: {msg}", "Rename failed: {msg}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_table_danger_modal(
        &mut self,
        action: TableDangerAction,
        schema: &str,
        table: &str,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr(
                    "当前连接为只读模式，无法执行写/DDL 操作",
                    "Connection is read-only; write/DDL operations are disabled",
                ),
                cx,
            );
            return;
        }
        self.data.active_modal = ActiveModal::ConfirmTableAction {
            action,
            schema: schema.to_string(),
            table: table.to_string(),
        };
        cx.notify();
    }

    pub fn execute_table_danger_action(
        &mut self,
        action: TableDangerAction,
        schema: String,
        table: String,
        cx: &mut Context<Self>,
    ) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读模式，已阻止该操作", "Operation blocked in read-only mode"),
                cx,
            );
            return;
        }
        let sql = build_danger_table_sql(self.active_driver(), action, &schema, &table);
        self.data.active_modal = ActiveModal::None;
        cx.notify();

        let log_ctx = self.execution_log_context();
        let sql_log = sql.clone();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { adapter.execute_sql(&sql, false).await })
                    .await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    match res {
                        Ok(Ok(qres)) => {
                            let entry = log_ctx.build_entry(
                                ExecutionLogSource::DatabaseAdmin,
                                sql_log,
                                elapsed_ms,
                                None,
                                Some(qres.affected_rows),
                                None,
                            );
                            app.data.execution_logs = append_execution_log(entry);
                            match action {
                                TableDangerAction::Truncate => {
                                    let is_active_table = app
                                        .active_tab()
                                        .and_then(|t| t.table_state.as_ref())
                                        .is_some_and(|ts| ts.schema == schema && ts.table == table);
                                    if is_active_table {
                                        app.query_active_table(cx);
                                    }
                                    app.show_toast(tf!("已清空表 {table}", "Truncated table {table}"), cx);
                                }
                                TableDangerAction::Drop => {
                                    let key = app.favorite_key(&schema, &table);
                                    if app.data.favorites.remove(&key) {
                                        save_favorites(&app.data.favorites);
                                    }
                                    let tab_ids: Vec<String> = app
                                        .data
                                        .tabs
                                        .iter()
                                        .filter(|t| {
                                            t.table_state.as_ref().is_some_and(|ts| {
                                                ts.schema == schema && ts.table == table
                                            })
                                        })
                                        .map(|t| t.id.clone())
                                        .collect();
                                    for tid in tab_ids {
                                        app.close_tab_inner(&tid, false, window, cx);
                                    }
                                    app.purge_closed_table_tabs(&schema, &table);
                                    let cur_schema = app.data.current_schema.clone();
                                    app.refresh_schema(cur_schema, cx);
                                    app.show_toast(tf!("已删除表 {table}", "Dropped table {table}"), cx);
                                }
                            }
                        }
                        Ok(Err(e)) => {
                            let msg = e.to_string();
                            let entry = log_ctx.build_entry(
                                ExecutionLogSource::DatabaseAdmin,
                                sql_log,
                                elapsed_ms,
                                None,
                                None,
                                Some(msg.clone()),
                            );
                            app.data.execution_logs = append_execution_log(entry);
                            app.show_toast(tf!("执行失败: {msg}", "Execution failed: {msg}"), cx);
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            let entry = log_ctx.build_entry(
                                ExecutionLogSource::DatabaseAdmin,
                                sql_log,
                                elapsed_ms,
                                None,
                                None,
                                Some(msg.clone()),
                            );
                            app.data.execution_logs = append_execution_log(entry);
                            app.show_toast(tf!("执行失败: {msg}", "Execution failed: {msg}"), cx);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub(in crate::ui) fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.data.sidebar_open = !self.data.sidebar_open;
        cx.notify();
    }

    pub(in crate::ui) fn close_inspector(&mut self) {
        self.data.drawer_open = false;
        self.inspector_editor_input = None;
        self.inspector_cache = crate::ui::inspector::InspectorCache::default();
        self.inspector_tree.reset(false);
    }

    pub(in crate::ui) fn toggle_inspector(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.drawer_open {
            self.close_inspector();
        } else {
            self.data.drawer_open = true;
            self.sync_inspector_for_active_cell(window, cx);
        }
        cx.notify();
    }

    pub fn focus_sidebar_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.sidebar_open = true;
        self.sidebar_filter_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn open_first_filtered_object(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((schema, name)) = self.first_matching_openable_object() {
            self.open_table_tab(&schema, &name, None, window, cx);
            self.focus_handle.focus(window, cx);
        }
    }

    pub fn copy_active_cell(&mut self, cx: &mut Context<Self>) {
        let val = match self.active_tab() {
            Some(tab) if tab.kind == TabKind::Table => tab.table_state.as_ref().and_then(|ts| {
                ts.rows
                    .get(ts.selected_row)
                    .and_then(|r| r.get(ts.selected_col_idx))
                    .map(|v| v.as_deref().unwrap_or("NULL").to_string())
            }),
            Some(tab) if tab.kind == TabKind::Sql => tab.sql_state.as_ref().and_then(|ss| {
                let r = ss.selected_row?;
                let c = ss.selected_col_idx?;
                ss.active_result()
                    .and_then(|res| res.rows.get(r))
                    .and_then(|row| row.get(c))
                    .map(|v| v.as_deref().unwrap_or("NULL").to_string())
            }),
            _ => None,
        };
        if let Some(v) = val {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(v));
            self.show_toast(tr("已复制单元格值", "Copied cell value"), cx);
        }
    }

    pub fn move_grid_selection(
        &mut self,
        dr: isize,
        dc: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::ui::data_grid::{column_width, reveal_grid_cell, ROW_NUMBER_WIDTH};
        let active_kind = self.active_tab().map(|t| t.kind);
        let mut changed = false;
        match active_kind {
            Some(TabKind::Table) => {
                if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    if ts.subview != TableSubview::Data {
                        return;
                    }
                    let displayed_rows = crate::ui::data_grid::compute_displayed_table_rows(ts);
                    let visible_cols: Vec<usize> = ts
                        .columns
                        .iter()
                        .enumerate()
                        .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
                        .map(|(i, _)| i)
                        .collect();
                    if !displayed_rows.is_empty() && !visible_cols.is_empty() {
                        let cur_vis_r = displayed_rows
                            .iter()
                            .position(|&ri| ri == ts.selected_row)
                            .unwrap_or(0);
                        let new_vis_r = (cur_vis_r as isize + dr)
                            .clamp(0, (displayed_rows.len() - 1) as isize)
                            as usize;
                        let new_r = displayed_rows[new_vis_r];
                        let cur_vis = visible_cols
                            .iter()
                            .position(|&ci| ci == ts.selected_col_idx)
                            .unwrap_or(0);
                        let new_vis = (cur_vis as isize + dc)
                            .clamp(0, (visible_cols.len() - 1) as isize)
                            as usize;
                        let new_c = visible_cols[new_vis];
                        if new_r != ts.selected_row || new_c != ts.selected_col_idx {
                            let left = visible_cols[..new_vis]
                                .iter()
                                .fold(ROW_NUMBER_WIDTH, |x, &i| x + column_width(ts, &ts.columns[i]));
                            reveal_grid_cell(
                                &ts.vertical_scroll,
                                &ts.horizontal_scroll,
                                new_vis_r,
                                left,
                                column_width(ts, &ts.columns[new_c]),
                            );
                            ts.selected_row = new_r;
                            ts.selected_col_idx = new_c;
                            ts.editing_cell = None;
                            changed = true;
                        }
                    }
                }
            }
            Some(TabKind::Sql) => {
                if let Some(ss) = self.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
                    if ss.result_tab != SqlResultTab::Result {
                        return;
                    }
                    if let Some(res) = ss.active_result() {
                        let displayed_rows = crate::ui::sql_workbench::compute_sql_result_row_order(
                            &res.rows,
                            ss.sort_col_idx,
                            ss.sort_asc,
                            &ss.result_search_query,
                        );
                        if !displayed_rows.is_empty() && !res.columns.is_empty() {
                            let cur_vis_r = ss
                                .selected_row
                                .and_then(|sel| displayed_rows.iter().position(|&ri| ri == sel))
                                .unwrap_or(0);
                            let cur_c = ss.selected_col_idx.unwrap_or(0);
                            let new_vis_r = (cur_vis_r as isize + dr)
                                .clamp(0, (displayed_rows.len() - 1) as isize)
                                as usize;
                            let new_r = displayed_rows[new_vis_r];
                            let new_c = (cur_c as isize + dc)
                                .clamp(0, (res.columns.len() - 1) as isize)
                                as usize;
                            if ss.selected_row != Some(new_r) || ss.selected_col_idx != Some(new_c) {
                                let left = (0..new_c).fold(ROW_NUMBER_WIDTH, |x, i| {
                                    x + ss.column_width_for(i, res)
                                });
                                reveal_grid_cell(
                                    &ss.vertical_scroll,
                                    &ss.horizontal_scroll,
                                    new_vis_r,
                                    left,
                                    ss.column_width_for(new_c, res),
                                );
                                ss.selected_row = Some(new_r);
                                ss.selected_col_idx = Some(new_c);
                                ss.editing_cell = None;
                                ss.refresh_col_summary();
                                changed = true;
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        if changed {
            self.sync_inspector_for_active_cell(window, cx);
            cx.notify();
        }
    }

}
