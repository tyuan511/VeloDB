use crate::adapter::{ConnectionConfig, DbDriver};
use crate::i18n::{display_env_label, tr};
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::icons::{app_icon, db_driver_icon, hgi};
use crate::ui::sidebar::{build_sidebar_tooltip, matches_search_query, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{ActiveModal, LauncherGroupFilter, LauncherViewMode, SettingsCategory};
use crate::ui::theme::{parse_hex, with_alpha, VeloTheme};
use gpui::{
    div, img, prelude::*, px, Anchor, AnyElement, Context, InteractiveElement, ParentElement,
    SharedString, Styled, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::scroll::ScrollableElement;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LauncherSection {
    pub key: String,
    pub title: String,
    pub is_pinned: bool,
    pub is_ungrouped: bool,
    pub group_name: Option<String>,
    pub indices: Vec<usize>,
}

pub(crate) fn matches_connection_query(conn: &ConnectionConfig, query: &str) -> bool {
    let q = query.trim();
    if q.is_empty() {
        return true;
    }
    let host_display = conn.display_host();
    let driver_name = conn.driver.display_name();
    let driver_category = conn.driver.profile().category;
    let group_name = conn.normalized_group().unwrap_or("");
    let fields = [
        conn.name.as_str(),
        host_display.as_str(),
        conn.host.as_str(),
        conn.database.as_str(),
        conn.label.as_str(),
        display_env_label(&conn.label),
        driver_name,
        driver_category,
        group_name,
    ];
    q.split_whitespace().all(|tok| {
        fields
            .iter()
            .any(|field| !field.is_empty() && matches_search_query("", field, tok))
    })
}

fn sort_pinned_first(indices: &mut [usize], connections: &[ConnectionConfig]) {
    indices.sort_by_key(|&idx| (!connections[idx].pinned, idx));
}

pub(crate) fn build_launcher_sections(
    connections: &[ConnectionConfig],
    groups: &[String],
    filter: &LauncherGroupFilter,
    driver_filter: Option<DbDriver>,
    query: &str,
) -> Vec<LauncherSection> {
    let matches_common = |conn: &ConnectionConfig| {
        driver_filter.is_none_or(|drv| conn.driver == drv) && matches_connection_query(conn, query)
    };

    match filter {
        LauncherGroupFilter::RecentQuick => Vec::new(),
        LauncherGroupFilter::Pinned => {
            let indices: Vec<usize> = connections
                .iter()
                .enumerate()
                .filter(|(_, c)| c.pinned && matches_common(c))
                .map(|(i, _)| i)
                .collect();
            if indices.is_empty() {
                Vec::new()
            } else {
                vec![LauncherSection {
                    key: "__pinned_view__".to_string(),
                    title: String::new(),
                    is_pinned: true,
                    is_ungrouped: false,
                    group_name: None,
                    indices,
                }]
            }
        }
        LauncherGroupFilter::Ungrouped => {
            let mut indices: Vec<usize> = connections
                .iter()
                .enumerate()
                .filter(|(_, c)| c.normalized_group().is_none() && matches_common(c))
                .map(|(i, _)| i)
                .collect();
            if indices.is_empty() {
                Vec::new()
            } else {
                sort_pinned_first(&mut indices, connections);
                vec![LauncherSection {
                    key: "__ungrouped_view__".to_string(),
                    title: String::new(),
                    is_pinned: false,
                    is_ungrouped: true,
                    group_name: None,
                    indices,
                }]
            }
        }
        LauncherGroupFilter::Group(target) => {
            let mut indices: Vec<usize> = connections
                .iter()
                .enumerate()
                .filter(|(_, c)| c.normalized_group() == Some(target.as_str()) && matches_common(c))
                .map(|(i, _)| i)
                .collect();
            if indices.is_empty() {
                Vec::new()
            } else {
                sort_pinned_first(&mut indices, connections);
                vec![LauncherSection {
                    key: format!("view:{target}"),
                    title: String::new(),
                    is_pinned: false,
                    is_ungrouped: false,
                    group_name: Some(target.clone()),
                    indices,
                }]
            }
        }
        LauncherGroupFilter::All => {
            let matching: Vec<usize> = connections
                .iter()
                .enumerate()
                .filter(|(_, c)| matches_common(c))
                .map(|(i, _)| i)
                .collect();
            if matching.is_empty() {
                return Vec::new();
            }

            let pinned: Vec<usize> = matching
                .iter()
                .copied()
                .filter(|&i| connections[i].pinned)
                .collect();

            // When no custom groups exist, avoid redundant headings or duplicate cards.
            if groups.is_empty() {
                if pinned.is_empty() || pinned.len() == matching.len() {
                    return vec![LauncherSection {
                        key: "__flat__".to_string(),
                        title: String::new(),
                        is_pinned: false,
                        is_ungrouped: false,
                        group_name: None,
                        indices: matching,
                    }];
                }
                let others: Vec<usize> = matching
                    .iter()
                    .copied()
                    .filter(|&i| !connections[i].pinned)
                    .collect();
                return vec![
                    LauncherSection {
                        key: "__pinned__".to_string(),
                        title: tr("星标置顶", "Pinned").to_string(),
                        is_pinned: true,
                        is_ungrouped: false,
                        group_name: None,
                        indices: pinned,
                    },
                    LauncherSection {
                        key: "__others__".to_string(),
                        title: tr("其他连接", "Other Connections").to_string(),
                        is_pinned: false,
                        is_ungrouped: true,
                        group_name: None,
                        indices: others,
                    },
                ];
            }

            let mut sections = Vec::new();
            if !pinned.is_empty() {
                sections.push(LauncherSection {
                    key: "__pinned__".to_string(),
                    title: tr("星标置顶", "Pinned").to_string(),
                    is_pinned: true,
                    is_ungrouped: false,
                    group_name: None,
                    indices: pinned,
                });
            }

            for g in groups {
                let mut group_indices: Vec<usize> = matching
                    .iter()
                    .copied()
                    .filter(|&i| connections[i].normalized_group() == Some(g.as_str()))
                    .collect();
                if !group_indices.is_empty() {
                    sort_pinned_first(&mut group_indices, connections);
                    sections.push(LauncherSection {
                        key: format!("group:{g}"),
                        title: g.clone(),
                        is_pinned: false,
                        is_ungrouped: false,
                        group_name: Some(g.clone()),
                        indices: group_indices,
                    });
                }
            }

            let mut ungrouped: Vec<usize> = matching
                .iter()
                .copied()
                .filter(|&i| connections[i].normalized_group().is_none())
                .collect();
            if !ungrouped.is_empty() {
                sort_pinned_first(&mut ungrouped, connections);
                sections.push(LauncherSection {
                    key: "__ungrouped__".to_string(),
                    title: tr("未分组", "Ungrouped").to_string(),
                    is_pinned: false,
                    is_ungrouped: true,
                    group_name: None,
                    indices: ungrouped,
                });
            }

            sections
        }
    }
}

impl VeloDbApp {
    pub fn render_launcher(
        &self,
        t: &VeloTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if self.data.connections.is_empty()
            && self.data.connection_groups.is_empty()
            && self.data.recent_quick_connections.is_empty()
        {
            return self.render_empty_launcher(t, cx);
        }
        self.render_launcher_workspace(t, window, cx)
    }

    fn render_empty_launcher(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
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
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.connect_quick_uri(cx);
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

    fn render_launcher_workspace(
        &self,
        t: &VeloTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total_count = self.data.connections.len();
        let pinned_count = self.data.connections.iter().filter(|c| c.pinned).count();
        let recent_quick_count = self.data.recent_quick_connections.len();
        let ungrouped_count = self
            .data
            .connections
            .iter()
            .filter(|c| c.normalized_group().is_none())
            .count();

        let sections = build_launcher_sections(
            &self.data.connections,
            &self.data.connection_groups,
            &self.data.launcher_filter,
            self.data.launcher_driver_filter,
            &self.data.launcher_search,
        );

        let recent_quick_indices: Vec<usize> = match &self.data.launcher_filter {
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
        };

        let scope_total = match &self.data.launcher_filter {
            LauncherGroupFilter::All => total_count,
            LauncherGroupFilter::Pinned => pinned_count,
            LauncherGroupFilter::RecentQuick => recent_quick_count,
            LauncherGroupFilter::Ungrouped => ungrouped_count,
            LauncherGroupFilter::Group(g) => self
                .data
                .connections
                .iter()
                .filter(|c| c.normalized_group() == Some(g.as_str()))
                .count(),
        };

        // Count unique matching connections across sections
        let matched_count = match &self.data.launcher_filter {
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
    fn render_launcher_sidebar(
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
                                    .child("VeloDB"),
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
                        tr("全部连接", "All Connections"),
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
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_launcher_main(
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
                                    .gap(px(8.0))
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

    fn render_quick_driver_strip(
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

    fn render_launcher_empty_state(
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

    fn render_launcher_section(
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

    fn render_recent_quick_section(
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

    fn resolve_recent_entry(&self, idx: usize) -> (&ConnectionConfig, bool, String) {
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

    fn recent_quick_action_menu(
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
                let app_copy = app.clone();
                let dsn_copy = dsn.clone();
                let app_remove = app.clone();
                let dsn_remove = dsn.clone();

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

                    menu.min_w(px(176.0))
                        .item(PopupMenuItem::new(tr("连接数据库", "Connect")).on_click(move |_, _, cx| {
                            let _ = app_connect.update(cx, |app, cx| {
                                app.connect_with_config(cfg_connect.clone(), cx);
                            });
                        }))
                        .item(PopupMenuItem::new(tr("在新窗口连接", "Connect in New Window")).on_click({
                            let app_nw = app.clone();
                            let cfg_nw = cfg.clone();
                            move |_, _, cx| {
                                let _ = app_nw.update(cx, |app, cx| {
                                    app.open_new_window(Some(cfg_nw.clone()), cx);
                                });
                            }
                        }))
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
                        .submenu(tr("移动到分组", "Move to Group"), window, cx, move |mut sub, _, _| {
                            let app_none = app_move.clone();
                            let id_none = id_move.clone();
                            sub = sub.min_w(px(164.0)).item(
                                PopupMenuItem::new(tr("未分组", "Ungrouped"))
                                    .checked(current_group.is_none())
                                    .on_click(move |_, _, cx| {
                                        let _ = app_none.update(cx, |app, cx| {
                                            app.set_connection_group(&id_none, None, cx);
                                        });
                                    }),
                            );
                            if !groups_sub.is_empty() {
                                sub = sub.separator();
                            }
                            for g in &groups_sub {
                                let app_g = app_move.clone();
                                let id_g = id_move.clone();
                                let g_name = g.clone();
                                let checked = current_group.as_deref() == Some(g.as_str());
                                sub = sub.item(
                                    PopupMenuItem::new(g_name.clone())
                                        .checked(checked)
                                        .on_click(move |_, _, cx| {
                                            let _ = app_g.update(cx, |app, cx| {
                                                app.set_connection_group(
                                                    &id_g,
                                                    Some(g_name.clone()),
                                                    cx,
                                                );
                                            });
                                        }),
                                );
                            }
                            let app_new_g = app_move.clone();
                            sub.separator().item(
                                PopupMenuItem::new(tr("＋ 新建分组…", "+ New Group…")).on_click(
                                    move |_, window, cx| {
                                        let _ = app_new_g.update(cx, |app, cx| {
                                            app.open_new_group_modal(window, cx);
                                        });
                                    },
                                ),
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
                                if let Some(saved) = app
                                    .data
                                    .connections
                                    .iter()
                                    .find(|c| c.id == id_edit)
                                    .cloned()
                                {
                                    app.open_edit_connection_modal(saved, false, window, cx);
                                }
                            });
                        }))
                        .separator()
                        .item(PopupMenuItem::new(tr("移出最近连接", "Remove from Recent")).on_click(move |_, _, cx| {
                            let _ = app_remove.update(cx, |app, cx| {
                                app.remove_recent_quick_connection(&dsn_remove, cx);
                            });
                        }))
                } else {
                    let app_save = app.clone();
                    let dsn_save = dsn.clone();
                    menu.min_w(px(176.0))
                        .item(PopupMenuItem::new(tr("立即连接", "Connect Now")).on_click(move |_, _, cx| {
                            let _ = app_connect.update(cx, |app, cx| {
                                app.connect_with_config(cfg_connect.clone(), cx);
                            });
                        }))
                        .item(PopupMenuItem::new(tr("在新窗口连接", "Connect in New Window")).on_click({
                            let app_nw = app.clone();
                            let cfg_nw = cfg.clone();
                            move |_, _, cx| {
                                let _ = app_nw.update(cx, |app, cx| {
                                    app.open_new_window(Some(cfg_nw.clone()), cx);
                                });
                            }
                        }))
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
                        }))
                        .separator()
                        .item(PopupMenuItem::new(tr("移出最近连接", "Remove from Recent")).on_click(move |_, _, cx| {
                            let _ = app_remove.update(cx, |app, cx| {
                                app.remove_recent_quick_connection(&dsn_remove, cx);
                            });
                        }))
                }
            })
            .into_any_element()
    }

    fn render_recent_quick_card(
        &self,
        idx: usize,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entry = &self.data.recent_quick_connections[idx];
        let rel_time = entry.format_relative_time();
        let (conn, is_saved, dsn) = self.resolve_recent_entry(idx);
        let c_color = parse_hex(&conn.color).unwrap_or(if is_saved { t.accent } else { t.cyan });
        let dsn_save = dsn.clone();
        let cfg_connect = conn.clone();
        let pin_id = conn.id.clone();
        let is_pinned = is_saved && conn.pinned;
        let has_ssh = conn.ssh.as_ref().is_some_and(|s| s.enabled);
        let read_only = conn.read_only;
        let group_badge = is_saved
            .then(|| conn.normalized_group().map(str::to_string))
            .flatten();
        let card_group = SharedString::from(format!("recent-card-grp-{idx}"));
        let menu_id = SharedString::from(format!("recent-quick-card-menu-{idx}"));
        let pin_tip_theme = *t;

        div()
            .id(("recent-quick-card", idx))
            .group(card_group.clone())
            .min_w_0()
            .rounded(px(10.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .flex()
            .flex_row()
            .cursor_pointer()
            .hover(|s| {
                s.border_color(if is_saved { t.accent } else { t.cyan })
                    .bg(t.surface_1)
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.connect_with_config(cfg_connect.clone(), cx);
            }))
            .child(
                div()
                    .w(px(3.5))
                    .flex_shrink_0()
                    .bg(with_alpha(if is_saved { c_color } else { t.cyan }, 0.8)),
            )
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
                                            .when(!is_saved, |row| {
                                                row.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.cyan_soft)
                                                        .text_color(t.cyan)
                                                        .text_size(t.fs_xs())
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .child(tr("未保存", "Unsaved")),
                                                )
                                            })
                                            .when(is_saved, |row| {
                                                row.when_some(conn.display_label(), |r, label| {
                                                    r.child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(with_alpha(c_color, 0.13))
                                                            .text_color(c_color)
                                                            .text_size(t.fs_xs())
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .child(display_env_label(label).to_owned()),
                                                    )
                                                })
                                            })
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .text_color(t.text_3)
                                                    .text_size(t.fs_xs())
                                                    .child(conn.driver.display_name()),
                                            )
                                            .when(has_ssh, |row| {
                                                row.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.purple_soft)
                                                        .text_color(t.purple)
                                                        .text_size(t.fs_xs())
                                                        .child("SSH"),
                                                )
                                            })
                                            .when(read_only, |row| {
                                                row.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.amber_soft)
                                                        .text_color(t.amber)
                                                        .text_size(t.fs_xs())
                                                        .child(tr("只读", "Read-only")),
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("recent-quick-card-acts", idx))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .when(is_saved, |d| {
                                        d.child(
                                            div()
                                                .id(("recent-card-pin", idx))
                                                .w(px(24.0))
                                                .h(px(24.0))
                                                .rounded(px(6.0))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .when(!is_pinned, |p| {
                                                    p.invisible()
                                                        .group_hover(card_group.clone(), |s| {
                                                            s.visible()
                                                        })
                                                })
                                                .hover(|s| s.bg(t.surface_2))
                                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                .tooltip(move |window, cx| {
                                                    build_sidebar_tooltip(
                                                        if is_pinned {
                                                            tr("取消星标置顶", "Unpin").to_string()
                                                        } else {
                                                            tr("星标置顶", "Pin").to_string()
                                                        },
                                                        pin_tip_theme,
                                                        window,
                                                        cx,
                                                    )
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_connection_pinned(&pin_id, cx);
                                                }))
                                                .child(hgi(
                                                    if is_pinned { "star-filled" } else { "star" },
                                                    12.5,
                                                    if is_pinned { t.amber } else { t.text_3 },
                                                )),
                                        )
                                    })
                                    .when(!is_saved, |d| {
                                        d.child(
                                            div()
                                                .id(("recent-quick-card-save", idx))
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
                                                .hover(|s| {
                                                    s.bg(t.accent).text_color(gpui::white())
                                                })
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.open_save_recent_quick_modal(
                                                            &dsn_save, window, cx,
                                                        );
                                                    },
                                                ))
                                                .child(hgi("bookmark", 11.0, t.accent))
                                                .child(tr("保存", "Save")),
                                        )
                                    })
                                    .child(self.recent_quick_action_menu(
                                        menu_id,
                                        dsn,
                                        conn.clone(),
                                        is_saved,
                                        t,
                                        cx,
                                    )),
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
                                        row.child(
                                            div()
                                                .max_w(px(90.0))
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(t.surface_2)
                                                .flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .child(hgi("folder", 9.5, t.text_3))
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.text_2)
                                                        .child(grp),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_3)
                                            .child(rel_time),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_recent_quick_list_row(
        &self,
        idx: usize,
        has_bottom_border: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entry = &self.data.recent_quick_connections[idx];
        let rel_time = entry.format_relative_time();
        let (conn, is_saved, dsn) = self.resolve_recent_entry(idx);
        let c_color = parse_hex(&conn.color).unwrap_or(if is_saved { t.accent } else { t.cyan });
        let dsn_save = dsn.clone();
        let cfg_connect = conn.clone();
        let pin_id = conn.id.clone();
        let is_pinned = is_saved && conn.pinned;
        let group_badge = is_saved
            .then(|| conn.normalized_group().map(str::to_string))
            .flatten();
        let menu_id = SharedString::from(format!("recent-quick-list-menu-{idx}"));
        let pin_tip_theme = *t;

        div()
            .id(("recent-quick-row", idx))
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
            .child(if is_saved {
                div()
                    .id(("recent-row-pin", idx))
                    .w(px(22.0))
                    .h(px(22.0))
                    .rounded(px(5.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2))
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            if is_pinned {
                                tr("取消星标置顶", "Unpin").to_string()
                            } else {
                                tr("星标置顶", "Pin").to_string()
                            },
                            pin_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_connection_pinned(&pin_id, cx);
                    }))
                    .child(hgi(
                        if is_pinned { "star-filled" } else { "star" },
                        12.0,
                        if is_pinned { t.amber } else { t.text_3 },
                    ))
                    .into_any_element()
            } else {
                div()
                    .w(px(22.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hgi("clock", 12.0, t.cyan))
                    .into_any_element()
            })
            .child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(if is_saved { c_color } else { t.cyan }),
            )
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
                    .when(!is_saved, |row| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(t.cyan_soft)
                                .text_color(t.cyan)
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(tr("未保存", "Unsaved")),
                        )
                    })
                    .when(is_saved, |row| {
                        row.when_some(conn.display_label(), |r, label| {
                            r.child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(with_alpha(c_color, 0.13))
                                    .text_color(c_color)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(display_env_label(label).to_owned()),
                            )
                        })
                    }),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .px(px(6.0))
                    .py(px(1.5))
                    .rounded(px(4.0))
                    .bg(t.surface_2)
                    .text_color(t.text_2)
                    .text_size(t.fs_xs())
                    .child(conn.driver.display_name()),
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
                row.child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(110.0))
                        .px(px(6.0))
                        .py(px(2.0))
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
                        ),
                )
            })
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(rel_time),
            )
            .child(
                div()
                    .id(("recent-quick-row-acts", idx))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .when(!is_saved, |d| {
                        d.child(
                            div()
                                .id(("recent-quick-row-save", idx))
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
                                .child(tr("保存", "Save")),
                        )
                    })
                    .child(self.recent_quick_action_menu(
                        menu_id,
                        dsn,
                        conn.clone(),
                        is_saved,
                        t,
                        cx,
                    )),
            )
            .child(hgi("arrow-right", 13.0, t.text_3))
            .into_any_element()
    }

    fn connection_action_menu(
        &self,
        menu_id: SharedString,
        conn: &ConnectionConfig,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let app = cx.weak_entity();
        let conn_id = conn.id.clone();
        let is_pinned = conn.pinned;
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

                menu.min_w(px(176.0))
                    .item(PopupMenuItem::new(tr("连接数据库", "Connect")).on_click(move |_, _, cx| {
                        let _ = app_connect.update(cx, |app, cx| {
                            if let Some(cfg) = app
                                .data
                                .connections
                                .iter()
                                .find(|c| c.id == id_connect)
                                .cloned()
                            {
                                app.connect_with_config(cfg, cx);
                            }
                        });
                    }))
                    .item(PopupMenuItem::new(tr("在新窗口连接", "Connect in New Window")).on_click({
                        let app_nw = app.clone();
                        let id_nw = conn_id.clone();
                        move |_, _, cx| {
                            let _ = app_nw.update(cx, |app, cx| {
                                if let Some(cfg) = app
                                    .data
                                    .connections
                                    .iter()
                                    .find(|c| c.id == id_nw)
                                    .cloned()
                                {
                                    app.open_new_window(Some(cfg), cx);
                                }
                            });
                        }
                    }))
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
                    .submenu(tr("移动到分组", "Move to Group"), window, cx, move |mut sub, _, _| {
                        let app_none = app_move.clone();
                        let id_none = id_move.clone();
                        sub = sub.min_w(px(164.0)).item(
                            PopupMenuItem::new(tr("未分组", "Ungrouped"))
                                .checked(current_group_sub.is_none())
                                .on_click(move |_, _, cx| {
                                    let _ = app_none.update(cx, |app, cx| {
                                        app.set_connection_group(&id_none, None, cx);
                                    });
                                }),
                        );
                        if !groups_sub.is_empty() {
                            sub = sub.separator();
                        }
                        for g in &groups_sub {
                            let app_g = app_move.clone();
                            let id_g = id_move.clone();
                            let g_name = g.clone();
                            let checked = current_group_sub.as_deref() == Some(g.as_str());
                            sub = sub.item(
                                PopupMenuItem::new(g_name.clone())
                                    .checked(checked)
                                    .on_click(move |_, _, cx| {
                                        let _ = app_g.update(cx, |app, cx| {
                                            app.set_connection_group(
                                                &id_g,
                                                Some(g_name.clone()),
                                                cx,
                                            );
                                        });
                                    }),
                            );
                        }
                        let app_new_g = app_move.clone();
                        sub.separator().item(
                            PopupMenuItem::new(tr("＋ 新建分组…", "+ New Group…")).on_click(move |_, window, cx| {
                                let _ = app_new_g.update(cx, |app, cx| {
                                    app.open_new_group_modal(window, cx);
                                });
                            }),
                        )
                    })
                    .separator()
                    .item(PopupMenuItem::new(tr("复制连接 DSN", "Copy Connection DSN")).on_click(move |_, _, cx| {
                        let _ = app_dsn.update(cx, |app, cx| {
                            app.copy_connection_dsn(&id_dsn, cx);
                        });
                    }))
                    .item(PopupMenuItem::new(tr("编辑连接", "Edit Connection")).on_click(move |_, window, cx| {
                        let _ = app_edit.update(cx, |app, cx| {
                            if let Some(cfg) = app
                                .data
                                .connections
                                .iter()
                                .find(|c| c.id == id_edit)
                                .cloned()
                            {
                                app.open_edit_connection_modal(cfg, false, window, cx);
                            }
                        });
                    }))
                    .item(PopupMenuItem::new(tr("复制为新连接", "Duplicate Connection")).on_click(move |_, _, cx| {
                        let _ = app_dup.update(cx, |app, cx| {
                            app.duplicate_connection(&id_dup, cx);
                        });
                    }))
                    .separator()
                    .item(PopupMenuItem::new(tr("删除连接", "Delete Connection")).on_click(move |_, _, cx| {
                        let _ = app_del.update(cx, |app, cx| {
                            app.delete_connection(&id_del, cx);
                        });
                    }))
            })
            .into_any_element()
    }

    fn render_connection_card(
        &self,
        section_idx: usize,
        conn_idx: usize,
        show_group_badge: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let conn = &self.data.connections[conn_idx];
        let c_color = parse_hex(&conn.color).unwrap_or(t.accent);
        let connect_id = conn.id.clone();
        let pin_id = conn.id.clone();
        let is_pinned = conn.pinned;
        let has_ssh = conn.ssh.as_ref().is_some_and(|s| s.enabled);
        let read_only = conn.read_only;
        let group_badge = if show_group_badge {
            conn.normalized_group().map(str::to_string)
        } else {
            None
        };
        let card_group = SharedString::from(format!("conn-card-grp-{section_idx}-{conn_idx}"));
        let menu_id = SharedString::from(format!("conn-card-menu-{section_idx}-{conn_idx}"));
        let pin_tip_theme = *t;

        div()
            .id(("conn-card", section_idx * 10_000 + conn_idx))
            .group(card_group.clone())
            .min_w_0()
            .rounded(px(10.0))
            .bg(t.panel_bg)
            .border_1()
            .border_color(t.border)
            .overflow_hidden()
            .flex()
            .flex_row()
            .cursor_pointer()
            .hover(|s| s.border_color(t.accent).bg(t.surface_1))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(cfg) = this
                    .data
                    .connections
                    .iter()
                    .find(|c| c.id == connect_id)
                    .cloned()
                {
                    this.connect_with_config(cfg, cx);
                }
            }))
            // Left color stripe
            .child(div().w(px(3.5)).flex_shrink_0().bg(with_alpha(c_color, 0.85)))
            // Main card content
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .px(px(12.0))
                    .py(px(11.0))
                    .flex()
                    .flex_col()
                    .gap(px(9.0))
                    // Header row: icon + name/badges + actions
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
                                            .when_some(conn.display_label(), |row, label| {
                                                row.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(with_alpha(c_color, 0.13))
                                                        .text_color(c_color)
                                                        .text_size(t.fs_xs())
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .child(display_env_label(label).to_owned()),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .text_color(t.text_3)
                                                    .text_size(t.fs_xs())
                                                    .child(conn.driver.display_name()),
                                            )
                                            .when(has_ssh, |row| {
                                                row.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.purple_soft)
                                                        .text_color(t.purple)
                                                        .text_size(t.fs_xs())
                                                        .child("SSH"),
                                                )
                                            })
                                            .when(read_only, |row| {
                                                row.child(
                                                    div()
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(4.0))
                                                        .bg(t.amber_soft)
                                                        .text_color(t.amber)
                                                        .text_size(t.fs_xs())
                                                        .child(tr("只读", "Read-only")),
                                                )
                                            }),
                                    ),
                            )
                            // Actions (stop propagation so clicking star/menu does not connect)
                            .child(
                                div()
                                    .id(("conn-card-acts", section_idx * 10_000 + conn_idx))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .child(
                                        div()
                                            .id(("conn-card-pin", section_idx * 10_000 + conn_idx))
                                            .w(px(24.0))
                                            .h(px(24.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .when(!is_pinned, |d| {
                                                d.invisible().group_hover(card_group.clone(), |s| {
                                                    s.visible()
                                                })
                                            })
                                            .hover(|s| s.bg(t.surface_2))
                                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                            .tooltip(move |window, cx| {
                                                build_sidebar_tooltip(
                                                    if is_pinned {
                                                        tr("取消星标置顶", "Unpin").to_string()
                                                    } else {
                                                        tr("星标置顶", "Pin").to_string()
                                                    },
                                                    pin_tip_theme,
                                                    window,
                                                    cx,
                                                )
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.toggle_connection_pinned(&pin_id, cx);
                                            }))
                                            .child(hgi(
                                                if is_pinned { "star-filled" } else { "star" },
                                                12.5,
                                                if is_pinned { t.amber } else { t.text_3 },
                                            )),
                                    )
                                    .child(self.connection_action_menu(menu_id, conn, t, cx)),
                            ),
                    )
                    // Footer row: host + optional group badge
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
                            .when_some(group_badge, |row, grp| {
                                row.child(
                                    div()
                                        .flex_shrink_0()
                                        .max_w(px(110.0))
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
                                        ),
                                )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn render_connection_list_row(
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
        let connect_id = conn.id.clone();
        let pin_id = conn.id.clone();
        let edit_id = conn.id.clone();
        let is_pinned = conn.pinned;
        let has_ssh = conn.ssh.as_ref().is_some_and(|s| s.enabled);
        let read_only = conn.read_only;
        let group_badge = if show_group_badge {
            conn.normalized_group().map(str::to_string)
        } else {
            None
        };
        let row_group = SharedString::from(format!("conn-list-grp-{section_idx}-{conn_idx}"));
        let menu_id = SharedString::from(format!("conn-list-menu-{section_idx}-{conn_idx}"));
        let pin_tip_theme = *t;
        let edit_tip_theme = *t;

        div()
            .id(("conn-row", section_idx * 10_000 + conn_idx))
            .group(row_group.clone())
            .h(px(46.0))
            .px(px(12.0))
            .when(has_bottom_border, |d| d.border_b_1().border_color(t.border))
            .flex()
            .items_center()
            .gap(px(10.0))
            .cursor_pointer()
            .hover(|s| s.bg(t.row_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(cfg) = this
                    .data
                    .connections
                    .iter()
                    .find(|c| c.id == connect_id)
                    .cloned()
                {
                    this.connect_with_config(cfg, cx);
                }
            }))
            // Star toggle
            .child(
                div()
                    .id(("conn-row-pin", section_idx * 10_000 + conn_idx))
                    .w(px(22.0))
                    .h(px(22.0))
                    .rounded(px(5.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2))
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            if is_pinned {
                                tr("取消星标置顶", "Unpin").to_string()
                            } else {
                                tr("星标置顶", "Pin").to_string()
                            },
                            pin_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_connection_pinned(&pin_id, cx);
                    }))
                    .child(hgi(
                        if is_pinned { "star-filled" } else { "star" },
                        12.0,
                        if is_pinned { t.amber } else { t.text_3 },
                    )),
            )
            // Color dot + driver icon
            .child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .bg(c_color),
            )
            .child(db_driver_icon(conn.driver, c_color))
            // Name + badges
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
                    .when_some(conn.display_label(), |row, label| {
                        row.child(
                            div()
                                .flex_shrink_0()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(with_alpha(c_color, 0.13))
                                .text_color(c_color)
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(display_env_label(label).to_owned()),
                        )
                    }),
            )
            // Driver + flags
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        div()
                            .px(px(6.0))
                            .py(px(1.5))
                            .rounded(px(4.0))
                            .bg(t.surface_2)
                            .text_color(t.text_2)
                            .text_size(t.fs_xs())
                            .child(conn.driver.display_name()),
                    )
                    .when(has_ssh, |row| {
                        row.child(
                            div()
                                .px(px(5.0))
                                .py(px(1.5))
                                .rounded(px(4.0))
                                .bg(t.purple_soft)
                                .text_color(t.purple)
                                .text_size(t.fs_xs())
                                .child("SSH"),
                        )
                    })
                    .when(read_only, |row| {
                        row.child(
                            div()
                                .px(px(5.0))
                                .py(px(1.5))
                                .rounded(px(4.0))
                                .bg(t.amber_soft)
                                .text_color(t.amber)
                                .text_size(t.fs_xs())
                                .child(tr("只读", "Read-only")),
                        )
                    }),
            )
            // Host address
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(conn.display_host()),
            )
            // Optional group pill
            .when_some(group_badge, |row, grp| {
                row.child(
                    div()
                        .flex_shrink_0()
                        .max_w(px(120.0))
                        .px(px(6.0))
                        .py(px(2.0))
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
                        ),
                )
            })
            // Quick actions
            .child(
                div()
                    .id(("conn-row-acts", section_idx * 10_000 + conn_idx))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(3.0))
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .id(("conn-row-clone", section_idx * 10_000 + conn_idx))
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .invisible()
                            .group_hover(row_group.clone(), |s| s.visible())
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_2))
                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                            .tooltip(move |window, cx| {
                                build_sidebar_tooltip(
                                    tr("克隆连接", "Duplicate Connection").to_string(),
                                    edit_tip_theme,
                                    window,
                                    cx,
                                )
                            })
                            .on_click({
                                let clone_id = edit_id.clone();
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.duplicate_connection(&clone_id, cx);
                                })
                            })
                            .child(hgi("copy", 12.0, t.text_2)),
                    )
                    .child(
                        div()
                            .id(("conn-row-edit", section_idx * 10_000 + conn_idx))
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .invisible()
                            .group_hover(row_group.clone(), |s| s.visible())
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_2))
                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                            .tooltip(move |window, cx| {
                                build_sidebar_tooltip(
                                    tr("编辑连接", "Edit Connection").to_string(),
                                    edit_tip_theme,
                                    window,
                                    cx,
                                )
                            })
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                if let Some(cfg) = this
                                    .data
                                    .connections
                                    .iter()
                                    .find(|c| c.id == edit_id)
                                    .cloned()
                                {
                                    this.open_edit_connection_modal(cfg, false, window, cx);
                                }
                            }))
                            .child(hgi("edit", 12.5, t.text_2)),
                    )
                    .child(self.connection_action_menu(menu_id, conn, t, cx)),
            )
            .child(hgi("arrow-right", 13.0, t.text_3))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::adapter::SslMode;

    fn make_conn(
        id: &str,
        name: &str,
        driver: DbDriver,
        host: &str,
        label: &str,
        group: Option<&str>,
        pinned: bool,
    ) -> ConnectionConfig {
        ConnectionConfig {
            id: id.into(),
            driver,
            name: name.into(),
            env: "custom".into(),
            label: label.into(),
            color: "#3b82f6".into(),
            host: host.into(),
            port: driver.default_port(),
            database: "app".into(),
            username: "root".into(),
            password: String::new(),
            file_path: None,
            driver_uri: None,
            ssl_mode: SslMode::Prefer,
            ssh: None,
            read_only: false,
            mcp_allowed: true,
            group: group.map(str::to_string),
            pinned,
        }
    }

    #[test]
    fn launcher_sections_group_and_pin_connections_cleanly() {
        let conns = vec![
            make_conn("1", "orders-prod", DbDriver::Postgres, "10.0.0.1", "生产", Some("核心业务"), true),
            make_conn("2", "users-prod", DbDriver::Mysql, "10.0.0.2", "生产", Some("核心业务"), false),
            make_conn("3", "analytics", DbDriver::Clickhouse, "10.0.0.3", "数仓", Some("分析"), false),
            make_conn("4", "local-dev", DbDriver::Sqlite, "", "本地", None, false),
        ];
        let groups = vec!["核心业务".to_string(), "空分组".to_string(), "分析".to_string()];

        let all = build_launcher_sections(&conns, &groups, &LauncherGroupFilter::All, None, "");
        let titles: Vec<&str> = all.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, vec!["星标置顶", "核心业务", "分析", "未分组"]);
        assert_eq!(all[0].indices, vec![0]);
        assert_eq!(all[1].indices, vec![0, 1]);
        assert_eq!(all[2].indices, vec![2]);
        assert_eq!(all[3].indices, vec![3]);

        // Specific group view returns flat list without duplicate section heading
        let core = build_launcher_sections(
            &conns,
            &groups,
            &LauncherGroupFilter::Group("核心业务".into()),
            None,
            "",
        );
        assert_eq!(core.len(), 1);
        assert!(core[0].title.is_empty());
        assert_eq!(core[0].indices, vec![0, 1]);

        // Search + driver filter combine cleanly
        let filtered = build_launcher_sections(
            &conns,
            &groups,
            &LauncherGroupFilter::All,
            Some(DbDriver::Mysql),
            "prod",
        );
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].title, "核心业务");
        assert_eq!(filtered[0].indices, vec![1]);
    }

    #[test]
    fn launcher_without_groups_avoids_duplicate_pinned_cards() {
        let conns = vec![
            make_conn("1", "alpha", DbDriver::Postgres, "127.0.0.1", "本地", None, true),
            make_conn("2", "beta", DbDriver::Mysql, "127.0.0.1", "本地", None, false),
        ];
        let sections = build_launcher_sections(&conns, &[], &LauncherGroupFilter::All, None, "");
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].title, "星标置顶");
        assert_eq!(sections[0].indices, vec![0]);
        assert_eq!(sections[1].title, "其他连接");
        assert_eq!(sections[1].indices, vec![1]);
    }

    #[test]
    fn launcher_search_matches_name_host_label_group_and_driver() {
        let conn = make_conn(
            "1",
            "billing-main",
            DbDriver::Postgres,
            "db.internal.prod",
            "生产环境",
            Some("支付组"),
            false,
        );
        assert!(matches_connection_query(&conn, "billing"));
        assert!(matches_connection_query(&conn, "internal.prod"));
        assert!(matches_connection_query(&conn, "生产"));
        assert!(matches_connection_query(&conn, "支付"));
        assert!(matches_connection_query(&conn, "postgres"));
        assert!(!matches_connection_query(&conn, "mongodb"));
    }
}
