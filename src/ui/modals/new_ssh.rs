use super::*;
use crate::ui::checkbox::checkbox_control;
use crate::ui::kit::form_section;
use crate::ui::state::{ActiveModal, LauncherResourceFilter, NewSshForm, NewSshInputs};
use gpui::Window;
use velodeck_config::secrets::delete_ssh_resource_secrets;
use velodeck_config::{save_connections, save_ssh_resources};
use velodeck_core::resource::{SshAuthMode, SshResourceConfig};

impl VeloDbApp {
    pub(in crate::ui) fn ensure_new_ssh_inputs(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.new_ssh_inputs.is_some() {
            return;
        }
        let f = &self.data.new_ssh;
        let name = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.name.clone())
                .placeholder(tr("例如: Prod API-1", "e.g. Prod API-1"))
        });
        let address = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.address.clone())
                .placeholder("10.0.0.10 or ssh.example.com")
        });
        let port = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.port.to_string())
                .placeholder("22")
        });
        let username = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.username.clone())
                .placeholder("root / deploy")
        });
        let identity_file = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.identity_file.clone())
                .placeholder("~/.ssh/id_ed25519")
        });
        let password = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.password.clone())
                .masked(true)
                .placeholder(tr("可选 SSH 登录密码", "Optional SSH password"))
        });
        let passphrase = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.passphrase.clone())
                .masked(true)
                .placeholder(tr("私钥加密口令（如有）", "Private key passphrase (optional)"))
        });
        let jump_host = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.jump_host.clone())
                .placeholder("bastion@jump.example.com:22")
        });
        let jump_relay_command = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.jump_relay_command.clone())
                .placeholder(tr("可选跳板交互命令，如 su - admin", "Optional jump relay cmd"))
        });
        let jump_relay_password = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.jump_relay_password.clone())
                .masked(true)
                .placeholder(tr("Relay 验证密码", "Relay password"))
        });
        let default_dir = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.default_dir.clone())
                .placeholder("/var/www / /home/deploy")
        });
        let group = cx.new(|cx| {
            gpui_component::input::InputState::new(window, cx)
                .default_value(f.group.clone())
                .placeholder(tr("分组，如 Production", "Group, e.g. Production"))
        });

        self.new_ssh_inputs = Some(NewSshInputs {
            name,
            address,
            port,
            username,
            identity_file,
            password,
            passphrase,
            jump_host,
            jump_relay_command,
            jump_relay_password,
            default_dir,
            group,
        });
    }

    pub fn open_new_ssh_host_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let default_group = match &self.data.launcher_filter {
            crate::ui::state::LauncherGroupFilter::Group(g)
                if !self.has_workspace_sessions() || self.data.show_home_tab =>
            {
                Some(g.clone())
            }
            _ => None,
        };
        self.open_new_ssh_host_modal_in_group(default_group, window, cx);
    }

    pub fn open_new_ssh_host_modal_in_group(
        &mut self,
        group: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.new_ssh = NewSshForm {
            group: group.unwrap_or_default(),
            ..NewSshForm::default()
        };
        self.new_ssh_inputs = None;
        self.ensure_new_ssh_inputs(window, cx);
        self.data.active_modal = ActiveModal::NewSshHost;
        cx.notify();
    }

    pub fn open_edit_ssh_host_modal(
        &mut self,
        host: &SshResourceConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.new_ssh = NewSshForm::from_resource(host);
        self.new_ssh_inputs = None;
        self.ensure_new_ssh_inputs(window, cx);
        self.data.active_modal = ActiveModal::NewSshHost;
        cx.notify();
    }

    pub fn save_ssh_host_from_form(
        &mut self,
        connect_after: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(inputs) = self.new_ssh_inputs.as_ref() else {
            return;
        };
        let name = inputs.name.read(cx).value().trim().to_owned();
        let address = inputs.address.read(cx).value().trim().to_owned();
        let port = inputs
            .port
            .read(cx)
            .value()
            .trim()
            .parse::<u16>()
            .unwrap_or(22)
            .max(1);
        let username = inputs.username.read(cx).value().trim().to_owned();
        let identity_file = inputs.identity_file.read(cx).value().trim().to_owned();
        let password = inputs.password.read(cx).value().to_string();
        let passphrase = inputs.passphrase.read(cx).value().to_string();
        let jump_host = inputs.jump_host.read(cx).value().trim().to_owned();
        let jump_relay_command = inputs.jump_relay_command.read(cx).value().trim().to_owned();
        let jump_relay_password = inputs.jump_relay_password.read(cx).value().to_string();
        let default_dir = inputs.default_dir.read(cx).value().trim().to_owned();
        let group = inputs.group.read(cx).value().trim().to_owned();

        if address.is_empty() {
            self.data.new_ssh.error = Some(
                tr("请填写主机地址 / Host", "Please enter a host address").to_owned(),
            );
            cx.notify();
            return;
        }
        let final_user = if username.is_empty() {
            "root".to_owned()
        } else {
            username
        };
        let final_name = if name.is_empty() {
            format!("{final_user}@{address}")
        } else {
            name
        };

        let existing = self
            .data
            .new_ssh
            .editing_id
            .as_deref()
            .and_then(|id| self.data.ssh_resources.iter().find(|h| h.id == id))
            .cloned();

        let id = self
            .data
            .new_ssh
            .editing_id
            .clone()
            .unwrap_or_else(|| format!("ssh-{}", uuid::Uuid::new_v4().simple()));

        let host = SshResourceConfig {
            id: id.clone(),
            name: final_name,
            address,
            port,
            username: final_user,
            auth_mode: self.data.new_ssh.auth_mode,
            identity_file,
            password,
            passphrase,
            jump_host,
            jump_host_id: self.data.new_ssh.jump_host_id.clone(),
            jump_relay_command,
            jump_relay_password,
            default_dir: (!default_dir.is_empty()).then_some(default_dir),
            env: self.data.new_ssh.env.clone(),
            label: existing.as_ref().map(|h| h.label.clone()).unwrap_or_default(),
            color: self.data.new_ssh.color.clone(),
            group: (!group.is_empty()).then_some(group),
            tags: existing.as_ref().map(|h| h.tags.clone()).unwrap_or_default(),
            pinned: existing.as_ref().is_some_and(|h| h.pinned),
            read_only: self.data.new_ssh.read_only,
            mcp_allowed: self.data.new_ssh.mcp_allowed,
            last_connected_at: existing.and_then(|h| h.last_connected_at),
        };

        if let Some(slot) = self.data.ssh_resources.iter_mut().find(|h| h.id == id) {
            *slot = host.clone();
        } else {
            self.data.ssh_resources.push(host.clone());
        }
        let _ = save_ssh_resources(&self.data.ssh_resources);
        let _ = save_connections(&self.data.connections);
        self.refresh_resource_groups();
        self.sync_file_manager_copy_targets(cx);
        self.maybe_auto_push_sync(cx);
        if self.data.launcher_resource_filter == LauncherResourceFilter::Database {
            self.data.launcher_resource_filter = LauncherResourceFilter::All;
        }
        self.data.active_modal = ActiveModal::None;
        self.new_ssh_inputs = None;
        if connect_after {
            self.open_ssh_tab(host, window, cx);
        } else {
            self.notify_sidebar(cx);
            self.show_toast(tr("已保存 SSH 主机配置", "Saved SSH host"), cx);
            cx.notify();
        }
    }

    pub fn delete_ssh_host(&mut self, id: &str, cx: &mut Context<Self>) {
        self.data.ssh_resources.retain(|h| h.id != id);
        let _ = save_ssh_resources(&self.data.ssh_resources);
        delete_ssh_resource_secrets(id);
        self.refresh_resource_groups();
        self.sync_file_manager_copy_targets(cx);
        self.maybe_auto_push_sync(cx);
        self.notify_sidebar(cx);
        self.show_toast(tr("已删除 SSH 主机", "Deleted SSH host"), cx);
        cx.notify();
    }

    pub fn duplicate_ssh_host(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(orig) = self.data.ssh_resources.iter().find(|h| h.id == id).cloned() else {
            return;
        };
        let mut copy = orig;
        copy.id = format!("ssh-{}", uuid::Uuid::new_v4().simple());
        copy.name = format!("{} (Copy)", copy.name);
        copy.pinned = false;
        copy.last_connected_at = None;
        self.data.ssh_resources.push(copy);
        let _ = save_ssh_resources(&self.data.ssh_resources);
        self.refresh_resource_groups();
        self.sync_file_manager_copy_targets(cx);
        self.maybe_auto_push_sync(cx);
        self.notify_sidebar(cx);
        self.show_toast(tr("已复制 SSH 主机", "Duplicated SSH host"), cx);
        cx.notify();
    }

    pub fn toggle_pin_ssh_host(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(host) = self.data.ssh_resources.iter_mut().find(|h| h.id == id) {
            host.pinned = !host.pinned;
            let _ = save_ssh_resources(&self.data.ssh_resources);
            self.notify_sidebar(cx);
            cx.notify();
        }
    }

    pub(super) fn modal_new_ssh_host(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(inputs) = self.new_ssh_inputs.as_ref() else {
            return div().into_any_element();
        };
        let form = &self.data.new_ssh;
        let is_edit = form.editing_id.is_some();

        let colors = [
            ("#06b6d4", "Cyan"),
            ("#3b82f6", "Blue"),
            ("#10b981", "Green"),
            ("#f59e0b", "Amber"),
            ("#ef4444", "Red"),
            ("#8b5cf6", "Purple"),
        ];
        let envs = [
            ("custom", tr("默认", "Default")),
            ("dev", tr("开发", "Dev")),
            ("staging", tr("预发", "Staging")),
            ("prod", tr("生产", "Prod")),
        ];
        let auth_modes = [
            (SshAuthMode::Key, tr("私钥", "Private Key")),
            (SshAuthMode::Password, tr("密码", "Password")),
            (SshAuthMode::Agent, "SSH Agent"),
        ];

        let jump_candidates: Vec<SshResourceConfig> = self
            .data
            .ssh_resources
            .iter()
            .filter(|h| form.editing_id.as_deref() != Some(h.id.as_str()))
            .cloned()
            .collect();
        let jump_host_label = form
            .jump_host_id
            .as_deref()
            .and_then(|jid| jump_candidates.iter().find(|h| h.id == jid))
            .map(|h| h.display_title().to_owned())
            .unwrap_or_else(|| tr("不使用已保存跳板", "None (use text below)").to_owned());

        let body = div()
            .id("new-ssh-modal-scroll")
            .max_h(px(520.0))
            .overflow_y_scrollbar()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when_some(form.error.clone(), |d, err| d.child(alert_banner(true, err, t)))
            .child(
                form_section(tr("主机连接信息", "Host & Connection"), t)
                    .child(
                        div()
                            .flex()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .child(labeled_input(tr("名称", "Name"), &inputs.name, t)),
                            )
                            .child(
                                div()
                                    .w(px(160.0))
                                    .child(labeled_input(tr("分组", "Group"), &inputs.group, t)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(10.0))
                            .child(div().flex_1().child(labeled_input(
                                tr("主机地址", "Host / IP"),
                                &inputs.address,
                                t,
                            )))
                            .child(
                                div()
                                    .w(px(90.0))
                                    .child(labeled_input(tr("端口", "Port"), &inputs.port, t)),
                            )
                            .child(div().w(px(150.0)).child(labeled_input(
                                tr("用户名", "Username"),
                                &inputs.username,
                                t,
                            ))),
                    ),
            )
            .child(
                form_section(tr("身份认证", "Authentication"), t)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(field_label(tr("认证方式", "Authentication"), t))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .children(auth_modes.into_iter().enumerate().map(|(i, (mode, label))| {
                                        let active = form.auth_mode == mode;
                                        div()
                                            .id(("ssh-auth-mode", i))
                                            .px(px(10.0))
                                            .py(px(5.0))
                                            .rounded(px(6.0))
                                            .border_1()
                                            .border_color(if active { t.accent } else { t.border })
                                            .bg(if active { t.accent_soft } else { t.panel_bg })
                                            .text_size(t.fs_sm())
                                            .text_color(if active { t.accent } else { t.text_2 })
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.data.new_ssh.auth_mode = mode;
                                                cx.notify();
                                            }))
                                            .child(label)
                                    })),
                            ),
                    )
                    .when(form.auth_mode == SshAuthMode::Key, |d| {
                        d.child(
                            div()
                                .flex()
                                .gap(px(10.0))
                                .child(div().flex_1().child(labeled_input(
                                    tr("私钥路径", "Identity File"),
                                    &inputs.identity_file,
                                    t,
                                )))
                                .child(div().w(px(200.0)).child(labeled_input(
                                    tr("私钥口令", "Key Passphrase"),
                                    &inputs.passphrase,
                                    t,
                                ))),
                        )
                    })
                    .child(labeled_input(
                        tr("登录密码（可选）", "Password (optional)"),
                        &inputs.password,
                        t,
                    )),
            )
            .child(
                form_section(tr("外观、权限与高级选项", "Appearance, Safety & Advanced"), t)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(field_label(tr("环境", "Env"), t))
                                    .children(envs.into_iter().enumerate().map(|(i, (key, label))| {
                                        let active = form.env == key;
                                        div()
                                            .id(("ssh-env", i))
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(5.0))
                                            .border_1()
                                            .border_color(if active { t.accent } else { t.border })
                                            .bg(if active { t.accent_soft } else { t.panel_bg })
                                            .text_size(t.fs_xs())
                                            .text_color(if active { t.accent } else { t.text_2 })
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.data.new_ssh.env = key.to_owned();
                                                cx.notify();
                                            }))
                                            .child(label)
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .children(colors.into_iter().enumerate().map(|(i, (hex, _))| {
                                        let active = form.color == hex;
                                        let swatch = parse_hex(hex).unwrap_or(t.cyan);
                                        div()
                                            .id(("ssh-color", i))
                                            .size(px(18.0))
                                            .rounded_full()
                                            .bg(swatch)
                                            .border_2()
                                            .border_color(if active {
                                                t.text_1
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.data.new_ssh.color = hex.to_owned();
                                                cx.notify();
                                            }))
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(14.0))
                            .child(checkbox_control(
                                "ssh-ro-toggle",
                                tr(
                                    "只读保护（禁止 MCP 写入与 SFTP 修改）",
                                    "Read-only (block SFTP & MCP writes)",
                                ),
                                form.read_only,
                                t,
                                cx.listener(|this, checked: &bool, _, cx| {
                                    this.data.new_ssh.read_only = *checked;
                                    cx.notify();
                                }),
                            ))
                            .child(checkbox_control(
                                "ssh-mcp-toggle",
                                tr("允许 MCP 访问", "Allow MCP"),
                                form.mcp_allowed,
                                t,
                                cx.listener(|this, checked: &bool, _, cx| {
                                    this.data.new_ssh.mcp_allowed = *checked;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .pt(px(4.0))
                            .border_t_1()
                            .border_color(t.border)
                            .child(
                                small_action_btn(
                                    "ssh-adv-toggle",
                                    if form.show_advanced {
                                        tr(
                                            "▾ 高级选项（跳板机 / Relay / 默认目录）",
                                            "▾ Advanced (Jump Host / Relay / Default Dir)",
                                        )
                                    } else {
                                        tr(
                                            "▸ 高级选项（跳板机 / Relay / 默认目录）",
                                            "▸ Advanced (Jump Host / Relay / Default Dir)",
                                        )
                                    },
                                    t,
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.data.new_ssh.show_advanced = !this.data.new_ssh.show_advanced;
                                    cx.notify();
                                })),
                            ),
                    )
                    .when(form.show_advanced, |d| {
                        d.child(
                            div()
                                .p(px(10.0))
                                .rounded(px(8.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .when(!jump_candidates.is_empty(), |box_d| {
                                    box_d.child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(field_label(
                                                tr("选择已保存跳板机", "Saved Jump Host"),
                                                t,
                                            ))
                                            .child(
                                                small_action_btn(
                                                    "ssh-jump-cycle",
                                                    jump_host_label,
                                                    t,
                                                )
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    let ids: Vec<Option<String>> =
                                                        std::iter::once(None)
                                                            .chain(
                                                                jump_candidates
                                                                    .iter()
                                                                    .map(|h| Some(h.id.clone())),
                                                            )
                                                            .collect();
                                                    let idx = ids
                                                        .iter()
                                                        .position(|id| {
                                                            id == &this.data.new_ssh.jump_host_id
                                                        })
                                                        .map(|i| (i + 1) % ids.len())
                                                        .unwrap_or(0);
                                                    this.data.new_ssh.jump_host_id =
                                                        ids[idx].clone();
                                                    cx.notify();
                                                })),
                                            ),
                                    )
                                })
                                .child(labeled_input(
                                    tr(
                                        "跳板机地址链（user@host:port, ...）",
                                        "Jump Host(s) (user@host:port, ...)",
                                    ),
                                    &inputs.jump_host,
                                    t,
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .gap(px(10.0))
                                        .child(div().flex_1().child(labeled_input(
                                            tr("跳板交互 Relay 命令", "Jump Relay Command"),
                                            &inputs.jump_relay_command,
                                            t,
                                        )))
                                        .child(div().w(px(180.0)).child(labeled_input(
                                            tr("Relay 密码", "Relay Password"),
                                            &inputs.jump_relay_password,
                                            t,
                                        ))),
                                )
                                .child(labeled_input(
                                    tr("连接后默认工作目录", "Default Working Directory"),
                                    &inputs.default_dir,
                                    t,
                                )),
                        )
                    }),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(small_action_btn("ssh-modal-cancel", tr("取消", "Cancel"), t).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.data.active_modal = ActiveModal::None;
                            this.new_ssh_inputs = None;
                            cx.notify();
                        }),
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        dialog_button("ssh-modal-save", tr("保存", "Save"), false, t).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.save_ssh_host_from_form(false, window, cx);
                            }),
                        ),
                    )
                    .child(
                        dialog_button("ssh-modal-connect", tr("保存并连接", "Save & Connect"), true, t)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_ssh_host_from_form(true, window, cx);
                            })),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "new-ssh-host-modal",
            580.0,
            if is_edit {
                tr("编辑 SSH 主机", "Edit SSH Host").into()
            } else {
                tr("新建 SSH 主机", "New SSH Host").into()
            },
            body,
            Some(footer),
            t,
            cx,
        )
    }
}
