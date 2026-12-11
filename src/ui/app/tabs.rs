use super::*;

impl VeloDbApp {
    pub fn activate_tab(&mut self, tab_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.data.active_tab_id == tab_id && !self.data.show_home_tab {
            return;
        }
        self.save_active_tab_inputs(cx);
        self.data.active_tab_id = tab_id;
        self.data.show_home_tab = false;
        self.sync_inputs_for_active_tab(window, cx);
        self.sync_terminal_telemetry_visibility(cx);
        if let Some(tv) = self.terminal_tabs.get(&self.data.active_tab_id).cloned() {
            tv.update(cx, |v, cx| v.focus_active_pane(window, cx));
        } else if let Some(fm) = self.file_manager_tabs.get(&self.data.active_tab_id) {
            fm.focus_handle(cx).focus(window, cx);
        }
        self.persist_workspace_session(cx);
        self.notify_sidebar(cx);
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
        self.persist_workspace_session(cx);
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
        let orphan_term_ids: Vec<String> = self
            .terminal_tabs
            .keys()
            .filter(|id| !live_ids.contains(id.as_str()))
            .cloned()
            .collect();
        for id in orphan_term_ids {
            self.terminal_tab_subs.remove(&id);
            self.terminal_tabs.remove(&id);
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
        if record_history && !removed.kind.is_non_db_workspace() {
            self.record_closed_tab(&removed, cx);
        }
        if removed.kind == TabKind::ErDiagram {
            self.er_diagram_state = None;
        }
        if removed.kind.is_terminal() {
            self.terminal_tab_subs.remove(&removed.id);
            if let Some(tv) = self.terminal_tabs.remove(&removed.id) {
                tv.update(cx, |v, cx| v.terminate_all(cx));
            }
        }
        if removed.kind.is_file_manager() {
            self.file_manager_tab_subs.remove(&removed.id);
            if let Some(fm) = self.file_manager_tabs.remove(&removed.id) {
                fm.update(cx, |v, _| v.close_session());
            }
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
            if let Some(tv) = self.terminal_tabs.get(&self.data.active_tab_id).cloned() {
                tv.update(cx, |v, cx| v.focus_active_pane(window, cx));
            }
        }
        if !self.has_workspace_sessions() {
            self.data.show_home_tab = false;
        }
        self.sync_terminal_telemetry_visibility(cx);
        self.persist_sql_drafts(cx);
        self.persist_workspace_session(cx);
        self.notify_sidebar(cx);
        cx.notify();
    }

    pub fn close_other_tabs(&mut self, keep_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.save_active_tab_inputs(cx);
        let removed_term_ids: Vec<String> = self
            .data
            .tabs
            .iter()
            .filter(|t| t.id != keep_id && t.kind.is_terminal())
            .map(|t| t.id.clone())
            .collect();
        for id in removed_term_ids {
            self.terminal_tab_subs.remove(&id);
            if let Some(tv) = self.terminal_tabs.remove(&id) {
                tv.update(cx, |v, cx| v.terminate_all(cx));
            }
        }
        let removed_fm_ids: Vec<String> = self
            .data
            .tabs
            .iter()
            .filter(|t| t.id != keep_id && t.kind.is_file_manager())
            .map(|t| t.id.clone())
            .collect();
        for id in removed_fm_ids {
            self.file_manager_tab_subs.remove(&id);
            if let Some(fm) = self.file_manager_tabs.remove(&id) {
                fm.update(cx, |v, _| v.close_session());
            }
        }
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
        self.data.show_home_tab = false;
        self.sync_terminal_telemetry_visibility(cx);
        self.sync_inputs_for_active_tab(window, cx);
        if let Some(tv) = self.terminal_tabs.get(&self.data.active_tab_id).cloned() {
            tv.update(cx, |v, cx| v.focus_active_pane(window, cx));
        } else if let Some(fm) = self.file_manager_tabs.get(&self.data.active_tab_id) {
            fm.focus_handle(cx).focus(window, cx);
        }
        self.persist_sql_drafts(cx);
        self.persist_workspace_session(cx);
        self.notify_sidebar(cx);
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
        self.save_active_tab_inputs(cx);
        let removed_term_ids: Vec<String> = self
            .data
            .tabs
            .iter()
            .skip(pos + 1)
            .filter(|t| t.kind.is_terminal())
            .map(|t| t.id.clone())
            .collect();
        for id in removed_term_ids {
            self.terminal_tab_subs.remove(&id);
            if let Some(tv) = self.terminal_tabs.remove(&id) {
                tv.update(cx, |v, cx| v.terminate_all(cx));
            }
        }
        let removed_fm_ids: Vec<String> = self
            .data
            .tabs
            .iter()
            .skip(pos + 1)
            .filter(|t| t.kind.is_file_manager())
            .map(|t| t.id.clone())
            .collect();
        for id in removed_fm_ids {
            self.file_manager_tab_subs.remove(&id);
            if let Some(fm) = self.file_manager_tabs.remove(&id) {
                fm.update(cx, |v, _| v.close_session());
            }
        }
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
        self.sync_terminal_telemetry_visibility(cx);
        self.persist_sql_drafts(cx);
        self.persist_workspace_session(cx);
        self.notify_sidebar(cx);
        cx.notify();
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
            TabKind::SshTerminal | TabKind::LocalTerminal | TabKind::FileManager => None,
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
        self.terminal_tab_subs.clear();
        let term_views: Vec<_> = self.terminal_tabs.drain().map(|(_, v)| v).collect();
        for tv in term_views {
            tv.update(cx, |v, cx| v.terminate_all(cx));
        }
        self.file_manager_tab_subs.clear();
        let fm_views: Vec<_> = self.file_manager_tabs.drain().map(|(_, v)| v).collect();
        for fm in fm_views {
            fm.update(cx, |v, _| v.close_session());
        }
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

    pub fn persist_workspace_session(&self, cx: &gpui::App) {
        if self.restoring_workspace_session || crate::bench::bench_config().is_some() {
            return;
        }
        let mut saved_tabs = Vec::new();
        let mut active_tab_index = None;
        for tab in &self.data.tabs {
            let saved = match tab.kind {
                TabKind::LocalTerminal => {
                    let working_dir = self
                        .terminal_tabs
                        .get(&tab.id)
                        .and_then(|tv| tv.read(cx).active_cwd(cx));
                    Some(SavedWorkspaceTab::LocalTerminal { working_dir })
                }
                TabKind::SshTerminal => tab
                    .ssh_resource_id
                    .clone()
                    .map(|resource_id| SavedWorkspaceTab::SshTerminal { resource_id }),
                TabKind::FileManager => {
                    if let (Some(protocol), Some(resource_id)) =
                        (tab.file_protocol, tab.file_resource_id.clone())
                    {
                        let path = self
                            .file_manager_tabs
                            .get(&tab.id)
                            .map(|fm| fm.read(cx).current_path().to_owned());
                        Some(SavedWorkspaceTab::FileManager {
                            protocol,
                            resource_id,
                            path,
                        })
                    } else {
                        None
                    }
                }
                _ => None,
            };
            if let Some(item) = saved {
                if tab.id == self.data.active_tab_id {
                    active_tab_index = Some(saved_tabs.len());
                }
                saved_tabs.push(item);
            }
        }
        let active_db_connection_id = self.data.active_conn.as_ref().map(|c| c.id.clone());
        let active_db_name = if self.data.current_db.trim().is_empty() {
            None
        } else {
            Some(self.data.current_db.clone())
        };
        let session = WorkspaceSession {
            active_db_connection_id,
            active_db_name,
            tabs: saved_tabs,
            active_tab_index,
            show_home_tab: self.data.show_home_tab,
        };
        save_workspace_session(&session);
    }

    pub fn restore_workspace_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let session = load_workspace_session();
        if session.tabs.is_empty() && session.active_db_connection_id.is_none() {
            return;
        }
        self.restoring_workspace_session = true;
        for saved in session.tabs.into_iter().take(12) {
            match saved {
                SavedWorkspaceTab::LocalTerminal { working_dir } => {
                    self.open_local_terminal_tab(
                        working_dir.map(std::path::PathBuf::from),
                        window,
                        cx,
                    );
                }
                SavedWorkspaceTab::SshTerminal { resource_id } => {
                    if let Some(host) = self
                        .data
                        .ssh_resources
                        .iter()
                        .find(|h| h.id == resource_id)
                        .cloned()
                    {
                        self.open_ssh_tab(host, window, cx);
                    }
                }
                SavedWorkspaceTab::FileManager {
                    protocol,
                    resource_id,
                    path,
                } => match protocol {
                    velodeck_core::storage::FileProtocol::Local => {
                        self.open_local_files_tab(
                            path.map(std::path::PathBuf::from),
                            window,
                            cx,
                        );
                    }
                    velodeck_core::storage::FileProtocol::Sftp => {
                        if let Some(host) = self
                            .data
                            .ssh_resources
                            .iter()
                            .find(|h| h.id == resource_id)
                            .cloned()
                        {
                            self.open_sftp_files_tab(host, path, window, cx);
                        }
                    }
                    velodeck_core::storage::FileProtocol::S3 => {
                        if let Some(store) = self
                            .data
                            .object_storage_resources
                            .iter()
                            .find(|s| s.id == resource_id)
                            .cloned()
                        {
                            self.open_s3_files_tab_at(store, path, window, cx);
                        }
                    }
                },
            }
        }
        if let Some(idx) = session.active_tab_index {
            if let Some(tab_id) = self.data.tabs.get(idx).map(|t| t.id.clone()) {
                self.data.active_tab_id = tab_id;
                self.sync_terminal_telemetry_visibility(cx);
            }
        }
        self.data.show_home_tab = session.show_home_tab && self.has_workspace_sessions();
        if let Some(conn_id) = session.active_db_connection_id {
            if let Some(mut cfg) = self
                .data
                .connections
                .iter()
                .find(|c| c.id == conn_id)
                .cloned()
            {
                if let Some(db) = session.active_db_name {
                    if !db.trim().is_empty() {
                        cfg.database = db;
                    }
                }
                self.connect_with_config(cfg, cx);
            }
        }
        self.restoring_workspace_session = false;
        self.notify_sidebar(cx);
        cx.notify();
    }

}
