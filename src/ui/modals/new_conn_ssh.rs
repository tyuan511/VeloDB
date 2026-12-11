use super::*;

impl VeloDbApp {
    pub(super) fn render_new_conn_ssh_section(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(ni) = self.nc_inputs.as_ref() else {
            return div().into_any_element();
        };
        let nc = &self.data.new_conn;
        let field_box = |label: &'static str, input_el: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(field_label(label, t))
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(2.0))
                        .rounded(px(6.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .child(input_el),
                )
        };
            let is_pwd_auth = nc.ssh_auth == "password";
            let is_agent_auth = nc.ssh_auth == "agent";
            let is_key_auth = !is_pwd_auth && !is_agent_auth;
            let ssh_cfg_hosts = nc.ssh_config_hosts.clone();
            let agent_sock = nc.ssh_agent_socket.clone();
            let ssh_cfg_open = self.data.open_dropdown == Some("ssh-config-host");
            let saved_ssh_hosts = self.data.ssh_resources.clone();
            let linked_ssh_id = nc.ssh_resource_id.clone();
            let saved_ssh_open = self.data.open_dropdown == Some("saved-ssh-host");
        div()
            .rounded(px(9.0))
            .bg(t.surface_1)
            .border_1()
            .border_color(t.border)
            .child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(tr("SSH 跳板机转发 (SSH Tunnel)", "SSH Tunnel")),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(tr(
                                        "通过 Bastion 跳板机加密转发内网数据库端口",
                                        "Forward private database ports securely through a bastion host",
                                    )),
                            ),
                    )
                    .child(self.toggle_pill(
                        "nc-ssh-toggle",
                        nc.ssh_enabled,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.new_conn.ssh_enabled =
                                !this.data.new_conn.ssh_enabled;
                            if this.data.new_conn.ssh_enabled {
                                this.refresh_ssh_discovery_cache();
                            }
                            cx.notify();
                        }),
                    )),
            )
            .when(nc.ssh_enabled, |d| {
                d.child(
                    div()
                        .p(px(12.0))
                        .border_t_1()
                        .border_color(t.border)
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .when(!saved_ssh_hosts.is_empty(), |box_d| {
                            let saved_count = saved_ssh_hosts.len();
                            let linked_title = linked_ssh_id
                                .as_deref()
                                .and_then(|id| {
                                    saved_ssh_hosts
                                        .iter()
                                        .find(|h| h.id == id)
                                        .map(|h| h.display_title().to_owned())
                                });
                            let trigger_label = if let Some(name) = linked_title {
                                tf!("已关联：{name} ▾", "Linked: {name} ▾")
                            } else {
                                tf!(
                                    "选择已保存主机 ({saved_count} 个) ▾",
                                    "Select Saved Host ({saved_count}) ▾"
                                )
                            };
                            box_d.child(
                                div()
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.text_2)
                                            .child(tr("复用已保存 SSH 主机", "Reuse Saved SSH Host")),
                                    )
                                    .child(
                                        div()
                                            .id("saved-ssh-host-trigger")
                                            .px(px(8.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(if linked_ssh_id.is_some() {
                                                t.accent_soft
                                            } else {
                                                t.surface_2
                                            })
                                            .border_1()
                                            .border_color(if saved_ssh_open || linked_ssh_id.is_some() {
                                                t.accent
                                            } else {
                                                t.border
                                            })
                                            .text_size(t.fs_xs())
                                            .text_color(if linked_ssh_id.is_some() {
                                                t.accent
                                            } else {
                                                t.text_1
                                            })
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(t.accent))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.data.open_dropdown =
                                                    if this.data.open_dropdown == Some("saved-ssh-host") {
                                                        None
                                                    } else {
                                                        Some("saved-ssh-host")
                                                    };
                                                cx.notify();
                                            }))
                                            .child(trigger_label),
                                    )
                                    .when(saved_ssh_open, |dd| {
                                        let has_link = linked_ssh_id.is_some();
                                        let active_id = linked_ssh_id.clone();
                                        dd.child(
                                            div()
                                                .id("saved-ssh-host-menu")
                                                .occlude()
                                                .absolute()
                                                .right_0()
                                                .top(px(28.0))
                                                .w(px(290.0))
                                                .rounded(px(8.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(t.border_strong)
                                                .shadow_lg()
                                                .flex()
                                                .flex_col()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    |_, _, cx| cx.stop_propagation(),
                                                )
                                                .child(
                                                    div()
                                                        .id("saved-ssh-host-menu-scroll")
                                                        .w_full()
                                                        .h_auto()
                                                        .min_w_0()
                                                        .max_h(px(240.0))
                                                        .overflow_y_scrollbar()
                                                        .p(px(4.0))
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(2.0))
                                                        .when(has_link, |list| {
                                                            list.child(
                                                                div()
                                                                    .id("saved-ssh-host-unlink")
                                                                    .px(px(8.0))
                                                                    .py(px(6.0))
                                                                    .rounded(px(5.0))
                                                                    .cursor_pointer()
                                                                    .text_size(t.fs_xs())
                                                                    .text_color(t.amber)
                                                                    .hover(|s| s.bg(t.surface_2))
                                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                                        this.data.open_dropdown = None;
                                                                        this.data.new_conn.ssh_resource_id = None;
                                                                        this.show_toast(
                                                                            tr("已解除 SSH 主机关联", "Unlinked SSH host"),
                                                                            cx,
                                                                        );
                                                                        cx.notify();
                                                                    }))
                                                                    .child(tr("解除关联（手动填写）", "Unlink (Manual Edit)")),
                                                            )
                                                        })
                                                        .children(
                                                            saved_ssh_hosts
                                                                .into_iter()
                                                                .enumerate()
                                                                .map(|(idx, host)| {
                                                                    let is_selected = active_id.as_deref() == Some(host.id.as_str());
                                                                    let title = host.display_title().to_owned();
                                                                    let sub = host.endpoint();
                                                                    div()
                                                                        .id(("saved-ssh-host-item", idx))
                                                                        .px(px(8.0))
                                                                        .py(px(6.0))
                                                                        .rounded(px(5.0))
                                                                        .cursor_pointer()
                                                                        .when(is_selected, |d| d.bg(t.accent_soft))
                                                                        .hover(|s| s.bg(t.surface_2))
                                                                        .on_click(cx.listener(move |this, _, window, cx| {
                                                                            this.data.open_dropdown = None;
                                                                            this.data.new_conn.ssh_resource_id = Some(host.id.clone());
                                                                            this.data.new_conn.ssh_host = host.address.clone();
                                                                            this.data.new_conn.ssh_port =
                                                                                if host.port == 0 { 22 } else { host.port }.to_string();
                                                                            this.data.new_conn.ssh_user = host.username.clone();
                                                                            this.data.new_conn.ssh_auth = match host.auth_mode {
                                                                                velodeck_core::resource::SshAuthMode::Key => "key",
                                                                                velodeck_core::resource::SshAuthMode::Password => "password",
                                                                                velodeck_core::resource::SshAuthMode::Agent => "agent",
                                                                            }
                                                                            .to_owned();
                                                                            this.data.new_conn.ssh_key_path = host.identity_file.clone();
                                                                            this.data.new_conn.ssh_password = host.password.clone();
                                                                            this.data.new_conn.ssh_passphrase = host.passphrase.clone();
                                                                            this.sync_new_conn_ssh_inputs(window, cx);
                                                                            this.show_toast(
                                                                                tf!("已关联 SSH 主机：{}", "Linked SSH host: {}", host.display_title()),
                                                                                cx,
                                                                            );
                                                                            cx.notify();
                                                                        }))
                                                                        .flex()
                                                                        .flex_col()
                                                                        .gap(px(1.0))
                                                                        .child(
                                                                            div()
                                                                                .text_size(t.fs_sm())
                                                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                                                .text_color(if is_selected { t.accent } else { t.text_1 })
                                                                                .child(title),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .text_size(t.fs_xs())
                                                                                .text_color(t.text_3)
                                                                                .child(sub),
                                                                        )
                                                                }),
                                                        ),
                                                ),
                                        )
                                    }),
                            )
                        })
                        .when(!ssh_cfg_hosts.is_empty(), |box_d| {
                            let host_count = ssh_cfg_hosts.len();
                            box_d.child(
                                div()
                                    .relative()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.text_2)
                                            .child(tr("从 ~/.ssh/config 快速导入", "Import from ~/.ssh/config")),
                                    )
                                    .child(
                                        div()
                                            .id("ssh-cfg-import-trigger")
                                            .px(px(8.0))
                                            .py(px(4.0))
                                            .rounded(px(6.0))
                                            .bg(t.surface_2)
                                            .border_1()
                                            .border_color(if ssh_cfg_open {
                                                t.accent
                                            } else {
                                                t.border
                                            })
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_1)
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(t.accent))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.data.open_dropdown =
                                                    if this.data.open_dropdown
                                                        == Some("ssh-config-host")
                                                    {
                                                        None
                                                    } else {
                                                        Some("ssh-config-host")
                                                    };
                                                cx.notify();
                                            }))
                                            .child(tf!(
                                                "选择 Host（{host_count} 个） ▾",
                                                "Select Host ({host_count}) ▾"
                                            )),
                                    )
                                    .when(ssh_cfg_open, |dd| {
                                        dd.child(
                                            div()
                                                .id("ssh-cfg-import-menu")
                                                .occlude()
                                                .absolute()
                                                .right_0()
                                                .top(px(28.0))
                                                .w(px(280.0))
                                                .rounded(px(8.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(t.border_strong)
                                                .shadow_lg()
                                                .flex()
                                                .flex_col()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    |_, _, cx| cx.stop_propagation(),
                                                )
                                                .child(
                                                    div()
                                                        .id("ssh-cfg-import-menu-scroll")
                                                        .w_full()
                                                        .h_auto()
                                                        .min_w_0()
                                                        .max_h(px(220.0))
                                                        .overflow_y_scrollbar()
                                                        .p(px(4.0))
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(2.0))
                                                .children(
                                                    ssh_cfg_hosts
                                                        .into_iter()
                                                        .enumerate()
                                                        .map(|(idx, entry)| {
                                                            let sub = format!(
                                                                "{}@{}:{}",
                                                                entry.user,
                                                                entry.host_name,
                                                                entry.port
                                                            );
                                                            let alias =
                                                                entry.alias.clone();
                                                            div()
                                                                .id((
                                                                    "ssh-cfg-host",
                                                                    idx,
                                                                ))
                                                                .px(px(8.0))
                                                                .py(px(6.0))
                                                                .rounded(px(5.0))
                                                                .cursor_pointer()
                                                                .hover(|s| {
                                                                    s.bg(t.surface_2)
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |this, _, window, cx| {
                                                                        this.data.open_dropdown = None;
                                                                        this.data.new_conn.ssh_resource_id = None;
                                                                        let h = entry.host_name.clone();
                                                                        let p = entry.port.to_string();
                                                                        let u = entry.user.clone();
                                                                        if let Some(ni) = this.nc_inputs.as_ref() {
                                                                            ni.ssh_host.update(cx, |s, cx| {
                                                                                s.set_value(h, window, cx);
                                                                            });
                                                                            ni.ssh_port.update(cx, |s, cx| {
                                                                                s.set_value(p, window, cx);
                                                                            });
                                                                            ni.ssh_user.update(cx, |s, cx| {
                                                                                s.set_value(u, window, cx);
                                                                            });
                                                                        }
                                                                        if let Some(id_file) = entry.identity_file.clone() {
                                                                            this.data.new_conn.ssh_auth = "key".to_string();
                                                                            if let Some(ni) = this.nc_inputs.as_ref() {
                                                                                ni.ssh_key.update(cx, |s, cx| {
                                                                                    s.set_value(id_file, window, cx);
                                                                                });
                                                                            }
                                                                        } else if this.data.new_conn.ssh_agent_socket.is_some() {
                                                                            this.data.new_conn.ssh_auth = "agent".to_string();
                                                                        }
                                                                        this.show_toast(
                                                                            tf!(
                                                                                "已导入 SSH Host: {}",
                                                                                "Imported SSH Host: {}",
                                                                                entry.alias
                                                                            ),
                                                                            cx,
                                                                        );
                                                                        cx.notify();
                                                                    },
                                                                ))
                                                                .flex()
                                                                .flex_col()
                                                                .gap(px(1.0))
                                                                .child(
                                                                    div()
                                                                        .text_size(t.fs_sm())
                                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                                        .text_color(t.text_1)
                                                                        .child(alias),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(t.fs_xs())
                                                                        .text_color(t.text_3)
                                                                        .child(sub),
                                                                )
                                                        }),
                                                ),
                                                ),
                                        )
                                    }),
                            )
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(t.fs_sm())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.text_2)
                                        .child(tr("认证方式", "Auth Method")),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .p(px(2.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_2)
                                        .border_1()
                                        .border_color(t.border)
                                        .child(
                                            div()
                                                .id("ssh-auth-key")
                                                .px(px(10.0))
                                                .py(px(3.0))
                                                .rounded(px(4.0))
                                                .text_size(t.fs_sm())
                                                .cursor_pointer()
                                                .bg(if is_key_auth {
                                                    t.panel_bg
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .text_color(if is_key_auth {
                                                    t.text_1
                                                } else {
                                                    t.text_3
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    if this.data.new_conn.ssh_auth != "key" {
                                                        if this.data.new_conn.ssh_auth == "password" {
                                                            if let Some(ni) = this.nc_inputs.as_ref() {
                                                                this.data.new_conn.ssh_password = ni
                                                                    .ssh_secret
                                                                    .read(cx)
                                                                    .value()
                                                                    .to_string();
                                                            }
                                                        }
                                                        this.data.new_conn.ssh_auth =
                                                            "key".to_string();
                                                        let next_val = this
                                                            .data
                                                            .new_conn
                                                            .ssh_passphrase
                                                            .clone();
                                                        if let Some(ni) = this.nc_inputs.as_ref() {
                                                            ni.ssh_secret.update(cx, |s, cx| {
                                                                s.set_value(next_val, window, cx)
                                                            });
                                                        }
                                                        cx.notify();
                                                    }
                                                }))
                                                .child(tr("私钥认证", "Private Key")),
                                        )
                                        .child(
                                            div()
                                                .id("ssh-auth-agent")
                                                .px(px(10.0))
                                                .py(px(3.0))
                                                .rounded(px(4.0))
                                                .text_size(t.fs_sm())
                                                .cursor_pointer()
                                                .bg(if is_agent_auth {
                                                    t.panel_bg
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .text_color(if is_agent_auth {
                                                    t.text_1
                                                } else {
                                                    t.text_3
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if this.data.new_conn.ssh_auth != "agent" {
                                                        if let Some(ni) = this.nc_inputs.as_ref() {
                                                            if this.data.new_conn.ssh_auth == "password" {
                                                                this.data.new_conn.ssh_password = ni
                                                                    .ssh_secret
                                                                    .read(cx)
                                                                    .value()
                                                                    .to_string();
                                                            } else {
                                                                this.data.new_conn.ssh_passphrase = ni
                                                                    .ssh_secret
                                                                    .read(cx)
                                                                    .value()
                                                                    .to_string();
                                                            }
                                                        }
                                                        this.data.new_conn.ssh_auth =
                                                            "agent".to_string();
                                                        cx.notify();
                                                    }
                                                }))
                                                .child("SSH Agent"),
                                        )
                                        .child(
                                            div()
                                                .id("ssh-auth-password")
                                                .px(px(10.0))
                                                .py(px(3.0))
                                                .rounded(px(4.0))
                                                .text_size(t.fs_sm())
                                                .cursor_pointer()
                                                .bg(if is_pwd_auth {
                                                    t.panel_bg
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .text_color(if is_pwd_auth {
                                                    t.text_1
                                                } else {
                                                    t.text_3
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    if this.data.new_conn.ssh_auth != "password" {
                                                        if this.data.new_conn.ssh_auth == "key" {
                                                            if let Some(ni) = this.nc_inputs.as_ref() {
                                                                this.data.new_conn.ssh_passphrase = ni
                                                                    .ssh_secret
                                                                    .read(cx)
                                                                    .value()
                                                                    .to_string();
                                                            }
                                                        }
                                                        this.data.new_conn.ssh_auth =
                                                            "password".to_string();
                                                        let next_val = this
                                                            .data
                                                            .new_conn
                                                            .ssh_password
                                                            .clone();
                                                        if let Some(ni) = this.nc_inputs.as_ref() {
                                                            ni.ssh_secret.update(cx, |s, cx| {
                                                                s.set_value(next_val, window, cx)
                                                            });
                                                        }
                                                        cx.notify();
                                                    }
                                                }))
                                                .child(tr("密码认证", "Password")),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .grid()
                                .grid_cols(2)
                                .gap(px(10.0))
                                .child(field_box(
                                    tr("跳板机地址 (SSH Host)", "SSH Host"),
                                    Input::new(&ni.ssh_host)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                ))
                                .child(field_box(
                                    tr("SSH 端口", "SSH Port"),
                                    Input::new(&ni.ssh_port)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                ))
                                .child(field_box(
                                    tr("SSH 用户名", "SSH Username"),
                                    Input::new(&ni.ssh_user)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h(t.control_h())
                                        .text_size(t.fs_md())
                                        .into_any_element(),
                                ))
                                .when(is_key_auth, |g| {
                                    g.child(field_box(
                                        tr("私钥路径", "Private Key Path"),
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    Input::new(&ni.ssh_key)
                                                        .appearance(false)
                                                        .px_0()
                                                        .py_0()
                                                        .h(t.control_h())
                                                        .text_size(t.fs_md()),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .id("choose-ssh-key")
                                                    .cursor_pointer()
                                                    .text_size(t.fs_sm())
                                                    .text_color(t.accent)
                                                    .on_click(cx.listener(|_, _, _, cx| {
                                                        let picker = cx.prompt_for_paths(
                                                            gpui::PathPromptOptions {
                                                                files: true,
                                                                directories: false,
                                                                multiple: false,
                                                                prompt: Some(tr("选择 SSH 私钥文件", "Select SSH Private Key").into()),
                                                            },
                                                        );
                                                        cx.spawn(async move |this, cx| {
                                                            if let Ok(Ok(Some(paths))) = picker.await {
                                                                if let Some(path) = paths.first() {
                                                                    let _ = this.update_in(cx, |app, window, cx| {
                                                                        if let Some(ni) = app.nc_inputs.as_ref() {
                                                                            ni.ssh_key.update(cx, |s, cx| {
                                                                                s.set_value(path.to_string_lossy().into_owned(), window, cx);
                                                                            });
                                                                        }
                                                                    });
                                                                }
                                                            }
                                                        })
                                                        .detach();
                                                    }))
                                                    .child(tr("选择…", "Browse…")),
                                            )
                                            .into_any_element(),
                                    ))
                                })
                                .when(!is_agent_auth, |g| {
                                    g.child(field_box(
                                        if is_pwd_auth {
                                            tr("SSH 密码", "SSH Password")
                                        } else {
                                            tr("私钥口令（可选）", "Key Passphrase (Optional)")
                                        },
                                        Input::new(&ni.ssh_secret)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(t.control_h())
                                            .text_size(t.fs_md())
                                            .into_any_element(),
                                    ))
                                }),
                        )
                        .when(is_agent_auth, |d| {
                            let (dot_color, msg) = match agent_sock {
                                Some(p) => (
                                    t.green,
                                    tf!(
                                        "已检测到 SSH Agent：{}",
                                        "SSH Agent detected: {}",
                                        p.display()
                                    ),
                                ),
                                None => (
                                    t.amber,
                                    tr(
                                        "未检测到 SSH_AUTH_SOCK 或 1Password Agent，请先启动本地 ssh-agent",
                                        "SSH_AUTH_SOCK or 1Password Agent not found; please start local ssh-agent first",
                                    )
                                    .into(),
                                ),
                            };
                            d.child(
                                div()
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .w(px(7.0))
                                            .h(px(7.0))
                                            .rounded(px(99.0))
                                            .bg(dot_color),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_2)
                                            .child(msg),
                                    ),
                            )
                        }),
                )
            })
            .into_any_element()
    }
}
