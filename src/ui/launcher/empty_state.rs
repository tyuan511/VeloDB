use super::*;

impl VeloDbApp {
    pub(super) fn render_launcher_empty_state(
        &self,
        is_filtering: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if is_filtering {
            return div()
                .flex_1()
                .min_h(px(320.0))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(46.0))
                        .h(px(46.0))
                        .rounded(px(12.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(hgi("search", 20.0, t.text_3)),
                )
                .child(
                    div()
                        .text_size(t.fs_lg())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.text_1)
                        .child(tr("没有找到匹配的数据库连接", "No Matching Connections")),
                )
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(tr(
                            "尝试调整搜索关键字或切换其他数据库类型筛选条件。",
                            "Try adjusting your search keywords or driver filter.",
                        )),
                )
                .child(
                    div()
                        .id("launcher-clear-filter-btn")
                        .mt(px(4.0))
                        .px(px(12.0))
                        .py(px(6.0))
                        .rounded(px(7.0))
                        .bg(t.panel_bg)
                        .border_1()
                        .border_color(t.border_strong)
                        .text_size(t.fs_sm())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.text_1)
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_2))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.clear_launcher_filters(window, cx);
                        }))
                        .child(tr("清除筛选条件", "Clear Filters")),
                )
                .into_any_element();
        }

        let no_saved_conns = self.data.connections.is_empty();

        if self.data.launcher_resource_filter == LauncherResourceFilter::Ssh {
            return div()
                .flex_1()
                .min_h(px(320.0))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(48.0))
                        .h(px(48.0))
                        .rounded(px(13.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(hgi("server", 22.0, t.cyan)),
                )
                .child(
                    div()
                        .text_size(t.fs_lg())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_1)
                        .child(tr("还没有 SSH 主机", "No SSH Hosts Yet")),
                )
                .child(
                    div()
                        .max_w(px(420.0))
                        .text_center()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(tr(
                            "新增 SSH 主机（支持跳板机 / Relay 与 SFTP 文件管理），或从 ~/.ssh/config 与 Portus 一键导入。",
                            "Add an SSH host with optional Jump/Relay & SFTP file browser, or import from ~/.ssh/config or Portus.",
                        )),
                )
                .child(
                    div()
                        .mt(px(4.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("launcher-empty-new-ssh-btn")
                                .h(px(32.0))
                                .px(px(14.0))
                                .rounded(px(8.0))
                                .bg(t.accent)
                                .text_color(gpui::white())
                                .text_size(t.fs_md())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.92))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_new_ssh_host_modal(window, cx);
                                }))
                                .child(hgi("plus", 13.0, gpui::white()))
                                .child(tr("新建 SSH 主机", "New SSH Host")),
                        )
                        .child(
                            div()
                                .id("launcher-empty-import-ssh-btn")
                                .h(px(32.0))
                                .px(px(14.0))
                                .rounded(px(8.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border_strong)
                                .text_color(t.text_1)
                                .text_size(t.fs_md())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_2))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.import_ssh_config_action(cx);
                                }))
                                .child(hgi("server", 13.0, t.text_2))
                                .child(tr("导入 ~/.ssh/config", "Import ~/.ssh/config")),
                        ),
                )
                .into_any_element();
        }

        match &self.data.launcher_filter {
            LauncherGroupFilter::All => div()
                .flex_1()
                .min_h(px(360.0))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(52.0))
                        .h(px(52.0))
                        .rounded(px(14.0))
                        .bg(t.accent_soft)
                        .border_1()
                        .border_color(with_alpha(t.accent, 0.22))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(hgi("database", 24.0, t.accent)),
                )
                .child(
                    div()
                        .text_size(t.fs_xl())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_1)
                        .child(tr("还没有保存的数据库连接", "No Saved Connections Yet")),
                )
                .child(
                    div()
                        .max_w(px(420.0))
                        .text_center()
                        .text_size(t.fs_md())
                        .text_color(t.text_2)
                        .child(tr(
                            "新建一个数据库连接、从其他客户端一键导入，或直接粘贴 URI 快速建立会话。",
                            "Create a new connection, import from another client, or paste a URI to start a session.",
                        )),
                )
                .child(
                    div()
                        .mt(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("launcher-empty-all-new-conn")
                                .h(px(32.0))
                                .px(px(14.0))
                                .rounded(px(8.0))
                                .bg(t.accent)
                                .text_color(gpui::white())
                                .text_size(t.fs_md())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.92))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_new_connection_modal(window, cx);
                                }))
                                .child(hgi("plus", 13.0, gpui::white()))
                                .child(tr("新建数据库连接", "New Connection")),
                        )
                        .child(
                            div()
                                .id("launcher-empty-all-quick-uri")
                                .h(px(32.0))
                                .px(px(12.0))
                                .rounded(px(8.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border_strong)
                                .text_color(t.text_1)
                                .text_size(t.fs_md())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_2))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_quick_uri_modal(window, cx);
                                }))
                                .child(hgi("link-up", 13.0, t.text_2))
                                .child(tr("URI 快速直连", "Quick URI Connect")),
                        )
                        .child(self.import_menu_sized(
                            "launcher-empty-all-import",
                            px(32.0),
                            t,
                            cx,
                        )),
                )
                .child(self.render_quick_driver_strip("empty-all-drv", None, t, cx))
                .into_any_element(),
            LauncherGroupFilter::Pinned => div()
                .flex_1()
                .min_h(px(320.0))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(46.0))
                        .h(px(46.0))
                        .rounded(px(12.0))
                        .bg(t.amber_soft)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(hgi("star", 20.0, t.amber)),
                )
                .child(
                    div()
                        .text_size(t.fs_lg())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.text_1)
                        .child(tr("还没有星标置顶的连接", "No Pinned Connections Yet")),
                )
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(tr(
                            "点击任意连接上的星标图标，即可将常用数据库固定到这里。",
                            "Click the star icon on any connection to pin it here.",
                        )),
                )
                .into_any_element(),
            LauncherGroupFilter::RecentQuick => div()
                .flex_1()
                .min_h(px(320.0))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(
                    div()
                        .w(px(46.0))
                        .h(px(46.0))
                        .rounded(px(12.0))
                        .bg(t.cyan_soft)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(hgi("clock", 20.0, t.cyan)),
                )
                .child(
                    div()
                        .text_size(t.fs_lg())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.text_1)
                        .child(tr("还没有最近连接记录", "No Recent Connections")),
                )
                .child(
                    div()
                        .max_w(px(420.0))
                        .text_center()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(tr(
                            "最近成功连接的数据库（包括已保存连接与 URI 快速直连）都会按时间展示在这里，方便一键重连或保存。",
                            "Recently connected databases (both saved and quick URI sessions) appear here for quick reconnect or saving.",
                        )),
                )
                .child(
                    div()
                        .id("launcher-empty-recent-quick-btn")
                        .mt(px(4.0))
                        .h(px(32.0))
                        .px(px(14.0))
                        .rounded(px(8.0))
                        .bg(t.panel_bg)
                        .border_1()
                        .border_color(t.border_strong)
                        .text_color(t.text_1)
                        .text_size(t.fs_md())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .cursor_pointer()
                        .hover(|s| s.bg(t.surface_2))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_quick_uri_modal(window, cx);
                        }))
                        .child(hgi("link-up", 13.0, t.text_2))
                        .child(tr("打开 URI 快速直连", "Open Quick URI Connect")),
                )
                .into_any_element(),
            LauncherGroupFilter::Ungrouped => div()
                .flex_1()
                .min_h(px(320.0))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(8.0))
                .child(
                    div()
                        .w(px(46.0))
                        .h(px(46.0))
                        .rounded(px(12.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(hgi("inbox", 20.0, t.text_3)),
                )
                .child(
                    div()
                        .text_size(t.fs_lg())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.text_1)
                        .child(tr("没有未分组的连接", "No Ungrouped Connections")),
                )
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(if no_saved_conns {
                            tr(
                                "尚未添加任何数据库连接，可点击下方快速新建。",
                                "No database connections yet. Pick one below to create your first.",
                            )
                        } else {
                            tr(
                                "你保存的所有数据库连接都已归类到对应分组中。",
                                "All your saved connections are organized into groups.",
                            )
                        }),
                )
                .when(no_saved_conns, |d| {
                    d.child(self.render_quick_driver_strip("empty-ungrouped-drv", None, t, cx))
                })
                .into_any_element(),
            LauncherGroupFilter::Group(grp) => {
                let grp_add = grp.clone();
                let grp_strip = grp.clone();
                div()
                    .flex_1()
                    .min_h(px(360.0))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(48.0))
                            .h(px(48.0))
                            .rounded(px(13.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(hgi("folder", 22.0, t.text_3)),
                    )
                    .child(
                        div()
                            .text_size(t.fs_lg())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_1)
                            .child(tf!("分组「{grp}」中还没有连接", "No connections in \"{grp}\" yet")),
                    )
                    .child(
                        div()
                            .max_w(px(420.0))
                            .text_center()
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child(tr(
                                "可以在这里直接新建连接，或在「全部连接」的卡片菜单中将已有连接移入此分组。",
                                "Create a new connection here, or move an existing one into this group from its menu in All Connections.",
                            )),
                    )
                    .child(
                        div()
                            .id("launcher-empty-group-new-conn")
                            .mt(px(4.0))
                            .h(px(32.0))
                            .px(px(14.0))
                            .rounded(px(8.0))
                            .bg(t.accent)
                            .text_color(gpui::white())
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.92))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_new_connection_modal_in_group(
                                    Some(grp_add.clone()),
                                    window,
                                    cx,
                                );
                            }))
                            .child(hgi("plus", 13.0, gpui::white()))
                            .child(tr("新建连接到此分组", "New Connection in Group")),
                    )
                    .child(self.render_quick_driver_strip(
                        "empty-grp-drv",
                        Some(grp_strip),
                        t,
                        cx,
                    ))
                    .into_any_element()
            }
        }
    }

    pub(super) fn render_launcher_section(
        &self,
        section_idx: usize,
        section: &LauncherSection,
        is_filtering: bool,
        grid_cols: u16,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let has_header = !section.title.is_empty();
        let is_collapsed =
            has_header && !is_filtering && self.data.launcher_collapsed_groups.contains(&section.key);
        let collapse_key = section.key.clone();
        let show_group_badge = section.is_pinned
            || matches!(
                self.data.launcher_filter,
                LauncherGroupFilter::Pinned
            );

        let content: Option<AnyElement> = if is_collapsed {
            None
        } else if self.data.launcher_view == LauncherViewMode::Grid {
            Some(
                div()
                    .w_full()
                    .grid()
                    .grid_cols(grid_cols)
                    .gap(px(10.0))
                    .children(section.indices.iter().copied().map(|conn_idx| {
                        self.render_connection_card(
                            section_idx,
                            conn_idx,
                            show_group_badge,
                            t,
                            cx,
                        )
                    }))
                    .into_any_element(),
            )
        } else {
            let len = section.indices.len();
            Some(
                div()
                    .w_full()
                    .rounded(px(10.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(t.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .children(section.indices.iter().copied().enumerate().map(|(row_i, conn_idx)| {
                        self.render_connection_list_row(
                            section_idx,
                            conn_idx,
                            row_i + 1 < len,
                            show_group_badge,
                            t,
                            cx,
                        )
                    }))
                    .into_any_element(),
            )
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .when(has_header, |d| {
                let icon_name = if section.is_pinned {
                    "star-filled"
                } else if section.is_ungrouped {
                    "inbox"
                } else {
                    "folder"
                };
                let icon_color = if section.is_pinned {
                    t.amber
                } else {
                    t.text_3
                };
                let add_group = section.group_name.clone();

                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id(("launcher-sec-hdr", section_idx))
                                .px(px(4.0))
                                .py(px(3.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_1))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.data.launcher_collapsed_groups.remove(&collapse_key) {
                                        this.data
                                            .launcher_collapsed_groups
                                            .insert(collapse_key.clone());
                                    }
                                    cx.notify();
                                }))
                                .child(hgi(
                                    if is_collapsed {
                                        "arrow-right"
                                    } else {
                                        "arrow-down"
                                    },
                                    12.0,
                                    t.text_3,
                                ))
                                .child(hgi(icon_name, 13.0, icon_color))
                                .child(
                                    div()
                                        .text_size(t.fs_sm())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_2)
                                        .child(section.title.clone()),
                                )
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(999.0))
                                        .bg(t.surface_2)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(section.indices.len().to_string()),
                                ),
                        )
                        .when_some(add_group, |row, grp| {
                            row.child(
                                div()
                                    .id(("launcher-sec-add", section_idx))
                                    .px(px(7.0))
                                    .py(px(2.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_new_connection_modal_in_group(
                                            Some(grp.clone()),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(hgi("plus", 11.0, t.text_3))
                                    .child(tr("添加", "Add")),
                            )
                        }),
                )
            })
            .when_some(content, |d, el| d.child(el))
            .into_any_element()
    }

    pub(super) fn render_recent_quick_section(
        &self,
        indices: &[usize],
        show_header: bool,
        is_filtering: bool,
        grid_cols: u16,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let collapse_key = "__recent_quick__".to_string();
        let is_collapsed = show_header
            && !is_filtering
            && self.data.launcher_collapsed_groups.contains(&collapse_key);

        let content: Option<AnyElement> = if is_collapsed {
            None
        } else if self.data.launcher_view == LauncherViewMode::Grid {
            Some(
                div()
                    .w_full()
                    .grid()
                    .grid_cols(grid_cols)
                    .gap(px(10.0))
                    .children(indices.iter().copied().map(|idx| {
                        self.render_recent_quick_card(idx, t, cx)
                    }))
                    .into_any_element(),
            )
        } else {
            let len = indices.len();
            Some(
                div()
                    .w_full()
                    .rounded(px(10.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(t.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .children(indices.iter().copied().enumerate().map(|(row_i, idx)| {
                        self.render_recent_quick_list_row(idx, row_i + 1 < len, t, cx)
                    }))
                    .into_any_element(),
            )
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .when(show_header, |d| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("launcher-recent-quick-sec-hdr")
                                .px(px(4.0))
                                .py(px(3.0))
                                .rounded(px(6.0))
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_1))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if !this.data.launcher_collapsed_groups.remove(&collapse_key) {
                                        this.data
                                            .launcher_collapsed_groups
                                            .insert(collapse_key.clone());
                                    }
                                    cx.notify();
                                }))
                                .child(hgi(
                                    if is_collapsed {
                                        "arrow-right"
                                    } else {
                                        "arrow-down"
                                    },
                                    12.0,
                                    t.text_3,
                                ))
                                .child(hgi("clock", 13.0, t.cyan))
                                .child(
                                    div()
                                        .text_size(t.fs_sm())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_2)
                                        .child(tr("最近快速连接", "Recent Quick Connections")),
                                )
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(999.0))
                                        .bg(t.surface_2)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(indices.len().to_string()),
                                ),
                        )
                        .child(
                            div()
                                .id("launcher-recent-quick-sec-clear")
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(5.0))
                                .cursor_pointer()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.clear_recent_quick_connections(cx);
                                }))
                                .child(tr("清空", "Clear")),
                        ),
                )
            })
            .when_some(content, |d, el| d.child(el))
            .into_any_element()
    }

    pub(super) fn resolve_recent_entry(&self, idx: usize) -> (&ConnectionConfig, bool, String) {
        let entry = &self.data.recent_quick_connections[idx];
        let key = entry.key();
        if let Some(saved) = self
            .data
            .connections
            .iter()
            .find(|c| c.id == entry.config.id || c.to_dsn() == key)
        {
            (saved, true, key)
        } else {
            (&entry.config, false, key)
        }
    }

    pub(super) fn render_ssh_section(
        &self,
        indices: &[usize],
        is_filtering: bool,
        grid_cols: u16,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let collapse_key = "__ssh_hosts__".to_owned();
        let is_collapsed =
            !is_filtering && self.data.launcher_collapsed_groups.contains(&collapse_key);

        let content: Option<AnyElement> = if is_collapsed {
            None
        } else if self.data.launcher_view == LauncherViewMode::Grid {
            Some(
                div()
                    .w_full()
                    .grid()
                    .grid_cols(grid_cols)
                    .gap(px(10.0))
                    .children(
                        indices
                            .iter()
                            .copied()
                            .map(|idx| self.render_ssh_card(idx, t, cx)),
                    )
                    .into_any_element(),
            )
        } else {
            let len = indices.len();
            Some(
                div()
                    .w_full()
                    .rounded(px(10.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(t.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .children(indices.iter().copied().enumerate().map(|(row_i, idx)| {
                        self.render_ssh_list_row(idx, row_i + 1 < len, t, cx)
                    }))
                    .into_any_element(),
            )
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("launcher-ssh-sec-hdr")
                            .px(px(4.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_1))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.data.launcher_collapsed_groups.remove(&collapse_key) {
                                    this.data
                                        .launcher_collapsed_groups
                                        .insert(collapse_key.clone());
                                }
                                cx.notify();
                            }))
                            .child(hgi(
                                if is_collapsed {
                                    "arrow-right"
                                } else {
                                    "arrow-down"
                                },
                                12.0,
                                t.text_3,
                            ))
                            .child(hgi("server", 13.0, t.cyan))
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_2)
                                    .child(tr("SSH 主机", "SSH Hosts")),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(999.0))
                                    .bg(t.surface_2)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(indices.len().to_string()),
                            ),
                    )
                    .child(
                        div()
                            .id("launcher-ssh-sec-add")
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_ssh_host_modal(window, cx);
                            }))
                            .child(hgi("plus", 11.0, t.text_3))
                            .child(tr("添加", "Add")),
                    ),
            )
            .when_some(content, |d, el| d.child(el))
            .into_any_element()
    }

    pub(super) fn render_s3_section(
        &self,
        indices: &[usize],
        is_filtering: bool,
        grid_cols: u16,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let collapse_key = "__object_storage__".to_owned();
        let is_collapsed =
            !is_filtering && self.data.launcher_collapsed_groups.contains(&collapse_key);

        let content: Option<AnyElement> = if is_collapsed {
            None
        } else if self.data.launcher_view == LauncherViewMode::Grid {
            Some(
                div()
                    .w_full()
                    .grid()
                    .grid_cols(grid_cols)
                    .gap(px(10.0))
                    .children(
                        indices
                            .iter()
                            .copied()
                            .map(|idx| self.render_s3_card(idx, t, cx)),
                    )
                    .into_any_element(),
            )
        } else {
            let len = indices.len();
            Some(
                div()
                    .w_full()
                    .rounded(px(10.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(t.border)
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .children(indices.iter().copied().enumerate().map(|(row_i, idx)| {
                        self.render_s3_list_row(idx, row_i + 1 < len, t, cx)
                    }))
                    .into_any_element(),
            )
        };

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("launcher-s3-sec-hdr")
                            .px(px(4.0))
                            .py(px(3.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_1))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if !this.data.launcher_collapsed_groups.remove(&collapse_key) {
                                    this.data
                                        .launcher_collapsed_groups
                                        .insert(collapse_key.clone());
                                }
                                cx.notify();
                            }))
                            .child(hgi(
                                if is_collapsed {
                                    "arrow-right"
                                } else {
                                    "arrow-down"
                                },
                                12.0,
                                t.text_3,
                            ))
                            .child(hgi("bucket", 13.0, t.amber))
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_2)
                                    .child(tr("对象存储 (S3)", "Object Storage (S3)")),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(999.0))
                                    .bg(t.surface_2)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(indices.len().to_string()),
                            ),
                    )
                    .child(
                        div()
                            .id("launcher-s3-sec-add")
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(5.0))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_s3_modal(window, cx);
                            }))
                            .child(hgi("plus", 11.0, t.text_3))
                            .child(tr("添加", "Add")),
                    ),
            )
            .when_some(content, |d, el| d.child(el))
            .into_any_element()
    }

    pub(super) fn render_s3_empty_state(
        &self,
        is_filtering: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .flex_1()
            .min_h(px(320.0))
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(24.0))
            .child(
                div()
                    .w(px(520.0))
                    .p(px(24.0))
                    .rounded(px(12.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .w(px(52.0))
                            .h(px(52.0))
                            .rounded(px(14.0))
                            .bg(t.amber_soft)
                            .border_1()
                            .border_color(with_alpha(t.amber, 0.28))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(hgi("bucket", 24.0, t.amber)),
                    )
                    .child(badge_pill("AWS S3 · R2 · MinIO · OSS", t.surface_2, t.amber, t))
                    .child(
                        div()
                            .text_size(t.fs_lg())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_1)
                            .child(if is_filtering {
                                tr("没有匹配的对象存储资源", "No Matching Object Storage")
                            } else {
                                tr("添加 S3 / 对象存储资源", "Add Object Storage (S3 / R2 / MinIO)")
                            }),
                    )
                    .child(
                        div()
                            .text_center()
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child(tr(
                                "在统一文件管理视图中直接浏览 Bucket、预览对象文本、上传下载与管理目录。",
                                "Browse buckets, preview files, upload, download, and manage objects in VeloDeck's unified File Manager.",
                            )),
                    )
                    .child(
                        div()
                            .mt(px(4.0))
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("launcher-s3-add-btn")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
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
                                        this.open_new_s3_modal(window, cx);
                                    }))
                                    .child(hgi("plus", 12.0, gpui::white()))
                                    .child(tr("新建 S3 / 对象存储", "New Object Storage")),
                            )
                            .child(
                                div()
                                    .id("launcher-s3-local-btn")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_color(t.text_2)
                                    .text_size(t.fs_sm())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_local_files_tab(None, window, cx);
                                    }))
                                    .child(hgi("folder", 12.0, t.amber))
                                    .child(tr("打开文件管理", "Open File Manager")),
                            )
                            .child(
                                div()
                                    .id("launcher-s3-back-btn")
                                    .h(px(30.0))
                                    .px(px(12.0))
                                    .rounded(px(7.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_color(t.text_2)
                                    .text_size(t.fs_sm())
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.launcher_resource_filter = LauncherResourceFilter::All;
                                        cx.notify();
                                    }))
                                    .child(tr("全部资源", "All Resources")),
                            ),
                    ),
            )
            .into_any_element()
    }
}
