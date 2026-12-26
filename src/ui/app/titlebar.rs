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
            .px(px(10.0))
            .py(px(6.5))
            .rounded(px(9.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .text_size(t.fs_md())
            .text_color(t.text_1)
            .cursor_pointer()
            .hover(|s| s.bg(t.glass_hover_pill()))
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
                        .px(px(6.5))
                        .py(px(1.5))
                        .rounded_full()
                        .bg(t.glass_capsule_bg())
                        .border_1()
                        .border_color(t.glass_rim())
                        .text_size(t.fs_xs())
                        .text_color(t.text_2)
                        .child(kbd),
                )
            })
            .into_any_element()
    }

    pub(in crate::ui) fn render_titlebar_tools_menu(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        const TOOLS_DROPDOWN_ID: &str = "titlebar-tools";
        let is_open = self.data.open_dropdown == Some(TOOLS_DROPDOWN_ID);
        let supports_monitor = self.active_driver().supports_monitor();
        let supports_sql_tools = !self.active_driver().uses_json();
        let tools_tip_theme = *t;

        div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .id("titlebar-tools-btn")
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap(px(4.5))
                    .cursor_pointer()
                    .bg(if is_open {
                        t.glass_active_pill()
                    } else {
                        gpui::transparent_black()
                    })
                    .border_1()
                    .border_color(if is_open {
                        t.glass_rim()
                    } else {
                        gpui::transparent_black()
                    })
                    .text_size(t.fs_sm())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(if is_open { t.text_1 } else { t.text_2 })
                    .hover(|s| s.bg(t.glass_hover_pill()).text_color(t.text_1))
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
                    .child(hgi("grid", 13.5, if is_open { t.text_1 } else { t.text_2 }))
                    .child(tr("工具", "Tools"))
                    .child(hgi("arrow-down", 10.5, t.text_3)),
            )
            .when(is_open, |d| {
                d.child(
                    deferred(
                        div()
                            .id("titlebar-tools-menu")
                            .absolute()
                            .top(px(34.0))
                            .right_0()
                            .w(px(264.0))
                            .occlude()
                            .rounded(px(14.0))
                            .bg(t.popover_bg())
                            .border_1()
                            .border_color(t.glass_rim_strong())
                            .shadow(t.glass_shadow())
                            .p(px(6.0))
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
                                    "tools-menu-data-diff",
                                    "layers",
                                    tr("数据比对与同步 (Data Diff)", "Data Diff & Sync"),
                                    None,
                                    t,
                                    |this, window, cx| {
                                        this.open_data_diff_modal(None, window, cx)
                                    },
                                    cx,
                                ))
                                .when(
                                    velodb_sql::privileges::supports_privilege_manager(
                                        self.active_driver(),
                                    ),
                                    |m| {
                                        m.child(self.render_titlebar_tool_item(
                                            "tools-menu-privileges",
                                            "key",
                                            tr("账号与权限管理", "Users & Privileges"),
                                            None,
                                            t,
                                            |this, window, cx| {
                                                this.open_privilege_manager_modal(window, cx)
                                            },
                                            cx,
                                        ))
                                    },
                                )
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

    pub fn render_titlebar(
        &self,
        t: &VeloTheme,
        fused_sidebar: bool,
        is_fullscreen: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let conn = self.data.active_conn.as_ref();
        let conn_label = conn.map_or(Some("DB"), ConnectionConfig::display_label);
        let conn_color = conn
            .and_then(|c| crate::ui::theme::parse_hex(&c.color))
            .unwrap_or(t.accent);
        let conn_name = conn
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "velodb".into());
        let conn_tip = conn
            .map(|c| format!("{} · {}", c.name, c.display_host()))
            .unwrap_or_else(|| tr("切换或管理连接", "Switch or Manage Connections").to_string());

        let left_pad = if !fused_sidebar && cfg!(target_os = "macos") && !is_fullscreen {
            px(86.0)
        } else {
            px(12.0)
        };
        // Transparent background & no corner radii: the parent container already paints
        // the single translucent `content_bg` / `chrome_bg` backdrop, so painting it
        // again here would double-composite alpha and create a visible seam.
        TitleBar::new()
            .h(px(46.0))
            .pt(px(8.0))
            .bg(gpui::transparent_black())
            .rounded_none()
            .border_b_0()
            .pl(left_pad)
            .pr(px(10.0))
            .child(
                div()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(self.data.is_connected, |d| {
                                let sidebar_icon_color = if self.data.sidebar_open {
                                    t.text_1
                                } else {
                                    t.text_2
                                };
                                let sidebar_tip_theme = *t;
                                let conn_tip_theme = *t;
                                d.when(!fused_sidebar, |d| {
                                    d.child(
                                        div()
                                            .flex_shrink_0()
                                            .h(px(28.0))
                                            .px(px(2.0))
                                            .rounded_full()
                                            .bg(t.glass_capsule_bg())
                                            .border_1()
                                            .border_color(t.glass_rim())
                                            .flex()
                                            .items_center()
                                            .child(
                                                div()
                                                    .id("toggle-sidebar-btn")
                                                    .size(px(24.0))
                                                    .rounded_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .bg(if self.data.sidebar_open {
                                                        t.glass_active_pill()
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .hover(|s| s.bg(t.glass_hover_pill()))
                                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                    .tooltip(move |window, cx| {
                                                        build_sidebar_tooltip(
                                                            tr(
                                                                "切换左侧栏 (⌘B)",
                                                                "Toggle Sidebar (⌘B)",
                                                            )
                                                            .to_string(),
                                                            sidebar_tip_theme,
                                                            window,
                                                            cx,
                                                        )
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        |_, window, _| {
                                                            window.prevent_default();
                                                        },
                                                    )
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.data.open_dropdown = None;
                                                        this.toggle_sidebar(cx);
                                                    }))
                                                    .child(hgi(
                                                        "sidebar-left",
                                                        14.0,
                                                        sidebar_icon_color,
                                                    )),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .id("conn-pill-btn")
                                        .min_w_0()
                                        .max_w_full()
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded_full()
                                        .bg(t.glass_capsule_bg())
                                        .border_1()
                                        .border_color(t.glass_rim())
                                        .flex()
                                        .items_center()
                                        .gap(px(7.0))
                                        .cursor_pointer()
                                        .hover(|s| {
                                            s.bg(t.glass_hover_pill())
                                                .border_color(t.glass_rim_strong())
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
                                            this.data.active_modal = ActiveModal::ConnectionManager;
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .w(px(6.5))
                                                .h(px(6.5))
                                                .rounded_full()
                                                .bg(conn_color),
                                        )
                                        .child(
                                            div()
                                                .flex_initial()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(t.fs_sm())
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(t.text_1)
                                                .child(conn_name),
                                        )
                                        .when_some(conn_label, |row, label| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded_full()
                                                    .bg(with_alpha(conn_color, 0.16))
                                                    .text_color(conn_color)
                                                    .text_size(t.fs_xs())
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .child(display_env_label(label).to_owned()),
                                            )
                                        })
                                        .child(
                                            div()
                                                .flex_shrink_0()
                                                .child(hgi("arrow-down", 11.0, t.text_3)),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .id("cmd-trigger-btn")
                            .flex_1()
                            .min_w(px(180.0))
                            .max_w(px(430.0))
                            .h(px(28.0))
                            .px(px(12.0))
                            .rounded_full()
                            .bg(t.glass_capsule_bg())
                            .border_1()
                            .border_color(t.glass_rim())
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(t.glass_hover_pill())
                                    .border_color(t.glass_rim_strong())
                            })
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
                                    .gap(px(7.0))
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .child(hgi("search", 12.5, t.text_3)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(tr(
                                                "搜索表、命令或切换连接...",
                                                "Search tables, commands, or connections...",
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(6.5))
                                    .py(px(1.0))
                                    .rounded_full()
                                    .bg(t.glass_capsule_bg())
                                    .border_1()
                                    .border_color(t.glass_rim())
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
                            .gap(px(6.0))
                            .when_some(self.update_state.badge(), |d, label| {
                                d.child(
                                    div()
                                        .id("titlebar-update")
                                        .flex_shrink_0()
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(4.5))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(with_alpha(t.accent, 0.36))
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.accent)
                                        .bg(t.accent_soft)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(with_alpha(t.accent, 0.24)))
                                        .on_mouse_down(MouseButton::Left, |_, window, _| {
                                            window.prevent_default();
                                        })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            cx.stop_propagation();
                                            this.data.open_dropdown = None;
                                            this.open_updates(cx);
                                        }))
                                        .child(hgi("download", 12.5, t.accent))
                                        .child(label),
                                )
                            })
                            .child(self.render_titlebar_mcp_approvals_menu(t, cx))
                            .child(
                                // Portus-inspired unified Liquid Glass right-side control capsule
                                div()
                                    .h(px(28.0))
                                    .flex_shrink_0()
                                    .px(px(2.5))
                                    .rounded_full()
                                    .bg(t.glass_capsule_bg())
                                    .border_1()
                                    .border_color(t.glass_rim())
                                    .flex()
                                    .items_center()
                                    .gap(px(1.5))
                                    .when(self.data.is_connected, |d| {
                                        let inspector_icon_color = if self.data.drawer_open {
                                            t.text_1
                                        } else {
                                            t.text_2
                                        };
                                        let inspector_tip_theme = *t;
                                        d.child(self.render_titlebar_tools_menu(t, cx))
                                            .child(
                                                div()
                                                    .id("toggle-inspector-btn")
                                                    .flex_shrink_0()
                                                    .size(px(24.0))
                                                    .rounded_full()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .bg(if self.data.drawer_open {
                                                        t.glass_active_pill()
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .hover(|s| s.bg(t.glass_hover_pill()))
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
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        |_, window, _| {
                                                            window.prevent_default();
                                                        },
                                                    )
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.data.open_dropdown = None;
                                                        this.toggle_inspector(window, cx);
                                                    }))
                                                    .child(hgi(
                                                        "sidebar-right",
                                                        14.0,
                                                        inspector_icon_color,
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .w(px(1.0))
                                                    .h(px(14.0))
                                                    .bg(t.hairline_strong())
                                                    .mx(px(2.0)),
                                            )
                                    })
                                    .child({
                                        let log_tip_theme = *t;
                                        div()
                                            .id("open-exec-log-btn")
                                            .flex_shrink_0()
                                            .size(px(24.0))
                                            .rounded_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.glass_hover_pill()))
                                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                            .tooltip(move |window, cx| {
                                                build_sidebar_tooltip(
                                                    tr(
                                                        "全局执行日志 (⌘⇧H)",
                                                        "Global Execution Log (⌘⇧H)",
                                                    )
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
                                            .child(hgi("clock", 14.0, t.text_2))
                                    })
                                    .child({
                                        let settings_tip_theme = *t;
                                        div()
                                            .id("open-settings-btn")
                                            .flex_shrink_0()
                                            .size(px(24.0))
                                            .rounded_full()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.glass_hover_pill()))
                                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                            .tooltip(move |window, cx| {
                                                build_sidebar_tooltip(
                                                    tr("偏好设置 (⌘,)", "Preferences (⌘,)")
                                                        .to_string(),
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
                                                this.open_settings_window(None, cx);
                                            }))
                                            .child(hgi("settings", 14.0, t.text_2))
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(in crate::ui) fn render_titlebar_mcp_approvals_menu(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const APPROVALS_DROPDOWN_ID: &str = "titlebar-mcp-approvals";
        let pending = self.pending_mcp_approvals(cx);
        if pending.is_empty() {
            return div().into_any_element();
        }
        let is_open = self.data.open_dropdown == Some(APPROVALS_DROPDOWN_ID);
        let count = pending.len();

        div()
            .relative()
            .flex_shrink_0()
            .child(
                div()
                    .id("titlebar-mcp-approvals-btn")
                    .h(px(28.0))
                    .px(px(10.0))
                    .rounded_full()
                    .border_1()
                    .border_color(with_alpha(t.amber, 0.45))
                    .bg(if is_open {
                        with_alpha(t.amber, 0.26)
                    } else {
                        t.amber_soft
                    })
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(with_alpha(t.amber, 0.24)))
                    .text_size(t.fs_xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.amber)
                    .on_mouse_down(MouseButton::Left, |_, window, cx| {
                        window.prevent_default();
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.data.open_dropdown =
                            if this.data.open_dropdown == Some(APPROVALS_DROPDOWN_ID) {
                                None
                            } else {
                                Some(APPROVALS_DROPDOWN_ID)
                            };
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w(px(6.5))
                            .h(px(6.5))
                            .rounded_full()
                            .bg(t.amber),
                    )
                    .child(tf!("MCP 待审批 ({count})", "Approvals ({count})"))
                    .child(hgi("arrow-down", 10.5, t.amber)),
            )
            .when(is_open, |d| {
                d.child(
                    deferred(
                        div()
                            .id("titlebar-mcp-approvals-menu")
                            .absolute()
                            .top(px(34.0))
                            .right_0()
                            .w(px(340.0))
                            .occlude()
                            .rounded(px(14.0))
                            .bg(t.popover_bg())
                            .border_1()
                            .border_color(t.glass_rim_strong())
                            .shadow(t.glass_shadow())
                            .p(px(8.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                                window.prevent_default();
                                cx.stop_propagation();
                            })
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(4.0))
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_3)
                                    .child(tr(
                                        "点击以下待审批请求预览完整 SQL",
                                        "Click a pending request to preview full SQL",
                                    )),
                            )
                            .children(pending.into_iter().map(|req| {
                                let req_id = req.id;
                                let preview =
                                    crate::ui::mcp_approval::truncate_single_line(&req.sql, 72);
                                let target = if req.database.is_empty() {
                                    req.conn_name.clone()
                                } else {
                                    format!("{} · {}", req.conn_name, req.database)
                                };
                                div()
                                    .id(("titlebar-mcp-approval-item", req_id as usize))
                                    .px(px(10.0))
                                    .py(px(8.0))
                                    .rounded(px(9.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .cursor_pointer()
                                    .hover(|s| {
                                        s.bg(t.glass_hover_pill())
                                            .border_color(with_alpha(t.amber, 0.5))
                                    })
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.open_mcp_approval_preview(req_id, cx);
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .text_size(t.fs_sm())
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(t.text_1)
                                                    .truncate()
                                                    .child(format!("{} → {target}", req.client)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.amber)
                                                    .child(tr("预览", "Review")),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .font_family(cx.theme().mono_font_family.clone())
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_2)
                                            .truncate()
                                            .child(preview),
                                    )
                            })),
                    )
                    .with_priority(22),
                )
            })
            .into_any_element()
    }

}
