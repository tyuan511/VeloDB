use super::*;

#[derive(Clone)]
pub(super) enum MoveGroupTarget {
    Database(String),
    Ssh(String),
    ObjectStorage(String),
}

impl VeloDbApp {
    pub(super) fn populate_move_group_submenu(
        mut sub: PopupMenu,
        app: gpui::WeakEntity<Self>,
        target: MoveGroupTarget,
        current_group: Option<String>,
        groups: Vec<String>,
    ) -> PopupMenu {
        let apply_group = |app: &mut VeloDbApp, target: &MoveGroupTarget, grp: Option<String>, cx: &mut Context<VeloDbApp>| {
            match target {
                MoveGroupTarget::Database(id) => app.set_connection_group(id, grp, cx),
                MoveGroupTarget::Ssh(id) => app.set_ssh_resource_group(id, grp, cx),
                MoveGroupTarget::ObjectStorage(id) => app.set_s3_resource_group(id, grp, cx),
            }
        };

        let app_none = app.clone();
        let target_none = target.clone();
        sub = sub.min_w(px(164.0)).item(
            PopupMenuItem::new(tr("未分组", "Ungrouped"))
                .checked(current_group.is_none())
                .on_click(move |_, _, cx| {
                    let _ = app_none.update(cx, |app, cx| {
                        apply_group(app, &target_none, None, cx);
                    });
                }),
        );
        if !groups.is_empty() {
            sub = sub.separator();
        }
        for g in &groups {
            let app_g = app.clone();
            let target_g = target.clone();
            let g_name = g.clone();
            let checked = current_group.as_deref() == Some(g.as_str());
            sub = sub.item(
                PopupMenuItem::new(g_name.clone())
                    .checked(checked)
                    .on_click(move |_, _, cx| {
                        let _ = app_g.update(cx, |app, cx| {
                            apply_group(app, &target_g, Some(g_name.clone()), cx);
                        });
                    }),
            );
        }
        let app_new_g = app;
        sub.separator().item(
            PopupMenuItem::new(tr("＋ 新建分组…", "+ New Group…")).on_click(move |_, window, cx| {
                let _ = app_new_g.update(cx, |app, cx| {
                    app.open_new_group_modal(window, cx);
                });
            }),
        )
    }

    pub(super) fn launcher_icon_btn(
        id: impl Into<ElementId>,
        icon: &'static str,
        icon_size: f32,
        icon_color: Hsla,
        tip: String,
        group_hide: Option<SharedString>,
        t: &VeloTheme,
    ) -> gpui::Stateful<gpui::Div> {
        let tip_theme = *t;
        let btn = div()
            .id(id)
            .w(px(24.0))
            .h(px(24.0))
            .rounded(px(6.0))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_2))
            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
            .tooltip(move |window, cx| build_sidebar_tooltip(tip.clone(), tip_theme, window, cx))
            .child(hgi(icon, icon_size, icon_color));
        if let Some(grp) = group_hide {
            btn.invisible().group_hover(grp, |s| s.visible())
        } else {
            btn
        }
    }

    pub(super) fn launcher_pin_btn(
        &self,
        id: impl Into<ElementId>,
        pin_id: String,
        is_pinned: bool,
        size: f32,
        group_hide: Option<SharedString>,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tip = if is_pinned {
            tr("取消星标置顶", "Unpin")
        } else {
            tr("星标置顶", "Pin")
        }
        .to_string();
        Self::launcher_icon_btn(
            id,
            if is_pinned { "star-filled" } else { "star" },
            size,
            if is_pinned { t.amber } else { t.text_3 },
            tip,
            group_hide,
            t,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.toggle_connection_pinned(&pin_id, cx);
        }))
        .into_any_element()
    }

    pub(super) fn launcher_save_btn(
        &self,
        id: impl Into<ElementId>,
        dsn_save: String,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        div()
            .id(id)
            .h(px(24.0))
            .px(px(8.0))
            .rounded(px(6.0))
            .bg(t.accent_soft)
            .border_1()
            .border_color(with_alpha(t.accent, 0.28))
            .text_color(t.accent)
            .text_size(t.fs_xs())
            .font_weight(gpui::FontWeight::MEDIUM)
            .flex()
            .items_center()
            .gap(px(4.0))
            .cursor_pointer()
            .hover(|s| s.bg(t.accent).text_color(gpui::white()))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_save_recent_quick_modal(&dsn_save, window, cx);
            }))
            .child(hgi("bookmark", 11.0, t.accent))
            .child(tr("保存", "Save"))
            .into_any_element()
    }

    pub(super) fn launcher_group_pill(grp: String, max_w: f32, t: &VeloTheme) -> gpui::Div {
        div()
            .flex_shrink_0()
            .max_w(px(max_w))
            .px(px(6.0))
            .py(px(1.5))
            .rounded(px(4.0))
            .bg(t.surface_2)
            .flex()
            .items_center()
            .gap(px(4.0))
            .child(hgi("folder", 10.0, t.text_3))
            .child(
                div()
                    .truncate()
                    .text_size(t.fs_xs())
                    .text_color(t.text_2)
                    .child(grp),
            )
    }

    pub(super) fn launcher_flag_badges(
        conn: &ConnectionConfig,
        c_color: Hsla,
        include_env_badge: bool,
        include_driver_badge: bool,
        is_saved: bool,
        t: &VeloTheme,
    ) -> Vec<AnyElement> {
        let mut pills = Vec::new();
        if include_env_badge {
            if !is_saved {
                pills.push(
                    badge_pill(tr("未保存", "Unsaved"), t.cyan_soft, t.cyan, t)
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .into_any_element(),
                );
            } else if let Some(label) = conn.display_label() {
                pills.push(
                    badge_pill(
                        display_env_label(label).to_owned(),
                        with_alpha(c_color, 0.13),
                        c_color,
                        t,
                    )
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .into_any_element(),
                );
            }
        }
        if include_driver_badge {
            pills.push(
                badge_pill(conn.driver.display_name(), t.surface_2, t.text_3, t).into_any_element(),
            );
        }
        if conn.ssh.as_ref().is_some_and(|s| s.enabled) {
            pills.push(badge_pill("SSH", t.purple_soft, t.purple, t).into_any_element());
        }
        if conn.read_only {
            pills.push(badge_pill(tr("只读", "Read-only"), t.amber_soft, t.amber, t).into_any_element());
        }
        pills
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_launcher_card_item(
        &self,
        id: impl Into<ElementId>,
        card_group: SharedString,
        acts_id: impl Into<ElementId>,
        conn: &ConnectionConfig,
        c_color: Hsla,
        stripe_color: Hsla,
        hover_border: Hsla,
        is_saved: bool,
        group_badge: Option<String>,
        footer_time: Option<String>,
        actions: Vec<AnyElement>,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let cfg_connect = conn.clone();
        let badges = Self::launcher_flag_badges(conn, c_color, true, true, is_saved, t);
        div()
            .id(id)
            .group(card_group)
            .min_w_0()
            .rounded(px(10.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .flex()
            .flex_row()
            .cursor_pointer()
            .hover(move |s| s.border_color(hover_border).bg(t.surface_1))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.connect_with_config(cfg_connect.clone(), cx);
            }))
            .child(div().w(px(3.5)).flex_shrink_0().bg(stripe_color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.0))
                    .py(px(11.0))
                    .flex()
                    .flex_col()
                    .gap(px(9.0))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.0))
                            .child(db_driver_icon(conn.driver, c_color))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text_1)
                                            .child(conn.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(5.0))
                                            .children(badges),
                                    ),
                            )
                            .child(
                                div()
                                    .id(acts_id)
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .children(actions),
                            ),
                    )
                    .child(
                        div()
                            .pt(px(7.0))
                            .border_t_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(conn.display_host()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when_some(group_badge, |row, grp| {
                                        row.child(Self::launcher_group_pill(grp, 100.0, t))
                                    })
                                    .when_some(footer_time, |row, rel| {
                                        row.child(
                                            div()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(rel),
                                        )
                                    }),
                            ),
                    ),
            )
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_launcher_list_row_item(
        &self,
        id: impl Into<ElementId>,
        row_group: SharedString,
        acts_id: impl Into<ElementId>,
        conn: &ConnectionConfig,
        c_color: Hsla,
        dot_color: Hsla,
        has_bottom_border: bool,
        is_saved: bool,
        leading_slot: AnyElement,
        group_badge: Option<String>,
        trailing_time: Option<String>,
        actions: Vec<AnyElement>,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let cfg_connect = conn.clone();
        let env_badges = Self::launcher_flag_badges(conn, c_color, true, false, is_saved, t);
        let flag_badges = Self::launcher_flag_badges(conn, c_color, false, true, is_saved, t);
        div()
            .id(id)
            .group(row_group)
            .h(px(46.0))
            .px(px(12.0))
            .when(has_bottom_border, |d| d.border_b_1().border_color(t.border))
            .flex()
            .items_center()
            .gap(px(10.0))
            .cursor_pointer()
            .hover(|s| s.bg(t.row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.connect_with_config(cfg_connect.clone(), cx);
            }))
            .child(leading_slot)
            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().flex_shrink_0().bg(dot_color))
            .child(db_driver_icon(conn.driver, c_color))
            .child(
                div()
                    .w(px(220.0))
                    .flex_shrink_0()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_1)
                            .child(conn.name.clone()),
                    )
                    .children(env_badges),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .children(flag_badges),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(conn.display_host()),
            )
            .when_some(group_badge, |row, grp| {
                row.child(Self::launcher_group_pill(grp, 120.0, t))
            })
            .when_some(trailing_time, |row, rel| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .text_size(t.fs_xs())
                        .text_color(t.text_3)
                        .child(rel),
                )
            })
            .child(
                div()
                    .id(acts_id)
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .children(actions),
            )
            .child(hgi("arrow-right", 13.0, t.text_3))
            .into_any_element()
    }

    pub(super) fn recent_quick_action_menu(
        &self,
        menu_id: SharedString,
        dsn: String,
        cfg: ConnectionConfig,
        is_saved: bool,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let app = cx.weak_entity();
        let all_groups = self.data.connection_groups.clone();

        Button::new(menu_id)
            .ghost()
            .compact()
            .w(px(24.0))
            .h(px(24.0))
            .p_0()
            .rounded(px(6.0))
            .child(hgi("more-horizontal", 13.0, t.text_2))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                let app_connect = app.clone();
                let cfg_connect = cfg.clone();
                let app_nw = app.clone();
                let cfg_nw = cfg.clone();
                let app_copy = app.clone();
                let dsn_copy = dsn.clone();
                let app_remove = app.clone();
                let dsn_remove = dsn.clone();

                let mut m = menu
                    .min_w(px(176.0))
                    .item(PopupMenuItem::new(tr("连接数据库", "Connect")).on_click(move |_, _, cx| {
                        let _ = app_connect.update(cx, |app, cx| {
                            app.connect_with_config(cfg_connect.clone(), cx);
                        });
                    }))
                    .item(PopupMenuItem::new(tr("在新窗口连接", "Connect in New Window")).on_click(move |_, _, cx| {
                        let _ = app_nw.update(cx, |app, cx| {
                            app.open_new_window(Some(cfg_nw.clone()), cx);
                        });
                    }));

                if is_saved {
                    let conn_id = cfg.id.clone();
                    let is_pinned = cfg.pinned;
                    let current_group = cfg.normalized_group().map(str::to_string);
                    let app_pin = app.clone();
                    let id_pin = conn_id.clone();
                    let app_move = app.clone();
                    let id_move = conn_id.clone();
                    let app_edit = app.clone();
                    let id_edit = conn_id.clone();
                    let groups_sub = all_groups.clone();

                    m = m
                        .item(
                            PopupMenuItem::new(if is_pinned {
                                tr("取消星标置顶", "Unpin")
                            } else {
                                tr("星标置顶", "Pin")
                            })
                            .on_click(move |_, _, cx| {
                                let _ = app_pin.update(cx, |app, cx| {
                                    app.toggle_connection_pinned(&id_pin, cx);
                                });
                            }),
                        )
                        .submenu(tr("移动到分组", "Move to Group"), window, cx, move |sub, _, _| {
                            Self::populate_move_group_submenu(
                                sub,
                                app_move.clone(),
                                MoveGroupTarget::Database(id_move.clone()),
                                current_group.clone(),
                                groups_sub.clone(),
                            )
                        })
                        .separator()
                        .item(PopupMenuItem::new(tr("复制连接 DSN", "Copy Connection DSN")).on_click(move |_, _, cx| {
                            let _ = app_copy.update(cx, |app, cx| {
                                app.copy_recent_quick_dsn(&dsn_copy, cx);
                            });
                        }))
                        .item(PopupMenuItem::new(tr("编辑连接", "Edit Connection")).on_click(move |_, window, cx| {
                            let _ = app_edit.update(cx, |app, cx| {
                                if let Some(saved) = app.data.connections.iter().find(|c| c.id == id_edit).cloned() {
                                    app.open_edit_connection_modal(saved, false, window, cx);
                                }
                            });
                        }));
                } else {
                    let app_save = app.clone();
                    let dsn_save = dsn.clone();
                    m = m
                        .item(PopupMenuItem::new(tr("保存连接…", "Save Connection…")).on_click(move |_, window, cx| {
                            let _ = app_save.update(cx, |app, cx| {
                                app.open_save_recent_quick_modal(&dsn_save, window, cx);
                            });
                        }))
                        .separator()
                        .item(PopupMenuItem::new(tr("复制连接 DSN", "Copy Connection DSN")).on_click(move |_, _, cx| {
                            let _ = app_copy.update(cx, |app, cx| {
                                app.copy_recent_quick_dsn(&dsn_copy, cx);
                            });
                        }));
                }
                m.separator().item(
                    PopupMenuItem::new(tr("移出最近连接", "Remove from Recent")).on_click(move |_, _, cx| {
                        let _ = app_remove.update(cx, |app, cx| {
                            app.remove_recent_quick_connection(&dsn_remove, cx);
                        });
                    }),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_recent_quick_card(
        &self,
        idx: usize,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rel_time = self.data.recent_quick_connections[idx].format_relative_time();
        let (conn, is_saved, dsn) = self.resolve_recent_entry(idx);
        let c_color = parse_hex(&conn.color).unwrap_or(if is_saved { t.accent } else { t.cyan });
        let is_pinned = is_saved && conn.pinned;
        let group_badge = is_saved.then(|| conn.normalized_group().map(str::to_string)).flatten();
        let card_group = SharedString::from(format!("recent-card-grp-{idx}"));
        let menu_id = SharedString::from(format!("recent-quick-card-menu-{idx}"));

        let mut actions = Vec::new();
        if is_saved {
            actions.push(self.launcher_pin_btn(
                ("recent-card-pin", idx),
                conn.id.clone(),
                is_pinned,
                12.5,
                (!is_pinned).then(|| card_group.clone()),
                t,
                cx,
            ));
        } else {
            actions.push(self.launcher_save_btn(("recent-quick-card-save", idx), dsn.clone(), t, cx));
        }
        actions.push(self.recent_quick_action_menu(menu_id, dsn, conn.clone(), is_saved, t, cx));

        self.render_launcher_card_item(
            ("recent-quick-card", idx),
            card_group,
            ("recent-quick-card-acts", idx),
            conn,
            c_color,
            with_alpha(if is_saved { c_color } else { t.cyan }, 0.8),
            if is_saved { t.accent } else { t.cyan },
            is_saved,
            group_badge,
            Some(rel_time),
            actions,
            t,
            cx,
        )
    }

    pub(super) fn render_recent_quick_list_row(
        &self,
        idx: usize,
        has_bottom_border: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rel_time = self.data.recent_quick_connections[idx].format_relative_time();
        let (conn, is_saved, dsn) = self.resolve_recent_entry(idx);
        let c_color = parse_hex(&conn.color).unwrap_or(if is_saved { t.accent } else { t.cyan });
        let dot_color = if is_saved { c_color } else { t.cyan };
        let group_badge = is_saved.then(|| conn.normalized_group().map(str::to_string)).flatten();
        let row_group = SharedString::from(format!("recent-row-grp-{idx}"));
        let menu_id = SharedString::from(format!("recent-quick-list-menu-{idx}"));

        let leading = if is_saved {
            self.launcher_pin_btn(("recent-row-pin", idx), conn.id.clone(), conn.pinned, 12.0, None, t, cx)
        } else {
            div().w(px(22.0)).flex_shrink_0().flex().items_center().justify_center()
                .child(hgi("clock", 12.0, t.cyan))
                .into_any_element()
        };
        let mut actions = Vec::new();
        if !is_saved {
            actions.push(self.launcher_save_btn(("recent-quick-row-save", idx), dsn.clone(), t, cx));
        }
        actions.push(self.recent_quick_action_menu(menu_id, dsn, conn.clone(), is_saved, t, cx));

        self.render_launcher_list_row_item(
            ("recent-quick-row", idx),
            row_group,
            ("recent-quick-row-acts", idx),
            conn,
            c_color,
            dot_color,
            has_bottom_border,
            is_saved,
            leading,
            group_badge,
            Some(rel_time),
            actions,
            t,
            cx,
        )
    }

    pub(super) fn connection_action_menu(
        &self,
        menu_id: SharedString,
        conn: &ConnectionConfig,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let app = cx.weak_entity();
        let conn_id = conn.id.clone();
        let is_pinned = conn.pinned;
        let has_ssh_tunnel = conn
            .ssh
            .as_ref()
            .is_some_and(|s| s.enabled && !s.host.trim().is_empty());
        let current_group = conn.normalized_group().map(str::to_string);
        let all_groups = self.data.connection_groups.clone();

        Button::new(menu_id)
            .ghost()
            .compact()
            .w(px(24.0))
            .h(px(24.0))
            .p_0()
            .rounded(px(6.0))
            .child(hgi("more-horizontal", 13.0, t.text_2))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                let app_connect = app.clone();
                let id_connect = conn_id.clone();
                let app_nw = app.clone();
                let id_nw = conn_id.clone();
                let app_ssh = app.clone();
                let id_ssh = conn_id.clone();
                let app_pin = app.clone();
                let id_pin = conn_id.clone();
                let app_dsn = app.clone();
                let id_dsn = conn_id.clone();
                let app_edit = app.clone();
                let id_edit = conn_id.clone();
                let app_dup = app.clone();
                let id_dup = conn_id.clone();
                let app_del = app.clone();
                let id_del = conn_id.clone();
                let app_move = app.clone();
                let id_move = conn_id.clone();
                let current_group_sub = current_group.clone();
                let groups_sub = all_groups.clone();

                let mut built = menu
                    .min_w(px(176.0))
                    .item(PopupMenuItem::new(tr("连接数据库", "Connect")).on_click(move |_, _, cx| {
                        let _ = app_connect.update(cx, |app, cx| {
                            if let Some(cfg) = app.data.connections.iter().find(|c| c.id == id_connect).cloned() {
                                app.connect_with_config(cfg, cx);
                            }
                        });
                    }))
                    .item(PopupMenuItem::new(tr("在新窗口连接", "Connect in New Window")).on_click(move |_, _, cx| {
                        let _ = app_nw.update(cx, |app, cx| {
                            if let Some(cfg) = app.data.connections.iter().find(|c| c.id == id_nw).cloned() {
                                app.open_new_window(Some(cfg), cx);
                            }
                        });
                    }));
                if has_ssh_tunnel {
                    built = built.item(
                        PopupMenuItem::new(tr("打开 SSH 终端", "Open SSH Terminal")).on_click(
                            move |_, window, cx| {
                                let _ = app_ssh.update(cx, |app, cx| {
                                    if let Some(cfg) =
                                        app.data.connections.iter().find(|c| c.id == id_ssh).cloned()
                                    {
                                        app.open_ssh_for_db_connection(&cfg, window, cx);
                                    }
                                });
                            },
                        ),
                    );
                }
                built
                    .item(
                        PopupMenuItem::new(if is_pinned { tr("取消星标置顶", "Unpin") } else { tr("星标置顶", "Pin") })
                            .on_click(move |_, _, cx| {
                                let _ = app_pin.update(cx, |app, cx| app.toggle_connection_pinned(&id_pin, cx));
                            }),
                    )
                    .submenu(tr("移动到分组", "Move to Group"), window, cx, move |sub, _, _| {
                        Self::populate_move_group_submenu(
                            sub,
                            app_move.clone(),
                            MoveGroupTarget::Database(id_move.clone()),
                            current_group_sub.clone(),
                            groups_sub.clone(),
                        )
                    })
                    .separator()
                    .item(PopupMenuItem::new(tr("复制连接 DSN", "Copy Connection DSN")).on_click(move |_, _, cx| {
                        let _ = app_dsn.update(cx, |app, cx| app.copy_connection_dsn(&id_dsn, cx));
                    }))
                    .item(PopupMenuItem::new(tr("编辑连接", "Edit Connection")).on_click(move |_, window, cx| {
                        let _ = app_edit.update(cx, |app, cx| {
                            if let Some(cfg) = app.data.connections.iter().find(|c| c.id == id_edit).cloned() {
                                app.open_edit_connection_modal(cfg, false, window, cx);
                            }
                        });
                    }))
                    .item(PopupMenuItem::new(tr("复制为新连接", "Duplicate Connection")).on_click(move |_, _, cx| {
                        let _ = app_dup.update(cx, |app, cx| app.duplicate_connection(&id_dup, cx));
                    }))
                    .separator()
                    .item(PopupMenuItem::new(tr("删除连接", "Delete Connection")).on_click(move |_, _, cx| {
                        let _ = app_del.update(cx, |app, cx| app.delete_connection(&id_del, cx));
                    }))
            })
            .into_any_element()
    }

    pub(super) fn render_connection_card(
        &self,
        section_idx: usize,
        conn_idx: usize,
        show_group_badge: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let conn = &self.data.connections[conn_idx];
        let c_color = parse_hex(&conn.color).unwrap_or(t.accent);
        let group_badge = show_group_badge
            .then(|| conn.normalized_group().map(str::to_string))
            .flatten();
        let key = section_idx * 10_000 + conn_idx;
        let card_group = SharedString::from(format!("conn-card-grp-{section_idx}-{conn_idx}"));
        let menu_id = SharedString::from(format!("conn-card-menu-{section_idx}-{conn_idx}"));
        let actions = vec![
            self.launcher_pin_btn(
                ("conn-card-pin", key),
                conn.id.clone(),
                conn.pinned,
                12.5,
                (!conn.pinned).then(|| card_group.clone()),
                t,
                cx,
            ),
            self.connection_action_menu(menu_id, conn, t, cx),
        ];
        self.render_launcher_card_item(
            ("conn-card", key),
            card_group,
            ("conn-card-acts", key),
            conn,
            c_color,
            with_alpha(c_color, 0.85),
            t.accent,
            true,
            group_badge,
            None,
            actions,
            t,
            cx,
        )
    }

    pub(super) fn render_connection_list_row(
        &self,
        section_idx: usize,
        conn_idx: usize,
        has_bottom_border: bool,
        show_group_badge: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let conn = &self.data.connections[conn_idx];
        let c_color = parse_hex(&conn.color).unwrap_or(t.accent);
        let edit_id = conn.id.clone();
        let clone_id = conn.id.clone();
        let group_badge = show_group_badge
            .then(|| conn.normalized_group().map(str::to_string))
            .flatten();
        let key = section_idx * 10_000 + conn_idx;
        let row_group = SharedString::from(format!("conn-list-grp-{section_idx}-{conn_idx}"));
        let menu_id = SharedString::from(format!("conn-list-menu-{section_idx}-{conn_idx}"));

        let leading = self.launcher_pin_btn(("conn-row-pin", key), conn.id.clone(), conn.pinned, 12.0, None, t, cx);
        let actions = vec![
            Self::launcher_icon_btn(
                ("conn-row-clone", key),
                "copy",
                12.0,
                t.text_2,
                tr("克隆连接", "Duplicate Connection").to_string(),
                Some(row_group.clone()),
                t,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.duplicate_connection(&clone_id, cx);
            }))
            .into_any_element(),
            Self::launcher_icon_btn(
                ("conn-row-edit", key),
                "edit",
                12.5,
                t.text_2,
                tr("编辑连接", "Edit Connection").to_string(),
                Some(row_group.clone()),
                t,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if let Some(cfg) = this.data.connections.iter().find(|c| c.id == edit_id).cloned() {
                    this.open_edit_connection_modal(cfg, false, window, cx);
                }
            }))
            .into_any_element(),
            self.connection_action_menu(menu_id, conn, t, cx),
        ];

        self.render_launcher_list_row_item(
            ("conn-row", key),
            row_group,
            ("conn-row-acts", key),
            conn,
            c_color,
            c_color,
            has_bottom_border,
            true,
            leading,
            group_badge,
            None,
            actions,
            t,
            cx,
        )
    }

    pub(super) fn ssh_action_menu(
        &self,
        menu_id: SharedString,
        host: &SshResourceConfig,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let app = cx.weak_entity();
        let host_id = host.id.clone();
        let is_pinned = host.pinned;
        let current_group = host.normalized_group().map(str::to_string);
        let all_groups = self.data.connection_groups.clone();

        Button::new(menu_id)
            .ghost()
            .compact()
            .w(px(24.0))
            .h(px(24.0))
            .p_0()
            .rounded(px(6.0))
            .child(hgi("more-horizontal", 13.0, t.text_2))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                let app_conn = app.clone();
                let id_conn = host_id.clone();
                let app_files = app.clone();
                let id_files = host_id.clone();
                let app_pin = app.clone();
                let id_pin = host_id.clone();
                let app_move = app.clone();
                let id_move = host_id.clone();
                let current_group_sub = current_group.clone();
                let groups_sub = all_groups.clone();
                let app_edit = app.clone();
                let id_edit = host_id.clone();
                let app_dup = app.clone();
                let id_dup = host_id.clone();
                let app_del = app.clone();
                let id_del = host_id.clone();

                menu.min_w(px(172.0))
                    .item(
                        PopupMenuItem::new(tr("打开 SSH 终端", "Open SSH Terminal")).on_click(
                            move |_, window, cx| {
                                let _ = app_conn.update(cx, |app, cx| {
                                    if let Some(h) =
                                        app.data.ssh_resources.iter().find(|h| h.id == id_conn).cloned()
                                    {
                                        app.open_ssh_tab(h, window, cx);
                                    }
                                });
                            },
                        ),
                    )
                    .item(
                        PopupMenuItem::new(tr("浏览 SFTP 文件", "Browse Files (SFTP)")).on_click(
                            move |_, window, cx| {
                                let _ = app_files.update(cx, |app, cx| {
                                    if let Some(h) =
                                        app.data.ssh_resources.iter().find(|h| h.id == id_files).cloned()
                                    {
                                        app.open_sftp_files_tab(h, None, window, cx);
                                    }
                                });
                            },
                        ),
                    )
                    .item(
                        PopupMenuItem::new(if is_pinned {
                            tr("取消星标置顶", "Unpin")
                        } else {
                            tr("星标置顶", "Pin")
                        })
                        .on_click(move |_, _, cx| {
                            let _ = app_pin.update(cx, |app, cx| app.toggle_pin_ssh_host(&id_pin, cx));
                        }),
                    )
                    .submenu(tr("移动到分组", "Move to Group"), window, cx, move |sub, _, _| {
                        Self::populate_move_group_submenu(
                            sub,
                            app_move.clone(),
                            MoveGroupTarget::Ssh(id_move.clone()),
                            current_group_sub.clone(),
                            groups_sub.clone(),
                        )
                    })
                    .separator()
                    .item(PopupMenuItem::new(tr("编辑主机", "Edit Host")).on_click(
                        move |_, window, cx| {
                            let _ = app_edit.update(cx, |app, cx| {
                                if let Some(h) =
                                    app.data.ssh_resources.iter().find(|h| h.id == id_edit).cloned()
                                {
                                    app.open_edit_ssh_host_modal(&h, window, cx);
                                }
                            });
                        },
                    ))
                    .item(PopupMenuItem::new(tr("复制主机", "Duplicate Host")).on_click(
                        move |_, _, cx| {
                            let _ = app_dup.update(cx, |app, cx| app.duplicate_ssh_host(&id_dup, cx));
                        },
                    ))
                    .separator()
                    .item(PopupMenuItem::new(tr("删除主机", "Delete Host")).on_click(
                        move |_, _, cx| {
                            let _ = app_del.update(cx, |app, cx| app.delete_ssh_host(&id_del, cx));
                        },
                    ))
            })
            .into_any_element()
    }

    fn ssh_badges(
        host: &SshResourceConfig,
        c_color: Hsla,
        is_live: bool,
        t: &VeloTheme,
    ) -> Vec<AnyElement> {
        let mut badges = Vec::new();
        if is_live {
            badges.push(
                div()
                    .px(px(6.0))
                    .py(px(1.5))
                    .rounded(px(999.0))
                    .bg(with_alpha(t.green, 0.15))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(t.fs_xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.green)
                    .child(div().w(px(5.0)).h(px(5.0)).rounded(px(999.0)).bg(t.green))
                    .child("Live")
                    .into_any_element(),
            );
        }
        badges.push(badge_pill("SSH", t.surface_2, t.text_2, t).into_any_element());
        if !host.label.is_empty() {
            let env_label = display_env_label(&host.label);
            badges.push(
                badge_pill(env_label, with_alpha(c_color, 0.14), c_color, t).into_any_element(),
            );
        }
        if host.has_jump() {
            badges.push(badge_pill("Jump", t.surface_2, t.cyan, t).into_any_element());
        }
        if host.read_only {
            badges.push(badge_pill("RO", t.amber_soft, t.amber, t).into_any_element());
        }
        if !host.mcp_allowed {
            badges.push(
                badge_pill("MCP Off", t.surface_2, t.text_3, t).into_any_element(),
            );
        }
        badges
    }

    pub(super) fn render_ssh_card(
        &self,
        section_idx: usize,
        host_idx: usize,
        show_group_badge: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let host = &self.data.ssh_resources[host_idx];
        let host_open = host.clone();
        let host_files = host.clone();
        let pin_id = host.id.clone();
        let c_color = parse_hex(&host.color).unwrap_or(t.cyan);
        let group_badge = show_group_badge
            .then(|| host.normalized_group().map(str::to_string))
            .flatten();
        let key = section_idx * 10_000 + host_idx;
        let card_group = SharedString::from(format!("ssh-card-grp-{section_idx}-{host_idx}"));
        let menu_id = SharedString::from(format!("ssh-card-menu-{section_idx}-{host_idx}"));
        let addr_display = format!("{}@{}:{}", host.username, host.address, host.port);
        let is_live = self.has_live_ssh_control(&host.id, cx);
        let badges = Self::ssh_badges(host, c_color, is_live, t);
        let pin_tip = if host.pinned {
            tr("取消星标置顶", "Unpin")
        } else {
            tr("星标置顶", "Pin")
        }
        .to_string();

        let actions = vec![
            Self::launcher_icon_btn(
                ("ssh-card-files", key),
                "folder",
                12.5,
                t.amber,
                tr("浏览 SFTP 文件", "Browse SFTP Files").to_string(),
                Some(card_group.clone()),
                t,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_sftp_files_tab(host_files.clone(), None, window, cx);
            }))
            .into_any_element(),
            Self::launcher_icon_btn(
                ("ssh-card-pin", key),
                if host.pinned { "star-filled" } else { "star" },
                12.5,
                if host.pinned { t.amber } else { t.text_3 },
                pin_tip,
                (!host.pinned).then(|| card_group.clone()),
                t,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_pin_ssh_host(&pin_id, cx);
            }))
            .into_any_element(),
            self.ssh_action_menu(menu_id, host, t, cx),
        ];

        div()
            .id(("ssh-card", key))
            .group(card_group)
            .min_w_0()
            .rounded(px(10.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .flex()
            .flex_row()
            .cursor_pointer()
            .hover(move |s| s.border_color(t.cyan).bg(t.surface_1).shadow_sm())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_ssh_tab(host_open.clone(), window, cx);
            }))
            .child(div().w(px(3.5)).flex_shrink_0().bg(with_alpha(c_color, 0.85)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.0))
                    .py(px(11.0))
                    .flex()
                    .flex_col()
                    .gap(px(9.0))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded(px(8.0))
                                    .bg(with_alpha(c_color, 0.12))
                                    .border_1()
                                    .border_color(with_alpha(c_color, 0.25))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(hgi("server", 15.0, c_color)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text_1)
                                            .child(host.display_title().to_owned()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(5.0))
                                            .children(badges),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("ssh-card-acts", key))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .children(actions),
                            ),
                    )
                    .child(
                        div()
                            .pt(px(7.0))
                            .border_t_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(addr_display),
                            )
                            .when_some(group_badge, |row, grp| {
                                row.child(Self::launcher_group_pill(grp, 100.0, t))
                            }),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_ssh_list_row(
        &self,
        section_idx: usize,
        host_idx: usize,
        has_bottom_border: bool,
        show_group_badge: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let host = &self.data.ssh_resources[host_idx];
        let host_open = host.clone();
        let host_files = host.clone();
        let host_edit = host.clone();
        let pin_id = host.id.clone();
        let dup_id = host.id.clone();
        let c_color = parse_hex(&host.color).unwrap_or(t.cyan);
        let group_badge = show_group_badge
            .then(|| host.normalized_group().map(str::to_string))
            .flatten();
        let key = section_idx * 10_000 + host_idx;
        let row_group = SharedString::from(format!("ssh-list-grp-{section_idx}-{host_idx}"));
        let menu_id = SharedString::from(format!("ssh-list-menu-{section_idx}-{host_idx}"));
        let addr_display = format!("{}@{}:{}", host.username, host.address, host.port);
        let is_live = self.has_live_ssh_control(&host.id, cx);
        let badges = Self::ssh_badges(host, c_color, is_live, t);
        let pin_tip = if host.pinned {
            tr("取消星标置顶", "Unpin")
        } else {
            tr("星标置顶", "Pin")
        }
        .to_string();

        div()
            .id(("ssh-row", key))
            .group(row_group.clone())
            .h(px(46.0))
            .px(px(12.0))
            .when(has_bottom_border, |d| d.border_b_1().border_color(t.border))
            .flex()
            .items_center()
            .gap(px(10.0))
            .cursor_pointer()
            .hover(|s| s.bg(t.row_hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_ssh_tab(host_open.clone(), window, cx);
            }))
            .child(
                Self::launcher_icon_btn(
                    ("ssh-row-pin", key),
                    if host.pinned { "star-filled" } else { "star" },
                    12.0,
                    if host.pinned { t.amber } else { t.text_3 },
                    pin_tip,
                    None,
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_pin_ssh_host(&pin_id, cx);
                })),
            )
            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().flex_shrink_0().bg(c_color))
            .child(
                div()
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded(px(7.0))
                    .bg(with_alpha(c_color, 0.12))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hgi("server", 14.0, c_color)),
            )
            .child(
                div()
                    .w(px(220.0))
                    .flex_shrink_0()
                    .min_w_0()
                    .truncate()
                    .text_size(t.fs_md())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_1)
                    .child(host.display_title().to_owned()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .children(badges),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(addr_display),
            )
            .when_some(group_badge, |row, grp| {
                row.child(Self::launcher_group_pill(grp, 120.0, t))
            })
            .child(
                div()
                    .id(("ssh-row-acts", key))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        Self::launcher_icon_btn(
                            ("ssh-row-files", key),
                            "folder",
                            12.0,
                            t.amber,
                            tr("浏览 SFTP 文件", "Browse SFTP Files").to_string(),
                            Some(row_group.clone()),
                            t,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_sftp_files_tab(host_files.clone(), None, window, cx);
                        })),
                    )
                    .child(
                        Self::launcher_icon_btn(
                            ("ssh-row-clone", key),
                            "copy",
                            12.0,
                            t.text_2,
                            tr("复制主机", "Duplicate Host").to_string(),
                            Some(row_group.clone()),
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.duplicate_ssh_host(&dup_id, cx);
                        })),
                    )
                    .child(
                        Self::launcher_icon_btn(
                            ("ssh-row-edit", key),
                            "edit",
                            12.5,
                            t.text_2,
                            tr("编辑主机", "Edit Host").to_string(),
                            Some(row_group),
                            t,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_edit_ssh_host_modal(&host_edit, window, cx);
                        })),
                    )
                    .child(self.ssh_action_menu(menu_id, host, t, cx)),
            )
            .into_any_element()
    }

    pub(super) fn s3_action_menu(
        &self,
        menu_id: SharedString,
        store: &ObjectStorageConfig,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let app = cx.weak_entity();
        let store_id = store.id.clone();
        let is_pinned = store.pinned;
        let current_group = store.normalized_group().map(str::to_string);
        let all_groups = self.data.connection_groups.clone();

        Button::new(menu_id)
            .ghost()
            .compact()
            .w(px(24.0))
            .h(px(24.0))
            .p_0()
            .rounded(px(6.0))
            .child(hgi("more-horizontal", 13.0, t.text_2))
            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, window, cx| {
                let app_open = app.clone();
                let id_open = store_id.clone();
                let app_pin = app.clone();
                let id_pin = store_id.clone();
                let app_move = app.clone();
                let id_move = store_id.clone();
                let current_group_sub = current_group.clone();
                let groups_sub = all_groups.clone();
                let app_edit = app.clone();
                let id_edit = store_id.clone();
                let app_dup = app.clone();
                let id_dup = store_id.clone();
                let app_del = app.clone();
                let id_del = store_id.clone();

                menu.min_w(px(176.0))
                    .item(
                        PopupMenuItem::new(tr("浏览存储桶文件", "Browse Bucket")).on_click(
                            move |_, window, cx| {
                                let _ = app_open.update(cx, |app, cx| {
                                    if let Some(s) = app
                                        .data
                                        .object_storage_resources
                                        .iter()
                                        .find(|s| s.id == id_open)
                                        .cloned()
                                    {
                                        app.open_s3_files_tab(s, window, cx);
                                    }
                                });
                            },
                        ),
                    )
                    .item(
                        PopupMenuItem::new(if is_pinned {
                            tr("取消星标置顶", "Unpin")
                        } else {
                            tr("星标置顶", "Pin")
                        })
                        .on_click(move |_, _, cx| {
                            let _ =
                                app_pin.update(cx, |app, cx| app.toggle_pin_s3_resource(&id_pin, cx));
                        }),
                    )
                    .submenu(tr("移动到分组", "Move to Group"), window, cx, move |sub, _, _| {
                        Self::populate_move_group_submenu(
                            sub,
                            app_move.clone(),
                            MoveGroupTarget::ObjectStorage(id_move.clone()),
                            current_group_sub.clone(),
                            groups_sub.clone(),
                        )
                    })
                    .separator()
                    .item(PopupMenuItem::new(tr("编辑配置", "Edit Storage")).on_click(
                        move |_, window, cx| {
                            let _ = app_edit.update(cx, |app, cx| {
                                if let Some(s) = app
                                    .data
                                    .object_storage_resources
                                    .iter()
                                    .find(|s| s.id == id_edit)
                                    .cloned()
                                {
                                    app.open_edit_s3_modal(&s, window, cx);
                                }
                            });
                        },
                    ))
                    .item(PopupMenuItem::new(tr("复制配置", "Duplicate Storage")).on_click(
                        move |_, _, cx| {
                            let _ = app_dup
                                .update(cx, |app, cx| app.duplicate_s3_resource(&id_dup, cx));
                        },
                    ))
                    .separator()
                    .item(PopupMenuItem::new(tr("删除配置", "Delete Storage")).on_click(
                        move |_, _, cx| {
                            let _ = app_del
                                .update(cx, |app, cx| app.delete_s3_resource(&id_del, cx));
                        },
                    ))
            })
            .into_any_element()
    }

    fn s3_badges(store: &ObjectStorageConfig, c_color: Hsla, t: &VeloTheme) -> Vec<AnyElement> {
        let mut badges = vec![badge_pill(
            store.provider.display_name(),
            t.surface_2,
            t.text_2,
            t,
        )
        .into_any_element()];
        if !store.label.is_empty() {
            let env_label = display_env_label(&store.label);
            badges.push(
                badge_pill(env_label, with_alpha(c_color, 0.14), c_color, t).into_any_element(),
            );
        }
        if store.read_only {
            badges.push(badge_pill("RO", t.amber_soft, t.amber, t).into_any_element());
        }
        if !store.mcp_allowed {
            badges.push(
                badge_pill("MCP Off", t.surface_2, t.text_3, t).into_any_element(),
            );
        }
        badges
    }

    pub(super) fn render_s3_card(
        &self,
        section_idx: usize,
        store_idx: usize,
        show_group_badge: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let store = &self.data.object_storage_resources[store_idx];
        let store_open = store.clone();
        let pin_id = store.id.clone();
        let c_color = parse_hex(&store.color).unwrap_or(t.amber);
        let group_badge = show_group_badge
            .then(|| store.normalized_group().map(str::to_string))
            .flatten();
        let key = section_idx * 10_000 + store_idx;
        let card_group = SharedString::from(format!("s3-card-grp-{section_idx}-{store_idx}"));
        let menu_id = SharedString::from(format!("s3-card-menu-{section_idx}-{store_idx}"));
        let summary = store.endpoint_summary();
        let badges = Self::s3_badges(store, c_color, t);
        let pin_tip = if store.pinned {
            tr("取消星标置顶", "Unpin")
        } else {
            tr("星标置顶", "Pin")
        }
        .to_string();

        let actions = vec![
            Self::launcher_icon_btn(
                ("s3-card-pin", key),
                if store.pinned { "star-filled" } else { "star" },
                12.5,
                if store.pinned { t.amber } else { t.text_3 },
                pin_tip,
                (!store.pinned).then(|| card_group.clone()),
                t,
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.toggle_pin_s3_resource(&pin_id, cx);
            }))
            .into_any_element(),
            self.s3_action_menu(menu_id, store, t, cx),
        ];

        div()
            .id(("s3-card", key))
            .group(card_group)
            .min_w_0()
            .rounded(px(10.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .flex()
            .flex_row()
            .cursor_pointer()
            .hover(move |s| s.border_color(t.amber).bg(t.surface_1).shadow_sm())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_s3_files_tab(store_open.clone(), window, cx);
            }))
            .child(div().w(px(3.5)).flex_shrink_0().bg(with_alpha(c_color, 0.85)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.0))
                    .py(px(11.0))
                    .flex()
                    .flex_col()
                    .gap(px(9.0))
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded(px(8.0))
                                    .bg(with_alpha(c_color, 0.12))
                                    .border_1()
                                    .border_color(with_alpha(c_color, 0.25))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(hgi("bucket", 15.0, c_color)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text_1)
                                            .child(store.display_title().to_owned()),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(5.0))
                                            .children(badges),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("s3-card-acts", key))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(3.0))
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .children(actions),
                            ),
                    )
                    .child(
                        div()
                            .pt(px(7.0))
                            .border_t_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(summary),
                            )
                            .when_some(group_badge, |row, grp| {
                                row.child(Self::launcher_group_pill(grp, 100.0, t))
                            }),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_s3_list_row(
        &self,
        section_idx: usize,
        store_idx: usize,
        has_bottom_border: bool,
        show_group_badge: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let store = &self.data.object_storage_resources[store_idx];
        let store_open = store.clone();
        let store_edit = store.clone();
        let pin_id = store.id.clone();
        let dup_id = store.id.clone();
        let c_color = parse_hex(&store.color).unwrap_or(t.amber);
        let group_badge = show_group_badge
            .then(|| store.normalized_group().map(str::to_string))
            .flatten();
        let key = section_idx * 10_000 + store_idx;
        let row_group = SharedString::from(format!("s3-list-grp-{section_idx}-{store_idx}"));
        let menu_id = SharedString::from(format!("s3-list-menu-{section_idx}-{store_idx}"));
        let summary = store.endpoint_summary();
        let badges = Self::s3_badges(store, c_color, t);
        let pin_tip = if store.pinned {
            tr("取消星标置顶", "Unpin")
        } else {
            tr("星标置顶", "Pin")
        }
        .to_string();

        div()
            .id(("s3-row", key))
            .group(row_group.clone())
            .h(px(46.0))
            .px(px(12.0))
            .when(has_bottom_border, |d| d.border_b_1().border_color(t.border))
            .flex()
            .items_center()
            .gap(px(10.0))
            .cursor_pointer()
            .hover(|s| s.bg(t.row_hover))
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_s3_files_tab(store_open.clone(), window, cx);
            }))
            .child(
                Self::launcher_icon_btn(
                    ("s3-row-pin", key),
                    if store.pinned { "star-filled" } else { "star" },
                    12.0,
                    if store.pinned { t.amber } else { t.text_3 },
                    pin_tip,
                    None,
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_pin_s3_resource(&pin_id, cx);
                })),
            )
            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().flex_shrink_0().bg(c_color))
            .child(
                div()
                    .w(px(28.0))
                    .h(px(28.0))
                    .rounded(px(7.0))
                    .bg(with_alpha(c_color, 0.12))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hgi("bucket", 14.0, c_color)),
            )
            .child(
                div()
                    .w(px(220.0))
                    .flex_shrink_0()
                    .min_w_0()
                    .truncate()
                    .text_size(t.fs_md())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_1)
                    .child(store.display_title().to_owned()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .children(badges),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(summary),
            )
            .when_some(group_badge, |row, grp| {
                row.child(Self::launcher_group_pill(grp, 120.0, t))
            })
            .child(
                div()
                    .id(("s3-row-acts", key))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        Self::launcher_icon_btn(
                            ("s3-row-clone", key),
                            "copy",
                            12.0,
                            t.text_2,
                            tr("复制配置", "Duplicate Storage").to_string(),
                            Some(row_group.clone()),
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.duplicate_s3_resource(&dup_id, cx);
                        })),
                    )
                    .child(
                        Self::launcher_icon_btn(
                            ("s3-row-edit", key),
                            "edit",
                            12.5,
                            t.text_2,
                            tr("编辑配置", "Edit Storage").to_string(),
                            Some(row_group),
                            t,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.open_edit_s3_modal(&store_edit, window, cx);
                        })),
                    )
                    .child(self.s3_action_menu(menu_id, store, t, cx)),
            )
            .into_any_element()
    }
}
