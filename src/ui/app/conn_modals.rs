use super::*;

impl VeloDbApp {
    pub fn refresh_ssh_discovery_cache(&mut self) {
        self.data.new_conn.ssh_config_hosts =
            crate::adapter::ssh_tunnel::load_user_ssh_config_hosts();
        self.data.new_conn.ssh_agent_socket =
            crate::adapter::ssh_tunnel::detect_ssh_agent_socket();
    }

    pub fn ensure_nc_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> &NewConnInputs {
        if self.nc_inputs.is_none() {
            let driver_search = cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr(
                    "搜索数据库名称、别名或类别",
                    "Search driver name, alias, or category",
                ))
            });
            cx.subscribe(&driver_search, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.notify_modal(cx);
                }
            })
            .detach();
            let uri = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr("粘贴数据库连接 URI", "Paste database connection URI"))
            });
            cx.subscribe_in(&uri, window, |this, input, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let val = input.read(cx).value().to_string();
                    let existing_driver = this.edited_connection().map(|conn| conn.driver);
                    if let Ok(mut parsed) =
                        ConnectionConfig::from_connection_uri(&val, existing_driver)
                    {
                        if this.data.new_conn.driver == DbDriver::Supabase
                            && parsed.driver == DbDriver::Postgres
                        {
                            parsed.driver = DbDriver::Supabase;
                        }
                        this.data.new_conn.driver = parsed.driver;
                        if this.data.new_conn.editing_id.is_none() {
                            this.data.new_conn.name = parsed.name.clone();
                            this.data.new_conn.tag = parsed.label.clone();
                        } else if let Some(ni) = this.nc_inputs.as_ref() {
                            this.data.new_conn.name = ni.name.read(cx).value().to_string();
                            this.data.new_conn.tag = ni.tag.read(cx).value().to_string();
                        }
                        this.data.new_conn.host = parsed.host.clone();
                        this.data.new_conn.port = parsed.port.to_string();
                        this.data.new_conn.database = parsed.database.clone();
                        this.data.new_conn.username = parsed.username.clone();
                        this.data.new_conn.password = parsed.password.clone();
                        this.data.new_conn.ssl_mode = parsed.ssl_mode;
                        if let Some(path) = parsed.file_path {
                            this.data.new_conn.sqlite_path = path;
                            this.data.new_conn.read_only |= parsed.read_only;
                        }
                        this.sync_new_conn_inputs(window, cx);
                        this.notify_modal(cx);
                    }
                }
            })
            .detach();
            let name = cx.new(|cx| InputState::new(window, cx).default_value("local_postgres"));
            let group = cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr(
                    "留空为未分组，或输入/选择分组名",
                    "Leave blank for ungrouped, or enter/select group",
                ))
            });
            let tag = cx.new(|cx| {
                InputState::new(window, cx).default_value(tr("本地", "Local"))
            });
            let host = cx.new(|cx| InputState::new(window, cx).default_value("127.0.0.1"));
            let port = cx.new(|cx| InputState::new(window, cx).default_value("5432"));
            let path = cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr(
                    "数据库文件的绝对路径",
                    "Absolute path to database file",
                ))
            });
            let db = cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(tr(
                        "可选（留空连接整个实例）",
                        "Optional (leave blank to connect to instance)",
                    ))
                    .default_value("postgres")
            });
            let user = cx.new(|cx| InputState::new(window, cx).default_value("postgres"));
            let pass = cx.new(|cx| InputState::new(window, cx).placeholder("••••••••"));
            let ssh_host =
                cx.new(|cx| InputState::new(window, cx).default_value("bastion.internal"));
            let ssh_port = cx.new(|cx| InputState::new(window, cx).default_value("22"));
            let ssh_user = cx.new(|cx| InputState::new(window, cx).default_value("ops"));
            let ssh_key =
                cx.new(|cx| InputState::new(window, cx).default_value("~/.ssh/id_ed25519"));
            let ssh_secret = cx.new(|cx| InputState::new(window, cx).placeholder("••••••••"));
            self.nc_inputs = Some(NewConnInputs {
                driver_search,
                uri,
                name,
                group,
                tag,
                host,
                port,
                path,
                db,
                user,
                pass,
                ssh_host,
                ssh_port,
                ssh_user,
                ssh_key,
                ssh_secret,
            });
        }
        self.nc_inputs.as_ref().unwrap()
    }

    pub fn sync_new_conn_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.refresh_ssh_discovery_cache();
        let _ = self.ensure_nc_inputs(window, cx);
        let nc = &self.data.new_conn;
        let Some(ni) = self.nc_inputs.as_ref() else {
            return;
        };
        ni.host
            .update(cx, |s, cx| s.set_value(nc.host.clone(), window, cx));
        ni.port
            .update(cx, |s, cx| s.set_value(nc.port.clone(), window, cx));
        ni.path
            .update(cx, |s, cx| s.set_value(nc.sqlite_path.clone(), window, cx));
        ni.db
            .update(cx, |s, cx| s.set_value(nc.database.clone(), window, cx));
        ni.user
            .update(cx, |s, cx| s.set_value(nc.username.clone(), window, cx));
        ni.pass
            .update(cx, |s, cx| s.set_value(nc.password.clone(), window, cx));
        ni.name
            .update(cx, |s, cx| s.set_value(nc.name.clone(), window, cx));
        ni.group
            .update(cx, |s, cx| s.set_value(nc.group.clone(), window, cx));
        ni.tag
            .update(cx, |s, cx| s.set_value(nc.tag.clone(), window, cx));
    }

    pub fn sync_new_conn_ssh_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.ensure_nc_inputs(window, cx);
        let nc = &self.data.new_conn;
        let Some(ni) = self.nc_inputs.as_ref() else {
            return;
        };
        ni.ssh_host
            .update(cx, |s, cx| s.set_value(nc.ssh_host.clone(), window, cx));
        ni.ssh_port
            .update(cx, |s, cx| s.set_value(nc.ssh_port.clone(), window, cx));
        ni.ssh_user
            .update(cx, |s, cx| s.set_value(nc.ssh_user.clone(), window, cx));
        ni.ssh_key
            .update(cx, |s, cx| s.set_value(nc.ssh_key_path.clone(), window, cx));
        let active_secret = if nc.ssh_auth == "password" {
            nc.ssh_password.clone()
        } else {
            nc.ssh_passphrase.clone()
        };
        ni.ssh_secret
            .update(cx, |s, cx| s.set_value(active_secret, window, cx));
    }

    pub fn open_new_connection_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_group = match &self.data.launcher_filter {
            LauncherGroupFilter::Group(g) if !self.data.is_connected => Some(g.clone()),
            _ => None,
        };
        self.open_new_connection_modal_in_group(default_group, window, cx);
    }

    pub fn open_new_connection_modal_in_group(
        &mut self,
        group: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.new_conn = NewConnForm {
            group: group.unwrap_or_default(),
            ..NewConnForm::default()
        };
        let _ = self.ensure_nc_inputs(window, cx);
        if let Some(ni) = self.nc_inputs.as_ref() {
            ni.driver_search.update(cx, |s, cx| s.set_value("", window, cx));
            ni.driver_search.focus_handle(cx).focus(window, cx);
            ni.uri.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.data.open_dropdown = None;
        self.sync_new_conn_inputs(window, cx);
        self.sync_new_conn_ssh_inputs(window, cx);
        self.data.active_modal = ActiveModal::NewConnection { step: 1 };
        cx.notify();
    }

    pub fn open_new_connection_modal_for_driver(
        &mut self,
        driver: DbDriver,
        group: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.recent_drivers.record(driver);
        let default_name = format!(
            "local_{}",
            driver.display_name().to_lowercase().replace(' ', "_")
        );
        self.data.new_conn = NewConnForm {
            driver,
            name: default_name,
            group: group.unwrap_or_default(),
            port: driver.default_port().to_string(),
            database: driver.default_db().into(),
            username: driver.default_user().into(),
            password: String::new(),
            sqlite_path: String::new(),
            ssh_enabled: false,
            ..NewConnForm::default()
        };
        self.data.open_dropdown = None;
        let _ = self.ensure_nc_inputs(window, cx);
        if let Some(ni) = self.nc_inputs.as_ref() {
            ni.uri.update(cx, |s, cx| s.set_value("", window, cx));
        }
        self.sync_new_conn_inputs(window, cx);
        self.sync_new_conn_ssh_inputs(window, cx);
        self.data.active_modal = ActiveModal::NewConnection { step: 2 };
        cx.notify();
    }

    pub fn open_quick_uri_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.open_dropdown = None;
        self.quick_uri_input.focus_handle(cx).focus(window, cx);
        self.data.active_modal = ActiveModal::QuickUriConnect;
        cx.notify();
    }

    pub fn connect_quick_uri(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let uri = self.quick_uri_input.read(cx).value().to_string();
        let target = uri.trim();
        if target.is_empty() {
            self.show_toast(
                tr("请输入 DB URI 或 SSH 地址", "Please enter a DB URI or SSH target"),
                cx,
            );
            return;
        }
        if target.len() >= 7 && target[..7].eq_ignore_ascii_case("file://") {
            if let Some(path) = velodeck_core::resource::parse_quick_file_uri(target) {
                if self.data.active_modal == ActiveModal::QuickUriConnect {
                    self.data.active_modal = ActiveModal::None;
                }
                self.open_local_files_tab(Some(path), window, cx);
            } else {
                self.show_toast(
                    tr("无效的 file:// 本地目录路径", "Invalid file:// local directory URI"),
                    cx,
                );
            }
            return;
        }
        if let Some((sftp_host, initial_path)) =
            velodeck_core::resource::parse_quick_sftp_uri(target)
        {
            if self.data.active_modal == ActiveModal::QuickUriConnect {
                self.data.active_modal = ActiveModal::None;
            }
            self.open_sftp_files_tab(sftp_host, initial_path, window, cx);
            return;
        }
        if let Some(s3_target) = velodeck_core::resource::parse_quick_s3_uri(target) {
            match s3_target {
                velodeck_core::resource::QuickS3Target::Direct(store, path) => {
                    if self.data.active_modal == ActiveModal::QuickUriConnect {
                        self.data.active_modal = ActiveModal::None;
                    }
                    self.open_s3_files_tab_at(store, path, window, cx);
                }
                velodeck_core::resource::QuickS3Target::SavedBucket { bucket, path } => {
                    if let Some(store) = self
                        .data
                        .object_storage_resources
                        .iter()
                        .find(|s| {
                            s.bucket.eq_ignore_ascii_case(&bucket)
                                || s.name.eq_ignore_ascii_case(&bucket)
                        })
                        .cloned()
                    {
                        if self.data.active_modal == ActiveModal::QuickUriConnect {
                            self.data.active_modal = ActiveModal::None;
                        }
                        self.open_s3_files_tab_at(store, path, window, cx);
                    } else {
                        self.show_toast(
                            tf!(
                                "未找到 Bucket 为 '{bucket}' 的已保存 S3 配置，或请使用 s3://AK:SK@endpoint/bucket",
                                "No saved S3 profile matches bucket '{bucket}'; use s3://AK:SK@endpoint/bucket"
                            ),
                            cx,
                        );
                    }
                }
            }
            return;
        }
        if let Some(ssh_host) = parse_quick_ssh_uri(target) {
            if self.data.active_modal == ActiveModal::QuickUriConnect {
                self.data.active_modal = ActiveModal::None;
            }
            self.open_ssh_tab(ssh_host, window, cx);
            return;
        }
        match ConnectionConfig::from_connection_uri(target, None) {
            Ok(cfg) => {
                if self.data.active_modal == ActiveModal::QuickUriConnect {
                    self.data.active_modal = ActiveModal::None;
                }
                self.connect_with_config(cfg, cx);
            }
            Err(e) => self.show_toast(format!("{e}"), cx),
        }
    }

    pub fn record_recent_quick_connection(&mut self, cfg: ConnectionConfig) {
        upsert_recent_quick_connection(
            &mut self.data.recent_quick_connections,
            cfg,
            chrono::Utc::now(),
        );
        save_recent_quick_connections(&self.data.recent_quick_connections);
    }

    pub fn open_save_recent_quick_modal(
        &mut self,
        dsn: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(entry) = self
            .data
            .recent_quick_connections
            .iter()
            .find(|item| item.key() == dsn)
            .cloned()
        else {
            return;
        };
        let mut cfg = entry.config;
        if cfg.normalized_group().is_none() {
            if let LauncherGroupFilter::Group(g) = &self.data.launcher_filter {
                cfg.group = Some(g.clone());
            }
        }
        self.open_edit_connection_modal(cfg, false, window, cx);
        // Treat saving a recent quick connection as creating a brand-new saved connection,
        // while remembering its original DSN so saving updates/links the recent entry.
        self.data.new_conn.editing_id = None;
        self.data.new_conn.source_recent_dsn = Some(dsn.to_string());
        cx.notify();
    }

    pub fn copy_recent_quick_dsn(&mut self, dsn: &str, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(dsn.to_string()));
        self.show_toast(tr("已复制连接 DSN", "Copied connection DSN"), cx);
    }

    pub fn remove_recent_quick_connection(&mut self, dsn: &str, cx: &mut Context<Self>) {
        self.data
            .recent_quick_connections
            .retain(|item| item.key() != dsn);
        save_recent_quick_connections(&self.data.recent_quick_connections);
        self.show_toast(tr("已移出最近连接", "Removed from recent connections"), cx);
    }

    pub fn clear_recent_quick_connections(&mut self, cx: &mut Context<Self>) {
        self.data.recent_quick_connections.clear();
        save_recent_quick_connections(&self.data.recent_quick_connections);
        self.show_toast(tr("已清空最近连接记录", "Cleared recent connections"), cx);
    }

    pub fn open_new_group_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.open_dropdown = None;
        self.group_name_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.group_name_input.focus_handle(cx).focus(window, cx);
        self.data.active_modal = ActiveModal::ManageGroup { renaming: None };
        cx.notify();
    }

    pub fn open_rename_group_modal(
        &mut self,
        old_name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        self.group_name_input
            .update(cx, |s, cx| s.set_value(old_name.clone(), window, cx));
        self.group_name_input.focus_handle(cx).focus(window, cx);
        self.data.active_modal = ActiveModal::ManageGroup {
            renaming: Some(old_name),
        };
        cx.notify();
    }

    pub fn submit_group_modal(&mut self, cx: &mut Context<Self>) {
        let ActiveModal::ManageGroup { renaming } = self.data.active_modal.clone() else {
            return;
        };
        let new_name = self.group_name_input.read(cx).value().trim().to_string();
        if new_name.is_empty() {
            self.show_toast(tr("请输入分组名称", "Please enter a group name"), cx);
            return;
        }
        match renaming {
            None => {
                if self.data.connection_groups.iter().any(|g| g == &new_name) {
                    self.show_toast(
                        tf!("分组「{new_name}」已存在", "Group \"{new_name}\" already exists"),
                        cx,
                    );
                    return;
                }
                self.data.connection_groups.push(new_name.clone());
                save_connection_groups(&self.data.connection_groups);
                self.data.launcher_filter = LauncherGroupFilter::Group(new_name.clone());
                self.data.active_modal = ActiveModal::None;
                self.maybe_auto_push_sync(cx);
                self.notify_sidebar(cx);
                self.show_toast(
                    tf!("已创建分组「{new_name}」", "Created group \"{new_name}\""),
                    cx,
                );
            }
            Some(old_name) => {
                if old_name == new_name {
                    self.data.active_modal = ActiveModal::None;
                    cx.notify();
                    return;
                }
                if self.data.connection_groups.iter().any(|g| g == &new_name) {
                    self.show_toast(
                        tf!("分组「{new_name}」已存在", "Group \"{new_name}\" already exists"),
                        cx,
                    );
                    return;
                }
                if let Some(slot) = self
                    .data
                    .connection_groups
                    .iter_mut()
                    .find(|g| **g == old_name)
                {
                    *slot = new_name.clone();
                } else {
                    self.data.connection_groups.push(new_name.clone());
                }
                for conn in &mut self.data.connections {
                    if conn.normalized_group() == Some(old_name.as_str()) {
                        conn.group = Some(new_name.clone());
                    }
                }
                let mut ssh_changed = false;
                for host in &mut self.data.ssh_resources {
                    if host.normalized_group() == Some(old_name.as_str()) {
                        host.group = Some(new_name.clone());
                        ssh_changed = true;
                    }
                }
                let mut s3_changed = false;
                for store in &mut self.data.object_storage_resources {
                    if store.normalized_group() == Some(old_name.as_str()) {
                        store.group = Some(new_name.clone());
                        s3_changed = true;
                    }
                }
                if let Some(active) = self.data.active_conn.as_mut() {
                    if active.normalized_group() == Some(old_name.as_str()) {
                        active.group = Some(new_name.clone());
                    }
                }
                if self.data.launcher_filter == LauncherGroupFilter::Group(old_name.clone()) {
                    self.data.launcher_filter = LauncherGroupFilter::Group(new_name.clone());
                }
                if self.data.launcher_collapsed_groups.remove(&old_name) {
                    self.data.launcher_collapsed_groups.insert(new_name.clone());
                }
                save_connections(&self.data.connections);
                if ssh_changed {
                    velodeck_config::save_ssh_resources(&self.data.ssh_resources);
                }
                if s3_changed {
                    velodeck_config::save_object_storage_resources(
                        &self.data.object_storage_resources,
                    );
                }
                save_connection_groups(&self.data.connection_groups);
                self.data.active_modal = ActiveModal::None;
                self.maybe_auto_push_sync(cx);
                self.notify_sidebar(cx);
                self.show_toast(tf!("已重命名为「{new_name}」", "Renamed to \"{new_name}\""), cx);
            }
        }
    }

    pub fn delete_connection_group(&mut self, name: &str, cx: &mut Context<Self>) {
        self.data.connection_groups.retain(|g| g != name);
        let mut moved = 0usize;
        for conn in &mut self.data.connections {
            if conn.normalized_group() == Some(name) {
                conn.group = None;
                moved += 1;
            }
        }
        let mut ssh_changed = false;
        for host in &mut self.data.ssh_resources {
            if host.normalized_group() == Some(name) {
                host.group = None;
                ssh_changed = true;
                moved += 1;
            }
        }
        let mut s3_changed = false;
        for store in &mut self.data.object_storage_resources {
            if store.normalized_group() == Some(name) {
                store.group = None;
                s3_changed = true;
                moved += 1;
            }
        }
        if let Some(active) = self.data.active_conn.as_mut() {
            if active.normalized_group() == Some(name) {
                active.group = None;
            }
        }
        if self.data.launcher_filter == LauncherGroupFilter::Group(name.to_string()) {
            self.data.launcher_filter = LauncherGroupFilter::All;
        }
        self.data.launcher_collapsed_groups.remove(name);
        save_connections(&self.data.connections);
        if ssh_changed {
            velodeck_config::save_ssh_resources(&self.data.ssh_resources);
        }
        if s3_changed {
            velodeck_config::save_object_storage_resources(&self.data.object_storage_resources);
        }
        save_connection_groups(&self.data.connection_groups);
        self.maybe_auto_push_sync(cx);
        self.notify_sidebar(cx);
        let msg = if moved > 0 {
            tf!(
                "已删除分组「{name}」，{moved} 项资源已移至未分组",
                "Deleted group \"{name}\"; moved {moved} resources to Ungrouped"
            )
        } else {
            tf!("已删除分组「{name}」", "Deleted group \"{name}\"")
        };
        self.show_toast(msg, cx);
    }

    fn normalize_and_register_group(&mut self, group: Option<String>) -> Option<String> {
        let clean_group = group
            .map(|g| g.trim().to_string())
            .filter(|g| !g.is_empty());
        if let Some(g) = clean_group.as_ref() {
            if !self.data.connection_groups.iter().any(|x| x == g) {
                self.data.connection_groups.push(g.clone());
                save_connection_groups(&self.data.connection_groups);
            }
        }
        clean_group
    }

    fn finish_move_group(&mut self, clean_group: Option<String>, cx: &mut Context<Self>) {
        self.maybe_auto_push_sync(cx);
        self.notify_sidebar(cx);
        let msg = match clean_group {
            Some(g) => tf!("已移至分组「{g}」", "Moved to group \"{g}\""),
            None => tr("已移至未分组", "Moved to Ungrouped").to_string(),
        };
        self.show_toast(msg, cx);
    }

    pub fn set_connection_group(
        &mut self,
        conn_id: &str,
        group: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let clean_group = self.normalize_and_register_group(group);
        if let Some(conn) = self.data.connections.iter_mut().find(|c| c.id == conn_id) {
            conn.group = clean_group.clone();
        }
        if let Some(active) = self.data.active_conn.as_mut() {
            if active.id == conn_id {
                active.group = clean_group.clone();
            }
        }
        save_connections(&self.data.connections);
        self.finish_move_group(clean_group, cx);
    }

    pub fn set_ssh_resource_group(
        &mut self,
        host_id: &str,
        group: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let clean_group = self.normalize_and_register_group(group);
        if let Some(host) = self.data.ssh_resources.iter_mut().find(|h| h.id == host_id) {
            host.group = clean_group.clone();
        }
        velodeck_config::save_ssh_resources(&self.data.ssh_resources);
        self.finish_move_group(clean_group, cx);
    }

    pub fn set_s3_resource_group(
        &mut self,
        store_id: &str,
        group: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let clean_group = self.normalize_and_register_group(group);
        if let Some(store) = self
            .data
            .object_storage_resources
            .iter_mut()
            .find(|s| s.id == store_id)
        {
            store.group = clean_group.clone();
        }
        velodeck_config::save_object_storage_resources(&self.data.object_storage_resources);
        self.finish_move_group(clean_group, cx);
    }

    pub fn toggle_connection_pinned(&mut self, conn_id: &str, cx: &mut Context<Self>) {
        let mut now_pinned = false;
        if let Some(conn) = self.data.connections.iter_mut().find(|c| c.id == conn_id) {
            conn.pinned = !conn.pinned;
            now_pinned = conn.pinned;
        }
        if let Some(active) = self.data.active_conn.as_mut() {
            if active.id == conn_id {
                active.pinned = now_pinned;
            }
        }
        save_connections(&self.data.connections);
        self.maybe_auto_push_sync(cx);
        self.notify_sidebar(cx);
        self.show_toast(
            if now_pinned {
                tr("已添加到星标置顶", "Pinned connection")
            } else {
                tr("已取消星标置顶", "Unpinned connection")
            },
            cx,
        );
    }

    pub fn copy_connection_dsn(&mut self, conn_id: &str, cx: &mut Context<Self>) {
        let Some(cfg) = self.data.connections.iter().find(|c| c.id == conn_id) else {
            return;
        };
        let dsn = cfg.to_dsn();
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(dsn));
        self.show_toast(tr("已复制连接 DSN", "Copied connection DSN"), cx);
    }

    pub fn duplicate_connection(&mut self, conn_id: &str, cx: &mut Context<Self>) {
        let Some(pos) = self.data.connections.iter().position(|c| c.id == conn_id) else {
            return;
        };
        let mut cloned = self.data.connections[pos].clone();
        cloned.id = format!("conn-{}", uuid::Uuid::new_v4().simple());
        cloned.name = tf!("{} (副本)", "{} (Copy)", cloned.name);
        cloned.pinned = false;
        self.data.connections.insert(pos + 1, cloned);
        save_connections(&self.data.connections);
        self.maybe_auto_push_sync(cx);
        self.notify_sidebar(cx);
        self.show_toast(tr("已复制连接配置", "Duplicated connection"), cx);
    }

    pub fn delete_connection(&mut self, conn_id: &str, cx: &mut Context<Self>) {
        self.data.connections.retain(|c| c.id != conn_id);
        let prev_recent_len = self.data.recent_quick_connections.len();
        self.data
            .recent_quick_connections
            .retain(|item| item.config.id != conn_id);
        crate::config::secrets::delete_connection_secrets(conn_id);
        if self.data.recent_quick_connections.len() != prev_recent_len {
            save_recent_quick_connections(&self.data.recent_quick_connections);
        }
        save_connections(&self.data.connections);
        self.maybe_auto_push_sync(cx);
        self.notify_sidebar(cx);
        self.show_toast(tr("已删除连接", "Deleted connection"), cx);
    }

    pub fn set_launcher_view_mode(&mut self, mode: LauncherViewMode, cx: &mut Context<Self>) {
        if self.data.launcher_view == mode {
            return;
        }
        self.data.launcher_view = mode;
        self.data.settings.launcher_view_mode = mode.as_setting().to_string();
        save_settings(&self.data.settings);
        cx.notify();
    }

    pub fn clear_launcher_filters(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.data.launcher_search.clear();
        self.data.launcher_driver_filter = None;
        self.data.launcher_resource_filter = LauncherResourceFilter::All;
        self.launcher_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        cx.notify();
    }
}

pub fn parse_quick_ssh_uri(raw: &str) -> Option<velodeck_core::resource::SshResourceConfig> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') {
        return None;
    }

    let (explicit_scheme, body) = if let Some(rest) = trimmed
        .strip_prefix("ssh://")
        .or_else(|| trimmed.strip_prefix("SSH://"))
    {
        (true, rest)
    } else if !trimmed.contains("://") && trimmed.contains('@') && !trimmed.contains('/') {
        (false, trimmed)
    } else {
        return None;
    };

    let without_path = body.split('/').next().unwrap_or(body).trim();
    if without_path.is_empty() {
        return None;
    }

    let (username, host_port) = match without_path.rsplit_once('@') {
        Some((user, hp)) if !user.trim().is_empty() => (user.trim().to_owned(), hp.trim()),
        Some((_, hp)) => ("root".to_owned(), hp.trim()),
        None if explicit_scheme => ("root".to_owned(), without_path),
        None => return None,
    };

    let (address, port) = if let Some(rest) = host_port.strip_prefix('[') {
        let (addr, after) = rest.split_once(']')?;
        let port = after
            .strip_prefix(':')
            .and_then(|p| p.trim().parse::<u16>().ok())
            .unwrap_or(22);
        (addr.trim().to_owned(), port)
    } else if let Some((addr, port_str)) = host_port.rsplit_once(':') {
        let port = port_str.trim().parse::<u16>().ok()?;
        (addr.trim().to_owned(), port)
    } else {
        (host_port.to_owned(), 22)
    };

    if address.is_empty() || address.contains(' ') {
        return None;
    }

    Some(velodeck_core::resource::SshResourceConfig {
        id: format!("quick-ssh-{}", uuid::Uuid::new_v4().simple()),
        name: format!("{username}@{address}"),
        address,
        port: if port == 0 { 22 } else { port },
        username,
        ..velodeck_core::resource::SshResourceConfig::default()
    })
}

#[cfg(test)]
mod quick_ssh_tests {
    use super::*;

    #[test]
    fn parses_ssh_uris_and_shorthand_without_matching_db_uris() {
        let cfg = parse_quick_ssh_uri("ssh://deploy@10.0.0.5:2222").expect("ssh scheme");
        assert_eq!(cfg.username, "deploy");
        assert_eq!(cfg.address, "10.0.0.5");
        assert_eq!(cfg.port, 2222);

        let bare = parse_quick_ssh_uri("ops@bastion.internal:2200").expect("bare user@host:port");
        assert_eq!(bare.username, "ops");
        assert_eq!(bare.address, "bastion.internal");
        assert_eq!(bare.port, 2200);

        let v6 = parse_quick_ssh_uri("ssh://root@[::1]:2222").expect("ipv6");
        assert_eq!(v6.address, "::1");
        assert_eq!(v6.port, 2222);

        assert!(parse_quick_ssh_uri("postgres://user@localhost:5432/app").is_none());
        assert!(parse_quick_ssh_uri("sqlite:///tmp/test.db").is_none());
    }
}
