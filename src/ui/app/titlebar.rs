use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn render_titlebar_tool_item(
        &self,
        id: &'static str,
        icon: &'static str,
        label: &'static str,
        shortcut: Option<&'static str>,
        t: &VeloTheme,
        on_select: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .px(px(8.0))
            .py(px(6.0))
            .rounded(px(5.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .text_size(t.fs_md())
            .text_color(t.text_1)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_2))
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.data.open_dropdown = None;
                on_select(this, window, cx);
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_shrink_0().child(hgi(icon, 14.0, t.text_2)))
                    .child(div().min_w_0().truncate().child(label)),
            )
            .when_some(shortcut, |row, kbd| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(4.0))
                        .bg(t.surface_2)
                        .border_1()
                        .border_color(t.border)
                        .text_size(t.fs_xs())
                        .text_color(t.text_3)
                        .child(kbd),
                )
            })
            .into_any_element()
    }

    pub(in crate::ui) fn render_titlebar_tools_menu(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        const TOOLS_DROPDOWN_ID: &str = "titlebar-tools";
        let is_open = self.data.open_dropdown == Some(TOOLS_DROPDOWN_ID);
        let supports_monitor =
            self.data.is_connected && self.active_driver().supports_monitor();
        let supports_sql_tools =
            self.data.is_connected && !self.active_driver().uses_json();
        let has_ssh_tunnel = self
            .data
            .active_conn
            .as_ref()
            .and_then(|c| c.ssh.as_ref())
            .is_some_and(|s| s.enabled && !s.host.trim().is_empty());
        let tools_tip_theme = *t;

        div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .id("titlebar-tools-btn")
                    .h(px(28.0))
                    .px(px(7.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .bg(if is_open {
                        t.surface_2
                    } else {
                        gpui::transparent_black()
                    })
                    .border_1()
                    .border_color(if is_open {
                        t.border_strong
                    } else {
                        gpui::transparent_black()
                    })
                    .text_size(t.fs_sm())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if is_open { t.text_1 } else { t.text_2 })
                    .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            tr("工作区工具", "Workspace Tools").to_string(),
                            tools_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.data.open_dropdown =
                            if this.data.open_dropdown == Some(TOOLS_DROPDOWN_ID) {
                                None
                            } else {
                                Some(TOOLS_DROPDOWN_ID)
                            };
                        cx.notify();
                    }))
                    .child(hgi("grid", 14.0, if is_open { t.text_1 } else { t.text_2 }))
                    .child(tr("工具", "Tools"))
                    .child(hgi("arrow-down", 11.0, t.text_3)),
            )
            .when(is_open, |d| {
                d.child(
                    deferred(
                        div()
                            .id("titlebar-tools-menu")
                            .absolute()
                            .top(px(34.0))
                            .right_0()
                            .w(px(252.0))
                            .occlude()
                            .rounded(px(8.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .p(px(5.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .when(supports_monitor, |menu| {
                                menu.child(self.render_titlebar_tool_item(
                                    "tools-menu-monitor",
                                    "activity",
                                    tr("实时监控", "Live Monitor"),
                                    None,
                                    t,
                                    |this, _, cx| this.open_monitor_tab(cx),
                                    cx,
                                ))
                            })
                            .when(supports_sql_tools, |menu| {
                                menu.child(self.render_titlebar_tool_item(
                                    "tools-menu-global-search",
                                    "search",
                                    tr("全局跨表搜索", "Global Cross-Table Search"),
                                    Some("⌘⇧F"),
                                    t,
                                    |this, window, cx| this.open_global_search_modal(window, cx),
                                    cx,
                                ))
                                .child(self.render_titlebar_tool_item(
                                    "tools-menu-schema-diff",
                                    "columns",
                                    tr("表结构对比 (Schema Diff)", "Schema Diff"),
                                    None,
                                    t,
                                    |this, window, cx| {
                                        this.open_schema_diff_modal(None, window, cx)
                                    },
                                    cx,
                                ))
                                .child(self.render_titlebar_tool_item(
                                    "tools-menu-er-diagram",
                                    "layers",
                                    tr("表关系 ER 图", "ER Diagram"),
                                    None,
                                    t,
                                    |this, window, cx| this.open_er_diagram_tab(window, cx),
                                    cx,
                                ))
                            })
                            .when(supports_monitor || supports_sql_tools, |menu| {
                                menu.child(div().h(px(1.0)).bg(t.border).my(px(3.0)).mx(px(4.0)))
                            })
                            .child(self.render_titlebar_tool_item(
                                "tools-menu-local-term",
                                "terminal",
                                tr("新建本地终端", "New Local Terminal"),
                                Some("⌘⌥T"),
                                t,
                                |this, window, cx| this.open_local_terminal_tab(None, window, cx),
                                cx,
                            ))
                            .child(self.render_titlebar_tool_item(
                                "tools-menu-file-manager",
                                "folder",
                                tr("打开文件管理", "Open File Manager"),
                                Some("⌘⌥F"),
                                t,
                                |this, window, cx| this.open_local_files_tab(None, window, cx),
                                cx,
                            ))
                            .when(has_ssh_tunnel, |menu| {
                                menu.child(self.render_titlebar_tool_item(
                                    "tools-menu-open-db-ssh",
                                    "server",
                                    tr("打开跳板机 SSH 终端", "Open SSH Terminal (Tunnel)"),
                                    None,
                                    t,
                                    |this, window, cx| {
                                        if let Some(conn) = this.data.active_conn.clone() {
                                            this.open_ssh_for_db_connection(&conn, window, cx);
                                        }
                                    },
                                    cx,
                                ))
                            })
                            .child(div().h(px(1.0)).bg(t.border).my(px(3.0)).mx(px(4.0)))
                            .child(self.render_titlebar_tool_item(
                                "tools-menu-new-window",
                                "new-window",
                                tr("新建独立窗口", "New Window"),
                                Some("⌘N"),
                                t,
                                |this, _, cx| this.open_new_window(None, cx),
                                cx,
                            )),
                    )
                    .with_priority(20),
                )
            })
            .into_any_element()
    }

    pub fn render_titlebar(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let conn = self.data.active_conn.as_ref();
        let conn_label = conn.map_or(Some("DB"), ConnectionConfig::display_label);
        let conn_color = conn
            .and_then(|c| crate::ui::theme::parse_hex(&c.color))
            .unwrap_or(t.accent);
        let conn_name = conn
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "velodeck".into());
        let conn_tip = conn
            .map(|c| format!("{} · {}", c.name, c.display_host()))
            .unwrap_or_else(|| tr("切换或管理连接", "Switch or Manage Connections").to_string());

        TitleBar::new()
            .h(px(44.0))
            .bg(t.titlebar_bg)
            .border_b_1()
            .border_color(t.border)
            .pl(px(78.0)) // Space for macOS native traffic lights
            .pr(px(12.0))
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(self.has_workspace_sessions(), |d| {
                                let sidebar_icon_color = if self.data.sidebar_open {
                                    t.accent
                                } else {
                                    t.text_2
                                };
                                let sidebar_tip_theme = *t;
                                let conn_tip_theme = *t;
                                d.child(
                                    div()
                                        .id("toggle-sidebar-btn")
                                        .flex_shrink_0()
                                        .h(px(28.0))
                                        .w(px(28.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .bg(if self.data.sidebar_open {
                                            t.accent_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(|s| s.bg(t.surface_2))
                                        .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                        .tooltip(move |window, cx| {
                                            build_sidebar_tooltip(
                                                tr("切换左侧栏 (⌘B)", "Toggle Sidebar (⌘B)")
                                                    .to_string(),
                                                sidebar_tip_theme,
                                                window,
                                                cx,
                                            )
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                                            window.prevent_default();
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.data.open_dropdown = None;
                                            this.toggle_sidebar(cx);
                                        }))
                                        .child(hgi("sidebar-left", 15.0, sidebar_icon_color)),
                                )
                                .when(self.has_workspace_sessions(), |d| {
                                    let active_fm = if !self.data.show_home_tab
                                        && self
                                            .active_tab()
                                            .is_some_and(|tab| tab.kind.is_file_manager())
                                    {
                                        self.active_file_manager_view()
                                    } else {
                                        None
                                    };
                                    let active_term = if !self.data.show_home_tab
                                        && self
                                            .active_tab()
                                            .is_some_and(|tab| tab.kind.is_terminal())
                                    {
                                        self.active_terminal_view()
                                    } else {
                                        None
                                    };

                                    if let Some(fm) = active_fm {
                                        let fm_ref = fm.read(cx);
                                        let proto = fm_ref.protocol();
                                        let pill_color = match proto {
                                            velodeck_core::storage::FileProtocol::Local => t.green,
                                            velodeck_core::storage::FileProtocol::Sftp => t.cyan,
                                            velodeck_core::storage::FileProtocol::S3 => t.amber,
                                        };
                                        let pill_title = fm_ref.target().title();
                                        let badge_lbl = proto.short_badge();
                                        let fm_tip = format!(
                                            "{} · {}",
                                            fm_ref.target().subtitle(),
                                            fm_ref.current_path()
                                        );
                                        let fm_tip_theme = *t;
                                        d.child(
                                            div()
                                                .id("fm-pill-btn")
                                                .min_w_0()
                                                .max_w_full()
                                                .h(px(28.0))
                                                .px(px(9.0))
                                                .rounded(px(6.0))
                                                .bg(t.surface_1)
                                                .border_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .gap(px(7.0))
                                                .cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(t.surface_2).border_color(t.border_strong)
                                                })
                                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                .tooltip(move |window, cx| {
                                                    build_sidebar_tooltip(
                                                        fm_tip.clone(),
                                                        fm_tip_theme,
                                                        window,
                                                        cx,
                                                    )
                                                })
                                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                                    window.prevent_default();
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    this.data.open_dropdown = None;
                                                    this.toggle_home_tab(window, cx);
                                                }))
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .w(px(7.0))
                                                        .h(px(7.0))
                                                        .rounded_full()
                                                        .bg(pill_color),
                                                )
                                                .child(
                                                    div()
                                                        .flex_initial()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(t.fs_md())
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(t.text_1)
                                                        .child(pill_title),
                                                )
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(with_alpha(pill_color, 0.14))
                                                        .text_color(pill_color)
                                                        .text_size(t.fs_xs())
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .child(badge_lbl),
                                                ),
                                        )
                                    } else if let Some(tv) = active_term {
                                        let tv_ref = tv.read(cx);
                                        let is_ssh = tv_ref.target.is_ssh();
                                        let dot_color = match tv_ref.active_status(cx) {
                                            Some(crate::ui::terminal::session::TerminalStatus::Connected) => t.green,
                                            Some(crate::ui::terminal::session::TerminalStatus::Connecting(_)) => t.amber,
                                            Some(crate::ui::terminal::session::TerminalStatus::Error(_)) => t.red,
                                            _ => t.text_3,
                                        };
                                        let badge_color = if is_ssh { t.cyan } else { t.green };
                                        let badge_lbl = if is_ssh { "SSH" } else { "LOCAL" };
                                        let pill_title = tv_ref.target.default_title();
                                        let term_tip = match &tv_ref.target {
                                            crate::ui::terminal::session::TerminalTarget::Ssh { host, .. } => {
                                                host.endpoint()
                                            }
                                            crate::ui::terminal::session::TerminalTarget::Local { .. } => {
                                                tv_ref.active_cwd(cx).unwrap_or_else(|| {
                                                    tr("本地终端", "Local Terminal").to_owned()
                                                })
                                            }
                                        };
                                        let term_tip_theme = *t;
                                        d.child(
                                            div()
                                                .id("term-pill-btn")
                                                .min_w_0()
                                                .max_w_full()
                                                .h(px(28.0))
                                                .px(px(9.0))
                                                .rounded(px(6.0))
                                                .bg(t.surface_1)
                                                .border_1()
                                                .border_color(t.border)
                                                .flex()
                                                .items_center()
                                                .gap(px(7.0))
                                                .cursor_pointer()
                                                .hover(|s| {
                                                    s.bg(t.surface_2).border_color(t.border_strong)
                                                })
                                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                .tooltip(move |window, cx| {
                                                    build_sidebar_tooltip(
                                                        term_tip.clone(),
                                                        term_tip_theme,
                                                        window,
                                                        cx,
                                                    )
                                                })
                                                .on_mouse_down(MouseButton::Left, |_, window, _| {
                                                    window.prevent_default();
                                                })
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    this.data.open_dropdown = None;
                                                    this.toggle_home_tab(window, cx);
                                                }))
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .w(px(7.0))
                                                        .h(px(7.0))
                                                        .rounded_full()
                                                        .bg(dot_color),
                                                )
                                                .child(
                                                    div()
                                                        .flex_initial()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(t.fs_md())
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(t.text_1)
                                                        .child(pill_title),
                                                )
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(with_alpha(badge_color, 0.14))
                                                        .text_color(badge_color)
                                                        .text_size(t.fs_xs())
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .child(badge_lbl),
                                                ),
                                        )
                                    } else {
                                        d.when(self.data.is_connected, |d| {
                                            d.child(
                                                div()
                                                    .id("conn-pill-btn")
                                                    .min_w_0()
                                                    .max_w_full()
                                                    .h(px(28.0))
                                                    .px(px(9.0))
                                                    .rounded(px(6.0))
                                                    .bg(t.surface_1)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(7.0))
                                                    .cursor_pointer()
                                                    .hover(|s| {
                                                        s.bg(t.surface_2).border_color(t.border_strong)
                                                    })
                                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                    .tooltip(move |window, cx| {
                                                        build_sidebar_tooltip(
                                                            conn_tip.clone(),
                                                            conn_tip_theme,
                                                            window,
                                                            cx,
                                                        )
                                                    })
                                                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                                                        window.prevent_default();
                                                    })
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.data.open_dropdown = None;
                                                        this.data.active_modal =
                                                            ActiveModal::ConnectionManager;
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .w(px(7.0))
                                                            .h(px(7.0))
                                                            .rounded_full()
                                                            .bg(conn_color),
                                                    )
                                                    .child(
                                                        div()
                                                            .flex_initial()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_size(t.fs_md())
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .text_color(t.text_1)
                                                            .child(conn_name),
                                                    )
                                                    .when_some(conn_label, |row, label| {
                                                        row.child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .px(px(5.0))
                                                                .py(px(1.0))
                                                                .rounded(px(4.0))
                                                                .bg(with_alpha(conn_color, 0.14))
                                                                .text_color(conn_color)
                                                                .text_size(t.fs_xs())
                                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                                .child(display_env_label(label).to_owned()),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .child(hgi("arrow-down", 12.0, t.text_3)),
                                                    ),
                                            )
                                        })
                                    }
                                })
                            }),
                    )
                    .child(
                        div()
                            .id("cmd-trigger-btn")
                            .flex_1()
                            .min_w(px(180.0))
                            .max_w(px(440.0))
                            .h(t.control_h())
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_2).border_color(t.border_strong))
                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                window.prevent_default();
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.data.open_dropdown = None;
                                this.open_command_palette(window, cx);
                            }))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .text_size(t.fs_md())
                                    .text_color(t.text_3)
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .child(hgi("search", 13.0, t.text_3)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(tr(
                                                "搜索数据库、SSH、S3、文件或命令...",
                                                "Search DB, SSH, S3, files, or commands...",
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .child("⌘K"),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap(px(4.0))
                            .when(self.has_workspace_sessions(), |d| {
                                let inspector_icon_color = if self.data.drawer_open {
                                    t.accent
                                } else {
                                    t.text_2
                                };
                                let inspector_tip_theme = *t;
                                let is_non_db_tab = self
                                    .active_tab()
                                    .is_some_and(|tab| tab.kind.is_non_db_workspace());
                                d.child(self.render_titlebar_tools_menu(t, cx))
                                    .when(self.data.is_connected && !is_non_db_tab, |row| {
                                        row.child(
                                            div()
                                                .id("toggle-inspector-btn")
                                            .flex_shrink_0()
                                            .h(px(28.0))
                                            .w(px(28.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .bg(if self.data.drawer_open {
                                                t.accent_soft
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(|s| s.bg(t.surface_2))
                                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                            .tooltip(move |window, cx| {
                                                build_sidebar_tooltip(
                                                    tr(
                                                        "切换右侧检视器 (⌘J)",
                                                        "Toggle Inspector (⌘J)",
                                                    )
                                                    .to_string(),
                                                    inspector_tip_theme,
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .on_mouse_down(MouseButton::Left, |_, window, _| {
                                                window.prevent_default();
                                            })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                cx.stop_propagation();
                                                this.data.open_dropdown = None;
                                                this.toggle_inspector(window, cx);
                                            }))
                                            .child(hgi(
                                                "sidebar-right",
                                                15.0,
                                                inspector_icon_color,
                                            )),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .w(px(1.0))
                                            .h(px(16.0))
                                            .bg(t.border_strong)
                                            .mx(px(2.0)),
                                    )
                            })
                            .when_some(self.update_state.badge(), |d, label| {
                                d.child(
                                    div()
                                        .id("titlebar-update")
                                        .flex_shrink_0()
                                        .h(px(28.0))
                                        .px(px(8.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .rounded(px(6.0))
                                        .text_size(t.fs_sm())
                                        .text_color(t.accent)
                                        .bg(t.accent_soft)
                                        .cursor_pointer()
                                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                                            window.prevent_default();
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.data.open_dropdown = None;
                                            this.open_updates(cx);
                                        }))
                                        .child(hgi("download", 13.0, t.accent))
                                        .child(label),
                                )
                            })
                            .child({
                                let log_tip_theme = *t;
                                div()
                                    .id("open-exec-log-btn")
                                    .flex_shrink_0()
                                    .h(px(28.0))
                                    .w(px(28.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("全局执行日志 (⌘⇧H)", "Global Execution Log (⌘⇧H)")
                                                .to_string(),
                                            log_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                                        window.prevent_default();
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.data.open_dropdown = None;
                                        this.open_execution_log_modal(window, cx);
                                    }))
                                    .child(hgi("clock", 15.0, t.text_2))
                            })
                            .child({
                                let settings_tip_theme = *t;
                                div()
                                    .id("open-settings-btn")
                                    .flex_shrink_0()
                                    .h(px(28.0))
                                    .w(px(28.0))
                                    .rounded(px(6.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("偏好设置 (⌘,)", "Preferences (⌘,)").to_string(),
                                            settings_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                                        window.prevent_default();
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.data.open_dropdown = None;
                                        this.data.active_modal = ActiveModal::Settings;
                                        cx.notify();
                                    }))
                                    .child(hgi("settings", 15.0, t.text_2))
                            }),
                    ),
            )
            .into_any_element()
    }

}
