use super::*;

impl VeloDbApp {
    pub fn ensure_inspector_editor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        if let Some(ed) = self.inspector_editor_input.as_ref() {
            return ed.clone();
        }
        let ed = new_code_editor_state(
            CodeEditorOptions::json(self.data.settings.show_line_numbers)
                .soft_wrap(self.data.inspector_soft_wrap)
                .placeholder(tr("输入文本或 JSON 内容...", "Enter text or JSON...")),
            window,
            cx,
        );
        cx.subscribe_in(&ed, window, |this, ed, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::Change) {
                if ed.read(cx).text().len() > 0 {
                    this.data.inspector_is_null = false;
                }
                this.refresh_inspector_diagnostics(cx);
                this.notify_inspector(cx);
            }
        })
        .detach();
        self.inspector_editor_input = Some(ed.clone());
        ed
    }

    pub fn ensure_sync_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> &SyncSettingsInputs {
        if self.sync_inputs.is_none() {
            let s3_init = self.data.sync_config.s3.clone();
            let dav_init = self.data.sync_config.webdav.clone();
            self.sync_inputs = Some(SyncSettingsInputs {
                s3_endpoint: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr(
                            "https://s3.amazonaws.com 或 http://127.0.0.1:9000",
                            "https://s3.amazonaws.com or http://127.0.0.1:9000",
                        ))
                        .default_value(s3_init.endpoint)
                }),
                s3_region: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr("us-east-1 或 auto", "us-east-1 or auto"))
                        .default_value(s3_init.region)
                }),
                s3_bucket: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("my-velodb-sync")
                        .default_value(s3_init.bucket)
                }),
                s3_key: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("velodb/config-sync.json")
                        .default_value(s3_init.object_key)
                }),
                s3_ak: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("AKIA...")
                        .default_value(s3_init.access_key_id)
                }),
                s3_sk: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("••••••••")
                        .default_value(s3_init.secret_access_key)
                }),
                s3_token: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr("可选（临时 STS 凭证）", "Optional (temporary STS token)"))
                        .default_value(s3_init.session_token)
                }),
                dav_endpoint: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr(
                            "https://dav.jianguoyun.com/dav/ 或 Nextcloud WebDAV 地址",
                            "https://dav.example.com/dav/ or Nextcloud WebDAV URL",
                        ))
                        .default_value(dav_init.endpoint)
                }),
                dav_user: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr("用户名 / 邮箱", "Username / Email"))
                        .default_value(dav_init.username)
                }),
                dav_pass: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr("密码 / 应用专用密码", "Password / App Password"))
                        .default_value(dav_init.password)
                }),
                dav_path: cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder("velodb/config-sync.json")
                        .default_value(dav_init.remote_path)
                }),
            });
        }
        self.sync_inputs.as_ref().unwrap()
    }

    pub fn build_sync_config_from_inputs(&self, cx: &gpui::App) -> SyncConfig {
        let mut cfg = self.data.sync_config.clone();
        let Some(si) = self.sync_inputs.as_ref() else {
            return cfg;
        };
        cfg.s3.endpoint = si.s3_endpoint.read(cx).value().trim().to_string();
        cfg.s3.region = {
            let r = si.s3_region.read(cx).value().trim().to_string();
            if r.is_empty() { "us-east-1".to_string() } else { r }
        };
        cfg.s3.bucket = si.s3_bucket.read(cx).value().trim().to_string();
        cfg.s3.object_key = {
            let k = si.s3_key.read(cx).value().trim().to_string();
            if k.is_empty() { "velodb/config-sync.json".to_string() } else { k }
        };
        cfg.s3.access_key_id = si.s3_ak.read(cx).value().trim().to_string();
        cfg.s3.secret_access_key = si.s3_sk.read(cx).value().trim().to_string();
        cfg.s3.session_token = si.s3_token.read(cx).value().trim().to_string();

        cfg.webdav.endpoint = si.dav_endpoint.read(cx).value().trim().to_string();
        cfg.webdav.username = si.dav_user.read(cx).value().trim().to_string();
        cfg.webdav.password = si.dav_pass.read(cx).value().to_string();
        cfg.webdav.remote_path = {
            let p = si.dav_path.read(cx).value().trim().to_string();
            if p.is_empty() { "velodb/config-sync.json".to_string() } else { p }
        };
        cfg
    }

    pub fn save_sync_settings_from_inputs(&mut self, cx: &mut Context<Self>) {
        self.data.sync_config = self.build_sync_config_from_inputs(cx);
        save_sync_config(&self.data.sync_config);
        self.show_toast(tr("同步配置已保存", "Sync settings saved"), cx);
        cx.notify();
    }

    pub fn test_sync_connection_action(&mut self, cx: &mut Context<Self>) {
        if self.data.sync_busy {
            return;
        }
        let cfg = self.build_sync_config_from_inputs(cx);
        self.data.sync_config = cfg.clone();
        save_sync_config(&self.data.sync_config);
        self.data.sync_busy = true;
        self.data.sync_status_msg =
            Some(tr("正在测试远端连接…", "Testing remote connection…").to_string());
        cx.notify();

        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt.spawn(async move { test_sync_connection(&cfg).await }).await;
                let _ = this.update_in(cx, |app, _window, cx| {
                    app.data.sync_busy = false;
                    match res {
                        Ok(Ok(info)) => {
                            let msg = format!("✓ {}", info.message);
                            app.data.sync_status_msg = Some(msg.clone());
                            app.show_toast(msg, cx);
                        }
                        Ok(Err(e)) => {
                            let msg = tf!("连接测试失败：{e}", "Connection test failed: {e}");
                            app.data.sync_status_msg = Some(msg.clone());
                            app.show_toast(msg, cx);
                        }
                        Err(e) => {
                            let msg = tf!("连接测试异常：{e}", "Connection test error: {e}");
                            app.data.sync_status_msg = Some(msg.clone());
                            app.show_toast(msg, cx);
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn push_sync_now(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.data.sync_busy {
            return;
        }
        let cfg = self.build_sync_config_from_inputs(cx);
        if !cfg.is_configured() {
            if !silent {
                self.show_toast(
                    tr(
                        "请先填写完整的 S3 或 WebDAV 同步配置",
                        "Please complete S3 or WebDAV sync configuration first",
                    ),
                    cx,
                );
            }
            return;
        }
        self.data.sync_config = cfg.clone();
        save_sync_config(&self.data.sync_config);

        let snippets = if cfg.sync_snippets {
            Some(self.data.snippets.clone())
        } else {
            None
        };
        let favorites = if cfg.sync_favorites {
            Some(&self.data.favorites)
        } else {
            None
        };
        let db_count = self.data.connections.len();
        let ssh_count = if cfg.sync_ssh_resources {
            self.data.ssh_resources.len()
        } else {
            0
        };
        let s3_count = if cfg.sync_object_storages {
            self.data.object_storage_resources.len()
        } else {
            0
        };
        let mut snapshot = SyncSnapshot::build(
            cfg.device_id.clone(),
            self.data.settings.clone(),
            self.data.connections.clone(),
            snippets,
            favorites,
        )
        .with_connection_groups(self.data.connection_groups.clone())
        .with_resource_groups(self.data.connection_groups.clone());

        if cfg.sync_ssh_resources {
            snapshot = snapshot.with_ssh_resources(self.data.ssh_resources.clone());
        }
        if cfg.sync_object_storages {
            snapshot = snapshot
                .with_object_storage_resources(self.data.object_storage_resources.clone());
        }
        if cfg.sync_shell_snippets {
            snapshot = snapshot.with_shell_snippets(self.data.shell_snippets.clone());
        }
        if cfg.sync_port_forwards {
            snapshot = snapshot.with_port_forwards(self.data.port_forwards.clone());
        }
        if !cfg.include_secrets {
            snapshot = snapshot.strip_secrets();
        }

        self.data.sync_busy = true;
        if !silent {
            self.data.sync_status_msg = Some(
                tr("正在上传全部资源配置与设置…", "Uploading all resources and settings…")
                    .to_string(),
            );
        }
        cx.notify();

        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { push_snapshot(&cfg, &snapshot).await })
                    .await;
                let _ = this.update_in(cx, |app, _window, cx| {
                    app.data.sync_busy = false;
                    match res {
                        Ok(Ok(())) => {
                            let now = chrono::Utc::now();
                            let local_str = now
                                .with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M:%S")
                                .to_string();
                            let msg = tf!(
                                "✓ 已上传 {db_count} 数据库 · {ssh_count} SSH · {s3_count} S3 与全部设置 ({local_str})",
                                "✓ Uploaded {db_count} DB · {ssh_count} SSH · {s3_count} S3 & settings ({local_str})"
                            );
                            app.data.sync_config.last_sync_at = Some(now);
                            app.data.sync_config.last_sync_status = Some(msg.clone());
                            app.data.sync_status_msg = Some(msg.clone());
                            save_sync_config(&app.data.sync_config);
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                        Ok(Err(e)) => {
                            let msg = tf!("上传配置失败：{e}", "Upload failed: {e}");
                            app.data.sync_config.last_sync_status = Some(msg.clone());
                            app.data.sync_status_msg = Some(msg.clone());
                            save_sync_config(&app.data.sync_config);
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                        Err(e) => {
                            let msg = tf!("上传任务异常：{e}", "Upload task error: {e}");
                            app.data.sync_status_msg = Some(msg.clone());
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn pull_sync_now(&mut self, silent: bool, cx: &mut Context<Self>) {
        if self.data.sync_busy {
            return;
        }
        let cfg = self.build_sync_config_from_inputs(cx);
        if !cfg.is_configured() {
            if !silent {
                self.show_toast(
                    tr(
                        "请先填写完整的 S3 或 WebDAV 同步配置",
                        "Please complete S3 or WebDAV sync configuration first",
                    ),
                    cx,
                );
            }
            return;
        }
        self.data.sync_config = cfg.clone();
        save_sync_config(&self.data.sync_config);

        self.data.sync_busy = true;
        if !silent {
            self.data.sync_status_msg =
                Some(tr("正在从远端拉取配置…", "Pulling configuration from remote…").to_string());
        }
        cx.notify();

        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt.spawn(async move { pull_snapshot(&cfg).await }).await;
                let _ = this.update_in(cx, |app, window, cx| {
                    app.data.sync_busy = false;
                    match res {
                        Ok(Ok(Some(snapshot))) => {
                            let count = app.apply_pulled_snapshot(snapshot, window, cx);
                            let now = chrono::Utc::now();
                            let local_str = now
                                .with_timezone(&chrono::Local)
                                .format("%Y-%m-%d %H:%M:%S")
                                .to_string();
                            let msg = tf!(
                                "✓ 已同步 {count} 个资源与全部设置 ({local_str})",
                                "✓ Synced {count} resources and settings ({local_str})"
                            );
                            app.data.sync_config.last_sync_at = Some(now);
                            app.data.sync_config.last_sync_status = Some(msg.clone());
                            app.data.sync_status_msg = Some(msg.clone());
                            save_sync_config(&app.data.sync_config);
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                        Ok(Ok(None)) => {
                            let msg = tr(
                                "远端尚无同步配置文件，可先点击「上传到云端」",
                                "No remote sync snapshot found yet — click \"Upload to Cloud\" first",
                            )
                            .to_string();
                            app.data.sync_status_msg = Some(msg.clone());
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                        Ok(Err(e)) => {
                            let msg = tf!("拉取配置失败：{e}", "Pull failed: {e}");
                            app.data.sync_config.last_sync_status = Some(msg.clone());
                            app.data.sync_status_msg = Some(msg.clone());
                            save_sync_config(&app.data.sync_config);
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                        Err(e) => {
                            let msg = tf!("拉取任务异常：{e}", "Pull task error: {e}");
                            app.data.sync_status_msg = Some(msg.clone());
                            if !silent {
                                app.show_toast(msg, cx);
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub fn apply_pulled_snapshot(
        &mut self,
        snapshot: SyncSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let strategy = self.data.sync_config.pull_strategy;

        // 1. Connections & Groups
        let merged_conns = merge_connections(&self.data.connections, &snapshot.connections, strategy);
        self.data.connections = merged_conns;
        save_connections(&self.data.connections);

        let mut remote_groups = snapshot.resource_groups.unwrap_or_default();
        if let Some(conn_groups) = snapshot.connection_groups {
            remote_groups.extend(conn_groups);
        }
        self.data.connection_groups =
            merge_groups(&self.data.connection_groups, &remote_groups, strategy);

        // Refresh active connection display metadata if still present
        if let Some(active) = self.data.active_conn.as_mut() {
            if let Some(updated) = self.data.connections.iter().find(|c| c.id == active.id) {
                active.name = updated.name.clone();
                active.env = updated.env.clone();
                active.label = updated.label.clone();
                active.color = updated.color.clone();
                active.read_only = updated.read_only;
            }
        }

        // 2. Settings
        self.data.settings = snapshot.settings;
        self.data.launcher_view =
            LauncherViewMode::from_setting(&self.data.settings.launcher_view_mode);
        let resolved_lang = crate::i18n::set_preference(&self.data.settings.language);
        self.last_rendered_language = resolved_lang;
        self.sidebar_tree = None;
        save_settings(&self.data.settings);
        crate::ui::menus::refresh_menus(cx);
        self.refresh_localized_placeholders(window, cx);
        self.sync_component_theme(window, cx);
        self.sync_all_editor_line_numbers(window, cx);
        self.notify_all_views(cx);
        cx.refresh_windows();

        // 3. Snippets
        if self.data.sync_config.sync_snippets {
            if let Some(remote_snips) = snapshot.snippets {
                self.data.snippets = merge_snippets(&self.data.snippets, &remote_snips, strategy);
                save_snippets(&self.data.snippets);
            }
        }

        // 4. Favorites
        if self.data.sync_config.sync_favorites {
            if let Some(remote_favs) = snapshot.favorites {
                self.data.favorites = merge_favorites(&self.data.favorites, &remote_favs, strategy);
                save_favorites(&self.data.favorites);
                self.sidebar_tree = None;
            }
        }

        // 5. SSH Resources
        if self.data.sync_config.sync_ssh_resources {
            if let Some(remote_ssh) = snapshot.ssh_resources {
                self.data.ssh_resources =
                    merge_ssh_resources(&self.data.ssh_resources, &remote_ssh, strategy);
                save_ssh_resources(&self.data.ssh_resources);
            }
        }

        // 6. Object Storage Resources (S3)
        if self.data.sync_config.sync_object_storages {
            if let Some(remote_s3) = snapshot.object_storage_resources {
                self.data.object_storage_resources = merge_object_storage_resources(
                    &self.data.object_storage_resources,
                    &remote_s3,
                    strategy,
                );
                save_object_storage_resources(&self.data.object_storage_resources);
            }
        }

        // 7. Shell Snippets
        if self.data.sync_config.sync_shell_snippets {
            if let Some(remote_shell_snips) = snapshot.shell_snippets {
                self.data.shell_snippets = merge_shell_snippets(
                    &self.data.shell_snippets,
                    &remote_shell_snips,
                    strategy,
                );
                save_shell_snippets(&self.data.shell_snippets);
            }
        }

        // 8. Port Forwards
        if self.data.sync_config.sync_port_forwards {
            if let Some(remote_forwards) = snapshot.port_forwards {
                self.data.port_forwards =
                    merge_port_forwards(&self.data.port_forwards, &remote_forwards, strategy);
                save_port_forwards(&self.data.port_forwards);
            }
        }

        // 9. Recompute resource groups & file manager copy targets
        self.refresh_resource_groups();
        save_connection_groups(&self.data.connection_groups);
        self.sync_file_manager_copy_targets(cx);

        self.data.connections.len()
            + self.data.ssh_resources.len()
            + self.data.object_storage_resources.len()
    }

    pub fn maybe_auto_push_sync(&mut self, cx: &mut Context<Self>) {
        if self.data.sync_config.enabled
            && self.data.sync_config.auto_push_on_change
            && self.data.sync_config.is_configured()
            && !self.data.sync_busy
        {
            self.push_sync_now(true, cx);
        }
    }

    pub fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &ev.keystroke;

        // Command palette keyboard navigation (works even while search input is focused)
        if self.data.active_modal == ActiveModal::CommandPalette {
            match ks.key.as_str() {
                "down" => {
                    let len = self.build_cmd_palette_items().len();
                    if len > 0 {
                        self.data.cmd_selected_idx = (self.data.cmd_selected_idx + 1) % len;
                        cx.notify();
                    }
                    return;
                }
                "up" => {
                    let len = self.build_cmd_palette_items().len();
                    if len > 0 {
                        self.data.cmd_selected_idx =
                            (self.data.cmd_selected_idx + len - 1) % len;
                        cx.notify();
                    }
                    return;
                }
                "enter" => {
                    self.execute_selected_cmd(window, cx);
                    return;
                }
                "escape" => {
                    self.data.active_modal = ActiveModal::None;
                    self.focus_handle.focus(window, cx);
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }

        if self.handle_schema_diff_picker_key(ks.key.as_str(), cx) {
            return;
        }
        if self.handle_er_picker_key(ks.key.as_str(), window, cx) {
            return;
        }

        if self.data.is_connected
            && self.data.active_modal == ActiveModal::None
            && ks.modifiers.platform
            && !ks.modifiers.control
            && !ks.modifiers.alt
        {
            if ks.modifiers.shift && matches!(ks.key.as_str(), "[" | "{") {
                self.cycle_tab(false, window, cx);
                return;
            }
            if ks.modifiers.shift && matches!(ks.key.as_str(), "]" | "}") {
                self.cycle_tab(true, window, cx);
                return;
            }
            if !ks.modifiers.shift {
                if let Some(d) = ks.key.as_str().parse::<usize>().ok().filter(|&n| (1..=9).contains(&n)) {
                    let target = if d == 9 {
                        self.data.tabs.len().saturating_sub(1)
                    } else {
                        d - 1
                    };
                    self.switch_tab_by_index(target, window, cx);
                    return;
                }
            }
        }

        if ks.modifiers.platform
            && ks.key == "v"
            && !ks.modifiers.control
            && !ks.modifiers.shift
            && !ks.modifiers.alt
            && self.data.is_connected
            && self.data.active_modal == ActiveModal::None
            && !self.is_any_text_input_focused(window, cx)
        {
            if self.paste_tsv_into_staged_rows(cx) {
                return;
            }
        }

        if ks.modifiers.platform
            && ks.key == "f"
            && !ks.modifiers.control
            && !ks.modifiers.shift
            && !ks.modifiers.alt
        {
            let in_code_editor = self
                .active_sql_editor()
                .is_some_and(|ed| ed.focus_handle(cx).is_focused(window))
                || self
                    .active_ddl_editor()
                    .is_some_and(|ed| ed.focus_handle(cx).is_focused(window))
                || self
                .inspector_editor_input
                .as_ref()
                .is_some_and(|ed| ed.focus_handle(cx).is_focused(window))
                || self
                    .redis_browser
                    .value_editor
                    .as_ref()
                    .is_some_and(|ed| ed.focus_handle(cx).is_focused(window))
                || self
                    .redis_key_state
                    .as_ref()
                    .is_some_and(|st| st.value_input.focus_handle(cx).is_focused(window))
                || self
                    .mongo_doc_state
                    .as_ref()
                    .is_some_and(|st| st.editor.focus_handle(cx).is_focused(window));
            if self.data.is_connected && self.data.active_modal == ActiveModal::None && !in_code_editor {
                let on_table_data = self
                    .active_tab()
                    .and_then(|t| t.table_state.as_ref())
                    .is_some_and(|ts| ts.subview == TableSubview::Data)
                    && !matches!(
                        self.active_driver(),
                        DbDriver::Redis | DbDriver::Valkey
                    );
                if on_table_data {
                    self.open_grid_search(window, cx);
                } else {
                    self.focus_sidebar_search(window, cx);
                }
                return;
            }
        }

        if ks.key == "escape" {
            if self.data.active_modal != ActiveModal::None {
                if self.data.open_dropdown.is_some() {
                    self.data.open_dropdown = None;
                    cx.notify();
                    return;
                }
                self.dismiss_active_modal(cx);
                self.focus_handle.focus(window, cx);
                return;
            }
            if self.where_autocomplete.close() {
                cx.notify();
                return;
            }
            if self.cancel_inline_cell_edit(window, cx) {
                return;
            }
            if self.data.row_form_editing_col.take().is_some() {
                self.focus_handle.focus(window, cx);
                cx.notify();
                return;
            }
            if self.data.ctx_menu.open
                || self.data.header_ctx_menu.open
                || self.data.sidebar_ctx_menu.open
                || self.data.tab_ctx_menu.open
                || self.data.db_dropdown_open
                || self.data.schema_dropdown_open
                || self.data.open_dropdown.is_some()
                || self
                    .active_tab()
                    .and_then(|t| t.table_state.as_ref())
                    .is_some_and(|ts| ts.filter_dropdown.is_some())
            {
                self.data.ctx_menu.open = false;
                self.data.header_ctx_menu.open = false;
                self.data.sidebar_ctx_menu.open = false;
                self.data.tab_ctx_menu.open = false;
                self.data.db_dropdown_open = false;
                self.data.schema_dropdown_open = false;
                self.data.open_dropdown = None;
                if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    ts.filter_dropdown = None;
                }
                cx.notify();
                return;
            }
            if self.redis_browser.renaming_key {
                self.redis_browser.renaming_key = false;
                self.focus_handle.focus(window, cx);
                cx.notify();
                return;
            }
            if self.data.monitor_armed_terminate_pid.is_some() {
                self.data.monitor_armed_terminate_pid = None;
                cx.notify();
                return;
            }
            if self.grid_search_input.focus_handle(cx).is_focused(window) {
                self.close_grid_search(window, cx);
                return;
            }
            if self
                .active_tab()
                .and_then(|t| t.table_state.as_ref())
                .is_some_and(|ts| ts.page_jump_open)
            {
                if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    ts.page_jump_open = false;
                }
                self.focus_handle.focus(window, cx);
                cx.notify();
                return;
            }
            if self.sidebar_filter_input.focus_handle(cx).is_focused(window) {
                if !self.data.sidebar_filter.is_empty() {
                    self.data.sidebar_filter.clear();
                    self.sidebar_filter_input
                        .update(cx, |s, cx| s.set_value("", window, cx));
                }
                self.focus_handle.focus(window, cx);
                cx.notify();
                return;
            }
            if self.data.drawer_open && !self.is_any_text_input_focused(window, cx) {
                self.close_inspector();
                cx.notify();
                return;
            }
            if !self.is_any_text_input_focused(window, cx)
                && self.handle_er_key_down("escape", cx)
            {
                return;
            }
        }

        // ER Diagram zoom / fit shortcuts (+/-/0/1, with or without Cmd/Ctrl)
        if self.data.is_connected
            && self.data.active_modal == ActiveModal::None
            && !ks.modifiers.alt
            && !self.is_any_text_input_focused(window, cx)
            && self.handle_er_key_down(ks.key.as_str(), cx)
        {
            return;
        }

        // Data / SQL result grid keyboard navigation when no input or modal is focused
        if self.data.is_connected
            && self.data.active_modal == ActiveModal::None
            && !ks.modifiers.platform
            && !ks.modifiers.control
            && !ks.modifiers.alt
            && !self.is_any_text_input_focused(window, cx)
        {
            match ks.key.as_str() {
                "up" => self.move_grid_selection(-1, 0, window, cx),
                "down" => self.move_grid_selection(1, 0, window, cx),
                "left" => self.move_grid_selection(0, -1, window, cx),
                "right" => self.move_grid_selection(0, 1, window, cx),
                "enter" | "f2" => {
                    match self.active_tab().map(|t| t.kind) {
                        Some(TabKind::Table) => {
                            let info = self
                                .active_tab()
                                .and_then(|t| t.table_state.as_ref())
                                .filter(|ts| ts.subview == TableSubview::Data)
                                .map(|ts| (ts.selected_row, ts.selected_col_idx));
                            if let Some((r, c)) = info {
                                if self.is_grid_writable() {
                                    self.start_inline_cell_edit(r, c, window, cx);
                                } else {
                                    self.data.drawer_open = true;
                                    self.data.drawer_tab = DrawerTab::Cell;
                                    self.sync_inspector_for_active_cell(window, cx);
                                    cx.notify();
                                }
                            }
                        }
                        Some(TabKind::Sql) => {
                            let info = self
                                .active_tab()
                                .and_then(|t| t.sql_state.as_ref())
                                .filter(|ss| ss.result_tab == SqlResultTab::Result)
                                .and_then(|ss| {
                                    Some((
                                        ss.selected_row?,
                                        ss.selected_col_idx?,
                                        ss.active_result_meta().is_some(),
                                    ))
                                });
                            if let Some((r, c, has_meta)) = info {
                                if self.is_grid_writable() && has_meta {
                                    self.start_inline_cell_edit(r, c, window, cx);
                                } else {
                                    self.data.drawer_open = true;
                                    self.data.drawer_tab = DrawerTab::Cell;
                                    self.sync_inspector_for_active_cell(window, cx);
                                    cx.notify();
                                }
                            }
                        }
                        _ => {}
                    }
                }
                "space" => {
                    let toggled_bool = if self.is_grid_writable() {
                        self.active_tab().and_then(|t| match t.kind {
                            TabKind::Table => t
                                .table_state
                                .as_ref()
                                .filter(|ts| ts.subview == TableSubview::Data)
                                .and_then(|ts| {
                                    let col = ts.columns.get(ts.selected_col_idx)?;
                                    if !crate::ui::data_grid::is_boolean_col_type(&col.data_type) {
                                        return None;
                                    }
                                    let cur = ts
                                        .rows
                                        .get(ts.selected_row)?
                                        .get(ts.selected_col_idx)?
                                        .map(str::to_owned);
                                    Some((ts.selected_row, ts.selected_col_idx, cur, col.nullable))
                                }),
                            TabKind::Sql => t
                                .sql_state
                                .as_ref()
                                .filter(|ss| ss.result_tab == SqlResultTab::Result)
                                .and_then(|ss| {
                                    let r = ss.selected_row?;
                                    let c = ss.selected_col_idx?;
                                    if !ss.is_active_col_writable(c) {
                                        return None;
                                    }
                                    let col = ss.active_result_col_def(c)?;
                                    if !crate::ui::data_grid::is_boolean_col_type(&col.data_type) {
                                        return None;
                                    }
                                    let cur = ss
                                        .active_result()?
                                        .rows
                                        .cell(r, c)
                                        .map(str::to_owned);
                                    Some((r, c, cur, col.nullable))
                                }),
                            TabKind::Monitor
                            | TabKind::ErDiagram
                            | TabKind::SshTerminal
                            | TabKind::LocalTerminal
                            | TabKind::FileManager => None,
                        })
                    } else {
                        None
                    };
                    if let Some((r, c, cur, nullable)) = toggled_bool {
                        let next =
                            crate::ui::data_grid::next_boolean_value(cur.as_deref(), nullable);
                        let label = next.as_deref().unwrap_or("NULL").to_string();
                        self.stage_cell_update(r, c, next, cx);
                        self.sync_inspector_for_active_cell(window, cx);
                        self.show_toast(
                            tf!("已切换为 {label}（已暂存）", "Toggled to {label} (staged)"),
                            cx,
                        );
                        cx.notify();
                    } else if matches!(
                        self.active_tab().map(|t| t.kind),
                        Some(TabKind::Table | TabKind::Sql)
                    ) {
                        if self.data.drawer_open {
                            self.close_inspector();
                        } else {
                            self.data.drawer_open = true;
                            self.data.drawer_tab = DrawerTab::Cell;
                            self.sync_inspector_for_active_cell(window, cx);
                        }
                        cx.notify();
                    }
                }
                _ => {}
            }
        }
    }

}
