use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn load_connection<T: Send + 'static>(
        &mut self,
        kind: ConnectionLoadKind,
        label: String,
        work: impl std::future::Future<Output = crate::adapter::AdapterResult<T>> + Send + 'static,
        on_success: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) {
        // The newest navigation owns the progress indicator and the workspace.
        // Dropping the previous handle also cancels its outstanding catalog reads.
        self.pending_connection.take();
        let task = self.rt.spawn(work);
        let id = task.id();
        let bar_height = if kind.is_sidebar_inline() { 2.5 } else { 4.0 };
        let bar = cx.new(|_| ConnectionProgressBar {
            height: bar_height,
        });
        let spinner = cx.new(|_| LoadingSpinner { size: px(12.0) });
        self.pending_connection = Some(ConnectionLoad {
            kind,
            label,
            bar,
            spinner,
            task: task.abort_handle(),
        });
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let Some(load) = app.pending_connection.take_if(|load| load.task.id() == id) else {
                    return;
                };
                match result {
                    Ok(Ok(value)) => on_success(app, value, cx),
                    Ok(Err(e)) => app.show_toast(
                        tf!("{}失败：{e}", "{} failed: {e}", load.label),
                        cx,
                    ),
                    Err(e) => app.show_toast(
                        tf!("{}失败：{e}", "{} failed: {e}", load.label),
                        cx,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn open_new_window(
        &mut self,
        initial_conn: Option<ConnectionConfig>,
        cx: &mut Context<Self>,
    ) {
        let rt = self.rt.clone();
        cx.defer(move |cx| {
            if let Err(err) = open_workspace_window(cx, rt, initial_conn) {
                eprintln!("Failed to open new VeloDB window: {err}");
            }
        });
    }

    pub fn connect_with_config(&mut self, cfg: ConnectionConfig, cx: &mut Context<Self>) {
        self.open_database(cfg, false, cx);
    }

    pub(in crate::ui) fn open_database(&mut self, cfg: ConnectionConfig, switching: bool, cx: &mut Context<Self>) {
        crate::crash::record_driver(cfg.driver);
        if !self.data.staged_changes.is_empty() {
            self.show_toast(
                tr(
                    "请先提交或丢弃当前连接的暂存修改",
                    "Commit or discard staged changes before switching",
                ),
                cx,
            );
            return;
        }
        if self
            .data
            .tabs
            .iter()
            .any(|t| t.sql_state.as_ref().is_some_and(|s| s.in_tx))
        {
            self.show_toast(
                tr(
                    "请先 COMMIT 或 ROLLBACK 当前未提交事务",
                    "Commit or roll back open transactions before switching",
                ),
                cx,
            );
            return;
        }
        let (kind, label) = if switching {
            (
                ConnectionLoadKind::SwitchDatabase {
                    target_db: cfg.database.clone(),
                },
                tf!("切换数据库 {}", "Switching to database {}", cfg.database),
            )
        } else {
            (
                ConnectionLoadKind::Connect,
                tf!("连接 {}", "Connecting to {}", cfg.name),
            )
        };
        let existing_adapter = if switching {
            self.data.adapter.clone()
        } else {
            None
        };
        let cfg_name_for_title = cfg.name.clone();
        let work = async move {
            let adapter = if let Some(existing) = existing_adapter {
                existing.switch_database(&cfg.database).await?
            } else {
                create_adapter_async(cfg).await?
            };
            let info = if switching {
                None
            } else {
                Some(adapter.test_connection().await?)
            };
            let has_selected_db = !adapter.config().database.trim().is_empty();
            // Run database listing and initial schema object listing concurrently to
            // cut connection wall-clock latency by ~40-50%.
            let fetch_dbs = !switching && (!adapter.driver().is_mysql_family() || !has_selected_db);
            let dbs_fut = async {
                if fetch_dbs {
                    adapter.list_databases().await.unwrap_or_default()
                } else {
                    Vec::new()
                }
            };
            let objects_fut = async {
                if has_selected_db {
                    let schema = if adapter.driver().is_mysql_family() {
                        adapter.config().database.as_str()
                    } else {
                        ""
                    };
                    adapter.list_schema_objects(schema).await
                } else {
                    Ok(SchemaObjects {
                        schemas: Vec::new(),
                        groups: Default::default(),
                    })
                }
            };
            let (databases, objects_res) = tokio::join!(dbs_fut, objects_fut);
            let objects = objects_res?;
            Ok((adapter, info, databases, objects))
        };
        self.load_connection(
            kind,
            label,
            work,
            move |app, (adapter, info, databases, objects), cx| {
                if !app.data.staged_changes.is_empty() {
                    app.show_toast(
                        tr(
                            "请先提交或丢弃当前连接的暂存修改",
                            "Commit or discard staged changes before switching",
                        ),
                        cx,
                    );
                    return;
                }
                if app
                    .data
                    .tabs
                    .iter()
                    .any(|t| t.sql_state.as_ref().is_some_and(|s| s.in_tx))
                {
                    app.show_toast(
                        tr(
                            "请先 COMMIT 或 ROLLBACK 当前未提交事务",
                            "Commit or roll back open transactions before switching",
                        ),
                        cx,
                    );
                    return;
                }
                app.session_generation += 1;
                let cfg = adapter.config();
                let has_selected_db = !cfg.database.trim().is_empty();
                if cfg.driver.is_mysql_family() && has_selected_db {
                    app.data.databases = objects.schemas.clone();
                } else if !switching {
                    app.data.databases = databases;
                    if app.data.databases.is_empty() && has_selected_db {
                        app.data.databases.push(cfg.database.clone());
                    }
                }
                app.data.current_db = if has_selected_db {
                    cfg.database.clone()
                } else {
                    String::new()
                };
                let message = if let Some(info) = info {
                    app.data.rtt_ms = info.rtt_ms;
                    app.data.server_version = info.server_version;
                    tf!(
                        "已连接至 {} ({}ms)",
                        "Connected to {} ({}ms)",
                        cfg.name,
                        info.rtt_ms
                    )
                } else {
                    tf!("已切换数据库：{}", "Switched database: {}", app.data.current_db)
                };
                if !switching {
                    app.record_recent_quick_connection(cfg.clone());
                }
                if switching {
                    // Keep SQL drafts. Results and editable table views belong to the old database.
                    app.data.tabs.retain(|tab| tab.kind != TabKind::Table);
                    app.recently_closed_tabs
                        .retain(|s| !matches!(s, crate::ui::state::ClosedTabSnapshot::Table { .. }));
                    for sql in app
                        .data
                        .tabs
                        .iter_mut()
                        .filter_map(|tab| tab.sql_state.as_mut())
                    {
                        sql.sql_session = None;
                        sql.manual_tx = false;
                        sql.in_tx = false;
                        sql.tx_stmt_count = 0;
                        sql.tx_busy = false;
                        sql.results.clear();
                        sql.result_metas.clear();
                        sql.pinned_results.clear();
                        sql.active_pinned_idx = None;
                        sql.chart_config.x_col = None;
                        sql.chart_config.y_col = None;
                        sql.last_error = None;
                        sql.is_loading = false;
                        sql.loading_started_at = None;
                        sql.active_result_idx = 0;
                        sql.sort_col_idx = None;
                        sql.sort_asc = true;
                        sql.result_search_query.clear();
                        sql.pending_query = None;
                        sql.explainable_sql = None;
                        sql.explain = None;
                        sql.messages.clear();
                        sql.selected_row = None;
                        sql.selected_col_idx = None;
                        sql.col_summary_cache = None;
                        sql.is_loading = false;
                    }
                } else {
                    app.persist_sql_drafts(cx);
                    app.data.tabs.clear();
                    app.recently_closed_tabs.clear();
                    app.sql_param_state = None;
                    app.er_diagram_state = None;
                    app.schema_diff_state = None;
                    app.data_diff_state = None;
                    app.privilege_state = None;
                    app.data.fk_peek = None;
                    app.staged_redo_stack.clear();
                    app.global_search_state = None;
                    app.db_dump_state = None;
                    app.create_table_state = None;
                    app.alter_structure_state = None;
                    app.redis_key_state = None;
                    app.mongo_doc_state = None;
                    app.data.import_state = crate::ui::state::ImportModalState::default();
                    if let Some(handle) = app.export_task.take() {
                        handle.abort();
                    }
                }
                if app.active_tab().is_none() {
                    app.data.active_tab_id.clear();
                }
                app.sql_param_state = None;
                app.monitor_timer = None;
                app.monitor_refresh_in_flight = false;
                app.data.monitor_refresh_secs = None;
                app.data.monitor_armed_terminate_pid = None;
                app.data.monitor_metrics = None;
                app.data.ctx_menu.open = false;
                app.data.header_ctx_menu.open = false;
                app.data.sidebar_ctx_menu.open = false;
                app.data.tab_ctx_menu.open = false;
                app.close_inspector();
                app.data.is_connected = true;
                app.data.active_conn = Some(cfg.clone());
                app.data.active_modal = ActiveModal::None;
                app.nc_inputs = None;
                app.sync_inputs = None;
                app.data.new_conn.editing_id = None;
                app.data.new_conn.source_recent_dsn = None;
                app.data.new_conn.return_to_manager = false;
                let schema = if !has_selected_db {
                    String::new()
                } else if cfg.driver.is_mysql_family() {
                    cfg.database.clone()
                } else {
                    objects.schemas.first().cloned().unwrap_or_default()
                };
                let connected_driver = cfg.driver;
                app.data.adapter = Some(adapter);
                app.set_schema(schema, objects, true);
                if matches!(
                    connected_driver,
                    DbDriver::Redis | DbDriver::Valkey
                ) {
                    app.redis_browser.reset_all();
                    app.load_redis_keys(cx);
                } else {
                    app.redis_browser.reset_all();
                    if !connected_driver.uses_json() {
                        app.prefetch_sql_lsp_columns(cx);
                    }
                }
                if app
                    .active_tab()
                    .is_some_and(|tab| tab.kind == TabKind::Monitor)
                {
                    app.refresh_monitor(cx);
                } else if app
                    .active_tab()
                    .is_some_and(|tab| tab.kind == TabKind::ErDiagram)
                {
                    app.refresh_er_diagram(cx);
                }
                let win_title = if app.data.current_db.is_empty() {
                    format!("VeloDB — {}", cfg_name_for_title)
                } else {
                    format!("VeloDB — {} ({})", cfg_name_for_title, app.data.current_db)
                };
                if !switching {
                    let conn_id_restore = app
                        .data
                        .active_conn
                        .as_ref()
                        .map(|c| c.id.clone())
                        .unwrap_or_default();
                    let this_weak = cx.weak_entity();
                    let _ = app.window_cx.update(|window, cx| {
                        window.set_window_title(&win_title);
                        let _ = this_weak.update(cx, |app, cx| {
                            app.restore_sql_drafts(&conn_id_restore, window, cx);
                        });
                    });
                } else {
                    let this_weak = cx.weak_entity();
                    let _ = app.window_cx.update(|window, cx| {
                        window.set_window_title(&win_title);
                        let _ = this_weak.update(cx, |app, cx| {
                            app.sql_result_search_input
                                .update(cx, |s, cx| s.set_value("", window, cx));
                        });
                    });
                }
                app.show_toast(message, cx);
            },
            cx,
        );
    }

    pub(in crate::ui) fn prefetch_sql_lsp_columns(&self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let tables: Vec<(String, String)> = self
            .data
            .schema_objects
            .values()
            .flat_map(|v| v.iter())
            .filter(|o| {
                matches!(
                    o.object_type,
                    crate::adapter::SchemaObjectType::Table | crate::adapter::SchemaObjectType::View
                )
            })
            .take(25)
            .map(|o| (o.schema.clone(), o.name.clone()))
            .collect();
        if tables.is_empty() {
            return;
        }
        let lsp = self.sql_lsp_catalog.clone();
        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let loaded: Vec<(String, Arc<[crate::adapter::ColumnDef]>)> = rt
                .spawn(async move {
                    let mut out = Vec::new();
                    for (sch, tbl) in tables {
                        if let Ok(st) = adapter.get_table_structure(&sch, &tbl).await {
                            out.push((tbl, st.columns));
                        }
                    }
                    out
                })
                .await
                .unwrap_or_default();
            let _ = this.update(cx, |app, _| {
                if app.session_generation != session {
                    return;
                }
                if let Ok(mut cat) = lsp.write() {
                    for (tbl, cols) in loaded {
                        cat.update_table_columns(&tbl, cols);
                    }
                }
            });
        })
        .detach();
    }

    pub(in crate::ui) fn set_schema(&mut self, schema: String, objects: SchemaObjects, reset_columns: bool) {
        self.data.current_schema = schema;
        self.data.schemas = objects.schemas;
        self.sidebar_tree = None;
        self.data.schema_objects = Arc::new(objects.groups);
        self.data.db_dropdown_open = false;
        self.data.schema_dropdown_open = false;
        if let Ok(mut cat) = self.sql_lsp_catalog.write() {
            if reset_columns {
                cat.columns_by_table.clear();
                cat.columns_by_schema_table.clear();
                for table in self.data.tabs.iter().filter_map(|t| t.table_state.as_ref()) {
                    if table.schema == self.data.current_schema && table.structure.is_some() {
                        cat.update_schema_table_columns(
                            &table.schema,
                            &table.table,
                            Arc::clone(&table.columns),
                        );
                    }
                }
            }
            cat.set_runtime_adapter(
                self.data.adapter.clone(),
                Some(self.rt.clone()),
                self.session_generation,
            );
            cat.update_schema_objects(
                self.data.active_conn.as_ref().unwrap().driver,
                self.data.current_db.clone(),
                self.data.current_schema.clone(),
                self.data.databases.clone(),
                self.data.schemas.clone(),
                Arc::clone(&self.data.schema_objects),
            );
        }
    }

    pub fn disconnect(&mut self, cx: &mut Context<Self>) {
        let has_tx = self
            .data
            .tabs
            .iter()
            .any(|t| t.sql_state.as_ref().is_some_and(|s| s.in_tx));
        if has_tx {
            self.data.pending_tx_action = Some(crate::ui::state::PendingTxAction::Disconnect);
            self.data.active_modal = ActiveModal::ConfirmUncommittedTx;
            cx.notify();
            return;
        }
        self.disconnect_immediate(cx);
    }

    pub(in crate::ui) fn disconnect_immediate(&mut self, cx: &mut Context<Self>) {
        crate::crash::clear_driver();
        self.persist_sql_drafts(cx);
        self.pending_connection.take();
        self.session_generation += 1;
        self.data.is_connected = false;
        self.data.active_conn = None;
        self.data.adapter = None;
        self.data.tabs.clear();
        self.data.active_tab_id.clear();
        self.data.staged_changes.clear();
        self.staged_redo_stack.clear();
        self.data.fk_peek = None;
        self.data_diff_state = None;
        self.privilege_state = None;
        self.recently_closed_tabs.clear();
        self.sql_param_state = None;
        self.last_sql_param_values.clear();
        self.redis_browser.reset_all();
        self.schema_diff_state = None;
        self.global_search_state = None;
        self.db_dump_state = None;
        self.create_table_state = None;
        self.alter_structure_state = None;
        self.redis_key_state = None;
        self.mongo_doc_state = None;
        self.data.import_state = crate::ui::state::ImportModalState::default();
        if let Some(handle) = self.export_task.take() {
            handle.abort();
        }
        self.close_inspector();
        self.data.active_modal = ActiveModal::None;
        self.nc_inputs = None;
        self.sync_inputs = None;
        self.data.monitor_metrics = None;
        self.data.monitor_refresh_secs = None;
        self.data.monitor_armed_terminate_pid = None;
        self.monitor_timer = None;
        self.sql_timer = None;
        self.er_diagram_state = None;
        self.data.current_db.clear();
        self.data.databases.clear();
        self.data.current_schema.clear();
        self.data.schemas.clear();
        self.sidebar_tree = None;
        self.data.schema_objects = Arc::default();
        if let Ok(mut cat) = self.sql_lsp_catalog.write() {
            *cat = SqlLspCatalog::default();
        }
        let _ = self
            .window_cx
            .update(|window, _| window.set_window_title("VeloDB"));
        self.show_toast(tr("已断开连接", "Disconnected"), cx);
    }

    pub fn reconnect_active_connection(&mut self, cx: &mut Context<Self>) {
        let Some(mut cfg) = self.data.active_conn.clone() else {
            return;
        };
        if !self.data.current_db.is_empty() {
            cfg.database = self.data.current_db.clone();
        }
        let session = self.session_generation;
        let rt = self.rt.clone();
        self.show_toast(
            tr(
                "正在重建数据库连接与 SSH 隧道…",
                "Reconnecting database and SSH tunnel…",
            ),
            cx,
        );
        cx.spawn(async move |this, cx| {
            let res: crate::adapter::AdapterResult<(
                Arc<dyn crate::adapter::DatabaseAdapter>,
                crate::adapter::ConnectionTestInfo,
            )> = rt
                .spawn(async move {
                    let adapter = create_adapter_async(cfg).await?;
                    let info = adapter.test_connection().await?;
                    Ok((adapter, info))
                })
                .await
                .map_err(|e| crate::adapter::AdapterError::Connection(e.to_string()))
                .and_then(|r| r);

            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session || !app.data.is_connected {
                    return;
                }
                match res {
                    Ok((adapter, info)) => {
                        app.data.adapter = Some(Arc::clone(&adapter));
                        app.data.rtt_ms = info.rtt_ms;
                        app.data.server_version = info.server_version;
                        for sql in app
                            .data
                            .tabs
                            .iter_mut()
                            .filter_map(|tab| tab.sql_state.as_mut())
                        {
                            sql.sql_session = None;
                            sql.in_tx = false;
                            sql.tx_stmt_count = 0;
                            sql.tx_busy = false;
                        }
                        if let Ok(mut cat) = app.sql_lsp_catalog.write() {
                            cat.set_runtime_adapter(
                                Some(Arc::clone(&adapter)),
                                Some(app.rt.clone()),
                                app.session_generation,
                            );
                        }
                        app.show_toast(
                            tf!(
                                "连接已重建 ({}ms)，所有标签页均已保留",
                                "Reconnected ({}ms); all tabs preserved",
                                info.rtt_ms
                            ),
                            cx,
                        );
                    }
                    Err(e) => {
                        app.show_toast(tf!("重新连接失败：{e}", "Reconnect failed: {e}"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn switch_database(&mut self, db: String, cx: &mut Context<Self>) {
        self.data.db_dropdown_open = false;
        self.data.schema_dropdown_open = false;
        let Some(mut cfg) = self.data.active_conn.clone() else {
            return;
        };
        if cfg.database == db {
            self.pending_connection.take();
            cx.notify();
            return;
        }
        cfg.database = db;
        self.open_database(cfg, true, cx);
    }

    pub fn refresh_schema(&mut self, schema: String, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        self.data.schema_dropdown_open = false;
        self.data.db_dropdown_open = false;
        if self.data.current_db.is_empty() {
            self.load_connection(
                ConnectionLoadKind::RefreshMetadata,
                tr("刷新数据库列表", "Refreshing databases").to_string(),
                async move { adapter.list_databases().await },
                |app, databases, cx| {
                    app.data.databases = databases;
                    app.show_toast(tr("数据库列表已刷新", "Database list refreshed"), cx);
                },
                cx,
            );
            return;
        }
        let (kind, label) = if schema == self.data.current_schema {
            (
                ConnectionLoadKind::RefreshMetadata,
                tf!("刷新 {schema} 的元数据", "Refreshing metadata for {schema}"),
            )
        } else {
            (
                ConnectionLoadKind::SwitchSchema {
                    target_schema: schema.clone(),
                },
                tf!("切换 Schema 至 {schema}", "Switching schema to {schema}"),
            )
        };
        self.load_connection(
            kind,
            label,
            async move {
                let objects = adapter.list_schema_objects(&schema).await?;
                Ok((schema, objects))
            },
            |app, (schema, objects), cx| {
                let changed = app.data.current_schema != schema;
                app.set_schema(schema, objects, changed);
                app.show_toast(tr("元数据已刷新", "Metadata refreshed"), cx);
            },
            cx,
        );
    }

}
