use super::*;

impl VeloDbApp {
    pub(super) fn modal_cmd_palette(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let filtered = self.build_cmd_palette_items();
        let selected_idx = if filtered.is_empty() {
            0
        } else {
            self.data.cmd_selected_idx.min(filtered.len() - 1)
        };

        div()
            .id("cmd-modal-card")
            .w(px(580.0))
            .bg(t.popover_bg())
            .border_1()
            .border_color(t.glass_rim_strong())
            .rounded(px(20.0))
            .shadow(t.modal_shadow())
            .overflow_hidden()
            .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .child(
                div()
                    .px(px(16.0))
                    .py(px(12.0))
                    .border_b_1()
                    .border_color(t.hairline())
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(hgi("search", 15.0, t.text_3))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.cmd_search_input)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(t.control_h())
                                .text_size(t.fs_md()),
                        ),
                    ),
            )
            .child(
                div()
                    .max_h(px(360.0))
                    .overflow_y_scrollbar()
                    .p(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .when(filtered.is_empty(), |d| {
                        d.child(
                            div()
                                .p(px(22.0))
                                .text_center()
                                .text_size(t.fs_md())
                                .text_color(t.text_3)
                                .child(tr("没有匹配的命令或数据表", "No matching commands or tables")),
                        )
                    })
                    .children(filtered.into_iter().enumerate().map(|(i, (label, tag, act))| {
                        let is_sel = i == selected_idx;
                        div()
                            .id(("cmd-item", i))
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(11.0))
                            .border_1()
                            .border_color(if is_sel {
                                t.glass_rim()
                            } else {
                                gpui::transparent_black()
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .text_size(t.fs_md())
                            .font_weight(if is_sel {
                                gpui::FontWeight::MEDIUM
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .bg(if is_sel {
                                t.glass_active_pill()
                            } else {
                                gpui::transparent_black()
                            })
                            .text_color(if is_sel { t.text_1 } else { t.text_2 })
                            .cursor_pointer()
                            .hover(|s| s.bg(t.glass_hover_pill()).text_color(t.text_1))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.data.active_modal = ActiveModal::None;
                                act(this, window, cx);
                            }))
                            .child(div().flex_1().min_w_0().truncate().child(label))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(7.5))
                                    .py(px(1.5))
                                    .rounded_full()
                                    .bg(t.glass_capsule_bg())
                                    .border_1()
                                    .border_color(t.glass_rim())
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .child(tag),
                            )
                    })),
            )
            .child(
                div()
                    .px(px(16.0))
                    .py(px(8.0))
                    .border_t_1()
                    .border_color(t.hairline())
                    .bg(t.surface_1)
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(tr("↑↓ 选择 · ⏎ 执行 · Esc 关闭", "↑↓ Navigate · ⏎ Run · Esc Close"))
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(1.5))
                            .rounded_full()
                            .bg(t.glass_capsule_bg())
                            .border_1()
                            .border_color(t.glass_rim())
                            .text_color(t.text_2)
                            .child("⌘K"),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn modal_conn_manager(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let active_id = self
            .data
            .active_conn
            .as_ref()
            .map(|c| c.id.as_str())
            .unwrap_or("");
        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .when(self.data.connections.is_empty(), |d| {
                d.child(
                    div()
                        .py(px(24.0))
                        .text_center()
                        .text_size(t.fs_md())
                        .text_color(t.text_3)
                        .child(tr("暂无已保存的连接", "No saved connections")),
                )
            })
            .children(self.data.connections.iter().enumerate().map(|(i, c)| {
                let c_color = parse_hex(&c.color).unwrap_or(t.accent);
                let is_active = c.id == active_id;
                let connect_id = c.id.clone();
                let new_win_id = c.id.clone();
                let dsn_id = c.id.clone();
                let edit_id = c.id.clone();
                let del_id = c.id.clone();
                let clone_id = c.id.clone();
                div()
                    .id(("cm-item", i))
                    .p(px(10.0))
                    .rounded(px(12.0))
                    .border_1()
                    .border_color(if is_active {
                        t.glass_rim_strong()
                    } else {
                        t.glass_rim()
                    })
                    .bg(if is_active {
                        t.glass_active_pill()
                    } else {
                        t.glass_card_bg()
                    })
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .cursor_pointer()
                    .hover(|s| {
                        s.border_color(t.glass_rim_strong())
                            .bg(t.glass_card_hover_bg())
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(cfg) = this.data.connections.iter().find(|c| c.id == connect_id).cloned() {
                            this.connect_with_config(cfg, cx);
                        }
                    }))
                    .child(db_driver_icon(c.driver, c_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .when(c.pinned, |d| d.child(hgi("star-filled", 11.0, t.amber)))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(c.name.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(format!(
                                        "{} · {}",
                                        c.driver.display_name(),
                                        c.display_host()
                                    )),
                            ),
                    )
                    .when_some(c.normalized_group(), |row, grp| {
                        row.child(
                            div()
                                .px(px(6.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(t.surface_2)
                                .text_color(t.text_2)
                                .text_size(t.fs_xs())
                                .flex()
                                .items_center()
                                .gap(px(4.0))
                                .child(hgi("folder", 10.0, t.text_3))
                                .child(grp.to_owned()),
                        )
                    })
                    .when_some(c.display_label(), |row, label| {
                        row.child(badge_pill(
                            display_env_label(label).to_owned(),
                            with_alpha(c_color, 0.14),
                            c_color,
                            t,
                        ))
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .child(
                                icon_tooltip_btn(
                                    ("cm-new-win", i),
                                    26.0,
                                    "new-window",
                                    13.0,
                                    t.text_2,
                                    t.surface_2,
                                    tr("在新窗口中连接", "Connect in New Window"),
                                    t,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    if let Some(cfg) = this
                                        .data
                                        .connections
                                        .iter()
                                        .find(|c| c.id == new_win_id)
                                        .cloned()
                                    {
                                        this.data.active_modal = ActiveModal::None;
                                        this.open_new_window(Some(cfg), cx);
                                        cx.notify();
                                    }
                                })),
                            )
                            .child(
                                icon_tooltip_btn(
                                    ("cm-copy-dsn", i),
                                    26.0,
                                    "copy",
                                    13.0,
                                    t.text_2,
                                    t.surface_2,
                                    tr("复制连接 DSN", "Copy Connection DSN"),
                                    t,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.copy_connection_dsn(&dsn_id, cx);
                                })),
                            )
                            .child(
                                icon_tooltip_btn(
                                    ("cm-clone-conn", i),
                                    26.0,
                                    "plus",
                                    13.0,
                                    t.text_2,
                                    t.surface_2,
                                    tr("克隆连接", "Duplicate Connection"),
                                    t,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.duplicate_connection(&clone_id, cx);
                                })),
                            )
                            .child(
                                icon_tooltip_btn(
                                    ("cm-edit-conn", i),
                                    26.0,
                                    "edit",
                                    13.0,
                                    t.text_2,
                                    t.surface_2,
                                    tr("编辑连接", "Edit Connection"),
                                    t,
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    if let Some(cfg) = this.data.connections.iter().find(|c| c.id == edit_id).cloned() {
                                        this.open_edit_connection_modal(cfg, true, window, cx);
                                    }
                                })),
                            )
                            .child(
                                icon_tooltip_btn(
                                    ("cm-del-conn", i),
                                    26.0,
                                    "trash",
                                    13.0,
                                    t.text_3,
                                    t.red_soft,
                                    tr("删除连接", "Delete Connection"),
                                    t,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.delete_connection(&del_id, cx);
                                })),
                            ),
                    )
            }))
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(
                danger_soft_btn("cm-disconnect-btn", tr("断开连接", "Disconnect"), t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.disconnect(cx);
                    }),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(self.import_menu("cm-import-btn", t, cx))
                    .child(
                        dialog_button("cm-new-btn", tr("新建连接", "New Connection"), true, t)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_connection_modal(window, cx);
                            })),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "conn-manager-modal",
            560.0,
            tr("数据库连接管理", "Manage Connections").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub(super) fn modal_quick_uri(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let recent_rows: Vec<AnyElement> = self
            .data
            .recent_quick_connections
            .iter()
            .take(5)
            .enumerate()
            .map(|(i, entry)| {
                let key = entry.key();
                let (conn, is_saved) = match self
                    .data
                    .connections
                    .iter()
                    .find(|c| c.id == entry.config.id || c.to_dsn() == key)
                {
                    Some(saved) => (saved, true),
                    None => (&entry.config, false),
                };
                let cfg_connect = conn.clone();
                let dsn_save = key.clone();
                let dsn_remove = key;
                let c_color = parse_hex(&conn.color).unwrap_or(t.cyan);
                let rel_time = entry.format_relative_time();

                div()
                    .id(("quick-uri-recent-row", i))
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent).bg(t.surface_2))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.connect_with_config(cfg_connect.clone(), cx);
                    }))
                    .child(db_driver_icon(conn.driver, c_color))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(1.5))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.fs_sm())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text_1)
                                            .child(conn.name.clone()),
                                    )
                                    .child(muted_badge(conn.driver.display_name(), t)),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(format!("{} · {rel_time}", conn.display_host())),
                            ),
                    )
                    .when(is_saved, |d| d.child(muted_badge(tr("已保存", "Saved"), t)))
                    .when(!is_saved, |d| {
                        d.child(
                            div()
                                .id(("quick-uri-recent-save", i))
                                .h(px(24.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .bg(t.accent_soft)
                                .text_color(t.accent)
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .gap(px(3.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_save_recent_quick_modal(&dsn_save, window, cx);
                                }))
                                .child(hgi("bookmark", 11.0, t.accent))
                                .child(tr("保存", "Save")),
                        )
                    })
                    .child(
                        div()
                            .id(("quick-uri-recent-del", i))
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(5.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.red_soft))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.remove_recent_quick_connection(&dsn_remove, cx);
                            }))
                            .child(hgi("cancel", 11.0, t.text_3)),
                    )
                    .into_any_element()
            })
            .collect();

        let has_recent = !recent_rows.is_empty();

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.text_2)
                    .child(tr(
                        "粘贴数据库连接 URI 即可直接建立会话，连接成功后会记录在「最近连接」中，随时可保存。",
                        "Paste a database connection URI to connect directly. Successful sessions are recorded in Recent so you can reconnect or save anytime.",
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(10.0))
                    .py(px(4.0))
                    .rounded(px(8.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border_strong)
                    .child(hgi("link-up", 14.0, t.text_3))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Input::new(&self.quick_uri_input)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md()),
                            ),
                    ),
            )
            .child(
                div()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(tr(
                        "支持 postgresql://、mysql://、sqlite:///path/to.db、redis://、mongodb://、clickhouse:// 等协议",
                        "Supports postgresql://, mysql://, sqlite:///path/to.db, redis://, mongodb://, clickhouse://, and more",
                    )),
            )
            .when(has_recent, |d| {
                d.child(
                    div()
                        .mt(px(4.0))
                        .pt(px(12.0))
                        .border_t_1()
                        .border_color(t.border)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_3)
                                        .child(hgi("clock", 11.0, t.cyan))
                                        .child(tr(
                                            "最近连接（点击重连，未保存可点击保存）",
                                            "Recent (click to reconnect, or save unsaved ones)",
                                        )),
                                )
                                .child(
                                    div()
                                        .id("quick-uri-recent-clear")
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(t.red))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.clear_recent_quick_connections(cx);
                                        }))
                                        .child(tr("清空", "Clear")),
                                ),
                        )
                        .children(recent_rows),
                )
            })
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                dialog_button("quick-uri-cancel", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.dismiss_active_modal(cx);
                    },
                )),
            )
            .child(
                dialog_button("quick-uri-submit", tr("立即连接", "Connect"), true, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.connect_quick_uri(cx);
                    },
                )),
            )
            .into_any_element();

        self.modal_shell(
            "quick-uri-modal",
            520.0,
            tr("URI 快速直连", "Quick URI Connect").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub(super) fn modal_manage_group(
        &self,
        renaming: Option<&str>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let title = if let Some(old) = renaming {
            tf!("重命名分组 · {old}", "Rename Group · {old}")
        } else {
            tr("新建连接分组", "New Connection Group").to_string()
        };
        let confirm_label = if renaming.is_some() {
            tr("保存名称", "Save Name")
        } else {
            tr("创建分组", "Create Group")
        };

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(labeled_input(
                tr("分组名称", "Group Name"),
                &self.group_name_input,
                t,
            ))
            .child(
                div()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(if renaming.is_some() {
                        tr(
                            "该分组内的所有连接都会自动更新为新分组名称。",
                            "All connections in this group will be updated to the new name.",
                        )
                    } else {
                        tr(
                            "可在首页左侧栏切换分组，或在连接卡片菜单中随时移动所属分组。",
                            "Switch groups from the home sidebar, or move connections from their card menu anytime.",
                        )
                    }),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                dialog_button("group-modal-cancel", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.dismiss_active_modal(cx);
                    },
                )),
            )
            .child(
                dialog_button("group-modal-submit", confirm_label, true, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.submit_group_modal(cx);
                    },
                )),
            )
            .into_any_element();

        self.modal_shell("manage-group-modal", 440.0, title, body, Some(footer), t, cx)
    }

    pub(super) fn database_picker(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ni) = self.nc_inputs.as_ref() else {
            return div().into_any_element();
        };
        let search = ni.driver_search.read(cx).value();
        let (recent, catalog) = self.recent_drivers.matching_choices(&search);
        let mut list = div()
            .id("driver-results")
            .max_h(px(416.0))
            .overflow_y_scrollbar()
            .px(px(16.0))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0));
        if catalog.is_empty() {
            list = list.child(div().py(px(16.0)).text_color(t.text_2).child(tr("没有匹配的数据库", "No matching databases")));
        }
        let categories = crate::adapter::CATEGORIES.iter().map(|&category| {
            let drivers = catalog.iter().copied().filter(|d| d.profile().category == category).collect();
            (Some(category), drivers)
        });
        for (category, drivers) in std::iter::once((None, recent)).chain(categories) {
            if drivers.is_empty() { continue; }
            let recent = category.is_none();
            list = list.child(div().id(category.unwrap_or("recent-drivers")).flex().flex_col().flex_shrink_0().gap(px(5.0))
                .when_some(category, |group, title| group.child(
                    div().text_size(t.fs_sm()).font_weight(gpui::FontWeight::SEMIBOLD).text_color(t.text_2).child(category_display_name(title))
                ))
                .child(div().grid().grid_cols(2).gap(px(6.0)).children(drivers.into_iter().map(|drv| {
                        let name = drv.display_name();
                        div()
                            .id(name)
                            .role(gpui::Role::Button)
                            .aria_label(name)
                            .when(recent, |d| d.aria_description(tr("最近选择", "Recent")))
                            .tab_stop(true)
                            .focusable()
                            .min_w_0()
                            .h(px(44.0))
                            .px(px(12.0))
                            .rounded(px(9.0))
                            .border_1()
                            .border_color(t.border)
                            .bg(t.surface_1)
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.accent).bg(t.accent_soft))
                            .focus_visible(|s| s.border_color(t.accent))
                            .active(|s| s.bg(t.surface_2))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.recent_drivers.record(drv);
                                if this.data.new_conn.driver != drv || this.data.new_conn.editing_id.is_none() {
                                    if let Some(ni) = this.nc_inputs.as_ref() {
                                        ni.uri.update(cx, |s, cx| s.set_value("", window, cx));
                                    }
                                    let nc = &mut this.data.new_conn;
                                    nc.driver = drv;
                                    nc.port = drv.default_port().to_string();
                                    nc.database = drv.default_db().into();
                                    nc.username = drv.default_user().into();
                                    nc.password.clear();
                                    nc.sqlite_path.clear();
                                    nc.ssh_enabled = false;
                                    if nc.editing_id.is_none() { nc.name = format!("local_{}", name.to_lowercase().replace(' ', "_")); }
                                    this.sync_new_conn_inputs(window, cx);
                                }
                                this.data.active_modal = ActiveModal::NewConnection { step: 2 };
                                cx.notify();
                            }))
                            .child(db_driver_icon(drv, t.border))
                            .child(
                                div()
                                    .min_w_0().truncate()
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_1)
                                    .child(name),
                            )
                            .when(recent, |d| d.child(
                                div()
                                    .flex_shrink_0()
                                    .rounded(px(4.0))
                                    .px(px(5.0))
                                    .py(px(2.0))
                                    .bg(t.accent_soft)
                                    .text_color(t.accent)
                                    .text_size(t.fs_xs())
                                    .child(tr("最近选择", "Recent")),
                            ))

                }))));
        }
        let body = div()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(16.0))
                    .pt(px(16.0))
                    .pb(px(10.0))
                    .child(Input::new(&ni.driver_search)),
            )
            .child(list)
            .into_any_element();

        self.modal_shell("new-conn-step1", 560.0, tr("选择数据库类型", "Select Database Type").into(), body, None, t, cx)
    }

}
