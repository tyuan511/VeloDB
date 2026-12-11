use std::path::PathBuf;

use gpui::{
    div, img, prelude::*, px, Anchor, AnyElement, Context, ParentElement, SharedString, Styled,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::input::Input;
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::scroll::ScrollableElement;
use velodeck_core::i18n::tr;
use velodeck_core::storage::FileProtocol;

use super::build_sidebar_tooltip;
use crate::ui::app::VeloDbApp;
use crate::ui::file_icons::material_icon_element;
use crate::ui::icons::{app_icon, hgi};
use crate::ui::kit::{badge_pill, mini_progress_bar, small_action_btn};
use crate::ui::state::{ResolvedSidebarMode, SidebarPaneMode, TabKind};
use crate::ui::theme::{parse_hex, VeloTheme};
use velodeck_ssh::ssh::ServerTelemetry;

impl VeloDbApp {
    pub fn render_unified_sidebar(
        &mut self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total_count = self.data.connections.len()
            + self.data.ssh_resources.len()
            + self.data.object_storage_resources.len();
        let resolved = self.effective_sidebar_mode();

        let body = match resolved {
            ResolvedSidebarMode::Outline => self.render_sidebar_outline_body(t, cx),
            ResolvedSidebarMode::Resources => {
                if self.is_home_view() {
                    self.render_launcher_sidebar_body(t, cx)
                } else {
                    self.render_unified_resources_body(t, cx)
                }
            }
        };

        div()
            .size_full()
            .bg(t.sidebar_bg)
            .border_r_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .min_h_0()
            .child(self.render_unified_sidebar_header(total_count, resolved, t, cx))
            .child(body)
            .into_any_element()
    }

    fn render_unified_sidebar_header(
        &self,
        total_count: usize,
        resolved: ResolvedSidebarMode,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let left_slot: AnyElement = if self.data.is_connected {
            let res_active = resolved == ResolvedSidebarMode::Resources;
            let outline_active = resolved == ResolvedSidebarMode::Outline;
            div()
                .flex()
                .items_center()
                .p(px(2.0))
                .rounded(px(7.0))
                .bg(t.surface_2)
                .border_1()
                .border_color(t.border)
                .gap(px(2.0))
                .child(
                    div()
                        .id("unified-sb-mode-res")
                        .h(px(22.0))
                        .px(px(8.0))
                        .rounded(px(5.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor_pointer()
                        .bg(if res_active {
                            t.panel_bg
                        } else {
                            gpui::transparent_black()
                        })
                        .when(res_active, |d| d.shadow_sm())
                        .text_size(t.fs_xs())
                        .font_weight(if res_active {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .text_color(if res_active { t.text_1 } else { t.text_2 })
                        .hover(|s| {
                            if res_active {
                                s
                            } else {
                                s.text_color(t.text_1)
                            }
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.data.sidebar_mode = SidebarPaneMode::Resources;
                            this.notify_sidebar(cx);
                            cx.notify();
                        }))
                        .child(hgi(
                            "layers",
                            11.5,
                            if res_active { t.accent } else { t.text_3 },
                        ))
                        .child(tr("资源", "Resources")),
                )
                .child(
                    div()
                        .id("unified-sb-mode-outline")
                        .h(px(22.0))
                        .px(px(8.0))
                        .rounded(px(5.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor_pointer()
                        .bg(if outline_active {
                            t.panel_bg
                        } else {
                            gpui::transparent_black()
                        })
                        .when(outline_active, |d| d.shadow_sm())
                        .text_size(t.fs_xs())
                        .font_weight(if outline_active {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                        .text_color(if outline_active { t.text_1 } else { t.text_2 })
                        .hover(|s| {
                            if outline_active {
                                s
                            } else {
                                s.text_color(t.text_1)
                            }
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.data.sidebar_mode = SidebarPaneMode::Outline;
                            this.notify_sidebar(cx);
                            cx.notify();
                        }))
                        .child(hgi(
                            "database",
                            11.5,
                            if outline_active { t.accent } else { t.text_3 },
                        ))
                        .child(tr("大纲", "Outline")),
                )
                .into_any_element()
        } else {
            div()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(7.0))
                .child(
                    div()
                        .w(px(19.0))
                        .h(px(19.0))
                        .rounded(px(5.0))
                        .overflow_hidden()
                        .flex_shrink_0()
                        .child(img(app_icon()).w(px(19.0)).h(px(19.0))),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(t.fs_md())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_1)
                        .child("VeloDeck"),
                )
                .child(
                    div()
                        .px(px(6.0))
                        .py(px(1.0))
                        .rounded(px(999.0))
                        .bg(t.surface_2)
                        .text_size(t.fs_xs())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(t.text_3)
                        .child(total_count.to_string()),
                )
                .into_any_element()
        };

        let app = cx.weak_entity();
        let item_fs = t.fs_sm();
        let item_text = t.text_1;
        let db_col = t.accent;
        let ssh_col = t.cyan;
        let s3_col = t.amber;
        let term_col = t.green;
        let muted_col = t.text_2;
        let new_tip_theme = *t;

        div()
            .h(px(38.0))
            .flex_shrink_0()
            .px(px(10.0))
            .bg(t.surface_1)
            .border_b_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(left_slot)
            .child(
                div()
                    .id("unified-sb-new-wrap")
                    .flex_shrink_0()
                    .tooltip_show_delay(super::SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            tr("新建资源或会话", "New Resource or Session").to_string(),
                            new_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .child(
                        Button::new("unified-sb-new-menu")
                            .ghost()
                            .compact()
                            .w(px(24.0))
                            .h(px(24.0))
                            .p_0()
                            .rounded(px(6.0))
                            .child(hgi("plus", 13.5, t.text_2))
                            .dropdown_menu_with_anchor(Anchor::TopRight, move |menu, _, _| {
                                let app_db = app.clone();
                                let app_ssh = app.clone();
                                let app_s3 = app.clone();
                                let app_term = app.clone();
                                let app_files = app.clone();
                                let app_grp = app.clone();
                                menu.min_w(px(176.0))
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
                                                app.open_new_connection_modal(window, cx);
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
                                                app.open_new_ssh_host_modal(window, cx);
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
                                                app.open_new_s3_modal(window, cx);
                                            });
                                        }),
                                    )
                                    .separator()
                                    .item(
                                        PopupMenuItem::element(move |_, _| {
                                            div()
                                                .h(px(26.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .text_size(item_fs)
                                                .text_color(item_text)
                                                .child(hgi("terminal", 12.5, term_col))
                                                .child(tr("新建本地终端", "New Local Terminal"))
                                        })
                                        .on_click(move |_, window, cx| {
                                            let _ = app_term.update(cx, |app, cx| {
                                                app.open_local_terminal_tab(None, window, cx);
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
                                                .child(hgi("folder", 12.5, s3_col))
                                                .child(tr("打开文件管理", "Open File Manager"))
                                        })
                                        .on_click(move |_, window, cx| {
                                            let _ = app_files.update(cx, |app, cx| {
                                                app.open_local_files_tab(None, window, cx);
                                            });
                                        }),
                                    )
                                    .separator()
                                    .item(
                                        PopupMenuItem::element(move |_, _| {
                                            div()
                                                .h(px(26.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .text_size(item_fs)
                                                .text_color(item_text)
                                                .child(hgi("folder-plus", 12.5, muted_col))
                                                .child(tr("新建资源分组", "New Resource Group"))
                                        })
                                        .on_click(move |_, window, cx| {
                                            let _ = app_grp.update(cx, |app, cx| {
                                                app.open_new_group_modal(window, cx);
                                            });
                                        }),
                                    )
                            }),
                    ),
            )
            .into_any_element()
    }

    fn unified_section_header(
        &self,
        id: &'static str,
        key: &'static str,
        label: String,
        collapsed: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key_str = key.to_string();
        div()
            .id(id)
            .px(px(10.0))
            .pt(px(10.0))
            .pb(px(4.0))
            .flex()
            .items_center()
            .gap(px(4.0))
            .cursor_pointer()
            .text_color(t.text_3)
            .hover(|s| s.text_color(t.text_2))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.data.unified_sidebar_collapsed.remove(&key_str) {
                    this.data
                        .unified_sidebar_collapsed
                        .insert(key_str.clone());
                }
                this.notify_sidebar(cx);
                cx.notify();
            }))
            .child(hgi(
                if collapsed {
                    "arrow-right"
                } else {
                    "arrow-down"
                },
                10.5,
                t.text_3,
            ))
            .child(
                div()
                    .text_size(t.fs_xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(label),
            )
            .into_any_element()
    }

    fn render_unified_resources_body(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_tab = self.active_tab();
        let active_kind = active_tab.map(|tab| tab.kind);
        let active_is_fm = active_kind.is_some_and(TabKind::is_file_manager);
        let active_is_term = active_kind.is_some_and(TabKind::is_terminal);
        let active_proto = active_tab.and_then(|tab| tab.file_protocol);
        let active_file_res_id = active_tab.and_then(|tab| tab.file_resource_id.clone());
        let active_ssh_id = active_tab.and_then(|tab| tab.ssh_resource_id.clone());
        let active_tab_is_db =
            !self.is_home_view() && active_kind.is_some_and(|k| !k.is_non_db_workspace());

        let filter_q = self.data.fm_sidebar_filter.trim().to_ascii_lowercase();
        let is_searching = !filter_q.is_empty();

        let filtered_db: Vec<_> = self
            .data
            .connections
            .iter()
            .filter(|c| {
                filter_q.is_empty()
                    || c.name.to_ascii_lowercase().contains(&filter_q)
                    || c.display_host().to_ascii_lowercase().contains(&filter_q)
                    || c.driver.display_name().to_ascii_lowercase().contains(&filter_q)
            })
            .cloned()
            .collect();

        let filtered_ssh: Vec<_> = self
            .data
            .ssh_resources
            .iter()
            .filter(|h| {
                filter_q.is_empty()
                    || h.display_title().to_ascii_lowercase().contains(&filter_q)
                    || h.endpoint().to_ascii_lowercase().contains(&filter_q)
            })
            .cloned()
            .collect();

        let filtered_s3: Vec<_> = self
            .data
            .object_storage_resources
            .iter()
            .filter(|s| {
                filter_q.is_empty()
                    || s.display_title().to_ascii_lowercase().contains(&filter_q)
                    || s.endpoint_summary().to_ascii_lowercase().contains(&filter_q)
            })
            .cloned()
            .collect();

        let local_bookmarks = collect_local_bookmarks();

        let active_term = active_is_term
            .then(|| self.active_terminal_view().cloned())
            .flatten();
        let active_telemetry = active_term
            .as_ref()
            .and_then(|tv| tv.read(cx).active_telemetry(cx));
        let active_rules: Vec<_> = if active_is_term {
            self.data
                .port_forwards
                .iter()
                .filter(|r| self.data.active_tunnel_ids.contains(&r.id))
                .cloned()
                .collect()
        } else {
            Vec::new()
        };
        let filtered_snippets: Vec<_> = if active_is_term {
            self.data
                .shell_snippets
                .iter()
                .filter(|s| {
                    filter_q.is_empty()
                        || s.name.to_ascii_lowercase().contains(&filter_q)
                        || s.command.to_ascii_lowercase().contains(&filter_q)
                })
                .take(12)
                .cloned()
                .collect()
        } else {
            Vec::new()
        };

        let db_collapsed =
            !is_searching && self.data.unified_sidebar_collapsed.contains("db");
        let ssh_collapsed =
            !is_searching && self.data.unified_sidebar_collapsed.contains("ssh");
        let s3_collapsed =
            !is_searching && self.data.unified_sidebar_collapsed.contains("s3");
        let local_collapsed =
            !is_searching && self.data.unified_sidebar_collapsed.contains("local");
        let snip_collapsed =
            !is_searching && self.data.unified_sidebar_collapsed.contains("snippets");

        let active_conn_id = self.data.active_conn.as_ref().map(|c| c.id.clone());

        let filter_box = div()
            .px(px(10.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(t.border)
            .child(
                div()
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(hgi("search", 11.5, t.text_3))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.fm_sidebar_filter_input)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(px(22.0))
                                .text_size(t.fs_xs()),
                        ),
                    )
                    .when(!self.data.fm_sidebar_filter.is_empty(), |box_d| {
                        box_d.child(
                            div()
                                .id("uni-sb-filter-clear")
                                .w(px(16.0))
                                .h(px(16.0))
                                .rounded(px(4.0))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_2))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.data.fm_sidebar_filter.clear();
                                    this.fm_sidebar_filter_input
                                        .update(cx, |s, cx| s.set_value("", window, cx));
                                    this.notify_sidebar(cx);
                                    cx.notify();
                                }))
                                .child(hgi("cancel", 10.0, t.text_3)),
                        )
                    }),
            );

        let body = div()
            .id("unified-resources-sidebar-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .pb(px(12.0))
            .flex()
            .flex_col()
            .when_some(active_telemetry, |d, tele| {
                d.child(render_terminal_telemetry_card(tele, t))
            })
            // Databases section
            .child(self.unified_section_header(
                "uni-sec-db",
                "db",
                format!("{} ({})", tr("数据库", "DATABASES"), filtered_db.len()),
                db_collapsed,
                t,
                cx,
            ))
            .when(!db_collapsed, |d| {
                d.children(filtered_db.iter().enumerate().map(|(i, conn)| {
                    let conn_open = conn.clone();
                    let conn_edit = conn.clone();
                    let is_connected_here =
                        self.data.is_connected && active_conn_id.as_deref() == Some(conn.id.as_str());
                    let is_cur = is_connected_here && active_tab_is_db;
                    let c_color = parse_hex(&conn.color).unwrap_or(t.accent);
                    let row_group = SharedString::from(format!("uni-sb-db-grp-{i}"));

                    div()
                        .id(("uni-sb-db", i))
                        .group(row_group.clone())
                        .relative()
                        .mx(px(8.0))
                        .px(px(8.0))
                        .py(px(5.5))
                        .rounded(px(6.0))
                        .bg(if is_cur {
                            t.row_selected
                        } else {
                            gpui::transparent_black()
                        })
                        .cursor_pointer()
                        .hover(|s| if is_cur { s } else { s.bg(t.row_hover) })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.focus_or_connect_db(conn_open.clone(), window, cx);
                        }))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .when(is_cur, |row| {
                            row.child(
                                div()
                                    .absolute()
                                    .left(px(1.5))
                                    .top(px(5.0))
                                    .bottom(px(5.0))
                                    .w(px(2.5))
                                    .rounded_full()
                                    .bg(c_color),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(7.0))
                                .child(hgi("database", 13.0, c_color))
                                .when(is_connected_here, |row| {
                                    row.child(
                                        div()
                                            .size(px(6.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(t.green),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(t.fs_sm())
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(t.text_1)
                                                .child(conn.name.clone()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(conn.display_host()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id(("uni-sb-db-edit", i))
                                .w(px(22.0))
                                .h(px(22.0))
                                .rounded(px(4.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .invisible()
                                .group_hover(row_group, |s| s.visible())
                                .hover(|s| s.bg(t.surface_2))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_edit_connection_modal(
                                        conn_edit.clone(),
                                        false,
                                        window,
                                        cx,
                                    );
                                }))
                                .child(hgi("edit", 11.0, t.text_3)),
                        )
                }))
                .when(filtered_db.is_empty(), |d| {
                    d.child(empty_sidebar_hint(
                        if self.data.connections.is_empty() {
                            tr("暂无已保存数据库", "No saved databases yet")
                        } else {
                            tr("无匹配数据库", "No matching databases")
                        },
                        t,
                    ))
                })
            })
            // SSH Hosts section
            .child(self.unified_section_header(
                "uni-sec-ssh",
                "ssh",
                format!("{} ({})", tr("SSH 主机", "SSH HOSTS"), filtered_ssh.len()),
                ssh_collapsed,
                t,
                cx,
            ))
            .when(!ssh_collapsed, |d| {
                d.children(filtered_ssh.iter().enumerate().map(|(i, host)| {
                    let host_click = host.clone();
                    let host_term = host.clone();
                    let host_files = host.clone();
                    let host_edit = host.clone();
                    let is_term_here = active_ssh_id.as_deref() == Some(host.id.as_str());
                    let is_sftp_here = active_proto == Some(FileProtocol::Sftp)
                        && active_file_res_id.as_deref() == Some(host.id.as_str());
                    let is_cur = is_term_here || is_sftp_here;
                    let is_live = self.has_live_ssh_control(&host.id, cx);
                    let row_group = SharedString::from(format!("uni-sb-ssh-grp-{i}"));

                    div()
                        .id(("uni-sb-ssh", i))
                        .group(row_group.clone())
                        .relative()
                        .mx(px(8.0))
                        .px(px(8.0))
                        .py(px(5.5))
                        .rounded(px(6.0))
                        .bg(if is_cur {
                            t.row_selected
                        } else {
                            gpui::transparent_black()
                        })
                        .cursor_pointer()
                        .hover(|s| if is_cur { s } else { s.bg(t.row_hover) })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if active_is_fm {
                                this.switch_or_open_sftp_files(host_click.clone(), None, window, cx);
                            } else {
                                this.open_ssh_tab(host_click.clone(), window, cx);
                            }
                        }))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .when(is_cur, |row| {
                            row.child(
                                div()
                                    .absolute()
                                    .left(px(1.5))
                                    .top(px(5.0))
                                    .bottom(px(5.0))
                                    .w(px(2.5))
                                    .rounded_full()
                                    .bg(t.cyan),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(7.0))
                                .child(hgi("server", 13.0, t.cyan))
                                .when(is_live, |row| {
                                    row.child(
                                        div()
                                            .size(px(6.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(t.green),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(5.0))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(t.fs_sm())
                                                        .font_weight(gpui::FontWeight::MEDIUM)
                                                        .text_color(t.text_1)
                                                        .child(host.display_title().to_owned()),
                                                )
                                                .when(is_live && active_is_fm, |row| {
                                                    row.child(badge_pill(
                                                        tr("复用", "Live"),
                                                        t.green_soft,
                                                        t.green,
                                                        t,
                                                    ))
                                                }),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(host.endpoint()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .invisible()
                                .group_hover(row_group, |s| s.visible())
                                .child(
                                    div()
                                        .id(("uni-sb-ssh-term", i))
                                        .w(px(20.0))
                                        .h(px(20.0))
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(t.surface_2))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_ssh_tab(host_term.clone(), window, cx);
                                        }))
                                        .child(hgi("terminal", 11.0, t.green)),
                                )
                                .child(
                                    div()
                                        .id(("uni-sb-ssh-files", i))
                                        .w(px(20.0))
                                        .h(px(20.0))
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(t.surface_2))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_sftp_files_tab(
                                                host_files.clone(),
                                                None,
                                                window,
                                                cx,
                                            );
                                        }))
                                        .child(hgi("folder", 11.0, t.amber)),
                                )
                                .child(
                                    div()
                                        .id(("uni-sb-ssh-edit", i))
                                        .w(px(20.0))
                                        .h(px(20.0))
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .hover(|s| s.bg(t.surface_2))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_edit_ssh_host_modal(&host_edit, window, cx);
                                        }))
                                        .child(hgi("edit", 11.0, t.text_3)),
                                ),
                        )
                }))
                .when(filtered_ssh.is_empty(), |d| {
                    d.child(empty_sidebar_hint(
                        if self.data.ssh_resources.is_empty() {
                            tr("暂无已保存 SSH 主机", "No saved SSH hosts yet")
                        } else {
                            tr("无匹配 SSH 主机", "No matching SSH hosts")
                        },
                        t,
                    ))
                })
            })
            // Object Storage (S3) section
            .child(self.unified_section_header(
                "uni-sec-s3",
                "s3",
                format!(
                    "{} ({})",
                    tr("对象存储 (S3)", "OBJECT STORAGE"),
                    filtered_s3.len()
                ),
                s3_collapsed,
                t,
                cx,
            ))
            .when(!s3_collapsed, |d| {
                d.children(filtered_s3.iter().enumerate().map(|(i, store)| {
                    let store_open = store.clone();
                    let store_edit = store.clone();
                    let is_cur = active_proto == Some(FileProtocol::S3)
                        && active_file_res_id.as_deref() == Some(store.id.as_str());
                    let row_group = SharedString::from(format!("uni-sb-s3-grp-{i}"));
                    div()
                        .id(("uni-sb-s3", i))
                        .group(row_group.clone())
                        .relative()
                        .mx(px(8.0))
                        .px(px(8.0))
                        .py(px(5.5))
                        .rounded(px(6.0))
                        .bg(if is_cur {
                            t.row_selected
                        } else {
                            gpui::transparent_black()
                        })
                        .cursor_pointer()
                        .hover(|s| if is_cur { s } else { s.bg(t.row_hover) })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.switch_or_open_s3_files(store_open.clone(), window, cx);
                        }))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .when(is_cur, |row| {
                            row.child(
                                div()
                                    .absolute()
                                    .left(px(1.5))
                                    .top(px(5.0))
                                    .bottom(px(5.0))
                                    .w(px(2.5))
                                    .rounded_full()
                                    .bg(t.amber),
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .items_center()
                                .gap(px(7.0))
                                .child(hgi("bucket", 13.0, t.amber))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(t.fs_sm())
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(t.text_1)
                                                .child(store.display_title().to_owned()),
                                        )
                                        .child(
                                            div()
                                                .truncate()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(store.endpoint_summary()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id(("uni-sb-s3-edit", i))
                                .w(px(22.0))
                                .h(px(22.0))
                                .rounded(px(4.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .invisible()
                                .group_hover(row_group, |s| s.visible())
                                .hover(|s| s.bg(t.surface_2))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_edit_s3_modal(&store_edit, window, cx);
                                }))
                                .child(hgi("edit", 11.0, t.text_3)),
                        )
                }))
                .when(filtered_s3.is_empty(), |d| {
                    d.child(empty_sidebar_hint(
                        if self.data.object_storage_resources.is_empty() {
                            tr("暂无已配置 S3 存储桶", "No S3 buckets configured")
                        } else {
                            tr("无匹配 S3 存储桶", "No matching S3 buckets")
                        },
                        t,
                    ))
                })
            })
            // Local Workspace section (Local Terminal + Local Directory Bookmarks)
            .child(self.unified_section_header(
                "uni-sec-local",
                "local",
                tr("本地工作区", "LOCAL WORKSPACE").to_string(),
                local_collapsed,
                t,
                cx,
            ))
            .when(!local_collapsed, |d| {
                let term_cur = active_kind == Some(TabKind::LocalTerminal);
                d.child(
                    div()
                        .id("uni-sb-local-term")
                        .relative()
                        .mx(px(8.0))
                        .px(px(8.0))
                        .py(px(5.5))
                        .rounded(px(6.0))
                        .bg(if term_cur {
                            t.row_selected
                        } else {
                            gpui::transparent_black()
                        })
                        .cursor_pointer()
                        .hover(|s| if term_cur { s } else { s.bg(t.row_hover) })
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_local_terminal_tab(None, window, cx);
                        }))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(term_cur, |row| {
                            row.child(
                                div()
                                    .absolute()
                                    .left(px(1.5))
                                    .top(px(5.0))
                                    .bottom(px(5.0))
                                    .w(px(2.5))
                                    .rounded_full()
                                    .bg(t.green),
                            )
                        })
                        .child(hgi("terminal", 13.0, t.green))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.text_1)
                                .child(tr("本地终端", "Local Terminal")),
                        )
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child("⌘⌥T"),
                        ),
                )
                .children(local_bookmarks.into_iter().enumerate().map(|(i, (id, label, path))| {
                    let is_cur = active_proto == Some(FileProtocol::Local)
                        && active_file_res_id.as_deref() == Some(id);
                    let icon_key = match id {
                        "local-home" => "folder-home",
                        "local-desktop" => "folder-desktop",
                        "local-downloads" => "folder-download",
                        "local-documents" => "folder-docs",
                        _ => "folder-open",
                    };
                    let path_str = path.to_string_lossy().into_owned();
                    let open_path = path.clone();
                    let title = label.to_owned();
                    div()
                        .id(("uni-sb-local", i))
                        .relative()
                        .mx(px(8.0))
                        .px(px(8.0))
                        .py(px(5.5))
                        .rounded(px(6.0))
                        .bg(if is_cur {
                            t.row_selected
                        } else {
                            gpui::transparent_black()
                        })
                        .cursor_pointer()
                        .hover(|s| if is_cur { s } else { s.bg(t.row_hover) })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.switch_or_open_local_files(id, &title, open_path.clone(), window, cx);
                        }))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(is_cur, |row| {
                            row.child(
                                div()
                                    .absolute()
                                    .left(px(1.5))
                                    .top(px(5.0))
                                    .bottom(px(5.0))
                                    .w(px(2.5))
                                    .rounded_full()
                                    .bg(t.green),
                            )
                        })
                        .child(material_icon_element(icon_key, 15.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(t.fs_sm())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.text_1)
                                        .child(label),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(path_str),
                                ),
                        )
                }))
            })
            // Active Tunnels (when Terminal tab active and tunnels running)
            .when(!active_rules.is_empty(), |d| {
                d.child(
                    div()
                        .px(px(12.0))
                        .pt(px(12.0))
                        .pb(px(4.0))
                        .text_size(t.fs_xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_3)
                        .child(tr("活动隧道", "ACTIVE TUNNELS")),
                )
                .children(active_rules.into_iter().enumerate().map(|(i, rule)| {
                    let rule_id = rule.id.clone();
                    let rule_summary = rule.summary();
                    div()
                        .id(("uni-sb-tun", i))
                        .mx(px(8.0))
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_1)
                                        .child(rule.name),
                                )
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(t.fs_xs())
                                        .text_color(t.green)
                                        .child(rule_summary),
                                ),
                        )
                        .child(
                            small_action_btn(("uni-sb-tun-stop", i), tr("停", "Stop"), t)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.stop_port_forward(&rule_id, cx);
                                })),
                        )
                }))
            })
            // Shell Snippets (when Terminal tab active)
            .when(!filtered_snippets.is_empty(), |d| {
                d.child(self.unified_section_header(
                    "uni-sec-snips",
                    "snippets",
                    format!("{} ({})", tr("命令片段", "SNIPPETS"), filtered_snippets.len()),
                    snip_collapsed,
                    t,
                    cx,
                ))
                .when(!snip_collapsed, |d| {
                    d.children(filtered_snippets.into_iter().enumerate().map(|(i, snip)| {
                        let payload = snip.payload();
                        let tv = active_term.clone();
                        div()
                            .id(("uni-sb-snip", i))
                            .mx(px(8.0))
                            .px(px(8.0))
                            .py(px(4.5))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.row_hover))
                            .on_click(move |_, _, cx| {
                                if let Some(view) = &tv {
                                    view.update(cx, |v, cx| v.write_to_focused(&payload, cx));
                                }
                            })
                            .child(
                                div()
                                    .truncate()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .child(snip.name),
                            )
                    }))
                })
            });

        div()
            .flex_1()
            .w_full()
            .min_h_0()
            .flex()
            .flex_col()
            .child(filter_box)
            .child(body)
            .into_any_element()
    }
}

fn empty_sidebar_hint(label: &'static str, t: &VeloTheme) -> AnyElement {
    div()
        .px(px(14.0))
        .py(px(6.0))
        .text_size(t.fs_xs())
        .text_color(t.text_3)
        .child(label)
        .into_any_element()
}

fn render_terminal_telemetry_card(tele: ServerTelemetry, t: &VeloTheme) -> AnyElement {
    let mem_text = if tele.mem_total_mb > 0 {
        format!("{}/{} MB", tele.mem_used_mb, tele.mem_total_mb)
    } else {
        "—".to_owned()
    };
    let mem_pct = if tele.mem_total_mb > 0 {
        (tele.mem_used_mb as f32 / tele.mem_total_mb as f32) * 100.0
    } else {
        0.0
    };
    div()
        .mx(px(10.0))
        .mt(px(8.0))
        .p(px(9.0))
        .rounded(px(8.0))
        .bg(t.panel_bg)
        .border_1()
        .border_color(t.border)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_size(t.fs_xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_2)
                        .child(tr("主机状态", "Host Telemetry")),
                )
                .child(badge_pill(
                    format!("{} ms", tele.latency_ms),
                    t.green_soft,
                    t.green,
                    t,
                )),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(t.fs_xs())
                        .child(div().text_color(t.text_3).child("CPU"))
                        .child(div().text_color(t.text_1).child(format!("{}%", tele.cpu_pct))),
                )
                .child(mini_progress_bar(tele.cpu_pct as f32, t)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(t.fs_xs())
                        .child(div().text_color(t.text_3).child(tr("内存", "Memory")))
                        .child(div().text_color(t.text_1).child(mem_text)),
                )
                .when(tele.mem_total_mb > 0, |col| {
                    col.child(mini_progress_bar(mem_pct, t))
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(3.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .text_size(t.fs_xs())
                        .child(div().text_color(t.text_3).child(tr("磁盘", "Disk")))
                        .child(
                            div()
                                .text_color(t.text_1)
                                .child(format!("{}% ({})", tele.disk_pct, tele.disk_used)),
                        ),
                )
                .child(mini_progress_bar(tele.disk_pct as f32, t)),
        )
        .when(!tele.load_avg.is_empty(), |card| {
            card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(t.fs_xs())
                    .child(div().text_color(t.text_3).child("Load"))
                    .child(
                        div()
                            .truncate()
                            .text_color(t.text_2)
                            .child(tele.load_avg.clone()),
                    ),
            )
        })
        .when(!tele.uptime.is_empty(), |card| {
            card.child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(t.fs_xs())
                    .child(div().text_color(t.text_3).child("Uptime"))
                    .child(
                        div()
                            .truncate()
                            .text_color(t.text_2)
                            .child(tele.uptime.clone()),
                    ),
            )
        })
        .into_any_element()
}

fn collect_local_bookmarks() -> Vec<(&'static str, &'static str, PathBuf)> {
    let candidates: [(&'static str, &'static str, Option<PathBuf>); 4] = [
        ("local-home", tr("主目录", "Home"), dirs::home_dir()),
        ("local-desktop", tr("桌面", "Desktop"), dirs::desktop_dir()),
        (
            "local-downloads",
            tr("下载", "Downloads"),
            dirs::download_dir(),
        ),
        (
            "local-documents",
            tr("文稿", "Documents"),
            dirs::document_dir(),
        ),
    ];
    let mut out = Vec::new();
    for (id, label, opt) in candidates {
        if let Some(p) = opt {
            if p.exists() {
                out.push((id, label, p));
            }
        }
    }
    if out.is_empty() {
        out.push(("local-root", tr("根目录", "Root"), PathBuf::from("/")));
    }
    out
}
