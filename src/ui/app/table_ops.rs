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
                    .map(|v| v.unwrap_or("NULL").to_string())
            }),
            Some(tab) if tab.kind == TabKind::Sql => tab.sql_state.as_ref().and_then(|ss| {
                let r = ss.selected_row?;
                let c = ss.selected_col_idx?;
                ss.active_result()
                    .and_then(|res| res.rows.get(r))
                    .and_then(|row| row.get(c))
                    .map(|v| v.unwrap_or("NULL").to_string())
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
        extend_selection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::ui::data_grid::{
            all_ordered_table_visible_cols, column_width, reveal_grid_cell, ROW_NUMBER_WIDTH,
        };
        let active_kind = self.active_tab().map(|t| t.kind);
        let mut changed = false;
        match active_kind {
            Some(TabKind::Table) => {
                if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    if ts.subview != TableSubview::Data {
                        return;
                    }
                    let displayed_rows = crate::ui::data_grid::compute_displayed_table_rows(ts);
                    let visible_cols = all_ordered_table_visible_cols(ts);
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
                        if extend_selection {
                            if ts.selection_anchor.is_none() {
                                ts.selection_anchor =
                                    Some((displayed_rows[cur_vis_r], visible_cols[cur_vis]));
                            }
                        } else if ts.selection_anchor.take().is_some() {
                            changed = true;
                        }
                        if new_r != ts.selected_row || new_c != ts.selected_col_idx {
                            let (frozen_cols, _) = crate::ui::data_grid::ordered_table_visible_cols(ts);
                            let frozen_w: f32 = frozen_cols
                                .iter()
                                .map(|&i| column_width(ts, &ts.columns[i]))
                                .sum();
                            let is_frozen = frozen_cols.contains(&new_c);
                            let left = visible_cols[..new_vis]
                                .iter()
                                .fold(ROW_NUMBER_WIDTH, |x, &i| x + column_width(ts, &ts.columns[i]));
                            crate::ui::data_grid::reveal_grid_cell_with_sticky(
                                &ts.vertical_scroll,
                                &ts.horizontal_scroll,
                                new_vis_r,
                                left,
                                column_width(ts, &ts.columns[new_c]),
                                ROW_NUMBER_WIDTH + frozen_w,
                                is_frozen,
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
                    let step_info = ss.active_result().and_then(|res| {
                        let displayed_rows = crate::ui::sql_workbench::compute_sql_result_row_order(
                            &res.rows,
                            ss.sort_col_idx,
                            ss.sort_asc,
                            &ss.result_search_query,
                        );
                        if displayed_rows.is_empty() || res.columns.is_empty() {
                            return None;
                        }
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
                        let left = (0..new_c).fold(ROW_NUMBER_WIDTH, |x, i| {
                            x + ss.column_width_for(i, res)
                        });
                        let cell_w = ss.column_width_for(new_c, res);
                        Some((cur_c, new_vis_r, new_r, new_c, left, cell_w))
                    });
                    if let Some((cur_c, new_vis_r, new_r, new_c, left, cell_w)) = step_info {
                        if extend_selection {
                            if ss.selection_anchor.is_none() {
                                ss.selection_anchor = Some((
                                    ss.selected_row.unwrap_or(new_r),
                                    cur_c,
                                ));
                            }
                        } else if ss.selection_anchor.take().is_some() {
                            changed = true;
                        }
                        if ss.selected_row != Some(new_r) || ss.selected_col_idx != Some(new_c) {
                            reveal_grid_cell(
                                &ss.vertical_scroll,
                                &ss.horizontal_scroll,
                                new_vis_r,
                                left,
                                cell_w,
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
            _ => {}
        }
        if changed {
            self.sync_inspector_for_active_cell(window, cx);
            cx.notify();
        }
    }

    pub fn copy_active_grid_selection(&mut self, cx: &mut Context<Self>) -> bool {
        use crate::ui::data_grid::{
            all_ordered_table_visible_cols, compute_displayed_table_rows, format_cell_range_as_tsv,
            sql_selection_bounds, table_selection_bounds,
        };
        let Some(tab) = self.active_tab() else {
            return false;
        };
        match tab.kind {
            TabKind::Table => {
                let Some(ts) = tab.table_state.as_ref() else {
                    return false;
                };
                if ts.subview != TableSubview::Data || ts.rows.is_empty() {
                    return false;
                }
                let displayed_rows = compute_displayed_table_rows(ts);
                let ordered_cols = all_ordered_table_visible_cols(ts);
                if let Some((r0, r1, c0, c1)) =
                    table_selection_bounds(ts, &displayed_rows, &ordered_cols)
                {
                    if r1 > r0 || c1 > c0 {
                        let rows_data: Vec<Vec<Option<&str>>> = (r0..=r1)
                            .map(|vr| {
                                let ri = displayed_rows[vr];
                                (c0..=c1)
                                    .map(|vc| ts.rows.cell(ri, ordered_cols[vc]))
                                    .collect()
                            })
                            .collect();
                        let r_cnt = r1 - r0 + 1;
                        let c_cnt = c1 - c0 + 1;
                        let tsv = format_cell_range_as_tsv(rows_data);
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(tsv));
                        self.show_toast(
                            tf!(
                                "已复制选区 ({r_cnt}×{c_cnt} TSV)",
                                "Copied selection ({r_cnt}×{c_cnt} TSV)"
                            ),
                            cx,
                        );
                        return true;
                    }
                }
                if ts.checked_rows.len() > 1 {
                    let mut rows: Vec<usize> = displayed_rows
                        .iter()
                        .copied()
                        .filter(|r| ts.checked_rows.contains(r))
                        .collect();
                    rows.dedup();
                    if !rows.is_empty() {
                        let count = rows.len();
                        let rows_data: Vec<Vec<Option<&str>>> = rows
                            .into_iter()
                            .map(|ri| {
                                ordered_cols
                                    .iter()
                                    .map(|&ci| ts.rows.cell(ri, ci))
                                    .collect()
                            })
                            .collect();
                        let tsv = format_cell_range_as_tsv(rows_data);
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(tsv));
                        self.show_toast(
                            tf!("已复制 {count} 行 (TSV)", "Copied {count} rows (TSV)"),
                            cx,
                        );
                        return true;
                    }
                }
                if ts.selected_row >= ts.rows.len() || !displayed_rows.contains(&ts.selected_row) {
                    return false;
                }
                let val = ts
                    .rows
                    .cell(ts.selected_row, ts.selected_col_idx)
                    .unwrap_or("NULL")
                    .to_string();
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(val));
                self.show_toast(tr("已复制单元格内容", "Copied cell value"), cx);
                true
            }
            TabKind::Sql => {
                let Some(ss) = tab.sql_state.as_ref() else {
                    return false;
                };
                if ss.result_tab != SqlResultTab::Result {
                    return false;
                }
                let Some(res) = ss.active_result() else {
                    return false;
                };
                if res.rows.is_empty() || res.columns.is_empty() {
                    return false;
                }
                let displayed_rows = crate::ui::sql_workbench::compute_sql_result_row_order(
                    &res.rows,
                    ss.sort_col_idx,
                    ss.sort_asc,
                    &ss.result_search_query,
                );
                if let Some((r0, r1, c0, c1)) =
                    sql_selection_bounds(ss, &displayed_rows, res.columns.len())
                {
                    if r1 > r0 || c1 > c0 {
                        let rows_data: Vec<Vec<Option<&str>>> = (r0..=r1)
                            .map(|vr| {
                                let ri = displayed_rows[vr];
                                (c0..=c1).map(|ci| res.rows.cell(ri, ci)).collect()
                            })
                            .collect();
                        let r_cnt = r1 - r0 + 1;
                        let c_cnt = c1 - c0 + 1;
                        let tsv = format_cell_range_as_tsv(rows_data);
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(tsv));
                        self.show_toast(
                            tf!(
                                "已复制选区 ({r_cnt}×{c_cnt} TSV)",
                                "Copied selection ({r_cnt}×{c_cnt} TSV)"
                            ),
                            cx,
                        );
                        return true;
                    }
                }
                let (Some(sr), Some(sc)) = (ss.selected_row, ss.selected_col_idx) else {
                    return false;
                };
                let val = res.rows.cell(sr, sc).unwrap_or("NULL").to_string();
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(val));
                self.show_toast(tr("已复制单元格内容", "Copied cell value"), cx);
                true
            }
            TabKind::Monitor | TabKind::ErDiagram => false,
        }
    }

    pub fn set_active_grid_selection_null(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::ui::data_grid::{
            all_ordered_table_visible_cols, compute_displayed_table_rows, sql_selection_bounds,
            table_selection_bounds,
        };
        if !self.is_grid_writable() || self.staged_commit_busy(cx) {
            return false;
        }
        let mut had_non_nullable = false;
        let targets: Vec<(usize, usize)> = {
            let Some(tab) = self.active_tab() else {
                return false;
            };
            match tab.kind {
                TabKind::Table => {
                    let Some(ts) = tab.table_state.as_ref() else {
                        return false;
                    };
                    if ts.subview != TableSubview::Data || ts.rows.is_empty() {
                        return false;
                    }
                    let displayed = compute_displayed_table_rows(ts);
                    if displayed.is_empty() {
                        return false;
                    }
                    let cols = all_ordered_table_visible_cols(ts);
                    let mut cells = Vec::new();
                    let mut inspect_cell = |ri: usize, ci: usize| {
                        if ts.deleted_rows.contains(&ri) || ts.cancelled_added_rows.contains(&ri) {
                            return;
                        }
                        if ts.columns.get(ci).is_some_and(|c| c.nullable) {
                            if ts.rows.cell(ri, ci).is_some() || ts.added_rows.contains(&ri) {
                                cells.push((ri, ci));
                            }
                        } else {
                            had_non_nullable = true;
                        }
                    };
                    if let Some((r0, r1, c0, c1)) = table_selection_bounds(ts, &displayed, &cols) {
                        for &ri in &displayed[r0..=r1] {
                            for &ci in &cols[c0..=c1] {
                                inspect_cell(ri, ci);
                            }
                        }
                    } else if displayed.contains(&ts.selected_row) {
                        inspect_cell(ts.selected_row, ts.selected_col_idx);
                    }
                    cells
                }
                TabKind::Sql => {
                    let Some(ss) = tab.sql_state.as_ref() else {
                        return false;
                    };
                    if ss.result_tab != SqlResultTab::Result || ss.active_result_meta().is_none() {
                        return false;
                    }
                    let Some(res) = ss.active_result() else {
                        return false;
                    };
                    let displayed = crate::ui::sql_workbench::compute_sql_result_row_order(
                        &res.rows,
                        ss.sort_col_idx,
                        ss.sort_asc,
                        &ss.result_search_query,
                    );
                    if displayed.is_empty() {
                        return false;
                    }
                    let mut cells = Vec::new();
                    let mut inspect_cell = |ri: usize, ci: usize| {
                        if !ss.is_active_col_writable(ci) {
                            return;
                        }
                        if ss.active_result_col_def(ci).is_some_and(|c| c.nullable) {
                            if res.rows.cell(ri, ci).is_some() {
                                cells.push((ri, ci));
                            }
                        } else {
                            had_non_nullable = true;
                        }
                    };
                    if let Some((r0, r1, c0, c1)) =
                        sql_selection_bounds(ss, &displayed, res.columns.len())
                    {
                        for &ri in &displayed[r0..=r1] {
                            for ci in c0..=c1 {
                                inspect_cell(ri, ci);
                            }
                        }
                    } else if let (Some(sr), Some(sc)) = (ss.selected_row, ss.selected_col_idx) {
                        if displayed.contains(&sr) {
                            inspect_cell(sr, sc);
                        }
                    }
                    cells
                }
                TabKind::Monitor | TabKind::ErDiagram => return false,
            }
        };
        if targets.is_empty() {
            if had_non_nullable {
                self.show_toast(
                    tr("该列不允许为 NULL", "Column is NOT NULL"),
                    cx,
                );
                return true;
            }
            return false;
        }
        let mut staged_count = 0usize;
        for (ri, ci) in targets {
            let before_len = self.data.staged_changes.len();
            let prev_cell = self.active_tab().and_then(|t| t.cell_value(ri, ci)).map(str::to_owned);
            self.stage_cell_update(ri, ci, None, cx);
            let after_cell = self.active_tab().and_then(|t| t.cell_value(ri, ci)).map(str::to_owned);
            if self.data.staged_changes.len() != before_len || prev_cell != after_cell {
                staged_count += 1;
            }
        }
        if staged_count == 0 {
            return true;
        }
        self.sync_inspector_for_active_cell(window, cx);
        if staged_count == 1 {
            self.show_toast(tr("已设为 NULL（已暂存）", "Set to NULL (staged)"), cx);
        } else {
            self.show_toast(
                tf!("已将 {staged_count} 个单元格设为 NULL（已暂存）", "Set {staged_count} cells to NULL (staged)"),
                cx,
            );
        }
        true
    }

    pub fn toggle_freeze_column(&mut self, col_name: String, cx: &mut Context<Self>) {
        let mut toast_msg = None;
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            if let Some(pos) = ts.frozen_cols.iter().position(|c| c == &col_name) {
                ts.frozen_cols.remove(pos);
                toast_msg = Some(tf!("已取消固定列 {col_name}", "Unfroze column {col_name}"));
            } else {
                ts.hidden_cols.remove(&col_name);
                ts.frozen_cols.push(col_name.clone());
                toast_msg = Some(tf!("已固定列 {col_name} 到左侧", "Pinned column {col_name} to left"));
            }
            ts.data_revision = ts.data_revision.wrapping_add(1);
        }
        if let Some(msg) = toast_msg {
            self.show_toast(msg, cx);
            cx.notify();
        }
    }

    pub fn jump_to_table_column(&mut self, col_name: &str, window: &mut Window, cx: &mut Context<Self>) {
        use crate::ui::data_grid::{
            all_ordered_table_visible_cols, column_width, compute_displayed_table_rows,
            ordered_table_visible_cols, reveal_grid_cell_with_sticky, ROW_NUMBER_WIDTH,
        };
        let mut jumped = false;
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            if let Some(ci) = ts.columns.iter().position(|c| c.name == col_name) {
                ts.hidden_cols.remove(col_name);
                ts.subview = TableSubview::Data;
                let displayed = compute_displayed_table_rows(ts);
                let vis_row = displayed
                    .iter()
                    .position(|&r| r == ts.selected_row)
                    .unwrap_or(0);
                let (frozen_cols, _) = ordered_table_visible_cols(ts);
                let frozen_w: f32 = frozen_cols
                    .iter()
                    .map(|&i| column_width(ts, &ts.columns[i]))
                    .sum();
                let is_frozen = frozen_cols.contains(&ci);
                let ordered = all_ordered_table_visible_cols(ts);
                if let Some(vis_idx) = ordered.iter().position(|&i| i == ci) {
                    let left = ordered[..vis_idx]
                        .iter()
                        .fold(ROW_NUMBER_WIDTH, |x, &i| x + column_width(ts, &ts.columns[i]));
                    reveal_grid_cell_with_sticky(
                        &ts.vertical_scroll,
                        &ts.horizontal_scroll,
                        vis_row,
                        left,
                        column_width(ts, &ts.columns[ci]),
                        ROW_NUMBER_WIDTH + frozen_w,
                        is_frozen,
                    );
                }
                ts.selected_col_idx = ci;
                ts.selection_anchor = None;
                jumped = true;
            }
        }
        if jumped {
            self.data.active_modal = ActiveModal::None;
            self.sync_inspector_for_active_cell(window, cx);
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub fn trigger_fk_peek(
        &mut self,
        schema: String,
        table: String,
        fk_col: String,
        fk_val: String,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_FK_PEEK_ID: AtomicU64 = AtomicU64::new(1);

        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let driver = self.active_driver();
        let (eff_schema, eff_table) = match table.split_once('.') {
            Some((s, t)) if !s.trim().is_empty() && !t.trim().is_empty() => {
                (s.trim().to_string(), t.trim().to_string())
            }
            _ => (schema.trim().to_string(), table.trim().to_string()),
        };
        let qualified = if eff_schema.is_empty() || driver.is_file_based() {
            driver.quote_ident(&eff_table)
        } else {
            format!(
                "{}.{}",
                driver.quote_ident(&eff_schema),
                driver.quote_ident(&eff_table)
            )
        };
        let where_expr = format!(
            "{} = {}",
            driver.quote_ident(&fk_col),
            driver.sql_literal(&Some(fk_val.clone()))
        );
        let peek_sql = match driver {
            DbDriver::Sqlserver => format!("SELECT TOP 1 * FROM {qualified} WHERE {where_expr}"),
            _ => format!("SELECT * FROM {qualified} WHERE {where_expr} LIMIT 1"),
        };
        let request_id = NEXT_FK_PEEK_ID.fetch_add(1, Ordering::Relaxed);
        self.data.fk_peek = Some(crate::ui::state::FkPeekState {
            request_id,
            x,
            y,
            schema: eff_schema,
            table: eff_table,
            fk_col: fk_col.clone(),
            fk_val: fk_val.clone(),
            loading: true,
            error: None,
            fields: Vec::new(),
        });
        cx.notify();

        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    match tokio::time::timeout(
                        std::time::Duration::from_secs(5),
                        adapter.execute_sql(&peek_sql, true),
                    )
                    .await
                    {
                        Ok(r) => r,
                        Err(_) => {
                            let _ = adapter.cancel_active_queries().await;
                            Err(crate::adapter::AdapterError::Query(
                                tr("外键预览查询超时（5 秒）", "FK peek query timed out (5s)")
                                    .into(),
                            ))
                        }
                    }
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let Some(peek) = app.data.fk_peek.as_mut() else {
                    return;
                };
                if peek.request_id != request_id {
                    return;
                }
                peek.loading = false;
                match res {
                    Ok(Ok(qr)) => {
                        if let Some(row) = qr.rows.get(0) {
                            peek.fields = qr
                                .columns
                                .iter()
                                .enumerate()
                                .map(|(i, col)| (col.clone(), row.cell(i).map(str::to_owned)))
                                .collect();
                        } else {
                            peek.error = Some(
                                tr("未找到匹配的外键记录", "No matching foreign key record found")
                                    .to_string(),
                            );
                        }
                    }
                    Ok(Err(e)) => {
                        peek.error = Some(e.to_string());
                    }
                    Err(e) => {
                        peek.error = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

}
