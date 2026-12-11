use std::path::PathBuf;

use gpui::{AppContext as _, Context, Entity, Subscription, Window};
use velodeck_config::{
    detect_portus_config_dir, import_portus_settings, import_ssh_config_resources,
    save_connections, save_port_forwards, save_shell_snippets, save_ssh_resources,
};
use velodeck_core::i18n::tr;
use velodeck_core::resource::{SshAuthMode, SshResourceConfig};
use velodeck_core::types::ConnectionConfig;
use velodeck_ssh::tunnel::{start_tunnel, TunnelEvent};

use super::VeloDbApp;
use crate::tf;
use crate::ui::state::{LauncherGroupFilter, LauncherResourceFilter, TabItem, TabKind};
use crate::ui::terminal::{TerminalTabEvent, TerminalTabView};

impl VeloDbApp {
    pub fn has_terminal_tabs(&self) -> bool {
        !self.terminal_tabs.is_empty()
    }

    pub fn active_terminal_view(&self) -> Option<&Entity<TerminalTabView>> {
        self.terminal_tabs.get(&self.data.active_tab_id)
    }

    pub fn sync_terminal_telemetry_visibility(&self, cx: &mut gpui::App) {
        for (id, view) in &self.terminal_tabs {
            let active = !self.data.show_home_tab && id == &self.data.active_tab_id;
            view.update(cx, |v, cx| v.set_telemetry_active(active, cx));
        }
    }

    pub fn sync_terminal_settings(&self, window: &Window, cx: &mut gpui::App) {
        let is_dark = self.theme(window).is_dark;
        let settings = self.data.settings.clone();
        for view in self.terminal_tabs.values() {
            view.update(cx, |tv, cx| tv.apply_settings(&settings, is_dark, cx));
        }
        for fm in self.file_manager_tabs.values() {
            fm.update(cx, |view, cx| view.apply_settings(settings.clone(), cx));
        }
    }

    pub fn open_local_terminal_tab(
        &mut self,
        working_dir: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_active_tab_inputs(cx);
        let id = format!("tab-term-{}", uuid::Uuid::new_v4().simple());
        let is_dark = self.theme(window).is_dark;
        let settings = self.data.settings.clone();
        let term_view = cx.new(|cx| TerminalTabView::new_local(working_dir, settings, is_dark, window, cx));
        let title = term_view.read(cx).active_title(cx);

        let sub = self.subscribe_terminal_tab(&id, &term_view, window, cx);
        self.terminal_tabs.insert(id.clone(), term_view.clone());
        self.terminal_tab_subs.insert(id.clone(), sub);
        self.data.tabs.push(TabItem {
            id: id.clone(),
            title,
            kind: TabKind::LocalTerminal,
            table_state: None,
            sql_state: None,
            ssh_resource_id: None,
            file_protocol: None,
            file_resource_id: None,
        });
        self.data.active_tab_id = id;
        self.data.show_home_tab = false;
        self.sync_terminal_telemetry_visibility(cx);
        term_view.update(cx, |v, cx| v.focus_active_pane(window, cx));
        self.persist_workspace_session(cx);
        self.notify_sidebar(cx);
        cx.notify();
    }

    pub fn open_ssh_tab(
        &mut self,
        mut host: SshResourceConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if host.address.trim().is_empty() {
            self.show_toast(tr("SSH 主机地址不能为空", "SSH address cannot be empty"), cx);
            return;
        }
        if host.port == 0 {
            host.port = 22;
        }
        if host.username.trim().is_empty() {
            host.username = "root".to_owned();
        }

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if let Some(saved) = self.data.ssh_resources.iter_mut().find(|h| h.id == host.id) {
            saved.last_connected_at = Some(now);
            let _ = save_ssh_resources(&self.data.ssh_resources);
        }

        self.save_active_tab_inputs(cx);
        let id = format!("tab-ssh-{}", uuid::Uuid::new_v4().simple());
        let is_dark = self.theme(window).is_dark;
        let settings = self.data.settings.clone();
        let all_hosts = self.data.ssh_resources.clone();
        let title = host.display_title().to_owned();
        let host_id = if host.id.is_empty() {
            None
        } else {
            Some(host.id.clone())
        };

        let term_view =
            cx.new(|cx| TerminalTabView::new_ssh(host, all_hosts, settings, is_dark, window, cx));
        let sub = self.subscribe_terminal_tab(&id, &term_view, window, cx);
        self.terminal_tabs.insert(id.clone(), term_view.clone());
        self.terminal_tab_subs.insert(id.clone(), sub);
        self.data.tabs.push(TabItem {
            id: id.clone(),
            title,
            kind: TabKind::SshTerminal,
            table_state: None,
            sql_state: None,
            ssh_resource_id: host_id,
            file_protocol: None,
            file_resource_id: None,
        });
        self.data.active_tab_id = id;
        self.data.show_home_tab = false;
        self.sync_terminal_telemetry_visibility(cx);
        term_view.update(cx, |v, cx| v.focus_active_pane(window, cx));
        self.persist_workspace_session(cx);
        self.notify_sidebar(cx);
        cx.notify();
    }

    pub fn open_ssh_for_db_connection(
        &mut self,
        conn: &ConnectionConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ssh) = conn.ssh.as_ref().filter(|s| s.enabled && !s.host.trim().is_empty()) else {
            self.show_toast(
                tr("该连接未启用 SSH 隧道", "This database connection has no SSH tunnel configured"),
                cx,
            );
            return;
        };
        if let Some(res_id) = ssh.ssh_resource_id.as_deref() {
            if let Some(saved) = self
                .data
                .ssh_resources
                .iter()
                .find(|h| h.id == res_id)
                .cloned()
            {
                self.open_ssh_tab(saved, window, cx);
                return;
            }
        }
        let auth_mode = match ssh.auth_type.as_str() {
            "password" => SshAuthMode::Password,
            "agent" => SshAuthMode::Agent,
            _ => SshAuthMode::Key,
        };
        let host = SshResourceConfig {
            id: format!("db-tunnel-{}", conn.id),
            name: format!("{} (SSH)", conn.name),
            address: ssh.host.clone(),
            port: if ssh.port == 0 { 22 } else { ssh.port },
            username: if ssh.username.trim().is_empty() {
                "root".to_owned()
            } else {
                ssh.username.clone()
            },
            auth_mode,
            identity_file: ssh.private_key_path.clone(),
            password: ssh.password.clone().unwrap_or_default(),
            passphrase: ssh.passphrase.clone().unwrap_or_default(),
            color: conn.color.clone(),
            env: conn.env.clone(),
            ..SshResourceConfig::default()
        };
        self.open_ssh_tab(host, window, cx);
    }

    fn subscribe_terminal_tab(
        &self,
        tab_id: &str,
        term_view: &Entity<TerminalTabView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Subscription {
        let tid = tab_id.to_owned();
        cx.subscribe_in(
            term_view,
            window,
            move |this, _, event: &TerminalTabEvent, window, cx| match event {
                TerminalTabEvent::TitleChanged(title) => {
                    if let Some(tab) = this.data.tabs.iter_mut().find(|t| t.id == tid) {
                        if tab.kind == TabKind::LocalTerminal {
                            tab.title = title.clone();
                        }
                    }
                    cx.notify();
                }
                TerminalTabEvent::StateChanged => {
                    cx.notify();
                }
                TerminalTabEvent::PopOutFileManager {
                    target,
                    current_path,
                } => {
                    this.open_file_manager_tab(
                        target.clone(),
                        Some(current_path.clone()),
                        window,
                        cx,
                    );
                }
                TerminalTabEvent::ImportToDatabase {
                    target,
                    remote_path,
                    file_name,
                } => {
                    this.start_import_from_file_manager(
                        target.clone(),
                        remote_path.clone(),
                        file_name.clone(),
                        cx,
                    );
                }
                TerminalTabEvent::UserInput {
                    source_pane_id,
                    bytes,
                } => {
                    if this.data.terminal_broadcast_input && !bytes.is_empty() {
                        let targets: Vec<(String, Entity<TerminalTabView>)> = this
                            .terminal_tabs
                            .iter()
                            .map(|(k, v)| (k.clone(), v.clone()))
                            .collect();
                        for (other_id, tv) in targets {
                            let skip = (other_id == tid).then_some(*source_pane_id);
                            tv.update(cx, |view, cx| view.write_broadcast_bytes(skip, bytes, cx));
                        }
                    }
                }
            },
        )
    }

    pub fn toggle_home_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.has_workspace_sessions() {
            return;
        }
        self.data.show_home_tab = !self.data.show_home_tab;
        self.sync_terminal_telemetry_visibility(cx);
        if !self.data.show_home_tab {
            if let Some(tv) = self.active_terminal_view().cloned() {
                tv.update(cx, |v, cx| v.focus_active_pane(window, cx));
            }
        }
        self.notify_sidebar(cx);
        cx.notify();
    }

    pub fn start_port_forward(&mut self, rule_id: &str, cx: &mut Context<Self>) {
        let Some(rule) = self
            .data
            .port_forwards
            .iter()
            .find(|r| r.id == rule_id)
            .cloned()
        else {
            return;
        };
        let Some(host) = self
            .data
            .ssh_resources
            .iter()
            .find(|h| h.id == rule.resource_id)
            .cloned()
        else {
            self.data.tunnel_errors.insert(
                rule_id.to_owned(),
                tr("未找到对应的 SSH 主机", "Target SSH host not found").to_owned(),
            );
            cx.notify();
            return;
        };

        self.stop_port_forward(rule_id, cx);
        self.data.tunnel_errors.remove(rule_id);
        let (tx, rx) = async_channel::unbounded::<TunnelEvent>();
        let handle = start_tunnel(rule, host, self.data.ssh_resources.clone(), tx);
        self.active_tunnels.insert(rule_id.to_owned(), handle);

        let rid = rule_id.to_owned();
        cx.spawn(async move |this, cx| {
            while let Ok(ev) = rx.recv().await {
                let keep = this
                    .update(cx, |app, cx| match ev {
                        TunnelEvent::Active(id) => {
                            app.data.tunnel_errors.remove(&id);
                            app.data.active_tunnel_ids.insert(id);
                            app.notify_sidebar(cx);
                            cx.notify();
                        }
                        TunnelEvent::Stopped(id) => {
                            app.data.active_tunnel_ids.remove(&id);
                            app.active_tunnels.remove(&id);
                            app.notify_sidebar(cx);
                            cx.notify();
                        }
                        TunnelEvent::Error(id, msg) => {
                            app.data.tunnel_errors.insert(id, msg);
                            app.notify_sidebar(cx);
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !keep {
                    break;
                }
            }
            let _ = this.update(cx, |app, _| {
                app.data.active_tunnel_ids.remove(&rid);
                app.active_tunnels.remove(&rid);
            });
        })
        .detach();
        cx.notify();
    }

    pub fn stop_port_forward(&mut self, rule_id: &str, cx: &mut Context<Self>) {
        if let Some(mut handle) = self.active_tunnels.remove(rule_id) {
            handle.stop();
        }
        self.data.active_tunnel_ids.remove(rule_id);
        self.notify_sidebar(cx);
        cx.notify();
    }

    pub fn refresh_resource_groups(&mut self) {
        let mut merged = velodeck_config::load_all_resource_groups(
            &self.data.connections,
            &self.data.ssh_resources,
            &self.data.object_storage_resources,
        );
        for existing in &self.data.connection_groups {
            if !merged.contains(existing) {
                merged.push(existing.clone());
            }
        }
        merged.sort_by_cached_key(|g| g.to_lowercase());
        self.data.connection_groups = merged;
    }

    pub fn import_ssh_config_action(&mut self, cx: &mut Context<Self>) {
        match import_ssh_config_resources() {
            Ok(imported) => {
                let mut added = 0usize;
                for host in imported {
                    let dup = self.data.ssh_resources.iter().any(|existing| {
                        (existing.address.eq_ignore_ascii_case(&host.address)
                            && existing.port == host.port
                            && existing.username == host.username)
                            || existing.name.eq_ignore_ascii_case(&host.name)
                    });
                    if !dup {
                        self.data.ssh_resources.push(host);
                        added += 1;
                    }
                }
                if added > 0 {
                    let _ = save_ssh_resources(&self.data.ssh_resources);
                    self.refresh_resource_groups();
                    self.data.launcher_resource_filter = LauncherResourceFilter::Ssh;
                    self.data.launcher_filter = LauncherGroupFilter::All;
                }
                self.show_toast(
                    tf!("从 ~/.ssh/config 导入 {added} 台主机", "Imported {added} host(s) from ~/.ssh/config"),
                    cx,
                );
                self.notify_sidebar(cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(
                    tf!("导入 ~/.ssh/config 失败: {err}", "Failed importing ~/.ssh/config: {err}"),
                    cx,
                );
            }
        }
    }

    pub fn import_portus_action(&mut self, cx: &mut Context<Self>) {
        let Some(dir) = detect_portus_config_dir() else {
            self.show_toast(
                tr("未检测到 Portus 配置目录", "Portus config directory not found"),
                cx,
            );
            return;
        };
        match import_portus_settings(&dir) {
            Ok(bundle) => {
                let mut added_hosts = 0usize;
                for host in bundle.ssh_hosts {
                    let dup = self.data.ssh_resources.iter().any(|existing| {
                        existing.address.eq_ignore_ascii_case(&host.address)
                            && existing.port == host.port
                            && existing.username == host.username
                    });
                    if !dup {
                        self.data.ssh_resources.push(host);
                        added_hosts += 1;
                    }
                }
                let mut added_tunnels = 0usize;
                for rule in bundle.port_forwards {
                    if !self.data.port_forwards.iter().any(|r| r.id == rule.id) {
                        self.data.port_forwards.push(rule);
                        added_tunnels += 1;
                    }
                }
                let mut added_snips = 0usize;
                for snip in bundle.snippets {
                    if !self
                        .data
                        .shell_snippets
                        .iter()
                        .any(|s| s.name == snip.name && s.command == snip.command)
                    {
                        self.data.shell_snippets.push(snip);
                        added_snips += 1;
                    }
                }
                let _ = save_ssh_resources(&self.data.ssh_resources);
                let _ = save_port_forwards(&self.data.port_forwards);
                let _ = save_shell_snippets(&self.data.shell_snippets);
                let _ = save_connections(&self.data.connections);
                self.refresh_resource_groups();
                self.show_toast(
                    tf!(
                        "从 Portus 导入 {added_hosts} 主机 · {added_tunnels} 隧道 · {added_snips} 片段",
                        "Imported from Portus: {added_hosts} hosts, {added_tunnels} tunnels, {added_snips} snippets"
                    ),
                    cx,
                );
                self.notify_sidebar(cx);
                cx.notify();
            }
            Err(err) => {
                self.show_toast(
                    tf!("导入 Portus 配置失败: {err}", "Failed importing Portus config: {err}"),
                    cx,
                );
            }
        }
    }

    pub fn total_connected_terminal_panes(&self, cx: &gpui::App) -> usize {
        self.terminal_tabs
            .values()
            .map(|tv| tv.read(cx).connected_pane_count(cx))
            .sum()
    }

    pub fn toggle_terminal_broadcast(&mut self, cx: &mut Context<Self>) {
        self.data.terminal_broadcast_input = !self.data.terminal_broadcast_input;
        let msg = if self.data.terminal_broadcast_input {
            let count = self.total_connected_terminal_panes(cx);
            tf!(
                "已开启终端广播输入（将同步到 {count} 个已连接窗格）",
                "Terminal broadcast enabled (sending input to {count} connected panes)"
            )
        } else {
            tr("已关闭终端广播输入", "Terminal broadcast disabled").to_owned()
        };
        self.show_toast(msg, cx);
        cx.notify();
    }

    pub fn export_active_terminal_log(
        &mut self,
        term_view: Entity<TerminalTabView>,
        cx: &mut Context<Self>,
    ) {
        let log_text = term_view.read(cx).export_focused_log_text(cx);
        let raw_title = term_view.read(cx).active_title(cx);
        let clean_title: String = raw_title
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let clean_title = clean_title.trim_matches('_');
        let stem = if clean_title.is_empty() {
            "session"
        } else {
            clean_title
        };
        let suggested = format!("{stem}-terminal.log");
        let start_dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let picker = cx.prompt_for_new_path(&start_dir, Some(&suggested));
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest_path))) = picker.await else {
                return;
            };
            let line_count = if log_text.is_empty() {
                0
            } else {
                log_text.lines().count()
            };
            let write_res = rt
                .spawn(async move { tokio::fs::write(&dest_path, log_text.as_bytes()).await })
                .await;
            let _ = this.update(cx, |app, cx| match write_res {
                Ok(Ok(())) => app.show_toast(
                    tf!(
                        "已导出终端日志（共 {line_count} 行）",
                        "Exported terminal log ({line_count} lines)"
                    ),
                    cx,
                ),
                Ok(Err(e)) => app.show_toast(
                    tf!("导出终端日志失败：{e}", "Failed to export terminal log: {e}"),
                    cx,
                ),
                Err(e) => app.show_toast(
                    tf!("导出终端日志异常：{e}", "Terminal log export failed: {e}"),
                    cx,
                ),
            });
        })
        .detach();
    }

    pub fn run_shell_snippet_in_terminal(
        &mut self,
        snippet: velodeck_core::resource::ShellSnippet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let payload = snippet.payload();
        if let Some(tv) = self.active_terminal_view().cloned() {
            tv.update(cx, |view, cx| {
                view.write_to_focused(&payload, cx);
                view.focus_active_pane(window, cx);
            });
            self.show_toast(
                tf!("已执行片段：{}", "Sent snippet: {}", snippet.name),
                cx,
            );
            return;
        }
        if let Some(first_term_id) = self
            .data
            .tabs
            .iter()
            .find(|t| t.kind.is_terminal())
            .map(|t| t.id.clone())
        {
            self.activate_tab(first_term_id.clone(), window, cx);
            if let Some(tv) = self.terminal_tabs.get(&first_term_id).cloned() {
                tv.update(cx, |view, cx| {
                    view.write_to_focused(&payload, cx);
                    view.focus_active_pane(window, cx);
                });
                self.show_toast(
                    tf!("已执行片段：{}", "Sent snippet: {}", snippet.name),
                    cx,
                );
                return;
            }
        }
        self.open_local_terminal_tab(None, window, cx);
        self.show_toast(
            tr(
                "已打开本地终端，请待 Shell 就绪后再次执行片段",
                "Opened a local terminal; run the snippet again once the shell is ready",
            ),
            cx,
        );
    }
}
