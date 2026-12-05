use super::*;

impl VeloDbApp {
    pub fn duplicate_table_row(&mut self, row_idx: usize, cx: &mut Context<Self>) {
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
        let (schema, table, col_name, old_val, is_insert, cols_arc, row_snapshot) = {
            let Some(tab) = self.active_tab() else {
                return;
            };
            let Some(ts) = tab.table_state.as_ref() else {
                return;
            };
            if row_idx >= ts.rows.len() || col_idx >= ts.columns.len() {
                return;
            }
            (
                ts.schema.clone(),
                ts.table.clone(),
                ts.columns[col_idx].name.clone(),
                ts.rows.cell(row_idx, col_idx).map(str::to_owned),
                ts.added_rows.contains(&row_idx),
                Arc::clone(&ts.columns),
                ts.rows
                    .get(row_idx)
                    .map(|r| r.to_owned_vec())
                    .unwrap_or_default(),
            )
        };
        if !is_insert && old_val == new_val {
            return;
        }

        let tab_id = self.data.active_tab_id.clone();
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

        let Some((pk_col, pk_val, extra_pk)) = StagedChange::extract_row_pks(
            &cols_arc,
            &row_snapshot,
            &tab_id,
            &schema,
            &table,
            row_idx,
            &self.data.staged_changes,
        ) else {
            self.show_toast(
                tr(
                    "当前表没有主键，暂不支持网格编辑（请使用 SQL 修改）",
                    "Table has no primary key; grid editing is disabled (use SQL instead)",
                ),
                cx,
            );
            return;
        };
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.rows.set_cell(row_idx, col_idx, new_val.as_deref());
            ts.data_revision = ts.data_revision.wrapping_add(1);
        }

        if let Some(existing) = self.data.staged_changes.iter_mut().find(|s| {
            s.tab_id == tab_id
                && s.schema == schema
                && s.table == table
                && s.row_idx == row_idx
                && matches!(&s.kind, StagedChangeKind::Update { col, .. } if col == &col_name)
        }) {
            if let StagedChangeKind::Update {
                old_val: orig,
                new_val: cur_new,
                ..
            } = &mut existing.kind
            {
                if *orig == new_val {
                    self.data.staged_changes.retain(|s| {
                        !(s.tab_id == tab_id
                            && s.schema == schema
                            && s.table == table
                            && s.row_idx == row_idx
                            && matches!(&s.kind, StagedChangeKind::Update { col, .. } if col == &col_name))
                    });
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
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.commit_staged_changes(&changes).await })
                .await;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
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
        let affected_tabs: std::collections::HashSet<String> = self
            .data
            .staged_changes
            .iter()
            .map(|c| c.tab_id.clone())
            .collect();
        self.data.staged_changes.clear();
        for tab in &mut self.data.tabs {
            if let Some(ts) = tab.table_state.as_mut() {
                ts.added_rows.clear();
                ts.cancelled_added_rows.clear();
                ts.deleted_rows.clear();
                if affected_tabs.contains(&tab.id) {
                    ts.editing_cell = None;
                }
            }
        }
        for tid in affected_tabs {
            if self.data.tabs.iter().any(|t| t.id == tid && t.kind == TabKind::Table) {
                self.load_table_content(tid, false, cx);
            }
        }
        self.show_toast(tr("已丢弃暂存修改", "Discarded staged changes"), cx);
    }

}
