use super::*;

impl VeloDbApp {
    pub fn open_edit_connection_modal(
        &mut self,
        conn: ConnectionConfig,
        return_to_manager: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let defaults = NewConnForm::default();
        let (
            ssh_enabled,
            ssh_protocol,
            ssh_host,
            ssh_port,
            ssh_user,
            ssh_auth,
            ssh_key_path,
            ssh_password,
            ssh_passphrase,
        ) = if let Some(ssh) = conn.ssh {
            let proto = match ssh.protocol.to_ascii_lowercase().as_str() {
                "socks5" => "socks5".to_string(),
                "http" | "http_connect" | "https" => "http".to_string(),
                _ => "ssh".to_string(),
            };
            let auth = if ssh.auth_type.is_empty() {
                defaults.ssh_auth
            } else {
                ssh.auth_type
            };
            let default_port = match proto.as_str() {
                "socks5" => "1080".to_string(),
                "http" => "8080".to_string(),
                _ => defaults.ssh_port,
            };
            (
                ssh.enabled,
                proto,
                if ssh.host.is_empty() {
                    defaults.ssh_host
                } else {
                    ssh.host
                },
                if ssh.port == 0 {
                    default_port
                } else {
                    ssh.port.to_string()
                },
                if ssh.username.is_empty() {
                    defaults.ssh_user
                } else {
                    ssh.username
                },
                auth,
                if ssh.private_key_path.is_empty() {
                    defaults.ssh_key_path
                } else {
                    ssh.private_key_path
                },
                ssh.password.unwrap_or_default(),
                ssh.passphrase.unwrap_or_default(),
            )
        } else {
            (
                false,
                defaults.ssh_protocol,
                defaults.ssh_host,
                defaults.ssh_port,
                defaults.ssh_user,
                defaults.ssh_auth,
                defaults.ssh_key_path,
                String::new(),
                String::new(),
            )
        };

        self.data.new_conn = NewConnForm {
            editing_id: Some(conn.id),
            source_recent_dsn: None,
            return_to_manager,
            driver: conn.driver,
            uri: conn.driver_uri.unwrap_or_default(),
            name: conn.name,
            group: conn.group.unwrap_or_default(),
            pinned: conn.pinned,
            tag: conn.label,
            color: conn.color,
            host: conn.host,
            port: conn.port.to_string(),
            database: conn.database,
            username: conn.username,
            password: conn.password,
            sqlite_path: conn.file_path.unwrap_or(defaults.sqlite_path),
            ssl_mode: conn.ssl_mode,
            ssh_enabled,
            ssh_protocol,
            ssh_host,
            ssh_port,
            ssh_user,
            ssh_auth,
            ssh_key_path,
            ssh_password,
            ssh_passphrase,
            ssh_config_hosts: Vec::new(),
            ssh_agent_socket: None,
            read_only: conn.read_only,
            mcp_allowed: conn.mcp_allowed,
            test_status: None,
        };
        self.data.open_dropdown = None;
        let _ = self.ensure_nc_inputs(window, cx);
        if let Some(ni) = self.nc_inputs.as_ref() {
            ni.uri.update(cx, |s, cx| {
                s.set_value(self.data.new_conn.uri.clone(), window, cx)
            });
        }
        self.sync_new_conn_inputs(window, cx);
        self.sync_new_conn_ssh_inputs(window, cx);
        self.data.active_modal = ActiveModal::NewConnection { step: 2 };
        cx.notify();
    }

    pub fn save_conn_from_form(&mut self, connect_after: bool, cx: &mut Context<Self>) {
        let cfg = match self.build_conn_from_form(cx) {
            Ok(cfg) => cfg,
            Err(e) => { self.show_toast(e.to_string(), cx); return; }
        };
        if cfg.driver.is_file_based() && !cfg.file_path.as_deref().is_some_and(|p| std::path::Path::new(p).is_absolute()) {
            self.show_toast(
                tr("请选择数据库文件或输入绝对路径", "Select a database file or enter an absolute path"),
                cx,
            );
            return;
        }
        let prev_dsn = self.edited_connection().map(|c| c.to_dsn());
        let source_recent_dsn = self.data.new_conn.source_recent_dsn.take();
        if let Some(edit_id) = self.data.new_conn.editing_id.clone() {
            if let Some(pos) = self.data.connections.iter().position(|c| c.id == edit_id) {
                self.data.connections[pos] = cfg.clone();
            } else {
                self.data.connections.insert(0, cfg.clone());
            }
        } else {
            self.data.connections.insert(0, cfg.clone());
        }
        if let Some(g) = cfg.normalized_group() {
            if !self.data.connection_groups.iter().any(|x| x == g) {
                self.data.connection_groups.push(g.to_string());
                save_connection_groups(&self.data.connection_groups);
            }
        }
        if sync_recent_quick_connections_on_save(
            &mut self.data.recent_quick_connections,
            &cfg,
            prev_dsn.as_deref(),
            source_recent_dsn.as_deref(),
        ) {
            save_recent_quick_connections(&self.data.recent_quick_connections);
        }
        save_connections(&self.data.connections);
        self.maybe_auto_push_sync(cx);

        if connect_after {
            self.data.new_conn.editing_id = Some(cfg.id.clone());
            self.data.open_dropdown = None;
            self.connect_with_config(cfg, cx);
            return;
        }

        let mut needs_reconnect_hint = false;
        if let Some(active) = self.data.active_conn.as_mut() {
            if active.id == cfg.id {
                let conn_params_changed = active.driver != cfg.driver
                    || active.host != cfg.host
                    || active.port != cfg.port
                    || active.username != cfg.username
                    || active.password != cfg.password
                    || active.ssl_mode != cfg.ssl_mode
                    || (!active.driver.supports_grid_edit() && active.read_only != cfg.read_only)
                    || active.driver_uri != cfg.driver_uri
                    || active.database != cfg.database
                    || active.file_path != cfg.file_path
                    || active.ssh != cfg.ssh;
                active.name = cfg.name.clone();
                active.env = cfg.env.clone();
                active.label = cfg.label.clone();
                active.color = cfg.color.clone();
                active.read_only = cfg.read_only;
                active.group = cfg.group.clone();
                active.pinned = cfg.pinned;
                needs_reconnect_hint = conn_params_changed;
            }
        }

        let return_to_manager = self.data.new_conn.return_to_manager;
        self.data.new_conn.editing_id = None;
        self.data.new_conn.return_to_manager = false;
        self.data.open_dropdown = None;
        self.data.active_modal = if return_to_manager {
            ActiveModal::ConnectionManager
        } else {
            ActiveModal::None
        };
        self.nc_inputs = None;
        if needs_reconnect_hint {
            self.show_toast(
                tr(
                    "连接配置已保存（重新连接后生效）",
                    "Connection saved (reconnect to apply changes)",
                ),
                cx,
            );
        } else {
            self.show_toast(tr("连接配置已保存", "Connection saved"), cx);
        }
    }

    pub(in crate::ui) fn edited_connection(&self) -> Option<&ConnectionConfig> {
        let id = self.data.new_conn.editing_id.as_deref()?;
        self.data.connections.iter().find(|conn| conn.id == id)
    }

    pub fn build_conn_from_form(&self, cx: &gpui::App) -> crate::adapter::AdapterResult<ConnectionConfig> {
        let nc = &self.data.new_conn;
        let existing = self.edited_connection();
        let existing_driver = existing.map(|conn| conn.driver);
        nc.driver.check_connection_availability(existing_driver)?;
        let Some(ni) = self.nc_inputs.as_ref() else {
            return Err(AdapterError::InvalidConfig(
                tr("连接表单未初始化", "Connection form not initialized").into(),
            ));
        };
        let uri = ni.uri.read(cx).value();
        let parsed_uri = match (!uri.trim().is_empty())
            .then(|| ConnectionConfig::from_connection_uri(&uri, existing_driver))
        {
            Some(Err(error @ AdapterError::NewConnectionUnavailable(_))) => return Err(error),
            parsed => parsed,
        };
        let host = ni.host.read(cx).value().to_string();
        let port: u16 = ni
            .port
            .read(cx)
            .value()
            .trim()
            .parse()
            .unwrap_or(nc.driver.default_port());
        let database = ni.db.read(cx).value().to_string();
        let username = ni.user.read(cx).value().to_string();
        let password = ni.pass.read(cx).value().to_string();
        let name = ni.name.read(cx).value().to_string();
        let group_raw = ni.group.read(cx).value().trim().to_string();
        let group = (!group_raw.is_empty()).then_some(group_raw);
        let tag = ni.tag.read(cx).value().to_string();

        let ssh_secret = ni.ssh_secret.read(cx).value().to_string();

        let file_based = nc.driver.is_file_based();
        let ssh = if !file_based && nc.ssh_enabled {
            let proto = match nc.ssh_protocol.to_ascii_lowercase().as_str() {
                "socks5" => "socks5".to_string(),
                "http" => "http".to_string(),
                _ => "ssh".to_string(),
            };
            let is_proxy = proto != "ssh";
            let (passphrase, ssh_password) = if is_proxy || nc.ssh_auth == "password" {
                (
                    (!nc.ssh_passphrase.is_empty()).then(|| nc.ssh_passphrase.clone()),
                    (!ssh_secret.is_empty()).then_some(ssh_secret),
                )
            } else if nc.ssh_auth == "agent" {
                (
                    (!nc.ssh_passphrase.is_empty()).then(|| nc.ssh_passphrase.clone()),
                    (!nc.ssh_password.is_empty()).then(|| nc.ssh_password.clone()),
                )
            } else {
                (
                    (!ssh_secret.is_empty()).then_some(ssh_secret),
                    (!nc.ssh_password.is_empty()).then(|| nc.ssh_password.clone()),
                )
            };
            let default_port = match proto.as_str() {
                "socks5" => 1080u16,
                "http" => 8080u16,
                _ => 22u16,
            };
            Some(SshTunnelConfig {
                enabled: true,
                protocol: proto,
                host: ni.ssh_host.read(cx).value().to_string(),
                port: ni
                    .ssh_port
                    .read(cx)
                    .value()
                    .trim()
                    .parse()
                    .unwrap_or(default_port),
                username: ni.ssh_user.read(cx).value().to_string(),
                auth_type: if is_proxy {
                    "password".to_string()
                } else {
                    nc.ssh_auth.clone()
                },
                private_key_path: if is_proxy {
                    String::new()
                } else {
                    ni.ssh_key.read(cx).value().to_string()
                },
                passphrase,
                password: ssh_password,
            })
        } else {
            None
        };

        let tag_lower = tag.to_ascii_lowercase();
        let env = if tag.contains("生产") || tag_lower == "prod" || tag_lower.contains("production") {
            "prod"
        } else if tag.contains("预发") || tag_lower == "staging" || tag_lower.contains("stage") {
            "staging"
        } else if tag.contains("开发") || tag_lower == "dev" || tag_lower.contains("development") {
            "dev"
        } else if tag.contains("本地") || tag_lower == "local" {
            "local"
        } else {
            "custom"
        };

        let mut cfg = ConnectionConfig {
            id: nc
                .editing_id
                .clone()
                .unwrap_or_else(|| format!("conn-{}", uuid::Uuid::new_v4().simple())),
            driver: nc.driver,
            name: if name.trim().is_empty() {
                format!("new_{}_conn", nc.driver.display_name().to_lowercase())
            } else {
                name
            },
            env: env.to_string(),
            label: if tag.trim().is_empty() {
                tr("自定义", "Custom").to_string()
            } else {
                tag
            },
            color: nc.color.clone(),
            host: if file_based { String::new() } else if host.trim().is_empty() {
                "127.0.0.1".to_string()
            } else {
                host
            },
            port: if file_based { 0 } else { port },
            database: if file_based { "main".into() } else { database.trim().to_string() },
            username: if file_based { String::new() } else if username.trim().is_empty() {
                nc.driver.default_user().to_string()
            } else {
                username
            },
            password: if file_based { String::new() } else { password },
            driver_uri: None,
            file_path: file_based.then(|| ni.path.read(cx).value().to_string()),
            ssl_mode: if file_based { SslMode::Disable } else { nc.ssl_mode },
            ssh,
            read_only: nc.read_only,
            mcp_allowed: nc.mcp_allowed,
            group,
            pinned: nc.pinned,
        };
        if nc.driver.uses_uri_form() && !file_based {
            let Some(parsed) = parsed_uri else {
                return Err(crate::adapter::AdapterError::InvalidConfig(tf!(
                    "请输入 {} 连接 URI",
                    "Please enter a {} connection URI",
                    nc.driver.display_name()
                )));
            };
            let parsed = parsed?;
            if parsed.driver != nc.driver {
                return Err(crate::adapter::AdapterError::InvalidConfig(
                    tr("URI 与数据库类型不匹配", "URI does not match selected driver").into(),
                ));
            }
            cfg = ConnectionConfig {
                id: cfg.id,
                name: cfg.name,
                label: cfg.label,
                env: cfg.env,
                color: cfg.color,
                ssh: cfg.ssh,
                read_only: cfg.read_only,
                mcp_allowed: cfg.mcp_allowed,
                group: cfg.group,
                pinned: cfg.pinned,
                ..parsed
            };
        }
        Ok(cfg)
    }

    pub fn test_new_conn(&mut self, cx: &mut Context<Self>) {
        let cfg = match self.build_conn_from_form(cx) {
            Ok(cfg) => cfg,
            Err(e) => { self.show_toast(e.to_string(), cx); return; }
        };
        self.load_connection(
            ConnectionLoadKind::TestConnection,
            tf!("测试连接 {}", "Testing connection {}", cfg.name),
            async move { create_adapter_async(cfg).await?.test_connection().await },
            |app, info, cx| {
                app.show_toast(
                    tf!(
                        "✓ 连接测试成功 ({} · {}ms)",
                        "✓ Connection succeeded ({} · {}ms)",
                        info.server_version,
                        info.rtt_ms
                    ),
                    cx,
                );
            },
            cx,
        );
    }

}
