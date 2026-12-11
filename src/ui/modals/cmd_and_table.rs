use super::*;

impl VeloDbApp {
    pub fn render_active_modal(
        &mut self,
        t: &VeloTheme,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.data.active_modal == ActiveModal::Settings
            && self.data.settings_cat == SettingsCategory::Sync
        {
            let _ = self.ensure_sync_inputs(window, cx);
        }
        if matches!(self.data.active_modal, ActiveModal::NewConnection { .. }) {
            let _ = self.ensure_nc_inputs(window, cx);
        }
        if matches!(self.data.active_modal, ActiveModal::NewSshHost) {
            self.ensure_new_ssh_inputs(window, cx);
        }
        if matches!(self.data.active_modal, ActiveModal::NewObjectStorage) {
            self.ensure_new_s3_inputs(window, cx);
        }
        let content: AnyElement = match &self.data.active_modal {
            ActiveModal::None => return div().into_any_element(),
            ActiveModal::CommandPalette => self.modal_cmd_palette(t, cx),
            ActiveModal::ImportConnections => self.modal_connection_import(t, cx),
            ActiveModal::QuickUriConnect => self.modal_quick_uri(t, cx),
            ActiveModal::ManageGroup { renaming } => {
                self.modal_manage_group(renaming.as_deref(), t, cx)
            }
            ActiveModal::ConnectionManager => self.modal_conn_manager(t, cx),
            ActiveModal::NewConnection { step } => self.modal_new_conn(*step, t, cx),
            ActiveModal::NewSshHost => self.modal_new_ssh_host(t, cx),
            ActiveModal::NewObjectStorage => self.modal_new_s3(t, cx),
            ActiveModal::ColumnsPicker => self.modal_columns_picker(t, cx),
            ActiveModal::PreviewSql => self.modal_preview_sql(t, cx),
            ActiveModal::ExportImport { is_import } => self.modal_export_import(*is_import, t, cx),
            ActiveModal::SnippetsManager => self.modal_snippets(t, cx),
            ActiveModal::Settings => self.modal_settings(t, window, cx),
            ActiveModal::RenameTable { schema, table } => {
                self.modal_rename_table(schema, table, t, cx)
            }
            ActiveModal::ConfirmTableAction {
                action,
                schema,
                table,
            } => self.modal_confirm_table_action(*action, schema, table, t, cx),
            ActiveModal::ConfirmDangerousSql => self.modal_confirm_dangerous_sql(t, cx),
            ActiveModal::SqlParameters => self.modal_sql_parameters(t, cx),
            ActiveModal::CreateTable => self.modal_create_table(t, cx),
            ActiveModal::AlterStructure => self.modal_alter_structure(t, cx),
            ActiveModal::RedisKeyEditor => self.modal_redis_key_editor(t, cx),
            ActiveModal::MongoDocEditor => self.modal_mongo_doc_editor(t, cx),
            ActiveModal::SchemaDiff => self.modal_schema_diff(t, cx),
            ActiveModal::GlobalSearch => self.modal_global_search(t, cx),
            ActiveModal::CreateDatabase => self.modal_create_database(t, cx),
            ActiveModal::CreateMongoCollection => self.modal_create_mongo_collection(t, cx),
            ActiveModal::ConfirmDropMongoCollection { collection } => {
                self.modal_confirm_drop_mongo_collection(collection, t, cx)
            }
            ActiveModal::DatabaseDump => self.modal_database_dump(t, cx),
            ActiveModal::ExecutionLog => self.modal_execution_log(t, cx),
        };

        let is_settings = self.data.active_modal == ActiveModal::Settings;
        div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(if is_settings {
                gpui::hsla(0.0, 0.0, 0.0, if t.is_dark { 0.56 } else { 0.34 })
            } else {
                gpui::hsla(0.0, 0.0, 0.0, 0.48)
            })
            .flex()
            .when(is_settings, |d| d.items_center())
            .when(!is_settings, |d| d.items_start().pt(px(56.0)))
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if this.data.open_dropdown.is_some() {
                        this.data.open_dropdown = None;
                        cx.notify();
                    }
                }),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.dismiss_active_modal(cx);
            }))
            .child(content)
            .into_any_element()
    }

    pub(in crate::ui) fn modal_shell(
        &self,
        id: &'static str,
        width: f32,
        title: String,
        body: AnyElement,
        footer: Option<AnyElement>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .w(px(width))
            .max_h(px(720.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border_strong)
            .rounded(px(12.0))
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_click(cx.listener(|_, _, _, cx| {
                cx.stop_propagation();
            }))
            .child(
                div()
                    .px(px(16.0))
                    .py(px(13.0))
                    .border_b_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_lg())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .id("modal-close-x")
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(t.text_2)
                            .hover(|s| s.bg(t.surface_2))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dismiss_active_modal(cx);
                            }))
                            .child(hgi("cancel", 14.0, t.text_2)),
                    ),
            )
            .child(div().flex_1().overflow_y_scrollbar().child(body))
            .when_some(footer, |d, f| {
                d.child(
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .border_t_1()
                        .border_color(t.border)
                        .bg(t.surface_1)
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(f),
                )
            })
            .into_any_element()
    }

    pub fn build_cmd_palette_items(
        &self,
    ) -> Vec<(
        String,
        &'static str,
        Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
    )> {
        let q = self.data.cmd_query.trim().to_string();
        let q_lower = q.to_lowercase();
        let mut items: Vec<(
            String,
            &'static str,
            Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
        )> = Vec::new();

        // 1. Currently open tabs, best matches first.
        let mut tab_items: Vec<(
            u8,
            String,
            &'static str,
            Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
        )> = Vec::new();
        for tab in &self.data.tabs {
            if tab.id == self.data.active_tab_id {
                continue;
            }
            let label = tf!("切换标签页：{}", "Switch Tab: {}", tab.title);
            if !q_lower.is_empty()
                && !label.to_lowercase().contains(&q_lower)
                && !matches_search_query("", &tab.title, &q)
            {
                continue;
            }
            let rank = search_match_rank("", &tab.title, &q);
            let tid = tab.id.clone();
            tab_items.push((
                rank,
                label,
                tr("标签", "Tab"),
                Box::new(move |app, window, cx| app.activate_tab(tid.clone(), window, cx)),
            ));
        }
        tab_items.sort_by_key(|entry| entry.0);
        items.extend(
            tab_items
                .into_iter()
                .map(|(_, label, badge, cb)| (label, badge, cb)),
        );

        // 2. Collect openable objects (tables, views, materialized views), pinning favorites first.
        let mut fav_objects: Vec<(
            u8,
            (String, &'static str, Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>),
        )> = Vec::new();
        let mut other_objects: Vec<(
            u8,
            (String, &'static str, Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>),
        )> = Vec::new();
        for objects in self.data.schema_objects.values() {
            for obj in objects {
                let kind_label = match obj.object_type {
                    SchemaObjectType::Table => tr("数据表", "Table"),
                    SchemaObjectType::View => tr("视图", "View"),
                    SchemaObjectType::MaterializedView => tr("物化视图", "Materialized View"),
                    _ => continue,
                };
                if !matches_search_query(&obj.schema, &obj.name, &q)
                    && !(q.is_empty() || kind_label.to_lowercase().contains(&q_lower))
                {
                    continue;
                }
                let is_fav = self.is_favorite(&obj.schema, &obj.name);
                let sch = obj.schema.clone();
                let name = obj.name.clone();
                let label = if is_fav {
                    tf!("★ {kind_label}：{sch}.{name}", "★ {kind_label}: {sch}.{name}")
                } else {
                    tf!("{kind_label}：{sch}.{name}", "{kind_label}: {sch}.{name}")
                };
                let badge = if is_fav {
                    tr("收藏", "Favorite")
                } else {
                    tr("跳转", "Go to")
                };
                let rank = search_match_rank(&obj.schema, &obj.name, &q);
                let entry: (
                    u8,
                    (String, &'static str, Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>),
                ) = (
                    rank,
                    (
                        label,
                        badge,
                        Box::new(move |app, window, cx| {
                            app.open_table_tab(&sch, &name, None, window, cx)
                        }),
                    ),
                );
                if is_fav {
                    fav_objects.push(entry);
                } else {
                    other_objects.push(entry);
                }
            }
        }
        // Exact matches surface first; only then cap the non-favorite list.
        fav_objects.sort_by_key(|entry| entry.0);
        other_objects.sort_by_key(|entry| entry.0);
        other_objects.truncate(80);
        items.extend(fav_objects.into_iter().map(|(_, entry)| entry));
        items.extend(other_objects.into_iter().map(|(_, entry)| entry));

        // 3. Databases & Schemas switchers (when connected), best matches first.
        if self.data.is_connected && self.data.databases.len() > 1 {
            let mut db_items: Vec<(
                u8,
                String,
                &'static str,
                Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
            )> = Vec::new();
            for db in &self.data.databases {
                if db == &self.data.current_db {
                    continue;
                }
                let label = tf!("切换数据库：{db}", "Switch Database: {db}");
                if q_lower.is_empty()
                    || label.to_lowercase().contains(&q_lower)
                    || matches_search_query("", db, &q)
                {
                    let rank = search_match_rank("", db, &q);
                    let db_c = db.clone();
                    db_items.push((
                        rank,
                        label,
                        tr("切库", "Database"),
                        Box::new(move |app, _, cx| app.switch_database(db_c.clone(), cx)),
                    ));
                }
            }
            db_items.sort_by_key(|entry| entry.0);
            db_items.truncate(40);
            items.extend(
                db_items
                    .into_iter()
                    .map(|(_, label, badge, cb)| (label, badge, cb)),
            );
        }
        let has_schema_picker = self.data.is_connected
            && !self.active_driver().is_mysql_family()
            && !self.active_driver().uses_json()
            && self.data.schemas.len() > 1;
        if has_schema_picker {
            let mut sch_items: Vec<(
                u8,
                String,
                &'static str,
                Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
            )> = Vec::new();
            for sch in &self.data.schemas {
                if sch == &self.data.current_schema {
                    continue;
                }
                let label = tf!("切换 Schema：{sch}", "Switch Schema: {sch}");
                if q_lower.is_empty()
                    || label.to_lowercase().contains(&q_lower)
                    || matches_search_query("", sch, &q)
                {
                    let rank = search_match_rank("", sch, &q);
                    let sch_c = sch.clone();
                    sch_items.push((
                        rank,
                        label,
                        "Schema",
                        Box::new(move |app, _, cx| app.refresh_schema(sch_c.clone(), cx)),
                    ));
                }
            }
            sch_items.sort_by_key(|entry| entry.0);
            items.extend(
                sch_items
                    .into_iter()
                    .map(|(_, label, badge, cb)| (label, badge, cb)),
            );
        }

        // 4. Saved connections switcher, best matches first.
        let active_conn_id = self.data.active_conn.as_ref().map(|c| c.id.as_str());
        {
            let mut conn_items: Vec<(
                u8,
                String,
                &'static str,
                Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
            )> = Vec::new();
            for conn in &self.data.connections {
                if active_conn_id == Some(conn.id.as_str()) {
                    continue;
                }
                let host_display = conn.display_host();
                let label = tf!(
                    "切换连接：{} ({} · {})",
                    "Switch Connection: {} ({} · {})",
                    conn.name,
                    conn.driver.display_name(),
                    host_display,
                );
                if q_lower.is_empty()
                    || label.to_lowercase().contains(&q_lower)
                    || matches_search_query(&host_display, &conn.name, &q)
                {
                    let rank = search_match_rank(&host_display, &conn.name, &q);
                    let conn_c = conn.clone();
                    conn_items.push((
                        rank,
                        label,
                        tr("连接", "Connection"),
                        Box::new(move |app, _, cx| app.connect_with_config(conn_c.clone(), cx)),
                    ));
                }
            }
            conn_items.sort_by_key(|entry| entry.0);
            items.extend(
                conn_items
                    .into_iter()
                    .map(|(_, label, badge, cb)| (label, badge, cb)),
            );
        }

        // 4b. Saved SSH hosts switcher, best matches first.
        {
            let mut ssh_items: Vec<(
                u8,
                String,
                &'static str,
                Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
            )> = Vec::new();
            for host in &self.data.ssh_resources {
                let target_disp = format!("{}@{}:{}", host.username, host.address, host.port);
                let label = tf!(
                    "打开 SSH 终端：{} ({})",
                    "Open SSH Terminal: {} ({})",
                    host.display_title(),
                    target_disp,
                );
                let tag_match = !q_lower.is_empty()
                    && host.tags.iter().any(|t| t.to_lowercase().contains(&q_lower));
                if q_lower.is_empty()
                    || label.to_lowercase().contains(&q_lower)
                    || matches_search_query(&target_disp, &host.name, &q)
                    || tag_match
                {
                    let rank = search_match_rank(&target_disp, &host.name, &q);
                    let host_c = host.clone();
                    ssh_items.push((
                        rank,
                        label,
                        tr("SSH", "SSH"),
                        Box::new(move |app, window, cx| app.open_ssh_tab(host_c.clone(), window, cx)),
                    ));
                    let host_files = host.clone();
                    let sftp_label = tf!(
                        "浏览 SFTP 文件：{} ({})",
                        "Browse SFTP Files: {} ({})",
                        host.display_title(),
                        target_disp,
                    );
                    ssh_items.push((
                        rank.saturating_add(1),
                        sftp_label,
                        tr("SFTP", "SFTP"),
                        Box::new(move |app, window, cx| {
                            app.open_sftp_files_tab(host_files.clone(), None, window, cx)
                        }),
                    ));
                }
            }
            for store in &self.data.object_storage_resources {
                let summary = store.endpoint_summary();
                let label = tf!(
                    "浏览 S3 对象存储：{} ({})",
                    "Browse S3 Bucket: {} ({})",
                    store.display_title(),
                    summary,
                );
                let tag_match = !q_lower.is_empty()
                    && store.tags.iter().any(|t| t.to_lowercase().contains(&q_lower));
                if q_lower.is_empty()
                    || label.to_lowercase().contains(&q_lower)
                    || matches_search_query(&summary, &store.name, &q)
                    || tag_match
                {
                    let rank = search_match_rank(&summary, &store.name, &q);
                    let store_c = store.clone();
                    ssh_items.push((
                        rank,
                        label,
                        tr("S3", "S3"),
                        Box::new(move |app, window, cx| {
                            app.open_s3_files_tab(store_c.clone(), window, cx)
                        }),
                    ));
                }
            }
            ssh_items.sort_by_key(|entry| entry.0);
            items.extend(
                ssh_items
                    .into_iter()
                    .map(|(_, label, badge, cb)| (label, badge, cb)),
            );
        }

        // 4c. Saved Shell Snippets, best matches first.
        {
            let mut snip_items: Vec<(
                u8,
                String,
                &'static str,
                Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
            )> = Vec::new();
            for snip in &self.data.shell_snippets {
                let label = tf!(
                    "执行终端片段：{} ({})",
                    "Run Shell Snippet: {} ({})",
                    snip.name,
                    snip.command,
                );
                let tag_match = !q_lower.is_empty()
                    && (snip.group.to_lowercase().contains(&q_lower)
                        || snip.tags.iter().any(|t| t.to_lowercase().contains(&q_lower)));
                if q_lower.is_empty()
                    || label.to_lowercase().contains(&q_lower)
                    || matches_search_query(&snip.command, &snip.name, &q)
                    || tag_match
                {
                    let rank = search_match_rank(&snip.command, &snip.name, &q);
                    let snip_c = snip.clone();
                    snip_items.push((
                        rank,
                        label,
                        tr("片段", "Snippet"),
                        Box::new(move |app, window, cx| {
                            app.run_shell_snippet_in_terminal(snip_c.clone(), window, cx);
                        }),
                    ));
                }
            }
            snip_items.sort_by_key(|entry| entry.0);
            items.extend(
                snip_items
                    .into_iter()
                    .map(|(_, label, badge, cb)| (label, badge, cb)),
            );
        }

        let mut cmd_items: Vec<(
            String,
            &'static str,
            Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>,
        )> = Vec::new();
        if self.has_workspace_sessions() {
            cmd_items.push((
                tr("主页 / 资源工作台 (⌘0)", "Home / Resources (⌘0)").into(),
                tr("工作台", "Home"),
                Box::new(|app, window, cx| app.toggle_home_tab(window, cx)),
            ));
        }
        cmd_items.push((
            tr("打开文件管理 (⌘⌥F)", "Open File Manager (⌘⌥F)").into(),
            tr("文件", "Files"),
            Box::new(|app, window, cx| app.open_local_files_tab(None, window, cx)),
        ));
        cmd_items.push((
            tr("新建 S3 / 对象存储…", "New Object Storage (S3)…").into(),
            tr("S3", "S3"),
            Box::new(|app, window, cx| app.open_new_s3_modal(window, cx)),
        ));
        cmd_items.push((
            tr("新建本地终端 (⌘⌥T)", "New Local Terminal (⌘⌥T)").into(),
            tr("终端", "Terminal"),
            Box::new(|app, window, cx| app.open_local_terminal_tab(None, window, cx)),
        ));
        cmd_items.push((
            tr("切换终端广播输入", "Toggle Terminal Broadcast Input").into(),
            tr("终端", "Terminal"),
            Box::new(|app, _, cx| app.toggle_terminal_broadcast(cx)),
        ));
        cmd_items.push((
            tr("新建 SSH 主机…", "New SSH Host…").into(),
            tr("SSH", "SSH"),
            Box::new(|app, window, cx| app.open_new_ssh_host_modal(window, cx)),
        ));
        cmd_items.push((
            tr("导入 ~/.ssh/config 主机", "Import Hosts from ~/.ssh/config").into(),
            tr("导入", "Import"),
            Box::new(|app, _, cx| app.import_ssh_config_action(cx)),
        ));
        if self.data.is_connected {
            cmd_items.push((
                tr("新建 SQL 查询标签页 (⌘T)", "New SQL Query Tab (⌘T)").into(),
                tr("查询", "Query"),
                Box::new(|app, window, cx| app.add_sql_tab(window, cx)),
            ));
            if !self.active_driver().uses_json() {
                cmd_items.push((
                    tr("全局跨表数据搜索 (⌘⇧F)", "Global Cross-Table Data Search (⌘⇧F)").into(),
                    tr("搜索", "Search"),
                    Box::new(|app, window, cx| app.open_global_search_modal(window, cx)),
                ));
                cmd_items.push((
                    tr("表结构差异对比 (Schema Diff)…", "Schema Diff…").into(),
                    tr("对比", "Diff"),
                    Box::new(|app, window, cx| app.open_schema_diff_modal(None, window, cx)),
                ));
            }
            if self.active_driver().supports_monitor() {
                cmd_items.push((
                    tr("打开实时监控", "Open Live Monitor").into(),
                    tr("监控", "Monitor"),
                    Box::new(|app, _, cx| app.open_monitor_tab(cx)),
                ));
            }
            if !self.active_driver().uses_json() {
                cmd_items.push((
                    tr("打开表关系 ER 图 (Schema Visualizer)", "Open ER Diagram (Schema Visualizer)").into(),
                    tr("关系图", "ER Diagram"),
                    Box::new(|app, window, cx| {
                        app.open_er_diagram_tab(window, cx);
                    }),
                ));
                cmd_items.push((
                    tr("整库 / 多表 SQL 备份导出 (.sql)…", "Export Database / Tables SQL Dump (.sql)…").into(),
                    tr("备份", "Dump"),
                    Box::new(|app, window, cx| {
                        app.open_db_dump_modal(crate::ui::state::DbDumpMode::Export, window, cx);
                    }),
                ));
                cmd_items.push((
                    tr("导入执行 .sql 脚本文件…", "Import & Execute .sql Script…").into(),
                    tr("导入", "Import"),
                    Box::new(|app, window, cx| {
                        app.open_db_dump_modal(crate::ui::state::DbDumpMode::ImportScript, window, cx);
                    }),
                ));
            }
            if self.active_driver().supports_ddl()
                && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only)
            {
                cmd_items.push((
                    tr("新建数据表…", "Create Table…").into(),
                    tr("建表", "DDL"),
                    Box::new(|app, window, cx| app.open_create_table_modal(window, cx)),
                ));
                cmd_items.push((
                    tr("从文件导入为新表 (CSV / JSON / XLSX)…", "Import File as New Table (CSV / JSON / XLSX)…").into(),
                    tr("导入", "Import"),
                    Box::new(|app, window, cx| app.open_import_new_table_modal(window, cx)),
                ));
                if self.active_driver().can_switch_database() {
                    cmd_items.push((
                        tr("新建数据库…", "Create Database…").into(),
                        tr("建库", "DDL"),
                        Box::new(|app, window, cx| app.open_create_database_modal(window, cx)),
                    ));
                }
            }
            cmd_items.push((
                tr("切换侧栏显示 (⌘B)", "Toggle Sidebar (⌘B)").into(),
                tr("布局", "Layout"),
                Box::new(|app, _, cx| app.toggle_sidebar(cx)),
            ));
            cmd_items.push((
                tr("切换右侧检视器 (⌘J)", "Toggle Inspector (⌘J)").into(),
                tr("布局", "Layout"),
                Box::new(|app, window, cx| app.toggle_inspector(window, cx)),
            ));
            if !self.recently_closed_tabs.is_empty() {
                cmd_items.push((
                    tr("重新打开最近关闭的标签页 (⌘⇧T)", "Reopen Recently Closed Tab (⌘⇧T)").into(),
                    tr("标签", "Tab"),
                    Box::new(|app, window, cx| app.reopen_last_closed_tab(window, cx)),
                ));
            }
            if let Some(kind) = self.active_tab().map(|t| t.kind) {
                if matches!(kind, crate::ui::state::TabKind::Table | crate::ui::state::TabKind::Sql) {
                    let target = if kind == crate::ui::state::TabKind::Table {
                        crate::ui::state::ExportTarget::Table
                    } else {
                        crate::ui::state::ExportTarget::SqlResult
                    };
                    cmd_items.push((
                        tr("导出当前表 / 查询结果…", "Export Current Table / Query Result…").into(),
                        tr("导出", "Export"),
                        Box::new(move |app, _, cx| app.open_export_modal(target, cx)),
                    ));
                }
            }
        }
        cmd_items.push((
            tr("全局执行日志 (⌘⇧H)", "Global Execution Log (⌘⇧H)").into(),
            tr("日志", "Logs"),
            Box::new(|app, window, cx| {
                app.open_execution_log_modal(window, cx);
            }),
        ));
        cmd_items.push((
            tr("查看本地 MCP 服务配置", "Local MCP Server Settings").into(),
            "MCP",
            Box::new(|app, _, cx| {
                app.open_mcp_settings(cx);
            }),
        ));
        cmd_items.push((
            tr("打开偏好设置 (⌘,)", "Open Preferences (⌘,)").into(),
            tr("设置", "Settings"),
            Box::new(|app, _, cx| {
                app.data.active_modal = ActiveModal::Settings;
                cx.notify();
            }),
        ));
        cmd_items.push((
            tr("云端配置同步 (S3 / WebDAV)", "Cloud Sync Settings (S3 / WebDAV)").into(),
            tr("同步", "Sync"),
            Box::new(|app, _, cx| {
                app.data.settings_cat = SettingsCategory::Sync;
                app.data.active_modal = ActiveModal::Settings;
                cx.notify();
            }),
        ));
        cmd_items.push((
            tr("新建数据库连接 (⌘⇧N)…", "New Database Connection (⌘⇧N)…").into(),
            tr("连接", "Connection"),
            Box::new(|app, window, cx| {
                app.open_new_connection_modal(window, cx);
            }),
        ));
        cmd_items.push((
            tr("新建独立工作窗口 (⌘N)", "New Window (⌘N)").into(),
            tr("窗口", "Window"),
            Box::new(|app, _, cx| {
                app.open_new_window(None, cx);
            }),
        ));
        cmd_items.push((
            tr("切换界面语言：English", "Switch Language: 简体中文").into(),
            tr("语言", "Language"),
            Box::new(|app, window, cx| {
                let next = if crate::i18n::is_en() { "zh-CN" } else { "en" };
                app.apply_language_preference(next, window, cx);
                app.show_toast(
                    tr("界面语言已切换为简体中文", "Language switched to English"),
                    cx,
                );
            }),
        ));
        cmd_items.push((
            tr("切换浅色 / 深色 / 跟随系统主题", "Cycle Theme (Light / Dark / System)").into(),
            tr("外观", "Theme"),
            Box::new(|app, window, cx| {
                app.data.settings.theme = match app.data.settings.theme.as_str() {
                    "system" => "light",
                    "light" => "dark",
                    _ => "system",
                }
                .to_string();
                app.sync_component_theme(window, cx);
                save_settings(&app.data.settings);
                let theme_label = match app.data.settings.theme.as_str() {
                    "light" => tr("浅色", "Light"),
                    "dark" => tr("深色", "Dark"),
                    _ => tr("跟随系统", "System"),
                };
                app.show_toast(
                    tf!("主题已切换：{theme_label}", "Theme switched to {theme_label}"),
                    cx,
                );
            }),
        ));
        if self.data.is_connected {
            cmd_items.push((
                tr("重新连接当前数据库（重建 SSH 隧道）", "Reconnect Database (Rebuild SSH Tunnel)").into(),
                tr("连接", "Connection"),
                Box::new(|app, _, cx| app.reconnect_active_connection(cx)),
            ));
            cmd_items.push((
                tr("断开连接并返回首页", "Disconnect and Return to Home").into(),
                tr("连接", "Connection"),
                Box::new(|app, _, cx| app.disconnect(cx)),
            ));
        }

        let mut matched_cmds: Vec<(
            u8,
            (String, &'static str, Box<dyn Fn(&mut Self, &mut gpui::Window, &mut Context<Self>)>),
        )> = cmd_items
            .into_iter()
            .filter(|(label, tag, _)| {
                q_lower.is_empty()
                    || label.to_lowercase().contains(&q_lower)
                    || tag.to_lowercase().contains(&q_lower)
            })
            .map(|entry| (search_match_rank("", &entry.0, &q), entry))
            .collect();
        matched_cmds.sort_by_key(|entry| entry.0);
        items.extend(matched_cmds.into_iter().map(|(_, entry)| entry));
        items
    }

    pub(super) fn modal_rename_table(
        &self,
        schema: &str,
        table: &str,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let new_preview = self.rename_table_input.read(cx).value().trim().to_string();
        let preview_target = if new_preview.is_empty() {
            table
        } else {
            new_preview.as_str()
        };
        let sql_preview =
            build_rename_table_sql(self.active_driver(), schema, table, preview_target);

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.text_2)
                    .child(tf!(
                        "为表 {schema}.{table} 输入新名称：",
                        "Enter a new name for {schema}.{table}:"
                    )),
            )
            .child(input_frame(&self.rename_table_input, t))
            .child(sql_preview_box(
                tr("将执行的 SQL：", "SQL to execute:"),
                sql_preview,
                false,
                t,
                cx,
            ))
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                dialog_button("rename-table-cancel", tr("取消", "Cancel"), false, t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    }),
                ),
            )
            .child(
                dialog_button("rename-table-confirm", tr("确认重命名", "Rename"), true, t).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.confirm_rename_table(window, cx);
                    }),
                ),
            )
            .into_any_element();

        self.modal_shell(
            "rename-table-modal",
            460.0,
            tf!("重命名表 · {table}", "Rename Table · {table}"),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub(super) fn modal_create_database(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let name = self.create_db_input.read(cx).value().trim().to_string();
        let preview = if name.is_empty() {
            tr("-- 请输入数据库名称", "-- Enter database name").to_string()
        } else {
            format!(
                "CREATE DATABASE {};",
                self.active_driver().quote_ident(&name)
            )
        };
        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(labeled_input(
                tr("新数据库名称", "New Database Name"),
                &self.create_db_input,
                t,
            ))
            .child(
                div()
                    .p(px(8.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(preview),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .gap(px(8.0))
            .child(
                dialog_button("create-db-cancel", tr("取消", "Cancel"), false, t).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.focus_handle.focus(window, cx);
                        cx.notify();
                    }),
                ),
            )
            .child(
                dialog_button("create-db-confirm", tr("创建并切换", "Create & Switch"), true, t).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.confirm_create_database(window, cx);
                    }),
                ),
            )
            .into_any_element();

        self.modal_shell(
            "create-database-modal",
            440.0,
            tr("新建数据库", "Create Database").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub(super) fn modal_confirm_table_action(
        &self,
        action: TableDangerAction,
        schema: &str,
        table: &str,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (title, desc, confirm_label) = match action {
            TableDangerAction::Truncate => (
                tf!("清空表 · {table}", "Truncate Table · {table}"),
                tf!(
                    "此操作将永久清空表 {schema}.{table} 中的所有数据行且不可撤销。",
                    "This will permanently delete all rows from {schema}.{table}. This action cannot be undone."
                ),
                tr("确认清空", "Truncate"),
            ),
            TableDangerAction::Drop => (
                tf!("删除表 · {table}", "Drop Table · {table}"),
                tf!(
                    "此操作将永久删除表 {schema}.{table} 及其全部数据与索引，且不可撤销。",
                    "This will permanently drop table {schema}.{table} along with all its data and indexes. This action cannot be undone."
                ),
                tr("确认删除 (DROP TABLE)", "Drop Table (DROP TABLE)"),
            ),
        };
        let sql_preview = build_danger_table_sql(self.active_driver(), action, schema, table);
        let sch_exec = schema.to_string();
        let tbl_exec = table.to_string();

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(alert_banner(true, desc, t))
            .child(sql_preview_box(
                tr("将执行的 SQL：", "SQL to execute:"),
                sql_preview,
                true,
                t,
                cx,
            ))
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                dialog_button("danger-table-cancel", tr("取消", "Cancel"), false, t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    }),
                ),
            )
            .child(
                danger_solid_btn("danger-table-confirm", confirm_label, t).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.execute_table_danger_action(
                            action,
                            sch_exec.clone(),
                            tbl_exec.clone(),
                            cx,
                        );
                    },
                )),
            )
            .into_any_element();

        self.modal_shell(
            "confirm-table-action-modal",
            480.0,
            title,
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub fn execute_selected_cmd(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let items = self.build_cmd_palette_items();
        if items.is_empty() {
            return;
        }
        let idx = self.data.cmd_selected_idx.min(items.len() - 1);
        let (_, _, act) = items.into_iter().nth(idx).unwrap();
        self.data.active_modal = ActiveModal::None;
        act(self, window, cx);
    }

}
