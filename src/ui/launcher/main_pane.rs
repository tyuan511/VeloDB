use super::*;
use gpui_component::Sizable as _;

impl VeloDbApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_launcher_main(
        &self,
        sections: &[LauncherSection],
        ssh_indices: &[usize],
        s3_indices: &[usize],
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
                    tr("全部资源", "All Resources").to_string(),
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

        let res_filter = self.data.launcher_resource_filter;
        let show_db_filters =
            matches!(res_filter, LauncherResourceFilter::All | LauncherResourceFilter::Database);
        let is_filtering = !self.data.launcher_search.trim().is_empty()
            || (show_db_filters && self.data.launcher_driver_filter.is_some());
        let count_text = if is_filtering {
            tf!(
                "筛选出 {matched_count} / {scope_total}",
                "{matched_count} / {scope_total} shown"
            )
        } else if self.data.launcher_filter == LauncherGroupFilter::RecentQuick {
            tf!("{scope_total} 条记录", "{scope_total} entries")
        } else {
            tf!("{scope_total} 项资源", "{scope_total} resources")
        };

        let grid_tip_theme = *t;
        let list_tip_theme = *t;
        let view_mode = self.data.launcher_view;
        let is_recent_view = self.data.launcher_filter == LauncherGroupFilter::RecentQuick;
        let show_s3_empty =
            res_filter == LauncherResourceFilter::ObjectStorage && s3_indices.is_empty();
        let show_empty = !show_s3_empty
            && sections.is_empty()
            && ssh_indices.is_empty()
            && s3_indices.is_empty()
            && recent_quick_indices.is_empty();
        let all_res_count = self.data.connections.len()
            + self.data.ssh_resources.len()
            + self.data.object_storage_resources.len();
        let db_res_count = self.data.connections.len();
        let ssh_res_count = self.data.ssh_resources.len();
        let s3_res_count = self.data.object_storage_resources.len();

        div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(t.window_bg)
            // Header & Toolbar
            .child(
                div()
                    .px(px(20.0))
                    .pt(px(14.0))
                    .pb(px(12.0))
                    .border_b_1()
                    .border_color(t.border)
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
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("launcher-new-local-term-btn")
                                            .h(px(30.0))
                                            .px(px(10.0))
                                            .rounded(px(7.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_2))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_local_terminal_tab(None, window, cx);
                                            }))
                                            .child(hgi("terminal", 13.0, t.text_2))
                                            .child(tr("本地终端", "Terminal")),
                                    )
                                    .child(
                                        div()
                                            .id("launcher-quick-uri-btn")
                                            .h(px(30.0))
                                            .px(px(10.0))
                                            .rounded(px(7.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_2))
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
                                            .id("launcher-open-files-btn")
                                            .h(px(30.0))
                                            .px(px(10.0))
                                            .rounded(px(7.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border)
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_2))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_local_files_tab(None, window, cx);
                                            }))
                                            .child(hgi("folder", 13.0, t.amber))
                                            .child(tr("文件", "Files")),
                                    )
                                    .child(match res_filter {
                                        LauncherResourceFilter::Database => div()
                                            .id("launcher-new-conn-btn")
                                            .h(px(30.0))
                                            .px(px(12.0))
                                            .rounded(px(7.0))
                                            .bg(t.accent)
                                            .text_color(gpui::white())
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.92))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_new_connection_modal(window, cx);
                                            }))
                                            .child(hgi("database", 13.0, gpui::white()))
                                            .child(tr("新建数据库", "New Database"))
                                            .into_any_element(),
                                        LauncherResourceFilter::Ssh => div()
                                            .id("launcher-new-ssh-btn")
                                            .h(px(30.0))
                                            .px(px(12.0))
                                            .rounded(px(7.0))
                                            .bg(t.accent)
                                            .text_color(gpui::white())
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.92))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_new_ssh_host_modal(window, cx);
                                            }))
                                            .child(hgi("server", 13.0, gpui::white()))
                                            .child(tr("新建 SSH", "New SSH"))
                                            .into_any_element(),
                                        LauncherResourceFilter::ObjectStorage => div()
                                            .id("launcher-new-s3-btn")
                                            .h(px(30.0))
                                            .px(px(12.0))
                                            .rounded(px(7.0))
                                            .bg(t.accent)
                                            .text_color(gpui::white())
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.92))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_new_s3_modal(window, cx);
                                            }))
                                            .child(hgi("bucket", 13.0, gpui::white()))
                                            .child(tr("新建 S3", "New S3"))
                                            .into_any_element(),
                                        LauncherResourceFilter::All => {
                                            let app = cx.entity().clone();
                                            let item_fs = t.fs_md();
                                            let item_text = t.text_1;
                                            let db_col = t.accent;
                                            let ssh_col = t.cyan;
                                            let s3_col = t.amber;
                                            Button::new("launcher-new-resource-menu")
                                                .accessibility_id("launcher-new-resource-menu")
                                                .accessibility_label(tr("新建资源", "New Resource"))
                                                .small()
                                                .primary()
                                                .h(px(30.0))
                                                .px(px(12.0))
                                                .rounded(px(7.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(5.0))
                                                        .text_size(t.fs_md())
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(gpui::white())
                                                        .child(hgi("plus", 13.0, gpui::white()))
                                                        .child(tr("新建资源", "New Resource"))
                                                        .child(hgi("arrow-down", 11.0, gpui::white())),
                                                )
                                                .dropdown_menu_with_anchor(
                                                    Anchor::TopRight,
                                                    move |menu, _, _| {
                                                        let app_db = app.clone();
                                                        let app_ssh = app.clone();
                                                        let app_s3 = app.clone();
                                                        menu.min_w(px(176.0))
                                                            .item(
                                                                PopupMenuItem::element(move |_, _| {
                                                                    div()
                                                                        .id("launcher-menu-new-db")
                                                                        .role(gpui::Role::Label)
                                                                        .aria_label(tr("新建数据库", "New Database"))
                                                                        .h(px(28.0))
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap(px(8.0))
                                                                        .text_size(item_fs)
                                                                        .text_color(item_text)
                                                                        .child(hgi("database", 13.0, db_col))
                                                                        .child(tr("新建数据库", "New Database"))
                                                                })
                                                                .on_click(move |_, window, cx| {
                                                                    let _ = app_db.update(cx, |app, cx| {
                                                                        app.open_new_connection_modal(window, cx);
                                                                    });
                                                                }),
                                                            )
                                                            .item(
                                                                PopupMenuItem::element(move |_, _| {
                                                                    div()
                                                                        .id("launcher-menu-new-ssh")
                                                                        .role(gpui::Role::Label)
                                                                        .aria_label(tr("新建 SSH 主机", "New SSH Host"))
                                                                        .h(px(28.0))
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap(px(8.0))
                                                                        .text_size(item_fs)
                                                                        .text_color(item_text)
                                                                        .child(hgi("server", 13.0, ssh_col))
                                                                        .child(tr("新建 SSH 主机", "New SSH Host"))
                                                                })
                                                                .on_click(move |_, window, cx| {
                                                                    let _ = app_ssh.update(cx, |app, cx| {
                                                                        app.open_new_ssh_host_modal(window, cx);
                                                                    });
                                                                }),
                                                            )
                                                            .item(
                                                                PopupMenuItem::element(move |_, _| {
                                                                    div()
                                                                        .id("launcher-menu-new-s3")
                                                                        .role(gpui::Role::Label)
                                                                        .aria_label(tr("新建 S3 存储", "New Object Storage"))
                                                                        .h(px(28.0))
                                                                        .flex()
                                                                        .items_center()
                                                                        .gap(px(8.0))
                                                                        .text_size(item_fs)
                                                                        .text_color(item_text)
                                                                        .child(hgi("bucket", 13.0, s3_col))
                                                                        .child(tr("新建 S3 存储", "New Object Storage"))
                                                                })
                                                                .on_click(move |_, window, cx| {
                                                                    let _ = app_s3.update(cx, |app, cx| {
                                                                        app.open_new_s3_modal(window, cx);
                                                                    });
                                                                }),
                                                            )
                                                    },
                                                )
                                                .into_any_element()
                                        }
                                    }),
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
                                    .px(px(10.0))
                                    .rounded(px(7.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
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
                                    .p(px(2.0))
                                    .rounded(px(7.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .id("launcher-view-grid")
                                            .w(px(28.0))
                                            .h_full()
                                            .rounded(px(5.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .bg(if view_mode == LauncherViewMode::Grid {
                                                t.panel_bg
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .when(view_mode == LauncherViewMode::Grid, |d| {
                                                d.shadow_sm()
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
                                                    t.accent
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
                                            .rounded(px(5.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .bg(if view_mode == LauncherViewMode::List {
                                                t.panel_bg
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .when(view_mode == LauncherViewMode::List, |d| {
                                                d.shadow_sm()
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
                                                    t.accent
                                                } else {
                                                    t.text_3
                                                },
                                            )),
                                    ),
                            ),
                    )
                    // Row 2b: Resource type segmented bar (All | Database | SSH | Object Storage)
                    .child(
                        div().flex().items_center().child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(2.0))
                                .p(px(3.0))
                                .rounded(px(9.0))
                                .bg(t.surface_1)
                                .border_1()
                                .border_color(t.border)
                                .children(
                                    [
                                        (
                                            "res-all",
                                            "layers",
                                            tr("全部资源", "All"),
                                            all_res_count.to_string(),
                                            LauncherResourceFilter::All,
                                            t.accent,
                                        ),
                                        (
                                            "res-db",
                                            "database",
                                            tr("数据库", "Databases"),
                                            db_res_count.to_string(),
                                            LauncherResourceFilter::Database,
                                            t.accent,
                                        ),
                                        (
                                            "res-ssh",
                                            "server",
                                            tr("SSH 主机", "SSH Hosts"),
                                            ssh_res_count.to_string(),
                                            LauncherResourceFilter::Ssh,
                                            t.cyan,
                                        ),
                                        (
                                            "res-s3",
                                            "bucket",
                                            tr("对象存储 (S3)", "Object Storage (S3)"),
                                            s3_res_count.to_string(),
                                            LauncherResourceFilter::ObjectStorage,
                                            t.amber,
                                        ),
                                    ]
                                    .into_iter()
                                    .map(|(id, icon, label, badge_text, target, seg_accent)| {
                                        let active = res_filter == target;
                                        div()
                                            .id(id)
                                            .px(px(9.0))
                                            .py(px(4.0))
                                            .rounded(px(6.5))
                                            .border_1()
                                            .border_color(if active {
                                                t.border_strong
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .when(active, |d| d.bg(t.panel_bg).shadow_sm())
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .text_size(t.fs_xs())
                                            .font_weight(if active {
                                                gpui::FontWeight::SEMIBOLD
                                            } else {
                                                gpui::FontWeight::MEDIUM
                                            })
                                            .text_color(if active { t.text_1 } else { t.text_2 })
                                            .cursor_pointer()
                                            .when(!active, |d| {
                                                d.hover(|s| s.bg(t.row_hover).text_color(t.text_1))
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.data.launcher_resource_filter = target;
                                                if !matches!(
                                                    target,
                                                    LauncherResourceFilter::All
                                                        | LauncherResourceFilter::Database
                                                ) {
                                                    this.data.launcher_driver_filter = None;
                                                }
                                                cx.notify();
                                            }))
                                            .child(hgi(
                                                icon,
                                                12.0,
                                                if active { seg_accent } else { t.text_3 },
                                            ))
                                            .child(label)
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(0.5))
                                                    .rounded(px(999.0))
                                                    .bg(if active {
                                                        with_alpha(seg_accent, 0.16)
                                                    } else {
                                                        t.surface_2
                                                    })
                                                    .text_color(if active {
                                                        seg_accent
                                                    } else {
                                                        t.text_3
                                                    })
                                                    .child(badge_text),
                                            )
                                    }),
                                ),
                        ),
                    )
                    // Row 3 (optional): Driver filter pills when 2+ drivers exist in scope
                    .when(show_db_filters && distinct_drivers.len() >= 2, |d| {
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
                                        .px(px(8.0))
                                        .py(px(2.5))
                                        .rounded(px(6.0))
                                        .border_1()
                                        .border_color(if active_drv.is_none() {
                                            t.accent
                                        } else {
                                            t.border
                                        })
                                        .bg(if active_drv.is_none() {
                                            t.accent_soft
                                        } else {
                                            t.surface_1
                                        })
                                        .text_color(if active_drv.is_none() {
                                            t.accent
                                        } else {
                                            t.text_2
                                        })
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .cursor_pointer()
                                        .hover(|s| s.border_color(t.accent))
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
                                            .px(px(8.0))
                                            .py(px(2.5))
                                            .rounded(px(6.0))
                                            .border_1()
                                            .border_color(if active { t.accent } else { t.border })
                                            .bg(if active { t.accent_soft } else { t.surface_1 })
                                            .text_color(if active { t.accent } else { t.text_2 })
                                            .text_size(t.fs_xs())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(t.accent))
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
                    .when(show_s3_empty, |d| {
                        d.child(self.render_s3_empty_state(is_filtering, t, cx))
                    })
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
                    .when(!ssh_indices.is_empty(), |d| {
                        d.child(self.render_ssh_section(
                            ssh_indices,
                            is_filtering,
                            grid_cols,
                            t,
                            cx,
                        ))
                    })
                    .when(!s3_indices.is_empty(), |d| {
                        d.child(self.render_s3_section(
                            s3_indices,
                            is_filtering,
                            grid_cols,
                            t,
                            cx,
                        ))
                    })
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
                            .h(px(40.0))
                            .px(px(10.0))
                            .rounded(px(8.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.accent).bg(t.accent_soft))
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
