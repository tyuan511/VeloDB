use super::*;

impl VeloDbApp {
    pub fn new(rt: TokioHandle, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = load_settings();
        let active_language = crate::i18n::init(&settings.language);
        let portus_migration = velodeck_config::ensure_portus_migrated();
        let connections = load_connections();
        let ssh_resources = load_ssh_resources();
        let object_storage_resources = velodeck_config::load_object_storage_resources();
        let port_forwards = load_port_forwards();
        let shell_snippets = load_shell_snippets();
        let recent_quick_connections = load_recent_quick_connections();
        let connection_groups = velodeck_config::load_all_resource_groups(
            &connections,
            &ssh_resources,
            &object_storage_resources,
        );
        let launcher_view = LauncherViewMode::from_setting(&settings.launcher_view_mode);
        let snippets = load_snippets();
        let favorites = load_favorites();
        let sync_config = load_sync_config();
        crate::bench::record_startup_stage("workspace_config_ready");

        let quick_uri_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "粘贴 DB / ssh:// / sftp:// / s3:// / file:// URI 直连",
                "Paste DB, ssh://, sftp://, s3://, or file:// URI to connect",
            ))
        });
        let launcher_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "搜索数据库、SSH 主机、S3 存储、分组或标签...",
                "Search databases, SSH hosts, S3 storage, groups, or tags...",
            ))
        });
        let group_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "输入分组名称（例如：生产业务、数据仓库、本地开发）",
                "Enter group name (e.g. Production, Analytics, Local Dev)",
            ))
        });
        let sidebar_filter_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("搜索表、集合或键名...", "Search tables, collections, or keys..."))
        });
        let fm_sidebar_filter_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("筛选数据库、SSH、S3…", "Filter DB, SSH, S3…"))
        });
        cx.subscribe(&fm_sidebar_filter_input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.data.fm_sidebar_filter = input.read(cx).value().to_string();
                this.notify_sidebar(cx);
            }
        })
        .detach();
        let where_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入筛选条件…", "Enter filter condition…"))
        });
        let sql_lsp_catalog = Arc::new(RwLock::new(SqlLspCatalog::default()));
        let cmd_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "搜索表名、打开监控、切换连接或执行命令...",
                "Search tables, open monitor, switch connections, or run commands...",
            ))
        });
        let snippet_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "输入片段名称（例如：月活用户统计）",
                "Enter snippet name (e.g. Monthly Active Users)",
            ))
        });
        let snippet_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("搜索代码片段名称或 SQL…", "Search snippets by name or SQL…"))
        });
        cx.subscribe(&snippet_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_modal(cx);
            }
        })
        .detach();
        let sql_result_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("筛选结果…", "Filter results…"))
        });
        cx.subscribe(&sql_result_search_input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                let q = input.read(cx).value().to_string();
                if let Some(ss) = this.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
                    ss.result_search_query = q;
                    ss.vertical_scroll
                        .scroll_to_item(0, gpui::ScrollStrategy::Top);
                }
                this.notify_workspace(cx);
            }
        })
        .detach();
        let inline_cell_input = cx.new(|cx| InputState::new(window, cx));
        cx.subscribe_in(&inline_cell_input, window, |this, input, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::PressEnter { .. } => {
                    this.commit_inline_cell_edit(window, cx);
                }
                InputEvent::Blur => {
                    if !input.focus_handle(cx).is_focused(window) {
                        this.commit_inline_cell_edit_inner(false, window, cx);
                    }
                }
                _ => {}
            }
        })
        .detach();
        let rename_table_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入新的表名...", "Enter new table name..."))
        });
        let create_db_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("例如 analytics", "e.g. analytics"))
        });
        let db_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("搜索数据库…", "Search databases…"))
        });
        let schema_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("搜索 Schema…", "Search schemas…"))
        });
        let columns_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("搜索列名或类型…", "Search columns or types…"))
        });
        let exec_log_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "搜索 SQL、连接、数据库或错误信息…",
                "Search SQL, connection, database, or error…",
            ))
        });
        let row_form_search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("搜索字段名或值…", "Search field name or value…"))
        });
        let row_form_edit_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("输入字段值，回车暂存", "Enter value, press Enter to stage"))
        });
        let grid_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("在当前结果中查找…", "Find in current results…"))
        });
        let page_jump_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("页码", "Page")));
        let import_new_table_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "输入新表名，例如 imported_orders",
                "Enter new table name, e.g. imported_orders",
            ))
        });
        let export_remote_path_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "远端目标路径，如 /exports/table.csv",
                "Remote destination path, e.g. /exports/table.csv",
            ))
        });
        let font_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(tr("搜索已安装字体…", "Search installed fonts…"))
        });
        cx.subscribe(&font_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_modal(cx);
            }
        })
        .detach();
        cx.subscribe(&import_new_table_input, |this, input, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.data.import_state.new_table_name = input.read(cx).value().to_string();
                this.notify_modal(cx);
            }
        })
        .detach();
        cx.subscribe_in(&grid_search_input, window, |this, input, ev: &InputEvent, _, cx| {
            match ev {
                InputEvent::Change => {
                    let q = input.read(cx).value().to_string();
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.grid_search_query = q;
                        ts.grid_search_match_idx = 0;
                    }
                    this.notify_workspace(cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.jump_grid_search_match(true, cx);
                }
                _ => {}
            }
        })
        .detach();
        cx.subscribe_in(&page_jump_input, window, |this, input, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                let raw = input.read(cx).value().to_string();
                this.commit_page_jump(&raw, window, cx);
            }
        })
        .detach();
        cx.subscribe_in(&db_search_input, window, |this, input, ev: &InputEvent, _, cx| {
            match ev {
                InputEvent::Change => this.notify_sidebar(cx),
                InputEvent::PressEnter { .. } if this.data.db_dropdown_open => {
                    let q = input.read(cx).value().to_string();
                    // Enter jumps to the most precise match (exact first).
                    if let Some(target) = this
                        .data
                        .databases
                        .iter()
                        .filter(|db| crate::ui::sidebar::matches_search_query("", db, &q))
                        .min_by_key(|db| crate::ui::sidebar::search_match_rank("", db, &q))
                        .cloned()
                    {
                        this.switch_database(target, cx);
                    }
                }
                _ => {}
            }
        })
        .detach();
        cx.subscribe_in(
            &schema_search_input,
            window,
            |this, input, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => this.notify_sidebar(cx),
                InputEvent::PressEnter { .. } if this.data.schema_dropdown_open => {
                    let q = input.read(cx).value().to_string();
                    // Enter jumps to the most precise match (exact first).
                    if let Some(target) = this
                        .data
                        .schemas
                        .iter()
                        .filter(|sch| crate::ui::sidebar::matches_search_query("", sch, &q))
                        .min_by_key(|sch| crate::ui::sidebar::search_match_rank("", sch, &q))
                        .cloned()
                    {
                        this.refresh_schema(target, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();
        cx.subscribe(&columns_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_modal(cx);
            }
        })
        .detach();
        cx.subscribe(&exec_log_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_modal(cx);
            }
        })
        .detach();
        cx.subscribe(&row_form_search_input, |this, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                this.notify_inspector(cx);
            }
        })
        .detach();
        cx.subscribe_in(&row_form_edit_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.commit_row_form_edit(window, cx);
            }
        })
        .detach();

        // Subscribe to filter, WHERE and command palette inputs
        cx.subscribe_in(
            &launcher_search_input,
            window,
            |this, input, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.data.launcher_search = input.read(cx).value().to_string();
                    cx.notify();
                }
            },
        )
        .detach();

        cx.subscribe_in(
            &group_name_input,
            window,
            |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::PressEnter { .. })
                    && matches!(this.data.active_modal, ActiveModal::ManageGroup { .. })
                {
                    this.submit_group_modal(cx);
                }
            },
        )
        .detach();

        cx.subscribe_in(
            &quick_uri_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. })
                    && (this.data.active_modal == ActiveModal::QuickUriConnect
                        || !this.data.is_connected
                        || this.data.show_home_tab)
                {
                    this.connect_quick_uri(window, cx);
                }
            },
        )
        .detach();

        cx.subscribe_in(
            &sidebar_filter_input,
            window,
            |this, input, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    this.data.sidebar_filter = input.read(cx).value().to_string();
                    this.notify_sidebar(cx);
                }
                InputEvent::PressEnter { .. } => {
                    if matches!(this.active_driver(), DbDriver::Redis | DbDriver::Valkey) {
                        let q = input.read(cx).value().to_string();
                        this.apply_redis_scan_pattern(&q, window, cx);
                    } else {
                        this.open_first_filtered_object(window, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();

        cx.subscribe_in(
            &rename_table_input,
            window,
            |this, _, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. })
                    && matches!(this.data.active_modal, ActiveModal::RenameTable { .. })
                {
                    this.confirm_rename_table(window, cx);
                }
            },
        )
        .detach();

        cx.subscribe_in(
            &create_db_input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    if matches!(
                        this.data.active_modal,
                        ActiveModal::CreateDatabase | ActiveModal::CreateMongoCollection
                    ) {
                        this.notify_modal(cx);
                    }
                }
                InputEvent::PressEnter { .. } => {
                    if matches!(this.data.active_modal, ActiveModal::CreateDatabase) {
                        this.confirm_create_database(window, cx);
                    } else if matches!(this.data.active_modal, ActiveModal::CreateMongoCollection) {
                        this.confirm_create_mongo_collection(window, cx);
                    }
                }
                _ => {}
            },
        )
        .detach();

        cx.subscribe_in(&where_input, window, |this, input, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::Change => {
                    let val = input.read(cx).value().to_string();
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.where_clause = val;
                    }
                    if this.where_autocomplete.suppress_next_change {
                        this.where_autocomplete.suppress_next_change = false;
                    } else if input.focus_handle(cx).is_focused(window) {
                        this.refresh_where_autocomplete(false, cx);
                    } else {
                        this.where_autocomplete.close();
                    }
                    this.notify_workspace(cx);
                }
                InputEvent::Blur => {
                    this.close_where_autocomplete(cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.where_autocomplete.close();
                    this.apply_table_filter(input.read(cx).value().to_string(), cx);
                }
                _ => {}
            }
        })
        .detach();

        cx.subscribe_in(&cmd_search_input, window, |this, input, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::Change => {
                    this.data.cmd_query = input.read(cx).value().to_string();
                    this.data.cmd_selected_idx = 0;
                    this.notify_modal(cx);
                }
                InputEvent::PressEnter { .. } => {
                    if this.data.active_modal == ActiveModal::CommandPalette {
                        this.execute_selected_cmd(window, cx);
                    }
                }
                _ => {}
            }
        })
        .detach();

        cx.observe_window_appearance(window, |this, window, cx| {
            this.sync_component_theme(window, cx);
            cx.notify();
        })
        .detach();

        crate::bench::record_startup_stage("workspace_inputs_ready");
        let blink = gpui_base::input::CursorBlink::default()
            .with_idle_timeout(std::time::Duration::from_secs(10));
        apply_settings_to_component_theme(&settings, window, cx, Some(blink));
        crate::bench::record_startup_stage("workspace_theme_ready");

        let data = AppData {
            is_connected: false,
            connections,
            ssh_resources,
            object_storage_resources,
            port_forwards,
            shell_snippets,
            recent_quick_connections,
            connection_groups,
            launcher_filter: LauncherGroupFilter::All,
            launcher_resource_filter: LauncherResourceFilter::All,
            launcher_driver_filter: None,
            launcher_search: String::new(),
            launcher_view,
            launcher_collapsed_groups: HashSet::new(),
            active_conn: None,
            adapter: None,
            server_version: "PostgreSQL".to_string(),
            rtt_ms: 0,
            sidebar_open: true,
            sidebar_mode: SidebarPaneMode::Auto,
            sidebar_resizing: false,
            inspector_resizing: false,
            sql_split_resizing: None,
            col_resizing: None,
            current_db: "postgres".to_string(),
            databases: vec!["postgres".to_string()],
            db_dropdown_open: false,
            current_schema: "public".to_string(),
            schemas: vec!["public".to_string()],
            schema_dropdown_open: false,
            schema_objects: Arc::default(),
            collapsed_groups: HashSet::new(),
            unified_sidebar_collapsed: HashSet::new(),
            favorites,
            sidebar_filter: String::new(),
            sidebar_favorites_only: false,
            fm_sidebar_filter: String::new(),
            tabs: Vec::new(),
            active_tab_id: String::new(),
            staged_changes: Vec::new(),
            staged_nav_idx: 0,
            drawer_open: false,
            drawer_tab: DrawerTab::Cell,
            inspector_view_mode: InspectorViewMode::Editor,
            inspector_soft_wrap: true,
            inspector_is_null: false,
            row_form_only_modified: false,
            row_form_hide_null: false,
            row_form_editing_col: None,
            monitor_metrics: None,
            monitor_refresh_secs: None,
            monitor_hide_idle: false,
            monitor_armed_terminate_pid: None,
            settings,
            settings_cat: SettingsCategory::General,
            sync_status_msg: sync_config.last_sync_status.clone(),
            sync_config,
            sync_busy: false,
            snippets,
            // The log dialog already reloads from disk when opened. Don't read or
            // migrate potentially large history files on the launch path.
            execution_logs: Vec::new(),
            exec_log_conn_filter: ExecutionLogConnFilter::All,
            exec_log_source_filter: ExecutionLogSourceFilter::All,
            exec_log_only_errors: false,
            exec_log_expanded_idx: None,
            active_modal: ActiveModal::None,
            pending_dangerous_sql: None,
            open_dropdown: None,
            cmd_query: String::new(),
            cmd_selected_idx: 0,
            export_fmt: ExportFormat::Csv,
            export_state: Default::default(),
            import_state: Default::default(),
            new_conn: NewConnForm::default(),
            new_ssh: NewSshForm::default(),
            new_s3: crate::ui::state::NewS3Form::default(),
            show_home_tab: false,
            active_tunnel_ids: HashSet::new(),
            tunnel_errors: std::collections::HashMap::new(),
            terminal_drawer_tab: TerminalDrawerTab::Files,
            terminal_drawer_open: false,
            terminal_drawer_height: 260.0,
            terminal_drawer_resizing: None,
            terminal_broadcast_input: false,
            ctx_menu: ContextMenuState {
                open: false,
                x: 0.0,
                y: 0.0,
                row_idx: 0,
                col_idx: 0,
                is_sql: false,
            },
            header_ctx_menu: HeaderContextMenu::default(),
            sidebar_ctx_menu: SidebarContextMenu::default(),
            tab_ctx_menu: TabContextMenu::default(),
            toast: None,
        };

        let mcp_page = crate::ui::mcp_settings::McpPage::new();
        let weak_app = cx.entity().downgrade();
        let sidebar_view = cx.new(|_| SidebarView {
            app: weak_app.clone(),
        });
        let workspace_view = cx.new(|_| WorkspacePaneView {
            app: weak_app.clone(),
        });
        let inspector_view = cx.new(|_| InspectorView {
            app: weak_app.clone(),
        });
        let modal_view = cx.new(|_| ModalOverlayView { app: weak_app });

        let app = Self {
            sidebar_view,
            workspace_view,
            inspector_view,
            modal_view,
            connection_import: Default::default(),
            create_table_state: None,
            alter_structure_state: None,
            redis_key_state: None,
            mongo_doc_state: None,
            schema_diff_state: None,
            global_search_state: None,
            db_dump_state: None,
            er_diagram_state: None,
            sql_param_state: None,
            last_sql_param_values: std::collections::HashMap::new(),
            recently_closed_tabs: Vec::new(),
            redis_browser: crate::ui::state::RedisBrowserState {
                tree_mode: true,
                string_pretty_json: true,
                ..Default::default()
            },
            export_task: None,
            recent_drivers: crate::config::recent_drivers::RecentDrivers::load(),
            update_state: Default::default(),
            crash_notice: crate::crash::take_pending_crash_notice(),
            rt,
            window_cx: window.to_async(cx),
            sidebar_tree: None,
            sidebar_scroll: gpui::UniformListScrollHandle::new(),
            pending_connection: None,
            mcp_page,
            toast_timer: None,
            monitor_timer: None,
            monitor_refresh_in_flight: false,
            monitor_req_id: 0,
            session_generation: 0,
            focus_handle: cx.focus_handle(),
            data,
            sql_lsp_catalog,
            quick_uri_input,
            launcher_search_input,
            group_name_input,
            sidebar_filter_input,
            fm_sidebar_filter_input,
            where_input,
            where_autocomplete: Default::default(),
            inspector_editor_input: None,
            row_form_search_input,
            row_form_edit_input,
            inspector_cache: Default::default(),
            inspector_tree: Default::default(),
            cmd_search_input,
            snippet_name_input,
            snippet_search_input,
            sql_result_search_input,
            inline_cell_input,
            rename_table_input,
            create_db_input,
            db_search_input,
            schema_search_input,
            columns_search_input,
            exec_log_search_input,
            grid_search_input,
            page_jump_input,
            import_new_table_input,
            export_remote_path_input,
            font_search_input,
            nc_inputs: None,
            new_ssh_inputs: None,
            new_s3_inputs: None,
            terminal_tabs: std::collections::HashMap::new(),
            terminal_tab_subs: std::collections::HashMap::new(),
            file_manager_tabs: std::collections::HashMap::new(),
            file_manager_tab_subs: std::collections::HashMap::new(),
            active_tunnels: std::collections::HashMap::new(),
            terminal_drawer_inputs: crate::ui::terminal::drawers::TerminalDrawerInputs::new(
                window, cx,
            ),
            sync_inputs: None,
            last_rendered_language: active_language,
            restoring_workspace_session: false,
        };
        let mut app = app;
        if let Some(report) = portus_migration {
            if report.hosts_added > 0 || report.tunnels_added > 0 || report.snippets_added > 0 {
                let hosts = report.hosts_added;
                let tunnels = report.tunnels_added;
                let snips = report.snippets_added;
                let msg = if tunnels > 0 {
                    tf!(
                        "已自动迁移 Portus 数据：{hosts} 主机 · {tunnels} 隧道 · {snips} 片段",
                        "Migrated Portus data: {hosts} hosts · {tunnels} tunnels · {snips} snippets"
                    )
                } else {
                    tf!(
                        "已自动迁移 Portus 数据：{hosts} 主机 · {snips} 片段",
                        "Migrated Portus data: {hosts} hosts · {snips} snippets"
                    )
                };
                app.show_toast(msg, cx);
            }
        }
        app.focus_handle.focus(window, cx);
        cx.on_focus_lost(window, |app, window, cx| app.focus_handle.focus(window, cx))
            .detach();
        if app.data.settings.auto_check_updates {
            app.check_updates(cx);
        }
        if app.data.sync_config.enabled
            && app.data.sync_config.auto_sync_on_startup
            && app.data.sync_config.is_configured()
        {
            app.pull_sync_now(true, cx);
        }
        app
    }
}
