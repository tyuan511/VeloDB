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
        let sql_log = if self.active_driver().is_mysql_family() {
            crate::adapter::mysql::generate_mysql_staged_sql(&changes)
        } else {
            crate::adapter::postgres::generate_staged_sql(&changes)
        };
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

}
