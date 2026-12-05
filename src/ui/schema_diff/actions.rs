use super::*;

impl VeloDbApp {
    pub fn open_schema_diff_modal(
        &mut self,
        initial_source: Option<(String, String)>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active_adapter) = self.data.adapter.clone() else {
            self.show_toast(tr("请先连接数据库", "Connect to a database first"), cx);
            return;
        };
        let tables = extract_tables(&self.data.schema_objects);

        let mut connections: Vec<ConnectionConfig> = Vec::new();
        let active_cfg = self
            .data
            .active_conn
            .clone()
            .unwrap_or_else(|| active_adapter.config().clone());
        connections.push(active_cfg.clone());
        for c in &self.data.connections {
            if !c.driver.uses_json() && !connections.iter().any(|x| x.id == c.id) {
                connections.push(c.clone());
            }
        }

        if tables.len() < 2 && self.data.databases.len() < 2 && connections.len() < 2 {
            self.show_toast(
                tr(
                    "当前库中至少需要 2 张表（或存在其他库/连接）才能进行结构对比",
                    "Need at least 2 tables (or another database/connection) to compare schemas",
                ),
                cx,
            );
            return;
        }

        let source_table = initial_source.or_else(|| tables.first().cloned());
        let target_table = pick_matching_table(&tables, source_table.as_ref(), true);

        let make_side = |selected_table: Option<(String, String)>| SchemaDiffSide {
            conn_id: active_cfg.id.clone(),
            conn_name: active_cfg.name.clone(),
            driver: active_cfg.driver,
            database: self.data.current_db.clone(),
            databases: self.data.databases.clone(),
            tables: tables.clone(),
            selected_table,
            adapter: Some(active_adapter.clone()),
            loading_meta: false,
            meta_error: None,
            meta_req_id: 0,
        };

        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("搜索…", "Search…")));
        cx.subscribe_in(&search_input, window, |this, _, ev: &InputEvent, _, cx| {
            match ev {
                InputEvent::Change => {
                    if let Some(st) = this.schema_diff_state.as_mut() {
                        st.picker_highlight = 0;
                    }
                    this.notify_modal(cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm_highlighted_schema_diff_item(cx);
                }
                _ => {}
            }
        })
        .detach();

        self.data.open_dropdown = None;
        self.schema_diff_state = Some(SchemaDiffState {
            connections,
            source: make_side(source_table),
            target: make_side(target_table),
            search_input,
            picker_highlight: 0,
            full_db_mode: false,
            db_tables: Vec::new(),
            selected_db_table: None,
            show_unchanged_tables: false,
            items: Vec::new(),
            migration_sql: String::new(),
            busy: false,
            compared: false,
            error: None,
            req_id: 0,
        });
        self.data.active_modal = ActiveModal::SchemaDiff;
        self.run_schema_diff(cx);
        cx.notify();
    }

    pub(super) fn schema_diff_active_picker(&self) -> Option<SchemaDiffPickerKind> {
        if self.data.active_modal != ActiveModal::SchemaDiff {
            return None;
        }
        match self.data.open_dropdown {
            Some(SD_SRC_CONN) => Some(SchemaDiffPickerKind::Connection { is_source: true }),
            Some(SD_DST_CONN) => Some(SchemaDiffPickerKind::Connection { is_source: false }),
            Some(SD_SRC_DB) => Some(SchemaDiffPickerKind::Database { is_source: true }),
            Some(SD_DST_DB) => Some(SchemaDiffPickerKind::Database { is_source: false }),
            Some(SD_SRC_TABLE) => Some(SchemaDiffPickerKind::Table { is_source: true }),
            Some(SD_DST_TABLE) => Some(SchemaDiffPickerKind::Table { is_source: false }),
            _ => None,
        }
    }

    pub(super) fn schema_diff_picker_len(&self, kind: SchemaDiffPickerKind, cx: &gpui::App) -> usize {
        let Some(st) = self.schema_diff_state.as_ref() else {
            return 0;
        };
        let query = st.search_input.read(cx).value();
        match kind {
            SchemaDiffPickerKind::Connection { .. } => st
                .connections
                .iter()
                .filter(|c| {
                    matches_search_query("", &c.name, &query)
                        || matches_search_query("", c.driver.display_name(), &query)
                        || matches_search_query("", &c.database, &query)
                })
                .count(),
            SchemaDiffPickerKind::Database { is_source } => {
                let side = if is_source { &st.source } else { &st.target };
                side.databases
                    .iter()
                    .filter(|db| matches_search_query("", db, &query))
                    .count()
            }
            SchemaDiffPickerKind::Table { is_source } => {
                let side = if is_source { &st.source } else { &st.target };
                filter_tables(&side.tables, &query).len()
            }
        }
    }

    pub(super) fn select_schema_diff_connection(
        &mut self,
        is_source: bool,
        conn: ConnectionConfig,
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        let is_active_conn = self
            .data
            .active_conn
            .as_ref()
            .is_some_and(|ac| ac.id == conn.id);
        if is_active_conn {
            if let Some(active_adapter) = self.data.adapter.clone() {
                let tables = extract_tables(&self.data.schema_objects);
                let active_db = self.data.current_db.clone();
                let active_dbs = self.data.databases.clone();
                if let Some(st) = self.schema_diff_state.as_mut() {
                    let (other_conn, other_db, other_tbl) = if is_source {
                        (
                            st.target.conn_id.clone(),
                            st.target.database.clone(),
                            st.target.selected_table.clone(),
                        )
                    } else {
                        (
                            st.source.conn_id.clone(),
                            st.source.database.clone(),
                            st.source.selected_table.clone(),
                        )
                    };
                    let same_scope = other_conn == conn.id && other_db == active_db;
                    let selected_table =
                        pick_matching_table(&tables, other_tbl.as_ref(), same_scope);
                    let side = if is_source {
                        &mut st.source
                    } else {
                        &mut st.target
                    };
                    side.meta_req_id = side.meta_req_id.wrapping_add(1);
                    side.conn_id = conn.id;
                    side.conn_name = conn.name;
                    side.driver = conn.driver;
                    side.database = active_db;
                    side.databases = active_dbs;
                    side.tables = tables;
                    side.selected_table = selected_table;
                    side.adapter = Some(active_adapter);
                    side.loading_meta = false;
                    side.meta_error = None;
                }
                self.run_schema_diff(cx);
                return;
            }
        }

        let meta_req_id = {
            let Some(st) = self.schema_diff_state.as_mut() else {
                return;
            };
            st.items.clear();
            st.migration_sql.clear();
            st.compared = false;
            st.error = None;
            let side = if is_source {
                &mut st.source
            } else {
                &mut st.target
            };
            side.meta_req_id = side.meta_req_id.wrapping_add(1);
            side.conn_id = conn.id.clone();
            side.conn_name = conn.name.clone();
            side.driver = conn.driver;
            side.database = conn.database.clone();
            side.databases.clear();
            side.tables.clear();
            side.selected_table = None;
            side.adapter = None;
            side.loading_meta = true;
            side.meta_error = None;
            side.meta_req_id
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let adapter = create_adapter_async(conn).await?;
                    load_adapter_db_tables(adapter, None).await
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let mut should_diff = false;
                if let Some(st) = app.schema_diff_state.as_mut() {
                    let (other_conn, other_db, other_tbl) = if is_source {
                        (
                            st.target.conn_id.clone(),
                            st.target.database.clone(),
                            st.target.selected_table.clone(),
                        )
                    } else {
                        (
                            st.source.conn_id.clone(),
                            st.source.database.clone(),
                            st.source.selected_table.clone(),
                        )
                    };
                    let side = if is_source {
                        &mut st.source
                    } else {
                        &mut st.target
                    };
                    if side.meta_req_id != meta_req_id {
                        return;
                    }
                    side.loading_meta = false;
                    match res {
                        Ok(Ok((adapter, cur_db, databases, tables))) => {
                            let same_scope =
                                other_conn == side.conn_id && other_db == cur_db;
                            side.database = cur_db;
                            side.databases = databases;
                            side.selected_table =
                                pick_matching_table(&tables, other_tbl.as_ref(), same_scope);
                            side.tables = tables;
                            side.adapter = Some(adapter);
                            side.meta_error = None;
                            should_diff = true;
                        }
                        Ok(Err(e)) => {
                            side.meta_error = Some(tf!("连接失败：{e}", "Connection failed: {e}"))
                        }
                        Err(e) => {
                            side.meta_error = Some(tf!("连接失败：{e}", "Connection failed: {e}"))
                        }
                    }
                }
                if should_diff {
                    app.run_schema_diff(cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn select_schema_diff_database(
        &mut self,
        is_source: bool,
        db: String,
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        let (base_adapter, meta_req_id) = {
            let Some(st) = self.schema_diff_state.as_mut() else {
                return;
            };
            st.items.clear();
            st.migration_sql.clear();
            st.compared = false;
            st.error = None;
            let side = if is_source {
                &mut st.source
            } else {
                &mut st.target
            };
            let Some(adapter) = side.adapter.clone() else {
                return;
            };
            side.meta_req_id = side.meta_req_id.wrapping_add(1);
            side.database = db.clone();
            side.tables.clear();
            side.selected_table = None;
            side.loading_meta = true;
            side.meta_error = None;
            (adapter, side.meta_req_id)
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { load_adapter_db_tables(base_adapter, Some(db)).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let mut should_diff = false;
                if let Some(st) = app.schema_diff_state.as_mut() {
                    let (other_conn, other_db, other_tbl) = if is_source {
                        (
                            st.target.conn_id.clone(),
                            st.target.database.clone(),
                            st.target.selected_table.clone(),
                        )
                    } else {
                        (
                            st.source.conn_id.clone(),
                            st.source.database.clone(),
                            st.source.selected_table.clone(),
                        )
                    };
                    let side = if is_source {
                        &mut st.source
                    } else {
                        &mut st.target
                    };
                    if side.meta_req_id != meta_req_id {
                        return;
                    }
                    side.loading_meta = false;
                    match res {
                        Ok(Ok((adapter, cur_db, databases, tables))) => {
                            let same_scope =
                                other_conn == side.conn_id && other_db == cur_db;
                            side.database = cur_db;
                            if !databases.is_empty() {
                                side.databases = databases;
                            }
                            side.selected_table =
                                pick_matching_table(&tables, other_tbl.as_ref(), same_scope);
                            side.tables = tables;
                            side.adapter = Some(adapter);
                            side.meta_error = None;
                            should_diff = true;
                        }
                        Ok(Err(e)) => {
                            side.meta_error =
                                Some(tf!("切换库失败：{e}", "Failed to switch database: {e}"))
                        }
                        Err(e) => {
                            side.meta_error =
                                Some(tf!("切换库失败：{e}", "Failed to switch database: {e}"))
                        }
                    }
                }
                if should_diff {
                    app.run_schema_diff(cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(super) fn select_schema_diff_table(
        &mut self,
        is_source: bool,
        table: (String, String),
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        if let Some(st) = self.schema_diff_state.as_mut() {
            if is_source {
                st.source.selected_table = Some(table);
            } else {
                st.target.selected_table = Some(table);
            }
        }
        self.run_schema_diff(cx);
    }

    pub(super) fn confirm_highlighted_schema_diff_item(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.schema_diff_active_picker() else {
            return;
        };
        let Some(st) = self.schema_diff_state.as_ref() else {
            return;
        };
        let query = st.search_input.read(cx).value();
        let highlight = st.picker_highlight;

        match kind {
            SchemaDiffPickerKind::Connection { is_source } => {
                let filtered: Vec<ConnectionConfig> = st
                    .connections
                    .iter()
                    .filter(|c| {
                        matches_search_query("", &c.name, &query)
                            || matches_search_query("", c.driver.display_name(), &query)
                            || matches_search_query("", &c.database, &query)
                    })
                    .cloned()
                    .collect();
                if let Some(conn) = filtered.get(highlight.min(filtered.len().saturating_sub(1))) {
                    self.select_schema_diff_connection(is_source, conn.clone(), cx);
                }
            }
            SchemaDiffPickerKind::Database { is_source } => {
                let side = if is_source { &st.source } else { &st.target };
                let filtered: Vec<String> = side
                    .databases
                    .iter()
                    .filter(|db| matches_search_query("", db, &query))
                    .cloned()
                    .collect();
                if let Some(db) = filtered.get(highlight.min(filtered.len().saturating_sub(1))) {
                    self.select_schema_diff_database(is_source, db.clone(), cx);
                }
            }
            SchemaDiffPickerKind::Table { is_source } => {
                let side = if is_source { &st.source } else { &st.target };
                let filtered = filter_tables(&side.tables, &query);
                if let Some(tbl) = filtered.get(highlight.min(filtered.len().saturating_sub(1))) {
                    self.select_schema_diff_table(is_source, tbl.clone(), cx);
                }
            }
        }
    }

    pub(in crate::ui) fn handle_schema_diff_picker_key(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(kind) = self.schema_diff_active_picker() else {
            return false;
        };
        match key {
            "down" => {
                let len = self.schema_diff_picker_len(kind, cx);
                if len > 0 {
                    if let Some(st) = self.schema_diff_state.as_mut() {
                        st.picker_highlight = (st.picker_highlight + 1) % len;
                    }
                    cx.notify();
                }
                true
            }
            "up" => {
                let len = self.schema_diff_picker_len(kind, cx);
                if len > 0 {
                    if let Some(st) = self.schema_diff_state.as_mut() {
                        st.picker_highlight = (st.picker_highlight + len - 1) % len;
                    }
                    cx.notify();
                }
                true
            }
            "enter" => {
                self.confirm_highlighted_schema_diff_item(cx);
                true
            }
            "escape" => {
                self.data.open_dropdown = None;
                cx.notify();
                true
            }
            _ => false,
        }
    }

    pub(super) fn run_schema_diff(&mut self, cx: &mut Context<Self>) {
        if self
            .schema_diff_state
            .as_ref()
            .is_some_and(|st| st.full_db_mode)
        {
            self.run_database_schema_diff(cx);
            return;
        }
        let (src_adapter, dst_adapter, src_tbl, dst_tbl, target_driver, req_id) = {
            let Some(st) = self.schema_diff_state.as_mut() else {
                return;
            };
            st.req_id = st.req_id.wrapping_add(1);
            st.error = None;
            let (Some(sa), Some(da), Some(stbl), Some(dtbl)) = (
                st.source.adapter.clone(),
                st.target.adapter.clone(),
                st.source.selected_table.clone(),
                st.target.selected_table.clone(),
            ) else {
                st.busy = false;
                st.compared = false;
                st.items.clear();
                st.migration_sql.clear();
                cx.notify();
                return;
            };
            st.busy = true;
            (sa, da, stbl, dtbl, st.target.driver, st.req_id)
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let (s, t) = tokio::try_join!(
                        src_adapter.get_table_structure(&src_tbl.0, &src_tbl.1),
                        dst_adapter.get_table_structure(&dst_tbl.0, &dst_tbl.1)
                    )?;
                    Ok::<_, crate::adapter::AdapterError>((s, t))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let Some(st) = app.schema_diff_state.as_mut() else {
                    return;
                };
                if st.req_id != req_id {
                    return;
                }
                st.busy = false;
                match res {
                    Ok(Ok((s, t))) => {
                        let (items, sql) = compute_schema_diff(&s, &t, target_driver);
                        st.items = items;
                        st.migration_sql = sql;
                        st.compared = true;
                    }
                    Ok(Err(e)) => {
                        st.error = Some(tf!(
                            "加载表结构失败：{e}",
                            "Failed to load table structure: {e}"
                        ))
                    }
                    Err(e) => {
                        st.error = Some(tf!(
                            "加载表结构失败：{e}",
                            "Failed to load table structure: {e}"
                        ))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn run_database_schema_diff(&mut self, cx: &mut Context<Self>) {
        let (src_adapter, dst_adapter, src_tables, dst_tables, target_driver, req_id) = {
            let Some(st) = self.schema_diff_state.as_mut() else {
                return;
            };
            st.req_id = st.req_id.wrapping_add(1);
            st.error = None;
            let (Some(sa), Some(da)) = (st.source.adapter.clone(), st.target.adapter.clone()) else {
                st.busy = false;
                st.compared = false;
                st.db_tables.clear();
                st.migration_sql.clear();
                cx.notify();
                return;
            };
            st.busy = true;
            (
                sa,
                da,
                st.source.tables.iter().take(100).cloned().collect::<Vec<_>>(),
                st.target.tables.iter().take(100).cloned().collect::<Vec<_>>(),
                st.target.driver,
                st.req_id,
            )
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let fetch_all = |adapter: Arc<dyn DatabaseAdapter>,
                                     tables: Vec<(String, String)>| async move {
                        let sem = Arc::new(tokio::sync::Semaphore::new(8));
                        let mut js = tokio::task::JoinSet::new();
                        for (sch, tbl) in tables {
                            let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                                break;
                            };
                            let adp = Arc::clone(&adapter);
                            js.spawn(async move {
                                let _p = permit;
                                adp.get_table_structure(&sch, &tbl).await.ok()
                            });
                        }
                        let mut out = Vec::new();
                        while let Some(joined) = js.join_next().await {
                            if let Ok(Some(st)) = joined {
                                out.push(st);
                            }
                        }
                        out
                    };
                    let (src_structs, dst_structs) = tokio::join!(
                        fetch_all(src_adapter, src_tables),
                        fetch_all(dst_adapter, dst_tables)
                    );
                    (src_structs, dst_structs)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let Some(st) = app.schema_diff_state.as_mut() else {
                    return;
                };
                if st.req_id != req_id {
                    return;
                }
                st.busy = false;
                match res {
                    Ok((src_structs, dst_structs)) => {
                        let entries = compute_database_diff(&src_structs, &dst_structs, target_driver);
                        let sql = build_database_migration_sql(&entries, target_driver);
                        let first_sel = entries
                            .iter()
                            .position(|e| e.status != DbTableDiffStatus::Unchanged)
                            .or_else(|| (!entries.is_empty()).then_some(0));
                        st.db_tables = entries;
                        st.selected_db_table = first_sel;
                        st.migration_sql = sql;
                        st.compared = true;
                    }
                    Err(e) => {
                        st.error = Some(tf!(
                            "整库结构对比失败：{e}",
                            "Database schema diff failed: {e}"
                        ))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

}
