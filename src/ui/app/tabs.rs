use super::*;

impl VeloDbApp {
    pub fn activate_tab(&mut self, tab_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.active_tab_id == tab_id {
            return;
        }
        self.save_active_tab_inputs(cx);
        self.data.active_tab_id = tab_id;
        self.sync_inputs_for_active_tab(window, cx);
        cx.notify();
    }

    pub fn reorder_tab(&mut self, from_id: &str, to_index: usize, cx: &mut Context<Self>) {
        let Some(from_idx) = self.data.tabs.iter().position(|t| t.id == from_id) else {
            return;
        };
        if self.data.tabs.len() <= 1 {
            return;
        }
        let target_idx = to_index.min(self.data.tabs.len() - 1);
        if from_idx == target_idx {
            return;
        }
        let tab = self.data.tabs.remove(from_idx);
        self.data.tabs.insert(target_idx, tab);
        cx.notify();
    }

    pub(in crate::ui) fn sync_after_tab_close(&mut self) {
        let live_ids: std::collections::HashSet<&str> =
            self.data.tabs.iter().map(|t| t.id.as_str()).collect();
        self.data
            .staged_changes
            .retain(|c| live_ids.contains(c.tab_id.as_str()));
        if !self.data.tabs.iter().any(|t| t.kind == TabKind::Monitor) {
            self.monitor_timer = None;
            self.monitor_refresh_in_flight = false;
            self.data.monitor_refresh_secs = None;
            self.data.monitor_armed_terminate_pid = None;
        }
    }

    pub(in crate::ui) fn purge_closed_table_tabs(&mut self, schema: &str, table: &str) {
        self.recently_closed_tabs.retain(|snap| {
            !matches!(
                snap,
                crate::ui::state::ClosedTabSnapshot::Table {
                    schema: s,
                    table: t,
                    ..
                } if t == table && (schema.is_empty() || s == schema)
            )
        });
    }

    pub fn close_tab(&mut self, tab_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let has_tx = self
            .data
            .tabs
            .iter()
            .any(|t| t.id == tab_id && t.sql_state.as_ref().is_some_and(|s| s.in_tx));
        if has_tx {
            self.data.pending_tx_action =
                Some(crate::ui::state::PendingTxAction::CloseTab(tab_id.to_string()));
            self.data.active_modal = ActiveModal::ConfirmUncommittedTx;
            cx.notify();
            return;
        }
        self.close_tab_inner(tab_id, true, window, cx);
    }

    pub(in crate::ui) fn close_tab_inner(
        &mut self,
        tab_id: &str,
        record_history: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pos) = self.data.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let was_active = self.data.active_tab_id == tab_id;
        if !was_active {
            self.save_active_tab_inputs(cx);
        }
        let removed = self.data.tabs.remove(pos);
        if record_history {
            self.record_closed_tab(&removed, cx);
        }
        if removed.kind == TabKind::ErDiagram {
            self.er_diagram_state = None;
        }
        self.sync_after_tab_close();
        if was_active {
            let next_id = if self.data.tabs.is_empty() {
                String::new()
            } else {
                let next_idx = pos.min(self.data.tabs.len() - 1);
                self.data.tabs[next_idx].id.clone()
            };
            self.data.active_tab_id = next_id;
            self.sync_inputs_for_active_tab(window, cx);
        }
        self.persist_sql_drafts(cx);
        cx.notify();
    }

    pub fn close_other_tabs(&mut self, keep_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let has_tx = self
            .data
            .tabs
            .iter()
            .any(|t| t.id != keep_id && t.sql_state.as_ref().is_some_and(|s| s.in_tx));
        if has_tx {
            self.data.pending_tx_action =
                Some(crate::ui::state::PendingTxAction::CloseOtherTabs(keep_id.to_string()));
            self.data.active_modal = ActiveModal::ConfirmUncommittedTx;
            cx.notify();
            return;
        }
        self.close_other_tabs_inner(keep_id, window, cx);
    }

    pub(in crate::ui) fn close_other_tabs_inner(
        &mut self,
        keep_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_active_tab_inputs(cx);
        self.data.tabs.retain(|t| t.id == keep_id);
        if !self.data.tabs.iter().any(|t| t.kind == TabKind::ErDiagram) {
            self.er_diagram_state = None;
        }
        self.sync_after_tab_close();
        self.data.active_tab_id = self
            .data
            .tabs
            .first()
            .map(|t| t.id.clone())
            .unwrap_or_default();
        self.sync_inputs_for_active_tab(window, cx);
        self.persist_sql_drafts(cx);
        cx.notify();
    }

    pub fn close_tabs_to_right(
        &mut self,
        pivot_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pos) = self.data.tabs.iter().position(|t| t.id == pivot_id) else {
            return;
        };
        let has_tx = self.data.tabs[pos + 1..]
            .iter()
            .any(|t| t.sql_state.as_ref().is_some_and(|s| s.in_tx));
        if has_tx {
            self.data.pending_tx_action = Some(
                crate::ui::state::PendingTxAction::CloseTabsToRight(pivot_id.to_string()),
            );
            self.data.active_modal = ActiveModal::ConfirmUncommittedTx;
            cx.notify();
            return;
        }
        self.close_tabs_to_right_inner(pivot_id, window, cx);
    }

    pub(in crate::ui) fn close_tabs_to_right_inner(
        &mut self,
        pivot_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pos) = self.data.tabs.iter().position(|t| t.id == pivot_id) else {
            return;
        };
        self.save_active_tab_inputs(cx);
        self.data.tabs.truncate(pos + 1);
        if !self.data.tabs.iter().any(|t| t.kind == TabKind::ErDiagram) {
            self.er_diagram_state = None;
        }
        self.sync_after_tab_close();
        if !self.data.tabs.iter().any(|t| t.id == self.data.active_tab_id) {
            self.data.active_tab_id = self
                .data
                .tabs
                .last()
                .map(|t| t.id.clone())
                .unwrap_or_default();
            self.sync_inputs_for_active_tab(window, cx);
        }
        self.persist_sql_drafts(cx);
        cx.notify();
    }

    pub fn resolve_uncommitted_tx_action(
        &mut self,
        commit: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(action) = self.data.pending_tx_action.take() else {
            self.data.active_modal = ActiveModal::None;
            cx.notify();
            return;
        };
        self.data.active_modal = ActiveModal::None;

        let sessions: Vec<std::sync::Arc<dyn crate::adapter::SqlSession>> = match &action {
            crate::ui::state::PendingTxAction::CloseTab(id) => self
                .data
                .tabs
                .iter()
                .filter(|t| &t.id == id)
                .filter_map(|t| t.sql_state.as_ref())
                .filter(|s| s.in_tx)
                .filter_map(|s| s.sql_session.as_ref().map(|h| std::sync::Arc::clone(&h.0)))
                .collect(),
            crate::ui::state::PendingTxAction::CloseOtherTabs(keep_id) => self
                .data
                .tabs
                .iter()
                .filter(|t| &t.id != keep_id)
                .filter_map(|t| t.sql_state.as_ref())
                .filter(|s| s.in_tx)
                .filter_map(|s| s.sql_session.as_ref().map(|h| std::sync::Arc::clone(&h.0)))
                .collect(),
            crate::ui::state::PendingTxAction::CloseTabsToRight(pivot_id) => {
                if let Some(pos) = self.data.tabs.iter().position(|t| &t.id == pivot_id) {
                    self.data.tabs[pos + 1..]
                        .iter()
                        .filter_map(|t| t.sql_state.as_ref())
                        .filter(|s| s.in_tx)
                        .filter_map(|s| s.sql_session.as_ref().map(|h| std::sync::Arc::clone(&h.0)))
                        .collect()
                } else {
                    Vec::new()
                }
            }
            crate::ui::state::PendingTxAction::Disconnect => self
                .data
                .tabs
                .iter()
                .filter_map(|t| t.sql_state.as_ref())
                .filter(|s| s.in_tx)
                .filter_map(|s| s.sql_session.as_ref().map(|h| std::sync::Arc::clone(&h.0)))
                .collect(),
        };

        let rt = self.rt.clone();
        let this = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let err_opt = rt
                .spawn(async move {
                    for s in sessions {
                        if commit {
                            s.commit_tx().await?;
                        } else {
                            s.rollback_tx().await?;
                        }
                    }
                    Ok::<(), crate::adapter::AdapterError>(())
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()))
                .err();

            let _ = this.update_in(cx, |app, window, cx| {
                if let Some(err) = err_opt {
                    let verb = if commit { "COMMIT" } else { "ROLLBACK" };
                    app.show_toast(tf!("{verb} 失败: {err}", "{verb} failed: {err}"), cx);
                    cx.notify();
                    return;
                }
                match action {
                    crate::ui::state::PendingTxAction::CloseTab(id) => {
                        app.close_tab_inner(&id, true, window, cx);
                    }
                    crate::ui::state::PendingTxAction::CloseOtherTabs(keep_id) => {
                        app.close_other_tabs_inner(&keep_id, window, cx);
                    }
                    crate::ui::state::PendingTxAction::CloseTabsToRight(pivot_id) => {
                        app.close_tabs_to_right_inner(&pivot_id, window, cx);
                    }
                    crate::ui::state::PendingTxAction::Disconnect => {
                        app.disconnect_immediate(cx);
                    }
                }
            });
        })
        .detach();
    }

    pub(in crate::ui) fn record_closed_tab(&mut self, tab: &TabItem, cx: &Context<Self>) {
        let snap = match tab.kind {
            TabKind::Table => tab.table_state.as_ref().map(|ts| {
                crate::ui::state::ClosedTabSnapshot::Table {
                    schema: ts.schema.clone(),
                    table: ts.table.clone(),
                    where_clause: ts.applied_where_clause.clone(),
                    subview: ts.subview,
                }
            }),
            TabKind::Sql => tab.sql_state.as_ref().map(|ss| {
                crate::ui::state::ClosedTabSnapshot::Sql {
                    title: tab.title.clone(),
                    sql: ss.editor.read(cx).text().to_string(),
                    file_path: ss.file_path.clone(),
                }
            }),
            TabKind::Monitor => Some(crate::ui::state::ClosedTabSnapshot::Monitor),
            TabKind::ErDiagram => Some(crate::ui::state::ClosedTabSnapshot::ErDiagram),
        };
        if let Some(s) = snap {
            self.recently_closed_tabs.push(s);
            if self.recently_closed_tabs.len() > 15 {
                let overflow = self.recently_closed_tabs.len() - 15;
                self.recently_closed_tabs.drain(0..overflow);
            }
        }
    }

    pub fn reopen_last_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snap) = self.recently_closed_tabs.pop() else {
            self.show_toast(tr("没有最近关闭的标签页", "No recently closed tabs"), cx);
            return;
        };
        match snap {
            crate::ui::state::ClosedTabSnapshot::Table {
                schema,
                table,
                where_clause,
                subview,
            } => {
                let wf = (!where_clause.trim().is_empty()).then_some(where_clause);
                self.open_table_tab_with_target_inner(
                    &schema,
                    &table,
                    wf,
                    subview,
                    StructTab::Columns,
                    true,
                    window,
                    cx,
                );
            }
            crate::ui::state::ClosedTabSnapshot::Sql {
                title,
                sql,
                file_path,
            } => {
                self.add_sql_tab_inner(Some(title), sql, file_path, window, cx);
            }
            crate::ui::state::ClosedTabSnapshot::Monitor => {
                self.open_monitor_tab(cx);
            }
            crate::ui::state::ClosedTabSnapshot::ErDiagram => {
                self.open_er_diagram_tab(window, cx);
            }
        }
        self.show_toast(tr("已重新打开关闭的标签页", "Reopened closed tab"), cx);
    }

    pub fn switch_tab_by_index(&mut self, idx: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.tabs.is_empty() {
            return;
        }
        let target = idx.min(self.data.tabs.len() - 1);
        let id = self.data.tabs[target].id.clone();
        self.activate_tab(id, window, cx);
    }

    pub fn cycle_tab(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let len = self.data.tabs.len();
        if len <= 1 {
            return;
        }
        let cur = self
            .data
            .tabs
            .iter()
            .position(|t| t.id == self.data.active_tab_id)
            .unwrap_or(0);
        let next = if forward {
            (cur + 1) % len
        } else {
            (cur + len - 1) % len
        };
        let id = self.data.tabs[next].id.clone();
        self.activate_tab(id, window, cx);
    }

    pub fn close_all_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.tabs.clear();
        self.data.active_tab_id.clear();
        self.er_diagram_state = None;
        self.sync_after_tab_close();
        self.persist_sql_drafts(cx);
        self.sync_inputs_for_active_tab(window, cx);
        cx.notify();
    }

    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.active_modal = ActiveModal::CommandPalette;
        self.data.cmd_query.clear();
        self.data.cmd_selected_idx = 0;
        self.cmd_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.cmd_search_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn favorite_key(&self, schema: &str, name: &str) -> String {
        let conn_id = self
            .data
            .active_conn
            .as_ref()
            .map(|c| c.id.as_str())
            .unwrap_or("");
        format!("{conn_id}::{}::{schema}::{name}", self.data.current_db)
    }

    pub fn is_favorite(&self, schema: &str, name: &str) -> bool {
        self.data
            .favorites
            .contains(&self.favorite_key(schema, name))
    }

    pub fn current_schema_favorites(&self) -> HashSet<(String, String)> {
        let mut out = HashSet::new();
        for objects in self.data.schema_objects.values() {
            for obj in objects {
                if self.is_favorite(&obj.schema, &obj.name) {
                    out.insert((obj.schema.clone(), obj.name.clone()));
                }
            }
        }
        out
    }

    pub fn toggle_favorite(&mut self, schema: &str, name: &str, cx: &mut Context<Self>) {
        let key = self.favorite_key(schema, name);
        let added = if self.data.favorites.contains(&key) {
            self.data.favorites.remove(&key);
            false
        } else {
            self.data.favorites.insert(key);
            true
        };
        save_favorites(&self.data.favorites);
        self.maybe_auto_push_sync(cx);
        self.sidebar_tree = None;
        if added {
            self.show_toast(tf!("已收藏 {name}", "Favorited {name}"), cx);
        } else {
            self.show_toast(tf!("已取消收藏 {name}", "Removed {name} from favorites"), cx);
        }
        cx.notify();
    }

    pub fn active_driver(&self) -> DbDriver {
        self.data
            .active_conn
            .as_ref()
            .map(|c| c.driver)
            .unwrap_or(DbDriver::Postgres)
    }

    pub fn qualified_table_sql(&self, schema: &str, name: &str) -> String {
        build_qualified_table_sql(self.active_driver(), schema, name)
    }

    pub fn open_table_select_sql(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let qualified = self.qualified_table_sql(schema, table);
        let limit = self.data.settings.default_limit.max(1);
        let sql = match self.active_driver() {
            d if d.uses_json() => serde_json::to_string_pretty(&serde_json::json!({"collection":table,"limit":limit})).unwrap(),
            DbDriver::Sqlserver => format!("SELECT TOP ({limit}) * FROM {qualified};"),
            _ => format!("SELECT *\nFROM {qualified}\nLIMIT {limit};"),
        };
        self.add_sql_tab_with_sql(sql, window, cx);
        self.run_active_sql(window, cx);
    }

    pub fn open_table_count_sql(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let qualified = self.qualified_table_sql(schema, table);
        let sql = format!("SELECT COUNT(*) AS total_rows\nFROM {qualified};");
        self.add_sql_tab_with_sql(sql, window, cx);
        self.run_active_sql(window, cx);
    }

    pub fn copy_table_ddl(&mut self, schema: &str, table: &str, cx: &mut Context<Self>) {
        if let Some(ddl) = self
            .data
            .tabs
            .iter()
            .filter_map(|t| t.table_state.as_ref())
            .find(|ts| ts.schema == schema && ts.table == table)
            .and_then(|ts| ts.structure.as_ref())
            .map(|st| crate::ui::structure_view::format_ddl(&st.ddl, self.data.settings.tab_size))
        {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(ddl));
            self.show_toast(tf!("已复制 {table} 的 DDL", "Copied DDL for {table}"), cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let sch = schema.to_string();
        let tbl = table.to_string();
        let tab_size = self.data.settings.tab_size;
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { adapter.get_table_structure(&sch, &tbl).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                match res {
                    Ok(Ok(st)) => {
                        let ddl = crate::ui::structure_view::format_ddl(&st.ddl, tab_size);
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(ddl));
                        app.show_toast(tf!("已复制 {} 的 DDL", "Copied DDL for {}", st.table), cx);
                    }
                    Ok(Err(e)) => app.show_toast(tf!("获取 DDL 失败: {e}", "Failed to get DDL: {e}"), cx),
                    Err(e) => app.show_toast(tf!("获取 DDL 失败: {e}", "Failed to get DDL: {e}"), cx),
                }
            });
        })
        .detach();
    }

    pub fn open_table_export(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_subview(schema, table, None, TableSubview::Data, window, cx);
        self.open_export_modal(crate::ui::state::ExportTarget::Table, cx);
    }

    pub fn open_table_import(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_table_tab_with_subview(schema, table, None, TableSubview::Data, window, cx);
        self.open_import_modal(cx);
    }

    pub fn open_table_clone_sql(
        &mut self,
        schema: &str,
        table: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sql = build_clone_table_sql(self.active_driver(), schema, table);
        self.add_sql_tab_with_sql(sql, window, cx);
        self.show_toast(
            tr(
                "已生成克隆表 SQL，请修改目标表名后运行",
                "Clone table SQL generated — update the target table name and run",
            ),
            cx,
        );
    }

    pub fn open_table_dml_template(
        &mut self,
        schema: &str,
        table: &str,
        kind: crate::ui::state::DmlTemplateKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let driver = self.active_driver();
        if let Some(cols) = self
            .data
            .tabs
            .iter()
            .filter_map(|t| t.table_state.as_ref())
            .find(|ts| ts.schema == schema && ts.table == table && !ts.columns.is_empty())
            .map(|ts| ts.columns.to_vec())
        {
            let sql = build_dml_template_sql(driver, schema, table, &cols, kind);
            self.add_sql_tab_with_sql(sql, window, cx);
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let sch = schema.to_string();
        let tbl = table.to_string();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn({
                        let sch = sch.clone();
                        let tbl = tbl.clone();
                        async move { adapter.get_table_structure(&sch, &tbl).await }
                    })
                    .await;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    let cols = match res {
                        Ok(Ok(s)) => s.columns.to_vec(),
                        Ok(Err(e)) => {
                            app.show_toast(
                                tf!(
                                    "读取表结构失败，已使用占位列模板：{e}",
                                    "Failed to read table structure, using placeholder template: {e}"
                                ),
                                cx,
                            );
                            Vec::new()
                        }
                        Err(e) => {
                            app.show_toast(
                                tf!(
                                    "读取表结构失败，已使用占位列模板：{e}",
                                    "Failed to read table structure, using placeholder template: {e}"
                                ),
                                cx,
                            );
                            Vec::new()
                        }
                    };
                    let sql = build_dml_template_sql(driver, &sch, &tbl, &cols, kind);
                    app.add_sql_tab_with_sql(sql, window, cx);
                });
            })
            .detach();
    }

}
