use super::*;

impl VeloDbApp {
    pub(super) fn modal_new_conn(&self, step: u8, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        if step == 1 {
            return self.database_picker(t, cx);
        }

        let Some(ni) = self.nc_inputs.as_ref() else {
            return div().into_any_element();
        };
        let swatches = [
            "#ef4444", "#f59e0b", "#10b981", "#3b82f6", "#6366f1", "#8b5cf6", "#06b6d4",
        ];
        let nc = &self.data.new_conn;
        let is_editing = nc.editing_id.is_some();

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

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when(is_editing, |d| d.child(div().id("change-driver").cursor_pointer().text_color(t.accent)
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(ni) = this.nc_inputs.as_ref() {
                        this.data.new_conn.name = ni.name.read(cx).value().to_string();
                        this.data.new_conn.group = ni.group.read(cx).value().to_string();
                        this.data.new_conn.tag = ni.tag.read(cx).value().to_string();
                        let ds = ni.driver_search.clone();
                        ds.update(cx, |s, cx| s.set_value("", window, cx));
                        ds.focus_handle(cx).focus(window, cx);
                    }
                    this.data.active_modal = ActiveModal::NewConnection { step: 1 };
                    cx.notify();
                })).child(tr("更改数据库类型…", "Change Database Type…"))))
            .child(field_box(
                if nc.driver.uses_uri_form() && !nc.driver.is_file_based() {
                    tr("连接 URI", "Connection URI")
                } else {
                    tr("快捷粘贴连接 URI（可选）", "Paste Connection URI (Optional)")
                },
                Input::new(&ni.uri).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
            ))
            .when(nc.driver.uses_uri_form(), |d| d.child(div().text_size(t.fs_sm()).text_color(t.text_2).child(nc.driver.uri_placeholder())))
            .child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.0))
                    .child(field_box(
                        tr("连接名称", "Connection Name"),
                        Input::new(&ni.name).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        tr("环境标签（自定义）", "Environment Tag (Custom)"),
                        Input::new(&ni.tag).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    )),
            )
            // Group picker & input
            .child({
                let current_group = ni.group.read(cx).value().trim().to_string();
                let groups = self.data.connection_groups.clone();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(field_box(
                        tr("所属分组（可选）", "Group (Optional)"),
                        Input::new(&ni.group)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(t.control_h())
                            .text_size(t.fs_md())
                            .into_any_element(),
                    ))
                    .when(!groups.is_empty(), |d| {
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child({
                                    let active = current_group.is_empty();
                                    div()
                                        .id("nc-group-chip-none")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(if active { t.accent } else { t.border })
                                        .bg(if active { t.accent_soft } else { t.surface_1 })
                                        .text_color(if active { t.accent } else { t.text_2 })
                                        .text_size(t.fs_xs())
                                        .cursor_pointer()
                                        .hover(|s| s.border_color(t.accent))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.data.new_conn.group.clear();
                                            if let Some(ni) = this.nc_inputs.as_ref() {
                                                ni.group.update(cx, |s, cx| {
                                                    s.set_value("", window, cx)
                                                });
                                            }
                                            cx.notify();
                                        }))
                                        .child(tr("未分组", "Ungrouped"))
                                })
                                .children(groups.into_iter().enumerate().map(|(gi, grp)| {
                                    let active = current_group == grp;
                                    let grp_click = grp.clone();
                                    div()
                                        .id(("nc-group-chip", gi))
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(if active { t.accent } else { t.border })
                                        .bg(if active { t.accent_soft } else { t.surface_1 })
                                        .text_color(if active { t.accent } else { t.text_2 })
                                        .text_size(t.fs_xs())
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .cursor_pointer()
                                        .hover(|s| s.border_color(t.accent))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.data.new_conn.group = grp_click.clone();
                                            if let Some(ni) = this.nc_inputs.as_ref() {
                                                ni.group.update(cx, |s, cx| {
                                                    s.set_value(grp_click.clone(), window, cx)
                                                });
                                            }
                                            cx.notify();
                                        }))
                                        .child(hgi("folder", 10.0, if active { t.accent } else { t.text_3 }))
                                        .child(grp)
                                })),
                        )
                    })
            })
            // Color picker bar
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.text_2)
                            .child(tr(
                                "连接主色（应用于首页图标与工作台主题色）",
                                "Accent Color (applied to home badge & workspace tint)",
                            )),
                    )
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(8.0))
                            .rounded(px(9.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .children(swatches.into_iter().enumerate().map(|(i, hex)| {
                                        let c = parse_hex(hex).unwrap_or(t.accent);
                                        let active = nc.color.eq_ignore_ascii_case(hex);
                                        div()
                                            .id(("nc-swatch", i))
                                            .w(px(20.0))
                                            .h(px(20.0))
                                            .rounded_full()
                                            .bg(c)
                                            .cursor_pointer()
                                            .border_2()
                                            .border_color(if active {
                                                t.text_1
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.data.new_conn.color = hex.to_string();
                                                cx.notify();
                                            }))
                                    })),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_2)
                                    .child(nc.color.to_uppercase()),
                            ),
                    ),
            )
            .when(nc.driver.is_file_based(), |d| d.child(field_box(
                tr("数据库文件", "Database File"),
                div().flex().items_center().gap(px(8.0))
                    .child(div().flex_1().min_w_0().child(Input::new(&ni.path)
                        .appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md())))
                    .child(div().id("choose-sqlite-file").cursor_pointer().text_color(t.accent)
                        .on_click(cx.listener(|_, _, _, cx| {
                            let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                                files: true, directories: false, multiple: false, prompt: Some(tr("选择数据库文件", "Select Database File").into()),
                            });
                            cx.spawn(async move |this, cx| {
                                if let Ok(Ok(Some(paths))) = picker.await {
                                    if let Some(path) = paths.first() {
                                        let _ = this.update_in(cx, |app, window, cx| {
                                            if let Some(ni) = app.nc_inputs.as_ref() {
                                                ni.path.update(cx, |s, cx| s.set_value(path.to_string_lossy().into_owned(), window, cx));
                                            }
                                        });
                                    }
                                }
                            }).detach();
                        })).child(tr("选择文件…", "Browse…")))
                    .into_any_element(),
            )))
            .when(!nc.driver.is_file_based() && !nc.driver.uses_uri_form(), |d| d.child(
                div()
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.0))
                    .child(field_box(
                        tr("主机地址", "Host"),
                        Input::new(&ni.host).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        tr("端口", "Port"),
                        Input::new(&ni.port).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        tr("数据库名", "Database"),
                        Input::new(&ni.db).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        tr("用户名", "Username"),
                        Input::new(&ni.user).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(field_box(
                        tr("密码", "Password"),
                        Input::new(&ni.pass).appearance(false).px_0().py_0().h(t.control_h()).text_size(t.fs_md()).into_any_element(),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_2)
                                    .child(tr("SSL 模式", "SSL Mode")),
                            )
                            .child(self.select_dropdown(
                                "nc-ssl",
                                nc.ssl_mode.as_str().to_string(),
                                true,
                                vec![
                                    (
                                        "disable",
                                        nc.ssl_mode == SslMode::Disable,
                                        Box::new(cx.listener(|this, _, _, cx| {
                                            this.data.new_conn.ssl_mode = SslMode::Disable;
                                            this.data.open_dropdown = None;
                                            cx.notify();
                                        })),
                                    ),
                                    (
                                        "prefer",
                                        nc.ssl_mode == SslMode::Prefer,
                                        Box::new(cx.listener(|this, _, _, cx| {
                                            this.data.new_conn.ssl_mode = SslMode::Prefer;
                                            this.data.open_dropdown = None;
                                            cx.notify();
                                        })),
                                    ),
                                    (
                                        "require",
                                        nc.ssl_mode == SslMode::Require,
                                        Box::new(cx.listener(|this, _, _, cx| {
                                            this.data.new_conn.ssl_mode = SslMode::Require;
                                            this.data.open_dropdown = None;
                                            cx.notify();
                                        })),
                                    ),
                                    (
                                        "verify-full",
                                        nc.ssl_mode == SslMode::VerifyFull,
                                        Box::new(cx.listener(|this, _, _, cx| {
                                            this.data.new_conn.ssl_mode = SslMode::VerifyFull;
                                            this.data.open_dropdown = None;
                                            cx.notify();
                                        })),
                                    ),
                                ],
                                t,
                                cx,
                            )),
                    ),
            ))
            .when(!nc.driver.is_file_based(), |d| {
                d.child(self.render_new_conn_ssh_section(t, cx))
            })
            // Read-Only lock
            .child(
                div()
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(9.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(tr(
                                "只读安全锁（禁止写入与 DDL 变更）",
                                "Read-Only Lock (block writes & DDL)",
                            )),
                    )
                    .child(self.toggle_pill(
                        "nc-ro-toggle",
                        nc.read_only,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.new_conn.read_only = !this.data.new_conn.read_only;
                            cx.notify();
                        }),
                    )),
            )
            // MCP access toggle
            .child(
                div()
                    .px(px(12.0))
                    .py(px(9.0))
                    .rounded(px(9.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .child(tr("允许 MCP 服务访问此连接", "Allow Local MCP Access")),
                    )
                    .child(self.toggle_pill(
                        "nc-mcp-toggle",
                        nc.mcp_allowed,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.new_conn.mcp_allowed = !this.data.new_conn.mcp_allowed;
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element();

        let footer_left: AnyElement = if is_editing {
            div()
                .id("nc-cancel-edit")
                .h(px(28.0))
                .px(px(10.0))
                .rounded(px(6.0))
                .bg(t.surface_2)
                .border_1()
                .border_color(t.border)
                .text_size(t.fs_md())
                .flex()
                .items_center()
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_3))
                .on_click(cx.listener(|this, _, _, cx| {
                    let return_to_manager = this.data.new_conn.return_to_manager;
                    this.data.new_conn.editing_id = None;
                    this.data.new_conn.source_recent_dsn = None;
                    this.data.new_conn.return_to_manager = false;
                    this.data.open_dropdown = None;
                    this.data.active_modal = if return_to_manager {
                        ActiveModal::ConnectionManager
                    } else {
                        ActiveModal::None
                    };
                    this.nc_inputs = None;
                    cx.notify();
                }))
                .child(tr("取消", "Cancel"))
                .into_any_element()
        } else {
            div()
                .id("nc-back-step1")
                .role(gpui::Role::Button)
                .aria_label(tr("返回选择类型", "Back to Database Picker"))
                .focusable()
                .tab_stop(true)
                .focus_visible(|s| s.border_color(t.accent))
                .h(px(28.0))
                .px(px(10.0))
                .rounded(px(6.0))
                .bg(t.surface_2)
                .border_1()
                .border_color(t.border)
                .text_size(t.fs_md())
                .flex()
                .items_center()
                .gap(px(5.0))
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_3))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.data.active_modal = ActiveModal::NewConnection { step: 1 };
                    cx.notify();
                }))
                .child(hgi("arrow-left", 13.0, t.text_2))
                .child(tr("返回选择类型", "Back"))
                .into_any_element()
        };

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(footer_left)
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("nc-test-btn")
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .text_size(t.fs_md())
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_3))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.test_new_conn(cx);
                            }))
                            .child(tr("测试连接", "Test Connection")),
                    )
                    .child(
                        div()
                            .id("nc-save-only-btn")
                            .h(px(28.0))
                            .px(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_3))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_conn_from_form(false, cx);
                            }))
                            .child(tr("保存", "Save")),
                    )
                    .child(
                        div()
                            .id("nc-save-connect-btn")
                            .h(px(28.0))
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(t.accent)
                            .text_color(gpui::white())
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.92))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.save_conn_from_form(true, cx);
                            }))
                            .child(tr("保存并连接", "Save & Connect")),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "new-conn-step2",
            600.0,
            if is_editing {
                tf!("编辑 {} 连接", "Edit {} Connection", nc.driver.display_name())
            } else {
                tf!("新建 {} 连接", "New {} Connection", nc.driver.display_name())
            },
            body,
            Some(footer),
            t,
            cx,
        )
    }

}
