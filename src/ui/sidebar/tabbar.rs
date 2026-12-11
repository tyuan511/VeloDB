use super::*;

impl VeloDbApp {
    pub fn render_tabbar(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let tab_count = self.data.tabs.len();
        let can_drag = tab_count > 1;
        let tabs_els: Vec<AnyElement> = self
            .data
            .tabs
            .iter()
            .enumerate()
            .map(|(idx, tab)| {
                let active = !self.data.show_home_tab && tab.id == self.data.active_tab_id;
                let tab_id = tab.id.clone();
                let mid_close_id = tab.id.clone();
                let ctx_tab_id = tab.id.clone();
                let close_id = tab.id.clone();
                let drag_over_tab_id = tab.id.clone();
                let display_title = match tab.kind {
                    TabKind::Monitor => tr("服务监控", "Server Monitor").to_string(),
                    TabKind::ErDiagram => tr("ER 关系图", "ER Diagram").to_string(),
                    _ => tab.title.clone(),
                };
                let tip_title = display_title.clone();
                let tip_theme = *t;
                let ico = match tab.kind {
                    TabKind::Table => "table",
                    TabKind::Monitor => "activity",
                    TabKind::ErDiagram => "layers",
                    TabKind::Sql => "code",
                    TabKind::SshTerminal => "server",
                    TabKind::LocalTerminal => "terminal",
                    TabKind::FileManager => match tab.file_protocol {
                        Some(velodeck_core::storage::FileProtocol::Local) => "hard-drive",
                        Some(velodeck_core::storage::FileProtocol::Sftp) => "server",
                        Some(velodeck_core::storage::FileProtocol::S3) => "bucket",
                        None => "folder",
                    },
                };
                let tab_accent = match tab.kind {
                    TabKind::SshTerminal => t.cyan,
                    TabKind::LocalTerminal => t.green,
                    TabKind::FileManager => match tab.file_protocol {
                        Some(velodeck_core::storage::FileProtocol::Local) => t.green,
                        Some(velodeck_core::storage::FileProtocol::Sftp) => t.cyan,
                        Some(velodeck_core::storage::FileProtocol::S3) => t.amber,
                        None => t.accent,
                    },
                    _ => t.accent,
                };
                let ico_color = if active { tab_accent } else { t.text_2 };
                let file_proto_badge = if tab.kind == TabKind::FileManager {
                    tab.file_protocol.map(|p| p.short_badge())
                } else {
                    None
                };
                let drag_payload = DraggedTab {
                    tab_id: tab.id.clone(),
                    from_idx: idx,
                    title: display_title.clone(),
                    icon: ico,
                    theme: *t,
                };
                let accent = t.accent;
                let hover_bg = t.surface_2;
                let item_id = gpui::SharedString::from(format!("tab-item-{}", tab.id));
                let tab_group = gpui::SharedString::from(format!("tab-grp-{}", tab.id));
                let close_btn_id = gpui::SharedString::from(format!("close-tab-{}", tab.id));

                div()
                    .id(item_id)
                    .group(tab_group.clone())
                    .relative()
                    .overflow_hidden()
                    .h(t.control_h())
                    .max_w(px(210.0))
                    .flex_shrink_0()
                    .px(px(10.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(t.fs_md())
                    .cursor_pointer()
                    .bg(if active {
                        t.panel_bg
                    } else {
                        gpui::transparent_black()
                    })
                    .border_1()
                    .border_color(if active {
                        t.border_strong
                    } else {
                        gpui::transparent_black()
                    })
                    .when(active, |d| d.shadow_sm())
                    .text_color(if active { t.text_1 } else { t.text_2 })
                    .font_weight(if active {
                        gpui::FontWeight::MEDIUM
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .hover(move |s| {
                        if active {
                            s
                        } else {
                            s.bg(t.surface_2).text_color(t.text_1)
                        }
                    })
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(tip_title.clone(), tip_theme, window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.activate_tab(tab_id.clone(), window, cx);
                    }))
                    .when(can_drag, |d| {
                        d.on_drag(drag_payload, |drag, _, _, cx| {
                            cx.stop_propagation();
                            cx.new(|_| DraggedTabView {
                                title: drag.title.clone(),
                                icon: drag.icon,
                                theme: drag.theme,
                            })
                        })
                        .drag_over::<DraggedTab>(move |style, drag, _, _| {
                            if drag.tab_id == drag_over_tab_id {
                                return style;
                            }
                            if drag.from_idx < idx {
                                style
                                    .rounded_r(px(0.0))
                                    .border_t_0()
                                    .border_b_0()
                                    .border_l_0()
                                    .border_r_2()
                                    .border_color(accent)
                                    .bg(hover_bg)
                            } else {
                                style
                                    .rounded_l(px(0.0))
                                    .border_t_0()
                                    .border_b_0()
                                    .border_r_0()
                                    .border_l_2()
                                    .border_color(accent)
                                    .bg(hover_bg)
                            }
                        })
                        .on_drop(cx.listener(move |this, drag: &DraggedTab, _, cx| {
                            this.reorder_tab(&drag.tab_id, idx, cx);
                        }))
                    })
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(&mid_close_id, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.data.ctx_menu.open = false;
                            this.data.header_ctx_menu.open = false;
                            this.data.sidebar_ctx_menu.open = false;
                            this.data.tab_ctx_menu.open = true;
                            this.data.tab_ctx_menu.x = f32::from(ev.position.x);
                            this.data.tab_ctx_menu.y = f32::from(ev.position.y);
                            this.data.tab_ctx_menu.tab_id = ctx_tab_id.clone();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .opacity(0.8)
                            .child(hgi(ico, 13.0, ico_color)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(display_title),
                    )
                    .when_some(file_proto_badge, |row, badge| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .px(px(4.0))
                                .py(px(0.5))
                                .rounded(px(3.5))
                                .bg(with_alpha(tab_accent, if active { 0.16 } else { 0.10 }))
                                .text_size(px(9.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(tab_accent)
                                .child(badge),
                        )
                    })
                    .child(
                        div()
                            .id(close_btn_id)
                            .flex_shrink_0()
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(!active, |btn| {
                                btn.invisible().group_hover(tab_group, |s| s.visible())
                            })
                            .hover(|s| s.bg(t.surface_3))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(&close_id, window, cx);
                            }))
                            .child(hgi("cancel", 10.0, t.text_3)),
                    )
                    .when(active, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom_0()
                                .left(px(6.0))
                                .right(px(6.0))
                                .h(px(2.0))
                                .rounded_full()
                                .bg(tab_accent),
                        )
                    })
                    .into_any_element()
            })
            .collect();

        let empty_accent = t.accent;
        let new_sql_tip_theme = *t;
        let home_tip_theme = *t;
        let new_term_tip_theme = *t;
        let open_files_tip_theme = *t;
        let home_active = self.data.show_home_tab;
        div()
            .h(px(38.0))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .child(
                div()
                    .id("pinned-home-tab")
                    .h(t.control_h())
                    .flex_shrink_0()
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .border_1()
                    .border_color(if home_active {
                        t.border_strong
                    } else {
                        gpui::transparent_black()
                    })
                    .bg(if home_active {
                        t.panel_bg
                    } else {
                        gpui::transparent_black()
                    })
                    .text_size(t.fs_sm())
                    .font_weight(if home_active {
                        gpui::FontWeight::SEMIBOLD
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(if home_active { t.text_1 } else { t.text_2 })
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .cursor_pointer()
                    .hover(|s| {
                        if !home_active {
                            s.bg(t.surface_2).text_color(t.text_1)
                        } else {
                            s
                        }
                    })
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            tr("资源首页 (⌘0)", "Home / Resources (⌘0)").to_string(),
                            home_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_home_tab(window, cx);
                    }))
                    .child(hgi("home", 13.0, if home_active { t.accent } else { t.text_2 }))
                    .child(tr("首页", "Home")),
            )
            .child(div().w(px(1.0)).h(px(16.0)).bg(t.border).flex_shrink_0())
            .child(
                div()
                    .id("tabbar-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .lock_scroll_axis()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .children(tabs_els)
                    .when(can_drag, |d| {
                        d.child(
                            div()
                                .id("tab-bar-empty-space")
                                .h(t.control_h())
                                .flex_1()
                                .min_w(px(24.0))
                                .drag_over::<DraggedTab>(move |style, drag, _, _| {
                                    if drag.from_idx + 1 < tab_count {
                                        style.border_l_2().border_color(empty_accent)
                                    } else {
                                        style
                                    }
                                })
                                .on_drop(cx.listener(move |this, drag: &DraggedTab, _, cx| {
                                    let last = this.data.tabs.len().saturating_sub(1);
                                    this.reorder_tab(&drag.tab_id, last, cx);
                                })),
                        )
                    }),
            )
            .when(self.data.is_connected, |bar| {
                bar.child(
                    div()
                        .id("new-sql-tab-btn")
                        .h(t.control_h())
                        .flex_shrink_0()
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(t.fs_sm())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.text_2)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                        .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                        .tooltip(move |window, cx| {
                            build_sidebar_tooltip(
                                tr("新建 SQL 查询 (⌘T)", "New SQL Query (⌘T)").to_string(),
                                new_sql_tip_theme,
                                window,
                                cx,
                            )
                        })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.add_sql_tab(window, cx);
                        }))
                        .child(hgi("plus", 13.0, t.text_2))
                        .child(tr("新建 SQL", "New SQL")),
                )
            })
            .child(
                div()
                    .id("new-term-tab-btn")
                    .h(t.control_h())
                    .flex_shrink_0()
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(t.fs_sm())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.text_2)
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            tr("新建本地终端 (⌘⌥T)", "New Local Terminal (⌘⌥T)").to_string(),
                            new_term_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_local_terminal_tab(None, window, cx);
                    }))
                    .child(hgi("terminal", 13.0, t.green))
                    .child(tr("终端", "Terminal")),
            )
            .child(
                div()
                    .id("open-files-tab-btn")
                    .h(t.control_h())
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .cursor_pointer()
                    .text_size(t.fs_sm())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.text_2)
                    .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            tr("打开文件管理 (⌘⌥F)", "Open File Manager (⌘⌥F)").to_string(),
                            open_files_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_local_files_tab(None, window, cx);
                    }))
                    .child(hgi("folder", 13.0, t.amber))
                    .child(tr("文件", "Files")),
            )
            .into_any_element()
    }

}
