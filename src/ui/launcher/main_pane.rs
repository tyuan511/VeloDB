use super::*;

impl VeloDbApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_launcher_main(
        &self,
        sections: &[LauncherSection],
        recent_quick_indices: &[usize],
        scope_total: usize,
        matched_count: usize,
        distinct_drivers: &[DbDriver],
        grid_cols: u16,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let (heading, heading_icon, heading_icon_color, current_group) =
            match &self.data.launcher_filter {
                LauncherGroupFilter::All => (
                    tr("全部连接", "All Connections").to_string(),
                    "layers",
                    t.accent,
                    None,
                ),
                LauncherGroupFilter::Pinned => (
                    tr("星标置顶", "Pinned").to_string(),
                    "star-filled",
                    t.amber,
                    None,
                ),
                LauncherGroupFilter::RecentQuick => (
                    tr("最近连接", "Recent").to_string(),
                    "clock",
                    t.cyan,
                    None,
                ),
                LauncherGroupFilter::Ungrouped => (
                    tr("未分组", "Ungrouped").to_string(),
                    "inbox",
                    t.text_2,
                    None,
                ),
                LauncherGroupFilter::Group(g) => (g.clone(), "folder", t.accent, Some(g.clone())),
            };

        let is_filtering = !self.data.launcher_search.trim().is_empty()
            || self.data.launcher_driver_filter.is_some();
        let count_text = if is_filtering {
            tf!(
                "筛选出 {matched_count} / {scope_total}",
                "{matched_count} / {scope_total} shown"
            )
        } else if self.data.launcher_filter == LauncherGroupFilter::RecentQuick {
            tf!("{scope_total} 条记录", "{scope_total} entries")
        } else {
            tf!("{scope_total} 个连接", "{scope_total} connections")
        };

        let grid_tip_theme = *t;
        let list_tip_theme = *t;
        let view_mode = self.data.launcher_view;
        let is_recent_view = self.data.launcher_filter == LauncherGroupFilter::RecentQuick;
        let show_empty = sections.is_empty() && recent_quick_indices.is_empty();

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(t.content_bg)
            // Header & Toolbar
            .child(
                div()
                    .px(px(20.0))
                    .pt(px(12.0))
                    .pb(px(12.0))
                    .border_b_1()
                    .border_color(t.hairline())
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    // Row 1: heading + primary actions
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(hgi(heading_icon, 16.0, heading_icon_color))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.fs_xl())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text_1)
                                            .child(heading),
                                    )
                                    .child(
                                        div()
                                            .px(px(7.0))
                                            .py(px(2.0))
                                            .rounded(px(999.0))
                                            .bg(t.surface_2)
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_2)
                                            .child(count_text),
                                    )
                                    .when_some(current_group.clone(), |row, grp| {
                                        let rename_tip_theme = *t;
                                        row.child(
                                            div()
                                                .id("launcher-header-rename-group")
                                                .w(px(24.0))
                                                .h(px(24.0))
                                                .rounded(px(6.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_2))
                                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                .tooltip(move |window, cx| {
                                                    build_sidebar_tooltip(
                                                        tr("重命名当前分组", "Rename Current Group").to_string(),
                                                        rename_tip_theme,
                                                        window,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        this.open_rename_group_modal(
                                                            grp.clone(),
                                                            window,
                                                            cx,
                                                        );
                                                    },
                                                ))
                                                .child(hgi("edit", 12.0, t.text_3)),
                                        )
                                    })
                                    .when(
                                        is_recent_view && !self.data.recent_quick_connections.is_empty(),
                                        |row| {
                                            row.child(
                                                div()
                                                    .id("launcher-clear-recent-quick")
                                                    .px(px(8.0))
                                                    .py(px(3.0))
                                                    .rounded(px(6.0))
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.clear_recent_quick_connections(cx);
                                                    }))
                                                    .child(tr("清空记录", "Clear History")),
                                            )
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("launcher-quick-uri-btn")
                                            .h(px(30.0))
                                            .px(px(12.0))
                                            .rounded_full()
                                            .bg(t.glass_capsule_bg())
                                            .border_1()
                                            .border_color(t.glass_rim())
                                            .text_size(t.fs_sm())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(t.glass_hover_pill())
                                                    .border_color(t.glass_rim_strong())
                                            })
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_quick_uri_modal(window, cx);
                                            }))
                                            .child(hgi("link-up", 13.0, t.text_2))
                                            .child(tr("快速直连", "Quick Connect")),
                                    )
                                    .child(self.import_menu_sized(
                                        "launcher-import-conn-btn",
                                        px(30.0),
                                        t,
                                        cx,
                                    ))
                                    .child(
                                        div()
                                            .id("launcher-new-conn-btn")
                                            .h(px(30.0))
                                            .px(px(13.0))
                                            .rounded_full()
                                            .bg(t.accent)
                                            .text_color(gpui::white())
                                            .text_size(t.fs_sm())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.92))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_new_connection_modal(window, cx);
                                            }))
                                            .child(hgi("plus", 13.0, gpui::white()))
                                            .child(tr("新建连接", "New Connection")),
                                    ),
                            ),
                    )
                    // Row 2: Search input + view switcher
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded_full()
                                    .bg(t.glass_capsule_bg())
                                    .border_1()
                                    .border_color(t.glass_rim())
                                    .flex()
                                    .items_center()
                                    .gap(px(7.0))
                                    .child(hgi("search", 13.0, t.text_3))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                Input::new(&self.launcher_search_input)
                                                    .appearance(false)
                                                    .px_0()
                                                    .py_0()
                                                    .h(px(26.0))
                                                    .text_size(t.fs_md()),
                                            ),
                                    )
                                    .when(!self.data.launcher_search.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .id("launcher-search-clear")
                                                .w(px(18.0))
                                                .h(px(18.0))
                                                .rounded(px(4.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_click(cx.listener(|this, _, window, cx| {
                                                    this.data.launcher_search.clear();
                                                    this.launcher_search_input.update(
                                                        cx,
                                                        |s, cx| s.set_value("", window, cx),
                                                    );
                                                    cx.notify();
                                                }))
                                                .child(hgi("cancel", 11.0, t.text_3)),
                                        )
                                    }),
                            )
                            // Segmented view toggle
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .h(px(30.0))
                                    .p(px(2.5))
                                    .rounded_full()
                                    .bg(t.glass_capsule_bg())
                                    .border_1()
                                    .border_color(t.glass_rim())
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .id("launcher-view-grid")
                                            .w(px(28.0))
                                            .h_full()
                                            .rounded_full()
                                            .border_1()
                                            .border_color(if view_mode == LauncherViewMode::Grid {
                                                t.glass_rim()
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .bg(if view_mode == LauncherViewMode::Grid {
                                                t.glass_active_pill()
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                            .tooltip(move |window, cx| {
                                                build_sidebar_tooltip(
                                                    tr("卡片网格视图", "Grid View").to_string(),
                                                    grid_tip_theme,
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_launcher_view_mode(
                                                    LauncherViewMode::Grid,
                                                    cx,
                                                );
                                            }))
                                            .child(hgi(
                                                "grid",
                                                13.0,
                                                if view_mode == LauncherViewMode::Grid {
                                                    t.text_1
                                                } else {
                                                    t.text_3
                                                },
                                            )),
                                    )
                                    .child(
                                        div()
                                            .id("launcher-view-list")
                                            .w(px(28.0))
                                            .h_full()
                                            .rounded_full()
                                            .border_1()
                                            .border_color(if view_mode == LauncherViewMode::List {
                                                t.glass_rim()
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .bg(if view_mode == LauncherViewMode::List {
                                                t.glass_active_pill()
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                            .tooltip(move |window, cx| {
                                                build_sidebar_tooltip(
                                                    tr("紧凑列表视图", "List View").to_string(),
                                                    list_tip_theme,
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.set_launcher_view_mode(
                                                    LauncherViewMode::List,
                                                    cx,
                                                );
                                            }))
                                            .child(hgi(
                                                "list",
                                                13.0,
                                                if view_mode == LauncherViewMode::List {
                                                    t.text_1
                                                } else {
                                                    t.text_3
                                                },
                                            )),
                                    ),
                            ),
                    )
                    // Row 3 (optional): Driver filter pills when 2+ drivers exist in scope
                    .when(distinct_drivers.len() >= 2, |d| {
                        let active_drv = self.data.launcher_driver_filter;
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .id("launcher-drv-all")
                                        .px(px(10.0))
                                        .py(px(3.0))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(if active_drv.is_none() {
                                            t.glass_rim_strong()
                                        } else {
                                            t.glass_rim()
                                        })
                                        .bg(if active_drv.is_none() {
                                            t.glass_active_pill()
                                        } else {
                                            t.glass_capsule_bg()
                                        })
                                        .text_color(if active_drv.is_none() {
                                            t.text_1
                                        } else {
                                            t.text_2
                                        })
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.glass_hover_pill()).border_color(t.glass_rim_strong()))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.data.launcher_driver_filter = None;
                                            cx.notify();
                                        }))
                                        .child(tr("全部类型", "All Drivers")),
                                )
                                .children(distinct_drivers.iter().copied().enumerate().map(
                                    |(di, drv)| {
                                        let active = active_drv == Some(drv);
                                        div()
                                            .id(("launcher-drv-chip", di))
                                            .px(px(10.0))
                                            .py(px(3.0))
                                            .rounded_full()
                                            .border_1()
                                            .border_color(if active {
                                                t.glass_rim_strong()
                                            } else {
                                                t.glass_rim()
                                            })
                                            .bg(if active {
                                                t.glass_active_pill()
                                            } else {
                                                t.glass_capsule_bg()
                                            })
                                            .text_color(if active { t.text_1 } else { t.text_2 })
                                            .text_size(t.fs_xs())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(t.glass_hover_pill())
                                                    .border_color(t.glass_rim_strong())
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.data.launcher_driver_filter = if active {
                                                    None
                                                } else {
                                                    Some(drv)
                                                };
                                                cx.notify();
                                            }))
                                            .child(drv.display_name())
                                    },
                                )),
                        )
                    }),
            )
            // Scrollable connection canvas (padding on scrollable element so scrollbar hugs edge)
            .child(
                div()
                    .id("launcher-canvas-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px(px(20.0))
                    .py(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(18.0))
                    .when(show_empty, |d| {
                        d.child(self.render_launcher_empty_state(is_filtering, t, cx))
                    })
                    .children(sections.iter().enumerate().map(|(si, section)| {
                        self.render_launcher_section(
                            si,
                            section,
                            is_filtering,
                            grid_cols,
                            t,
                            cx,
                        )
                    }))
                    .when(!recent_quick_indices.is_empty(), |d| {
                        d.child(self.render_recent_quick_section(
                            recent_quick_indices,
                            !is_recent_view,
                            is_filtering,
                            grid_cols,
                            t,
                            cx,
                        ))
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_quick_driver_strip(
        &self,
        id_prefix: &'static str,
        target_group: Option<String>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let quick_drivers = [
            DbDriver::Postgres,
            DbDriver::Mysql,
            DbDriver::Sqlite,
            DbDriver::Redis,
            DbDriver::Clickhouse,
            DbDriver::Mongodb,
        ];

        div()
            .w_full()
            .max_w(px(520.0))
            .mt(px(14.0))
            .pt(px(16.0))
            .border_t_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(t.fs_xs())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.text_3)
                    .child(tr("或选择常用数据库快速新建", "Or pick a popular database to get started")),
            )
            .child(
                div()
                    .w_full()
                    .grid()
                    .grid_cols(3)
                    .gap(px(8.0))
                    .children(quick_drivers.into_iter().enumerate().map(|(i, drv)| {
                        let grp = target_group.clone();
                        div()
                            .id((id_prefix, i))
                            .h(px(42.0))
                            .px(px(10.0))
                            .rounded(px(12.0))
                            .bg(t.glass_card_bg())
                            .border_1()
                            .border_color(t.glass_rim())
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(|s| {
                                s.border_color(t.glass_rim_strong())
                                    .bg(t.glass_card_hover_bg())
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_new_connection_modal_for_driver(
                                    drv,
                                    grp.clone(),
                                    window,
                                    cx,
                                );
                            }))
                            .child(db_driver_icon(drv, t.border))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.fs_sm())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_1)
                                    .child(drv.display_name()),
                            )
                    })),
            )
            .into_any_element()
    }

}
