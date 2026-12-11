use super::*;

impl VeloDbApp {
    pub fn render_launcher(
        &self,
        t: &VeloTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.data.connections.is_empty()
            && self.data.ssh_resources.is_empty()
            && self.data.object_storage_resources.is_empty()
            && self.data.connection_groups.is_empty()
            && self.data.recent_quick_connections.is_empty()
        {
            return self.render_empty_launcher(t, cx);
        }
        self.render_launcher_workspace(t, window, cx)
    }

    pub(super) fn render_empty_launcher(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .child(
                div()
                    .min_h_full()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p(px(32.0))
                    .child(
                        div()
                            .w(px(520.0))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(20.0))
                            .child(
                                div()
                                    .w(px(64.0))
                                    .h(px(64.0))
                                    .rounded(px(15.0))
                                    .overflow_hidden()
                                    .shadow_lg()
                                    .child(img(app_icon()).w(px(64.0)).h(px(64.0))),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_2xl())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_1)
                                    .child(tr("连接到数据库", "Connect to a Database")),
                            )
                            .child(
                                div()
                                    .mt(px(-10.0))
                                    .text_size(t.fs_lg())
                                    .text_color(t.text_2)
                                    .text_center()
                                    .max_w(px(390.0))
                                    .child(tr(
                                        "尚未添加任何数据库连接。新建连接、从其他客户端导入，或直接粘贴 URI 开始工作。",
                                        "No database connections yet. Create a new connection, import from another client, or paste a URI to get started.",
                                    )),
                            )
                            // Quick URI Box (onboarding convenience when zero connections)
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .p(px(6.0))
                                    .pl(px(12.0))
                                    .rounded(px(9.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border_strong)
                                    .shadow_sm()
                                    .child(hgi("link-up", 14.0, t.text_3))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h(t.control_h())
                                            .flex()
                                            .items_center()
                                            .child(
                                                Input::new(&self.quick_uri_input)
                                                    .appearance(false)
                                                    .px_0()
                                                    .py_0()
                                                    .h_full()
                                                    .text_size(t.fs_md()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("quick-uri-connect-btn")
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
                                            .hover(|s| s.opacity(0.9))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.connect_quick_uri(window, cx);
                                            }))
                                            .child(tr("直连", "Connect")),
                                    ),
                            )
                            // Primary CTA Row
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("launcher-new-conn-btn")
                                            .flex_1()
                                            .h(px(36.0))
                                            .rounded(px(9.0))
                                            .bg(t.accent)
                                            .text_color(gpui::white())
                                            .text_size(t.fs_lg())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.92))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_new_connection_modal(window, cx);
                                            }))
                                            .child(hgi("plus", 15.0, gpui::white()))
                                            .child(tr("新建数据库连接", "New Connection")),
                                    )
                                    .child(self.import_menu("launcher-import-conn-btn", t, cx)),
                            )
                            // Secondary Terminal & SSH Row
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("launcher-empty-new-ssh-host-btn")
                                            .flex_1()
                                            .h(px(34.0))
                                            .rounded(px(8.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .text_color(t.text_1)
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_2))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_new_ssh_host_modal(window, cx);
                                            }))
                                            .child(hgi("server", 14.0, t.cyan))
                                            .child(tr("新建 SSH 主机", "New SSH Host")),
                                    )
                                    .child(
                                        div()
                                            .id("launcher-empty-new-term-btn")
                                            .flex_1()
                                            .h(px(34.0))
                                            .rounded(px(8.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .text_color(t.text_1)
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_2))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_local_terminal_tab(None, window, cx);
                                            }))
                                            .child(hgi("terminal", 14.0, t.text_2))
                                            .child(tr("新建本地终端", "New Local Terminal")),
                                    )
                                    .child(
                                        div()
                                            .id("launcher-empty-new-s3")
                                            .h(px(36.0))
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
                                            .justify_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_2))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_new_s3_modal(window, cx);
                                            }))
                                            .child(hgi("bucket", 14.0, t.amber))
                                            .child(tr("新建 S3 存储", "New S3")),
                                    )
                                    .child(
                                        div()
                                            .id("launcher-empty-open-files")
                                            .h(px(36.0))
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
                                            .justify_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_2))
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.open_local_files_tab(None, window, cx);
                                            }))
                                            .child(hgi("folder", 14.0, t.amber))
                                            .child(tr("文件管理", "Files")),
                                    ),
                            )
                            // Shortcut feature cards
                            .child(
                                div()
                                    .w_full()
                                    .grid()
                                    .grid_cols(2)
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .id("empty-mcp-card")
                                            .p(px(12.0))
                                            .rounded(px(9.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border)
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(t.border_strong).bg(t.surface_1))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.data.settings_cat = SettingsCategory::Mcp;
                                                this.data.active_modal = ActiveModal::Settings;
                                                cx.notify();
                                            }))
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .text_size(t.fs_md())
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(t.text_1)
                                                    .child(hgi("plug", 14.0, t.cyan))
                                                    .child(tr("本地 MCP 服务", "Local MCP Server")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(t.fs_sm())
                                                    .text_color(t.text_3)
                                                    .child(tr(
                                                        "配置本地只读 MCP 供外部 Agent 调用",
                                                        "Configure a local read-only MCP server for external AI agents",
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("empty-settings-card")
                                            .p(px(12.0))
                                            .rounded(px(9.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border)
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(t.border_strong).bg(t.surface_1))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.data.settings_cat = SettingsCategory::General;
                                                this.data.active_modal = ActiveModal::Settings;
                                                cx.notify();
                                            }))
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .text_size(t.fs_md())
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(t.text_1)
                                                    .child(hgi("settings", 14.0, t.text_2))
                                                    .child(tr("外观与偏好设置", "Appearance & Preferences")),
                                            )
                                            .child(
                                                div()
                                                    .text_size(t.fs_sm())
                                                    .text_color(t.text_3)
                                                    .child(tr(
                                                        "自定义主题、字体、快捷键与云端同步",
                                                        "Customize themes, fonts, shortcuts, and cloud sync",
                                                    )),
                                            ),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_launcher_workspace(
        &self,
        t: &VeloTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total_count = self.data.connections.len()
            + self.data.ssh_resources.len()
            + self.data.object_storage_resources.len();
        let pinned_count = self.data.connections.iter().filter(|c| c.pinned).count()
            + self.data.ssh_resources.iter().filter(|h| h.pinned).count()
            + self
                .data
                .object_storage_resources
                .iter()
                .filter(|s| s.pinned)
                .count();
        let recent_quick_count = self.data.recent_quick_connections.len();
        let ungrouped_count = self
            .data
            .connections
            .iter()
            .filter(|c| c.normalized_group().is_none())
            .count()
            + self
                .data
                .ssh_resources
                .iter()
                .filter(|h| h.normalized_group().is_none())
                .count()
            + self
                .data
                .object_storage_resources
                .iter()
                .filter(|s| s.normalized_group().is_none())
                .count();

        let res_filter = self.data.launcher_resource_filter;
        let show_db =
            matches!(res_filter, LauncherResourceFilter::All | LauncherResourceFilter::Database);
        let show_ssh =
            matches!(res_filter, LauncherResourceFilter::All | LauncherResourceFilter::Ssh);
        let show_s3 = matches!(
            res_filter,
            LauncherResourceFilter::All | LauncherResourceFilter::ObjectStorage
        );

        let sections = if show_db {
            build_launcher_sections(
                &self.data.connections,
                &self.data.connection_groups,
                &self.data.launcher_filter,
                self.data.launcher_driver_filter,
                &self.data.launcher_search,
            )
        } else {
            Vec::new()
        };
        let ssh_indices = if show_ssh {
            filter_ssh_indices(
                &self.data.ssh_resources,
                &self.data.launcher_filter,
                &self.data.launcher_search,
            )
        } else {
            Vec::new()
        };
        let s3_indices = if show_s3 {
            filter_s3_indices(
                &self.data.object_storage_resources,
                &self.data.launcher_filter,
                &self.data.launcher_search,
            )
        } else {
            Vec::new()
        };

        let recent_quick_indices: Vec<usize> = if !show_db {
            Vec::new()
        } else {
            match &self.data.launcher_filter {
                LauncherGroupFilter::RecentQuick => self
                    .data
                    .recent_quick_connections
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| {
                        let (cfg, _, _) = self.resolve_recent_entry(*i);
                        self.data
                            .launcher_driver_filter
                            .is_none_or(|d| cfg.driver == d)
                            && matches_connection_query(cfg, &self.data.launcher_search)
                    })
                    .map(|(i, _)| i)
                    .collect(),
                LauncherGroupFilter::All => self
                    .data
                    .recent_quick_connections
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| {
                        let (cfg, is_saved, _) = self.resolve_recent_entry(*i);
                        !is_saved
                            && self
                                .data
                                .launcher_driver_filter
                                .is_none_or(|d| cfg.driver == d)
                            && matches_connection_query(cfg, &self.data.launcher_search)
                    })
                    .map(|(i, _)| i)
                    .collect(),
                _ => Vec::new(),
            }
        };

        let db_scope_total = match &self.data.launcher_filter {
            LauncherGroupFilter::All => self.data.connections.len(),
            LauncherGroupFilter::Pinned => self.data.connections.iter().filter(|c| c.pinned).count(),
            LauncherGroupFilter::RecentQuick => recent_quick_count,
            LauncherGroupFilter::Ungrouped => self
                .data
                .connections
                .iter()
                .filter(|c| c.normalized_group().is_none())
                .count(),
            LauncherGroupFilter::Group(g) => self
                .data
                .connections
                .iter()
                .filter(|c| c.normalized_group() == Some(g.as_str()))
                .count(),
        };
        let ssh_scope_total = match &self.data.launcher_filter {
            LauncherGroupFilter::All => self.data.ssh_resources.len(),
            LauncherGroupFilter::Pinned => self.data.ssh_resources.iter().filter(|h| h.pinned).count(),
            LauncherGroupFilter::RecentQuick => 0,
            LauncherGroupFilter::Ungrouped => self
                .data
                .ssh_resources
                .iter()
                .filter(|h| h.normalized_group().is_none())
                .count(),
            LauncherGroupFilter::Group(g) => self
                .data
                .ssh_resources
                .iter()
                .filter(|h| h.normalized_group() == Some(g.as_str()))
                .count(),
        };
        let s3_scope_total = match &self.data.launcher_filter {
            LauncherGroupFilter::All => self.data.object_storage_resources.len(),
            LauncherGroupFilter::Pinned => self
                .data
                .object_storage_resources
                .iter()
                .filter(|s| s.pinned)
                .count(),
            LauncherGroupFilter::RecentQuick => 0,
            LauncherGroupFilter::Ungrouped => self
                .data
                .object_storage_resources
                .iter()
                .filter(|s| s.normalized_group().is_none())
                .count(),
            LauncherGroupFilter::Group(g) => self
                .data
                .object_storage_resources
                .iter()
                .filter(|s| s.normalized_group() == Some(g.as_str()))
                .count(),
        };
        let scope_total = match res_filter {
            LauncherResourceFilter::All => {
                if self.data.launcher_filter == LauncherGroupFilter::RecentQuick {
                    db_scope_total
                } else {
                    db_scope_total + ssh_scope_total + s3_scope_total
                }
            }
            LauncherResourceFilter::Database => db_scope_total,
            LauncherResourceFilter::Ssh => ssh_scope_total,
            LauncherResourceFilter::ObjectStorage => s3_scope_total,
        };

        // Count unique matching resources across sections
        let db_matched = match &self.data.launcher_filter {
            LauncherGroupFilter::RecentQuick => recent_quick_indices.len(),
            _ => self
                .data
                .connections
                .iter()
                .filter(|c| {
                    let in_scope = match &self.data.launcher_filter {
                        LauncherGroupFilter::All => true,
                        LauncherGroupFilter::Pinned => c.pinned,
                        LauncherGroupFilter::RecentQuick => false,
                        LauncherGroupFilter::Ungrouped => c.normalized_group().is_none(),
                        LauncherGroupFilter::Group(g) => c.normalized_group() == Some(g.as_str()),
                    };
                    in_scope
                        && self
                            .data
                            .launcher_driver_filter
                            .is_none_or(|d| c.driver == d)
                        && matches_connection_query(c, &self.data.launcher_search)
                })
                .count(),
        };
        let matched_count = match res_filter {
            LauncherResourceFilter::All => db_matched + ssh_indices.len() + s3_indices.len(),
            LauncherResourceFilter::Database => db_matched,
            LauncherResourceFilter::Ssh => ssh_indices.len(),
            LauncherResourceFilter::ObjectStorage => s3_indices.len(),
        };

        // Collect distinct drivers present in the current scope (in stable appearance order)
        let mut distinct_drivers: Vec<DbDriver> = Vec::new();
        if self.data.launcher_filter == LauncherGroupFilter::RecentQuick {
            for item in &self.data.recent_quick_connections {
                if !distinct_drivers.contains(&item.config.driver) {
                    distinct_drivers.push(item.config.driver);
                }
            }
        } else {
            for conn in &self.data.connections {
                let in_scope = match &self.data.launcher_filter {
                    LauncherGroupFilter::All => true,
                    LauncherGroupFilter::Pinned => conn.pinned,
                    LauncherGroupFilter::RecentQuick => false,
                    LauncherGroupFilter::Ungrouped => conn.normalized_group().is_none(),
                    LauncherGroupFilter::Group(g) => conn.normalized_group() == Some(g.as_str()),
                };
                if in_scope && !distinct_drivers.contains(&conn.driver) {
                    distinct_drivers.push(conn.driver);
                }
            }
            if self.data.launcher_filter == LauncherGroupFilter::All {
                for item in &self.data.recent_quick_connections {
                    if !distinct_drivers.contains(&item.config.driver) {
                        distinct_drivers.push(item.config.driver);
                    }
                }
            }
        }

        let main_w = (f32::from(window.viewport_size().width) - 224.0).max(320.0);
        let grid_cols: u16 = if main_w >= 1020.0 {
            3
        } else if main_w >= 620.0 {
            2
        } else {
            1
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row()
            .overflow_hidden()
            .child(self.render_launcher_sidebar(
                total_count,
                pinned_count,
                recent_quick_count,
                ungrouped_count,
                t,
                cx,
            ))
            .child(self.render_launcher_main(
                &sections,
                &ssh_indices,
                &s3_indices,
                &recent_quick_indices,
                scope_total,
                matched_count,
                &distinct_drivers,
                grid_cols,
                t,
                cx,
            ))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_launcher_sidebar(
        &self,
        total_count: usize,
        pinned_count: usize,
        recent_quick_count: usize,
        ungrouped_count: usize,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_filter = &self.data.launcher_filter;
        let new_group_tip_theme = *t;

        let smart_item = |id: &'static str,
                          icon: &'static str,
                          icon_color: gpui::Hsla,
                          label: &'static str,
                          count: usize,
                          is_active: bool,
                          target: LauncherGroupFilter| {
            div()
                .id(id)
                .h(px(30.0))
                .px(px(10.0))
                .rounded(px(7.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .bg(if is_active {
                    t.row_selected
                } else {
                    gpui::transparent_black()
                })
                .text_color(if is_active { t.accent } else { t.text_1 })
                .hover(|s| {
                    if is_active {
                        s
                    } else {
                        s.bg(t.row_hover)
                    }
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.data.launcher_filter = target.clone();
                    this.data.launcher_driver_filter = None;
                    cx.notify();
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(hgi(icon, 14.0, if is_active { t.accent } else { icon_color }))
                        .child(
                            div()
                                .truncate()
                                .text_size(t.fs_md())
                                .font_weight(if is_active {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::MEDIUM
                                })
                                .child(label),
                        ),
                )
                .child(
                    div()
                        .text_size(t.fs_xs())
                        .text_color(if is_active { t.accent } else { t.text_3 })
                        .child(count.to_string()),
                )
        };

        let group_rows: Vec<AnyElement> = self
            .data
            .connection_groups
            .iter()
            .enumerate()
            .map(|(gi, grp)| {
                let is_active = *active_filter == LauncherGroupFilter::Group(grp.clone());
                let count = self
                    .data
                    .connections
                    .iter()
                    .filter(|c| c.normalized_group() == Some(grp.as_str()))
                    .count()
                    + self
                        .data
                        .ssh_resources
                        .iter()
                        .filter(|h| h.normalized_group() == Some(grp.as_str()))
                        .count()
                    + self
                        .data
                        .object_storage_resources
                        .iter()
                        .filter(|s| s.normalized_group() == Some(grp.as_str()))
                        .count();
                let grp_select = grp.clone();
                let grp_rename = grp.clone();
                let grp_delete = grp.clone();
                let row_group = SharedString::from(format!("launcher-grp-row-{gi}"));
                let rename_tip_theme = *t;
                let delete_tip_theme = *t;

                div()
                    .id(("launcher-grp-item", gi))
                    .group(row_group.clone())
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded(px(7.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .bg(if is_active {
                        t.row_selected
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if is_active { t.accent } else { t.text_1 })
                    .hover(|s| if is_active { s } else { s.bg(t.row_hover) })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.data.launcher_filter = LauncherGroupFilter::Group(grp_select.clone());
                        this.data.launcher_driver_filter = None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(hgi("folder", 14.0, if is_active { t.accent } else { t.text_3 }))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(t.fs_md())
                                    .font_weight(if is_active {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::NORMAL
                                    })
                                    .child(grp.clone()),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .id(("launcher-grp-rename", gi))
                                    .w(px(20.0))
                                    .h(px(20.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .invisible()
                                    .group_hover(row_group.clone(), |s| s.visible())
                                    .hover(|s| s.bg(t.surface_2))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("重命名分组", "Rename Group").to_string(),
                                            rename_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.open_rename_group_modal(
                                            grp_rename.clone(),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(hgi("edit", 11.0, t.text_2)),
                            )
                            .child(
                                div()
                                    .id(("launcher-grp-del", gi))
                                    .w(px(20.0))
                                    .h(px(20.0))
                                    .rounded(px(5.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .invisible()
                                    .group_hover(row_group.clone(), |s| s.visible())
                                    .hover(|s| s.bg(t.red_soft))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr("删除分组（保留连接）", "Delete Group (Keep Connections)").to_string(),
                                            delete_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.delete_connection_group(&grp_delete, cx);
                                    }))
                                    .child(hgi("trash", 11.0, t.text_3)),
                            )
                            .child(
                                div()
                                    .min_w(px(16.0))
                                    .text_right()
                                    .text_size(t.fs_xs())
                                    .text_color(if is_active { t.accent } else { t.text_3 })
                                    .child(count.to_string()),
                            ),
                    )
                    .into_any_element()
            })
            .collect();

        div()
            .w(px(224.0))
            .flex_shrink_0()
            .h_full()
            .bg(t.sidebar_bg)
            .border_r_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            // Brand header
            .child(
                div()
                    .px(px(14.0))
                    .pt(px(14.0))
                    .pb(px(10.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(9.0))
                            .child(
                                div()
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(6.0))
                                    .overflow_hidden()
                                    .shadow_sm()
                                    .child(img(app_icon()).w(px(24.0)).h(px(24.0))),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_lg())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_1)
                                    .child("VeloDeck"),
                            ),
                    )
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(999.0))
                            .bg(t.surface_2)
                            .text_size(t.fs_xs())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(t.text_2)
                            .child(format!("{total_count}")),
                    ),
            )
            // Smart views
            .child(
                div()
                    .px(px(8.0))
                    .pb(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(smart_item(
                        "launcher-nav-all",
                        "layers",
                        t.text_2,
                        tr("全部资源", "All Resources"),
                        total_count,
                        *active_filter == LauncherGroupFilter::All,
                        LauncherGroupFilter::All,
                    ))
                    .child(smart_item(
                        "launcher-nav-pinned",
                        if pinned_count > 0 { "star-filled" } else { "star" },
                        if pinned_count > 0 { t.amber } else { t.text_3 },
                        tr("星标置顶", "Pinned"),
                        pinned_count,
                        *active_filter == LauncherGroupFilter::Pinned,
                        LauncherGroupFilter::Pinned,
                    ))
                    .child(smart_item(
                        "launcher-nav-recent-quick",
                        "clock",
                        if recent_quick_count > 0 { t.cyan } else { t.text_3 },
                        tr("最近连接", "Recent"),
                        recent_quick_count,
                        *active_filter == LauncherGroupFilter::RecentQuick,
                        LauncherGroupFilter::RecentQuick,
                    ))
                    .child(smart_item(
                        "launcher-nav-ungrouped",
                        "inbox",
                        t.text_3,
                        tr("未分组", "Ungrouped"),
                        ungrouped_count,
                        *active_filter == LauncherGroupFilter::Ungrouped,
                        LauncherGroupFilter::Ungrouped,
                    )),
            )
            .child(div().mx(px(12.0)).h(px(1.0)).bg(t.border))
            // Custom groups header
            .child(
                div()
                    .px(px(14.0))
                    .pt(px(10.0))
                    .pb(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_3)
                            .child(tr("连接分组", "Groups")),
                    )
                    .child(
                        div()
                            .id("launcher-add-group-btn")
                            .w(px(22.0))
                            .h(px(22.0))
                            .rounded(px(5.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(t.text_3)
                            .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                            .tooltip(move |window, cx| {
                                build_sidebar_tooltip(
                                    tr("新建分组", "New Group").to_string(),
                                    new_group_tip_theme,
                                    window,
                                    cx,
                                )
                            })
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_group_modal(window, cx);
                            }))
                            .child(hgi("plus", 13.0, t.text_2)),
                    ),
            )
            // Custom groups scrollable list
            .child(
                div()
                    .id("launcher-groups-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px(px(8.0))
                    .pb(px(10.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .children(group_rows)
                    .when(self.data.connection_groups.is_empty(), |d| {
                        d.child(
                            div()
                                .id("launcher-empty-add-group")
                                .mt(px(4.0))
                                .px(px(10.0))
                                .py(px(8.0))
                                .rounded(px(7.0))
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .gap(px(7.0))
                                .cursor_pointer()
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .hover(|s| {
                                    s.bg(t.row_hover)
                                        .border_color(t.border_strong)
                                        .text_color(t.text_2)
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_new_group_modal(window, cx);
                                }))
                                .child(hgi("folder-plus", 13.0, t.text_3))
                                .child(tr("新建第一个分组", "Create First Group")),
                        )
                    }),
            )
            .child({
                let term_count = self.terminal_tabs.len();
                let fm_count = self.file_manager_tabs.len();
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(t.border)
                    .px(px(8.0))
                    .py(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(3.0))
                    .child(
                        div()
                            .px(px(6.0))
                            .pb(px(2.0))
                            .text_size(t.fs_xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_3)
                            .child(tr("工作台快捷入口", "Workspace")),
                    )
                    .child(
                        div()
                            .id("launcher-sb-terminal")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(7.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.row_hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_local_terminal_tab(None, window, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.0))
                                    .min_w_0()
                                    .child(hgi("terminal", 13.0, t.green))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.fs_sm())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .child(tr("本地终端", "Terminal")),
                                    ),
                            )
                            .child(if term_count > 0 {
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(999.0))
                                    .bg(t.green_soft)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.green)
                                    .child(term_count.to_string())
                                    .into_any_element()
                            } else {
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child("⌘⌥T")
                                    .into_any_element()
                            }),
                    )
                    .child(
                        div()
                            .id("launcher-sb-files")
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(7.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.row_hover))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_local_files_tab(None, window, cx);
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.0))
                                    .min_w_0()
                                    .child(hgi("folder", 13.0, t.amber))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(t.fs_sm())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .child(tr("文件管理", "Files")),
                                    ),
                            )
                            .child(if fm_count > 0 {
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(999.0))
                                    .bg(t.amber_soft)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.amber)
                                    .child(fm_count.to_string())
                                    .into_any_element()
                            } else {
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child("⌘⌥F")
                                    .into_any_element()
                            }),
                    )
            })
            .into_any_element()
    }
}
