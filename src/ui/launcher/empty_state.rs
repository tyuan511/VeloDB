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
                        .child(tr("没有找到匹配的资源", "No Matching Resources")),
                )
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(tr(
                            "尝试调整搜索关键字或切换其他筛选条件。",
                            "Try adjusting your search keywords or resource filters.",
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

        let no_saved_resources = self.data.connections.is_empty()
            && self.data.ssh_resources.is_empty()
            && self.data.object_storage_resources.is_empty();
        let is_db_only_filter = self.data.launcher_resource_filter == LauncherResourceFilter::Database;

        if self.data.launcher_resource_filter == LauncherResourceFilter::Ssh
            && !matches!(
                self.data.launcher_filter,
                LauncherGroupFilter::Pinned | LauncherGroupFilter::RecentQuick | LauncherGroupFilter::Group(_)
            )
        {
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
                        )
                        .child(
                            div()
                                .id("launcher-empty-import-portus-btn")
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
                                    this.import_portus_action(cx);
                                }))
                                .child(hgi("download", 13.0, t.text_2))
                                .child(tr("导入 Portus", "Import Portus")),
                        ),
                )
                .into_any_element();
        }

        match &self.data.launcher_filter {
            LauncherGroupFilter::All => {
                if is_db_only_filter {
                    return div()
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
                                .child(tr("还没有保存的数据库连接", "No Saved Databases Yet")),
                        )
                        .child(
                            div()
                                .max_w(px(420.0))
                                .text_center()
                                .text_size(t.fs_md())
                                .text_color(t.text_2)
                                .child(tr(
                                    "新建一个数据库连接、从其他客户端一键导入，或直接粘贴 URI 快速建立会话。",
                                    "Create a new database connection, import from another client, or paste a URI to connect.",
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
                                        .child(tr("新建数据库", "New Database")),
                                )
                                .child(self.import_menu_sized(
                                    "launcher-empty-all-import",
                                    px(32.0),
                                    t,
                                    cx,
                                )),
                        )
                        .child(self.render_quick_driver_strip("empty-all-drv", None, t, cx))
                        .into_any_element();
                }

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
                            .w(px(52.0))
                            .h(px(52.0))
                            .rounded(px(14.0))
                            .bg(t.accent_soft)
                            .border_1()
                            .border_color(with_alpha(t.accent, 0.22))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(hgi("layers", 24.0, t.accent)),
                    )
                    .child(
                        div()
                            .text_size(t.fs_xl())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_1)
                            .child(tr("还没有保存的资源", "No Saved Resources Yet")),
                    )
                    .child(
                        div()
                            .max_w(px(440.0))
                            .text_center()
                            .text_size(t.fs_md())
                            .text_color(t.text_2)
                            .child(tr(
                                "新建数据库、SSH 主机或 S3 对象存储，从其他客户端导入，或粘贴 URI 快速建立会话。",
                                "Create a Database, SSH host, or S3 storage, import configs, or paste a URI to connect.",
                            )),
                    )
                    .child(
                        div()
                            .mt(px(6.0))
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("launcher-empty-all-new-conn")
                                    .h(px(32.0))
                                    .px(px(12.0))
                                    .rounded(px(8.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(with_alpha(t.accent, 0.35))
                                    .text_color(t.text_1)
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.accent).bg(t.accent_soft))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_new_connection_modal(window, cx);
                                    }))
                                    .child(hgi("database", 13.0, t.accent))
                                    .child(tr("新建数据库", "New Database")),
                            )
                            .child(
                                div()
                                    .id("launcher-empty-all-new-ssh")
                                    .h(px(32.0))
                                    .px(px(12.0))
                                    .rounded(px(8.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(with_alpha(t.cyan, 0.35))
                                    .text_color(t.text_1)
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.cyan).bg(t.cyan_soft))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_new_ssh_host_modal(window, cx);
                                    }))
                                    .child(hgi("server", 13.0, t.cyan))
                                    .child(tr("新建 SSH", "New SSH")),
                            )
                            .child(
                                div()
                                    .id("launcher-empty-all-new-s3")
                                    .h(px(32.0))
                                    .px(px(12.0))
                                    .rounded(px(8.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(with_alpha(t.amber, 0.35))
                                    .text_color(t.text_1)
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.amber).bg(t.amber_soft))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_new_s3_modal(window, cx);
                                    }))
                                    .child(hgi("bucket", 13.0, t.amber))
                                    .child(tr("新建 S3", "New S3")),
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
                                    .child(tr("快速直连", "Quick URI")),
                            )
                            .child(self.import_menu_sized(
                                "launcher-empty-all-import",
                                px(32.0),
                                t,
                                cx,
                            )),
                    )
                    .into_any_element()
            }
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
                        .child(tr("还没有星标置顶的资源", "No Pinned Resources Yet")),
                )
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(tr(
                            "点击任意数据库、SSH 主机或 S3 存储上的星标图标，即可固定到这里。",
                            "Click the star icon on any Database, SSH host, or S3 bucket to pin it here.",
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
                            "最近成功连接的资源与 URI 快速直连记录都会按时间展示在这里，方便一键重连或保存。",
                            "Recently used sessions and quick URI connections appear here for quick reconnect or saving.",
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
                        .child(tr("没有未分组的资源", "No Ungrouped Resources")),
                )
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(if no_saved_resources {
                            tr(
                                "尚未添加任何资源，请从右上角新建或导入配置。",
                                "No saved resources yet. Create or import a resource to get started.",
                            )
                        } else {
                            tr(
                                "当前筛选范围内没有未分组的资源，已有资源都已归类到分组中。",
                                "No ungrouped resources in this view; existing items are organized into groups.",
                            )
                        }),
                )
                .when(is_db_only_filter && self.data.connections.is_empty(), |d| {
                    d.child(self.render_quick_driver_strip("empty-ungrouped-drv", None, t, cx))
                })
                .into_any_element(),
            LauncherGroupFilter::Group(grp) => {
                let grp_db = grp.clone();
                let grp_ssh = grp.clone();
                let grp_s3 = grp.clone();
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
                            .child(tf!("分组「{grp}」中还没有资源", "No resources in \"{grp}\" yet")),
                    )
                    .child(
                        div()
                            .max_w(px(440.0))
                            .text_center()
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child(tr(
                                "可以在这里直接新建数据库、SSH 主机或 S3 存储，或在「全部资源」中将已有资源移入此分组。",
                                "Create a Database, SSH host, or S3 storage here, or move an existing resource into this group.",
                            )),
                    )
                    .child(
                        div()
                            .mt(px(4.0))
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .id("launcher-empty-group-new-conn")
                                    .h(px(32.0))
                                    .px(px(12.0))
                                    .rounded(px(8.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(with_alpha(t.accent, 0.35))
                                    .text_color(t.text_1)
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.accent).bg(t.accent_soft))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_new_connection_modal_in_group(
                                            Some(grp_db.clone()),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(hgi("database", 13.0, t.accent))
                                    .child(tr("新建数据库", "New Database")),
                            )
                            .child(
                                div()
                                    .id("launcher-empty-group-new-ssh")
                                    .h(px(32.0))
                                    .px(px(12.0))
                                    .rounded(px(8.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(with_alpha(t.cyan, 0.35))
                                    .text_color(t.text_1)
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.cyan).bg(t.cyan_soft))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_new_ssh_host_modal_in_group(
                                            Some(grp_ssh.clone()),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(hgi("server", 13.0, t.cyan))
                                    .child(tr("新建 SSH", "New SSH")),
                            )
                            .child(
                                div()
                                    .id("launcher-empty-group-new-s3")
                                    .h(px(32.0))
                                    .px(px(12.0))
                                    .rounded(px(8.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(with_alpha(t.amber, 0.35))
                                    .text_color(t.text_1)
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.amber).bg(t.amber_soft))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.open_new_s3_modal_in_group(
                                            Some(grp_s3.clone()),
                                            window,
                                            cx,
                                        );
                                    }))
                                    .child(hgi("bucket", 13.0, t.amber))
                                    .child(tr("新建 S3", "New S3")),
                            ),
                    )
                    .when(is_db_only_filter, |d| {
                        d.child(self.render_quick_driver_strip(
                            "empty-grp-drv",
                            Some(grp_strip),
                            t,
                            cx,
                        ))
                    })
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
                    .children(section.items.iter().copied().map(|item| match item {
                        LauncherItem::Database(conn_idx) => self.render_connection_card(
                            section_idx,
                            conn_idx,
                            show_group_badge,
                            t,
                            cx,
                        ),
                        LauncherItem::Ssh(host_idx) => {
                            self.render_ssh_card(section_idx, host_idx, show_group_badge, t, cx)
                        }
                        LauncherItem::ObjectStorage(store_idx) => {
                            self.render_s3_card(section_idx, store_idx, show_group_badge, t, cx)
                        }
                    }))
                    .into_any_element(),
            )
        } else {
            let len = section.items.len();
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
                    .children(section.items.iter().copied().enumerate().map(|(row_i, item)| {
                        let has_bottom = row_i + 1 < len;
                        match item {
                            LauncherItem::Database(conn_idx) => self.render_connection_list_row(
                                section_idx,
                                conn_idx,
                                has_bottom,
                                show_group_badge,
                                t,
                                cx,
                            ),
                            LauncherItem::Ssh(host_idx) => self.render_ssh_list_row(
                                section_idx,
                                host_idx,
                                has_bottom,
                                show_group_badge,
                                t,
                                cx,
                            ),
                            LauncherItem::ObjectStorage(store_idx) => self.render_s3_list_row(
                                section_idx,
                                store_idx,
                                has_bottom,
                                show_group_badge,
                                t,
                                cx,
                            ),
                        }
                    }))
                    .into_any_element(),
            )
        };

        let res_filter = self.data.launcher_resource_filter;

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
                                        .child(section.items.len().to_string()),
                                ),
                        )
                        .when_some(add_group, |row, grp| {
                            if res_filter == LauncherResourceFilter::All {
                                let app = cx.weak_entity();
                                let item_fs = t.fs_sm();
                                let item_text = t.text_1;
                                let db_col = t.accent;
                                let ssh_col = t.cyan;
                                let s3_col = t.amber;
                                row.child(
                                    Button::new(("launcher-sec-add-menu", section_idx))
                                        .ghost()
                                        .compact()
                                        .h(px(22.0))
                                        .px(px(7.0))
                                        .rounded(px(5.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(hgi("plus", 11.0, t.text_3))
                                                .child(tr("添加", "Add")),
                                        )
                                        .dropdown_menu_with_anchor(
                                            Anchor::TopRight,
                                            move |menu, _, _| {
                                                let app_db = app.clone();
                                                let grp_db = grp.clone();
                                                let app_ssh = app.clone();
                                                let grp_ssh = grp.clone();
                                                let app_s3 = app.clone();
                                                let grp_s3 = grp.clone();
                                                menu.min_w(px(164.0))
                                                    .item(
                                                        PopupMenuItem::element(move |_, _| {
                                                            div()
                                                                .h(px(26.0))
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(8.0))
                                                                .text_size(item_fs)
                                                                .text_color(item_text)
                                                                .child(hgi("database", 12.5, db_col))
                                                                .child(tr("新建数据库", "New Database"))
                                                        })
                                                        .on_click(move |_, window, cx| {
                                                            let _ = app_db.update(cx, |app, cx| {
                                                                app.open_new_connection_modal_in_group(
                                                                    Some(grp_db.clone()),
                                                                    window,
                                                                    cx,
                                                                );
                                                            });
                                                        }),
                                                    )
                                                    .item(
                                                        PopupMenuItem::element(move |_, _| {
                                                            div()
                                                                .h(px(26.0))
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(8.0))
                                                                .text_size(item_fs)
                                                                .text_color(item_text)
                                                                .child(hgi("server", 12.5, ssh_col))
                                                                .child(tr("新建 SSH 主机", "New SSH Host"))
                                                        })
                                                        .on_click(move |_, window, cx| {
                                                            let _ = app_ssh.update(cx, |app, cx| {
                                                                app.open_new_ssh_host_modal_in_group(
                                                                    Some(grp_ssh.clone()),
                                                                    window,
                                                                    cx,
                                                                );
                                                            });
                                                        }),
                                                    )
                                                    .item(
                                                        PopupMenuItem::element(move |_, _| {
                                                            div()
                                                                .h(px(26.0))
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(8.0))
                                                                .text_size(item_fs)
                                                                .text_color(item_text)
                                                                .child(hgi("bucket", 12.5, s3_col))
                                                                .child(tr("新建 S3 存储", "New S3 Storage"))
                                                        })
                                                        .on_click(move |_, window, cx| {
                                                            let _ = app_s3.update(cx, |app, cx| {
                                                                app.open_new_s3_modal_in_group(
                                                                    Some(grp_s3.clone()),
                                                                    window,
                                                                    cx,
                                                                );
                                                            });
                                                        }),
                                                    )
                                            },
                                        ),
                                )
                            } else {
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
                                            match res_filter {
                                                LauncherResourceFilter::Ssh => {
                                                    this.open_new_ssh_host_modal_in_group(
                                                        Some(grp.clone()),
                                                        window,
                                                        cx,
                                                    );
                                                }
                                                LauncherResourceFilter::ObjectStorage => {
                                                    this.open_new_s3_modal_in_group(
                                                        Some(grp.clone()),
                                                        window,
                                                        cx,
                                                    );
                                                }
                                                LauncherResourceFilter::Database
                                                | LauncherResourceFilter::All => {
                                                    this.open_new_connection_modal_in_group(
                                                        Some(grp.clone()),
                                                        window,
                                                        cx,
                                                    );
                                                }
                                            }
                                        }))
                                        .child(hgi("plus", 11.0, t.text_3))
                                        .child(tr("添加", "Add")),
                                )
                            }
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
