use super::*;

impl VeloDbApp {
    /// Staging is frozen while a commit is in flight: a second click must not re-send the same
    /// batch (duplicate inserts on tables without a unique key), and a discard must not hide rows
    /// that are already being written.
    pub(in crate::ui) fn staged_commit_busy(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.staged_commit_in_flight {
            return false;
        }
        self.show_toast(
            tr(
                "正在提交暂存修改，请稍候",
                "Committing staged changes — please wait",
            ),
            cx,
        );
        true
    }

    pub fn duplicate_table_row(&mut self, row_idx: usize, cx: &mut Context<Self>) {
        if self.staged_commit_busy(cx) {
            return;
        }
        if !self.is_grid_writable() {
            self.show_toast(tr("当前连接为只读，无法克隆行", "Connection is read-only; cannot duplicate row"), cx);
            return;
        }
        let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) else {
            return;
        };
        let Some(src_row) = ts.rows.get(row_idx).map(|r| r.to_owned_vec()) else {
            return;
        };
        let (new_row, insert_values) = crate::ui::data_grid::build_duplicated_row(&ts.columns, &src_row);
        let new_idx = ts.rows.len();
        let schema = ts.schema.clone();
        let table = ts.table.clone();
        let pk_col = ts
            .columns
            .iter()
            .find(|c| c.is_pk)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "id".into());
        let target_col = crate::ui::data_grid::pick_initial_insert_col(
            &ts.columns,
            &ts.hidden_cols,
            Some(&insert_values),
        );
        ts.rows.push(new_row);
        ts.data_revision = ts.data_revision.wrapping_add(1);
        ts.added_rows.insert(new_idx);
        ts.selected_row = new_idx;
        ts.selected_col_idx = target_col;
        crate::ui::data_grid::reveal_table_cell(ts, new_idx, target_col, true);
        let tab_id = self.data.active_tab_id.clone();
        self.staged_redo_stack.clear();
        self.data.staged_changes.push(StagedChange {
            tab_id,
            schema,
            table,
            row_idx: new_idx,
            pk_col,
            pk_val: None,
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Insert {
                values: insert_values,
            },
        });
        self.show_toast(
            tr(
                "已克隆该行到暂存区，可修改后提交",
                "Duplicated row to staged changes — edit and commit",
            ),
            cx,
        );
    }

    pub fn stage_cell_update(
        &mut self,
        row_idx: usize,
        col_idx: usize,
        new_val: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.staged_commit_busy(cx) {
            return;
        }
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读，无法编辑数据", "Connection is read-only; cannot edit data"),
                cx,
            );
            return;
        }
        if !self.active_driver().supports_grid_edit() {
            self.show_toast(
                tr("当前数据库的网格为只读", "Data grid is read-only for this driver"),
                cx,
            );
            return;
        }
        let tab_id = self.data.active_tab_id.clone();
        let (schema, table, col_name, old_val, is_insert, pk_info) = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            match tab.kind {
                TabKind::Table => {
                    let Some(ts) = tab.table_state.as_ref() else {
                        return;
                    };
                    if row_idx >= ts.rows.len() || col_idx >= ts.columns.len() {
                        return;
                    }
                    let schema = ts.schema.clone();
                    let table = ts.table.clone();
                    let col_name = ts.columns[col_idx].name.clone();
                    let old_val = ts.rows.cell(row_idx, col_idx).map(str::to_owned);
                    let is_insert = ts.added_rows.contains(&row_idx);
                    let row_snapshot = ts
                        .rows
                        .get(row_idx)
                        .map(|r| r.to_owned_vec())
                        .unwrap_or_default();
                    let pk_info = if is_insert {
                        None
                    } else {
                        StagedChange::extract_row_pks(
                            &ts.columns,
                            &row_snapshot,
                            &tab_id,
                            &schema,
                            &table,
                            row_idx,
                            &self.data.staged_changes,
                        )
                    };
                    (schema, table, col_name, old_val, is_insert, pk_info)
                }
                TabKind::Sql => {
                    let Some(ss) = tab.sql_state.as_ref() else {
                        return;
                    };
                    let Some(res) = ss.active_result() else {
                        return;
                    };
                    let Some(meta) = ss.active_result_meta() else {
                        self.show_toast(
                            tr(
                                "仅支持单表且包含主键的查询结果编辑",
                                "Only single-table queries with primary keys can be edited",
                            ),
                            cx,
                        );
                        return;
                    };
                    if !meta.is_editable() {
                        self.show_toast(
                            tr(
                                "查询结果缺少主键列，暂不支持网格编辑",
                                "Query result lacks primary key columns; editing is disabled",
                            ),
                            cx,
                        );
                        return;
                    }
                    let Some(col_def) = meta.col_def(col_idx) else {
                        self.show_toast(
                            tr(
                                "该列为计算列或只读列，无法修改",
                                "Computed or read-only column cannot be edited",
                            ),
                            cx,
                        );
                        return;
                    };
                    if row_idx >= res.rows.len() || col_idx >= res.columns.len() {
                        return;
                    }
                    let row_snapshot = res
                        .rows
                        .get(row_idx)
                        .map(|r| r.to_owned_vec())
                        .unwrap_or_default();
                    let old_val = res.rows.cell(row_idx, col_idx).map(str::to_owned);
                    let pk_info = meta.extract_row_pks(
                        &row_snapshot,
                        &tab_id,
                        row_idx,
                        &self.data.staged_changes,
                    );
                    (
                        meta.schema.clone(),
                        meta.table.clone(),
                        col_def.name.clone(),
                        old_val,
                        false,
                        pk_info,
                    )
                }
                TabKind::Monitor | TabKind::ErDiagram => return,
            }
        };
        if !is_insert && old_val == new_val {
            return;
        }
        self.staged_redo_stack.clear();

        // Until the row is inserted it has no server-assigned key. Unedited
        // columns are omitted so the database evaluates their defaults.
        if is_insert {
            if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                ts.rows.set_cell(row_idx, col_idx, new_val.as_deref());
                ts.data_revision = ts.data_revision.wrapping_add(1);
            }
            for change in &mut self.data.staged_changes {
                if change.tab_id == tab_id
                    && change.schema == schema
                    && change.table == table
                    && change.row_idx == row_idx
                {
                    if let StagedChangeKind::Insert { values } = &mut change.kind {
                        values.insert(col_name, new_val);
                        break;
                    }
                }
            }
            cx.notify();
            return;
        }

        let Some((pk_col, pk_val, extra_pk)) = pk_info else {
            self.show_toast(
                tr(
                    "当前表没有主键，暂不支持网格编辑（请使用 SQL 修改）",
                    "Table has no primary key; grid editing is disabled (use SQL instead)",
                ),
                cx,
            );
            return;
        };
        if let Some(tab) = self.active_tab_mut() {
            if let Some(ts) = tab.table_state.as_mut() {
                ts.rows.set_cell(row_idx, col_idx, new_val.as_deref());
                ts.data_revision = ts.data_revision.wrapping_add(1);
            } else if let Some(ss) = tab.sql_state.as_mut() {
                if let Some(res) = ss.active_result_mut() {
                    res.rows.set_cell(row_idx, col_idx, new_val.as_deref());
                }
                ss.col_summary_cache = None;
                ss.refresh_col_summary();
            }
        }

        let matches_target = |s: &StagedChange| {
            s.tab_id == tab_id
                && s.schema == schema
                && s.table == table
                && s.row_idx == row_idx
                && s.pk_col == pk_col
                && s.pk_val == pk_val
                && s.extra_pk == extra_pk
                && matches!(&s.kind, StagedChangeKind::Update { col, .. } if col == &col_name)
        };
        if let Some(existing) = self.data.staged_changes.iter_mut().find(|s| matches_target(s)) {
            if let StagedChangeKind::Update {
                old_val: orig,
                new_val: cur_new,
                ..
            } = &mut existing.kind
            {
                if *orig == new_val {
                    self.data.staged_changes.retain(|s| !matches_target(s));
                } else {
                    *cur_new = new_val;
                }
            }
        } else {
            self.data.staged_changes.push(StagedChange {
                tab_id,
                schema,
                table,
                row_idx,
                pk_col,
                pk_val,
                extra_pk,
                kind: StagedChangeKind::Update {
                    col: col_name,
                    old_val,
                    new_val,
                },
            });
        }
        cx.notify();
    }

    pub fn commit_staged_changes(&mut self, cx: &mut Context<Self>) {
        if self.staged_commit_in_flight {
            return;
        }
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr("当前连接为只读，无法提交修改", "Connection is read-only; cannot commit changes"),
                cx,
            );
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let changes = self.data.staged_changes.clone();
        if changes.is_empty() {
            return;
        }
        let sql_log = velodb_core::sql_dialect::generate_staged_sql_for_driver(
            self.active_driver(),
            &changes,
        );
        let log_ctx = self.execution_log_context();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        self.staged_commit_in_flight = true;
        self.staged_commit_spinner =
            Some(cx.new(|_| LoadingSpinner { size: px(12.0) }));
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.commit_staged_changes(&changes).await })
                .await;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                app.staged_commit_in_flight = false;
                app.staged_commit_spinner = None;
                if app.session_generation != session {
                    cx.notify();
                    return;
                }
                match res {
                    Ok(Ok(n)) => {
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::GridCommit,
                            sql_log,
                            elapsed_ms,
                            None,
                            Some(n),
                            None,
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        let affected_tabs: std::collections::HashSet<String> = app
                            .data
                            .staged_changes
                            .iter()
                            .map(|c| c.tab_id.clone())
                            .collect();
                        app.data.staged_changes.clear();
                        app.staged_redo_stack.clear();
                        for tab in &mut app.data.tabs {
                            if let Some(ts) = tab.table_state.as_mut() {
                                ts.added_rows.clear();
                                ts.cancelled_added_rows.clear();
                                ts.deleted_rows.clear();
                                if affected_tabs.contains(&tab.id) {
                                    ts.editing_cell = None;
                                }
                            }
                            if let Some(ss) = tab.sql_state.as_mut() {
                                if affected_tabs.contains(&tab.id) {
                                    ss.editing_cell = None;
                                }
                            }
                        }
                        app.data.active_modal = ActiveModal::None;
                        app.show_toast(
                            tf!("✓ 事务 COMMIT 成功 ({n} 行受影响)", "✓ Committed transaction ({n} rows affected)"),
                            cx,
                        );
                        for tid in affected_tabs {
                            if app.data.tabs.iter().any(|t| t.id == tid && t.kind == TabKind::Table)
                            {
                                app.load_table_content(tid, false, cx);
                            }
                        }
                    }
                    Ok(Err(e)) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::GridCommit,
                            sql_log,
                            elapsed_ms,
                            None,
                            None,
                            Some(msg.clone()),
                        );
                        app.data.execution_logs = append_execution_log(entry);
                        app.show_toast(tf!("提交失败: {msg}", "Commit failed: {msg}"), cx);
                    }
                    Err(e) => {
                        let msg = e.to_string();
                        let entry = log_ctx.build_entry(
                            ExecutionLogSource::GridCommit,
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

    pub fn discard_staged_changes(&mut self, cx: &mut Context<Self>) {
        if self.staged_commit_busy(cx) {
            return;
        }
        let changes_snapshot = std::mem::take(&mut self.data.staged_changes);
        self.staged_redo_stack.clear();
        let affected_tabs: std::collections::HashSet<String> =
            changes_snapshot.iter().map(|c| c.tab_id.clone()).collect();
        for change in &changes_snapshot {
            let StagedChangeKind::Update { col, old_val, new_val } = &change.kind else {
                continue;
            };
            let Some(ss) = self
                .data
                .tabs
                .iter_mut()
                .find(|t| t.id == change.tab_id && t.kind == TabKind::Sql)
                .and_then(|t| t.sql_state.as_mut())
            else {
                continue;
            };
            let multi = ss.results.len() > 1;
            for (idx, meta_opt) in ss.result_metas.iter().enumerate() {
                let Some(meta) = meta_opt else {
                    continue;
                };
                if meta.schema != change.schema || meta.table != change.table {
                    continue;
                }
                let Some(col_idx) = meta
                    .result_columns
                    .iter()
                    .position(|c| c.as_ref().is_some_and(|def| def.name == *col))
                else {
                    continue;
                };
                if let Some(res) = ss.results.get_mut(idx) {
                    if change.row_idx < res.rows.len() {
                        if multi {
                            let cur_matches = res.rows.cell(change.row_idx, col_idx) == new_val.as_deref();
                            if !cur_matches {
                                continue;
                            }
                        }
                        res.rows
                            .set_cell(change.row_idx, col_idx, old_val.as_deref());
                    }
                }
            }
            ss.col_summary_cache = None;
            ss.refresh_col_summary();
        }
        for tab in &mut self.data.tabs {
            if let Some(ts) = tab.table_state.as_mut() {
                ts.added_rows.clear();
                ts.cancelled_added_rows.clear();
                ts.deleted_rows.clear();
                if affected_tabs.contains(&tab.id) {
                    ts.editing_cell = None;
                }
            }
            if let Some(ss) = tab.sql_state.as_mut() {
                if affected_tabs.contains(&tab.id) {
                    ss.editing_cell = None;
                }
            }
        }
        for tid in affected_tabs {
            if self.data.tabs.iter().any(|t| t.id == tid && t.kind == TabKind::Table) {
                self.load_table_content(tid, false, cx);
            }
        }
        self.show_toast(tr("已丢弃暂存修改", "Discarded staged changes"), cx);
        cx.notify();
    }

    pub fn undo_last_staged_change(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.staged_commit_busy(cx) {
            return false;
        }
        let active_tab_id = self.data.active_tab_id.clone();
        if active_tab_id.is_empty() {
            return false;
        }
        let Some(idx) = self
            .data
            .staged_changes
            .iter()
            .rposition(|c| c.tab_id == active_tab_id)
        else {
            return false;
        };
        let change = self.data.staged_changes.remove(idx);
        match &change.kind {
            StagedChangeKind::Update { col, old_val, .. } => {
                if let Some(tab) = self.data.tabs.iter_mut().find(|t| t.id == change.tab_id) {
                    if let Some(ts) = tab.table_state.as_mut() {
                        if let Some(ci) = ts.columns.iter().position(|c| &c.name == col) {
                            if change.row_idx < ts.rows.len() {
                                ts.rows.set_cell(change.row_idx, ci, old_val.as_deref());
                                ts.data_revision = ts.data_revision.wrapping_add(1);
                                ts.selected_row = change.row_idx;
                                ts.selected_col_idx = ci;
                            }
                        }
                    } else if let Some(ss) = tab.sql_state.as_mut() {
                        let r_idx = if ss.active_result_idx < ss.results.len() {
                            ss.active_result_idx
                        } else {
                            0
                        };
                        let col_idx_opt = ss
                            .result_metas
                            .get(r_idx)
                            .and_then(|m| m.as_ref())
                            .filter(|meta| {
                                meta.schema == change.schema && meta.table == change.table
                            })
                            .and_then(|meta| {
                                meta.result_columns
                                    .iter()
                                    .position(|c| c.as_ref().is_some_and(|d| &d.name == col))
                            });
                        if let (Some(ci), Some(res)) = (col_idx_opt, ss.results.get_mut(r_idx)) {
                            if change.row_idx < res.rows.len() {
                                res.rows.set_cell(change.row_idx, ci, old_val.as_deref());
                                ss.selected_row = Some(change.row_idx);
                                ss.selected_col_idx = Some(ci);
                            }
                        }
                        ss.col_summary_cache = None;
                        ss.refresh_col_summary();
                    }
                }
            }
            StagedChangeKind::Delete => {
                if let Some(ts) = self
                    .data
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == change.tab_id)
                    .and_then(|t| t.table_state.as_mut())
                {
                    ts.deleted_rows.remove(&change.row_idx);
                    ts.data_revision = ts.data_revision.wrapping_add(1);
                }
            }
            StagedChangeKind::Insert { .. } => {
                if let Some(ts) = self
                    .data
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == change.tab_id)
                    .and_then(|t| t.table_state.as_mut())
                {
                    ts.added_rows.remove(&change.row_idx);
                    ts.cancelled_added_rows.insert(change.row_idx);
                    ts.data_revision = ts.data_revision.wrapping_add(1);
                }
            }
        }
        self.staged_redo_stack.push(change);
        self.sync_inspector_for_active_cell(window, cx);
        let remaining = self.data.staged_changes.len();
        self.show_toast(
            tf!(
                "已撤销最近暂存修改（剩余 {remaining} 项）",
                "Undid last staged change ({remaining} remaining)"
            ),
            cx,
        );
        cx.notify();
        true
    }

    pub fn redo_staged_change(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.staged_commit_busy(cx) {
            return false;
        }
        let active_tab_id = self.data.active_tab_id.clone();
        if active_tab_id.is_empty() {
            return false;
        }
        // Only pop redo entries belonging to the active tab, and discard stale ones whose
        // tab was closed or whose row index no longer exists in the current page/result.
        let Some(redo_idx) = self
            .staged_redo_stack
            .iter()
            .rposition(|c| c.tab_id == active_tab_id)
        else {
            return false;
        };
        let change = self.staged_redo_stack.remove(redo_idx);
        let mut applied = false;
        match &change.kind {
            StagedChangeKind::Update { col, new_val, .. } => {
                if let Some(tab) = self.data.tabs.iter_mut().find(|t| t.id == change.tab_id) {
                    if let Some(ts) = tab.table_state.as_mut() {
                        if let Some(ci) = ts.columns.iter().position(|c| &c.name == col) {
                            if change.row_idx < ts.rows.len() {
                                ts.rows.set_cell(change.row_idx, ci, new_val.as_deref());
                                ts.data_revision = ts.data_revision.wrapping_add(1);
                                ts.selected_row = change.row_idx;
                                ts.selected_col_idx = ci;
                                applied = true;
                            }
                        }
                    } else if let Some(ss) = tab.sql_state.as_mut() {
                        let r_idx = if ss.active_result_idx < ss.results.len() {
                            ss.active_result_idx
                        } else {
                            0
                        };
                        let col_idx_opt = ss
                            .result_metas
                            .get(r_idx)
                            .and_then(|m| m.as_ref())
                            .filter(|meta| {
                                meta.schema == change.schema && meta.table == change.table
                            })
                            .and_then(|meta| {
                                meta.result_columns
                                    .iter()
                                    .position(|c| c.as_ref().is_some_and(|d| &d.name == col))
                            });
                        if let (Some(ci), Some(res)) = (col_idx_opt, ss.results.get_mut(r_idx)) {
                            if change.row_idx < res.rows.len() {
                                res.rows.set_cell(change.row_idx, ci, new_val.as_deref());
                                ss.selected_row = Some(change.row_idx);
                                ss.selected_col_idx = Some(ci);
                                applied = true;
                            }
                        }
                        if applied {
                            ss.col_summary_cache = None;
                            ss.refresh_col_summary();
                        }
                    }
                }
            }
            StagedChangeKind::Delete => {
                if let Some(ts) = self
                    .data
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == change.tab_id)
                    .and_then(|t| t.table_state.as_mut())
                {
                    if change.row_idx < ts.rows.len() {
                        ts.deleted_rows.insert(change.row_idx);
                        ts.data_revision = ts.data_revision.wrapping_add(1);
                        applied = true;
                    }
                }
            }
            StagedChangeKind::Insert { .. } => {
                if let Some(ts) = self
                    .data
                    .tabs
                    .iter_mut()
                    .find(|t| t.id == change.tab_id)
                    .and_then(|t| t.table_state.as_mut())
                {
                    if change.row_idx < ts.rows.len() {
                        ts.cancelled_added_rows.remove(&change.row_idx);
                        ts.added_rows.insert(change.row_idx);
                        ts.data_revision = ts.data_revision.wrapping_add(1);
                        applied = true;
                    }
                }
            }
        }
        if !applied {
            return false;
        }
        self.data.staged_changes.push(change);
        self.sync_inspector_for_active_cell(window, cx);
        let count = self.data.staged_changes.len();
        self.show_toast(
            tf!(
                "已重做暂存修改（当前 {count} 项）",
                "Redid staged change ({count} pending)"
            ),
            cx,
        );
        cx.notify();
        true
    }

}
