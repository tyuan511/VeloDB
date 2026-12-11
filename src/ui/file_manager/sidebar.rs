use std::path::PathBuf;

use gpui::{div, prelude::*, px, AnyElement, Context, MouseButton, ParentElement, SharedString, Styled};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement;
use velodeck_core::i18n::tr;
use velodeck_core::storage::FileProtocol;

use crate::ui::app::VeloDbApp;
use crate::ui::file_icons::material_icon_element;
use crate::ui::icons::hgi;
use crate::ui::kit::{badge_pill, small_action_btn};
use crate::ui::theme::{with_alpha, VeloTheme};

impl VeloDbApp {
    pub(in crate::ui) fn render_file_manager_sidebar(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sidebar_w = self.data.settings.sidebar_width.clamp(180.0, 520.0);
        let resizing = self.data.sidebar_resizing;
        let active_tab = self.active_tab();
        let active_proto = active_tab.and_then(|tab| tab.file_protocol);
        let active_resource_id = active_tab.and_then(|tab| tab.file_resource_id.clone());
        let filter_q = self.data.fm_sidebar_filter.trim().to_ascii_lowercase();

        let local_bookmarks = collect_local_bookmarks();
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

        let header = div()
            .px(px(12.0))
            .pt(px(10.0))
            .pb(px(8.0))
            .border_b_1()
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
                            .text_color(t.text_3)
                            .child(tr("文件工作区", "FILE MANAGER")),
                    )
                    .child(
                        small_action_btn("fm-sb-home", tr("资源首页", "Home"), t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.data.show_home_tab = true;
                                cx.notify();
                            }),
                        ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("fm-sb-new-s3")
                            .flex_1()
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.amber_soft)
                            .border_1()
                            .border_color(with_alpha(t.amber, 0.35))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.amber))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_s3_modal(window, cx);
                            }))
                            .child(hgi("bucket", 12.0, t.amber))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.amber)
                                    .child(tr("新建 S3", "New S3")),
                            ),
                    )
                    .child(
                        div()
                            .id("fm-sb-new-ssh")
                            .flex_1()
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.accent_soft)
                            .border_1()
                            .border_color(with_alpha(t.accent, 0.35))
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.accent))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_new_ssh_host_modal(window, cx);
                            }))
                            .child(hgi("plus", 12.0, t.accent))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.accent)
                                    .child(tr("新建 SSH", "New SSH")),
                            ),
                    ),
            )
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
                                .id("fm-sb-filter-clear")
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
                                    cx.notify();
                                }))
                                .child(hgi("cancel", 10.0, t.text_3)),
                        )
                    }),
            );

        let body = div()
            .id("file-manager-sidebar-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .pb(px(12.0))
            .flex()
            .flex_col()
            .child(section_label(tr("LOCAL · 本地目录", "LOCAL FOLDERS"), t))
            .children(local_bookmarks.into_iter().enumerate().map(|(i, (id, label, path))| {
                let is_cur = active_proto == Some(FileProtocol::Local)
                    && active_resource_id.as_deref() == Some(id);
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
                    .id(("fm-sb-local", i))
                    .relative()
                    .mx(px(8.0))
                    .px(px(8.0))
                    .py(px(6.0))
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
            .child(section_label(
                &format!(
                    "{} ({})",
                    tr("SFTP · SSH 主机", "SFTP · SSH HOSTS"),
                    filtered_ssh.len()
                ),
                t,
            ))
            .children(filtered_ssh.iter().enumerate().map(|(i, host)| {
                let host_open = host.clone();
                let host_term = host.clone();
                let host_edit = host.clone();
                let is_cur = active_proto == Some(FileProtocol::Sftp)
                    && active_resource_id.as_deref() == Some(host.id.as_str());
                let is_live = self.has_live_ssh_control(&host.id, cx);
                let row_group = SharedString::from(format!("fm-sb-ssh-grp-{i}"));
                div()
                    .id(("fm-sb-sftp", i))
                    .group(row_group.clone())
                    .relative()
                    .mx(px(8.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(if is_cur {
                        t.row_selected
                    } else {
                        gpui::transparent_black()
                    })
                    .cursor_pointer()
                    .hover(|s| if is_cur { s } else { s.bg(t.row_hover) })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.switch_or_open_sftp_files(host_open.clone(), None, window, cx);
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
                                            .when(is_live, |row| {
                                                row.child(
                                                    div()
                                                        .w(px(6.0))
                                                        .h(px(6.0))
                                                        .rounded_full()
                                                        .flex_shrink_0()
                                                        .bg(t.green),
                                                )
                                            })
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
                                            .when(is_live, |row| {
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
                                    .id(("fm-sb-sftp-term", i))
                                    .w(px(22.0))
                                    .h(px(22.0))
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
                                    .id(("fm-sb-sftp-edit", i))
                                    .w(px(22.0))
                                    .h(px(22.0))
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
                d.child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .text_size(t.fs_xs())
                        .text_color(t.text_3)
                        .child(if self.data.ssh_resources.is_empty() {
                            tr("暂无已保存 SSH 主机", "No saved SSH hosts yet")
                        } else {
                            tr("无匹配 SSH 主机", "No matching SSH hosts")
                        }),
                )
            })
            .child(section_label(
                &format!(
                    "{} ({})",
                    tr("S3 · 对象存储", "S3 · OBJECT STORAGE"),
                    filtered_s3.len()
                ),
                t,
            ))
            .children(filtered_s3.iter().enumerate().map(|(i, store)| {
                let store_open = store.clone();
                let store_edit = store.clone();
                let is_cur = active_proto == Some(FileProtocol::S3)
                    && active_resource_id.as_deref() == Some(store.id.as_str());
                let row_group = SharedString::from(format!("fm-sb-s3-grp-{i}"));
                div()
                    .id(("fm-sb-s3", i))
                    .group(row_group.clone())
                    .relative()
                    .mx(px(8.0))
                    .px(px(8.0))
                    .py(px(6.0))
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
                            .id(("fm-sb-s3-edit", i))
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
                d.child(
                    div()
                        .px(px(14.0))
                        .py(px(6.0))
                        .text_size(t.fs_xs())
                        .text_color(t.text_3)
                        .child(if self.data.object_storage_resources.is_empty() {
                            tr("暂无已配置 S3 存储桶", "No S3 buckets configured")
                        } else {
                            tr("无匹配 S3 存储桶", "No matching S3 buckets")
                        }),
                )
            });

        div()
            .w(px(sidebar_w))
            .h_full()
            .flex_shrink_0()
            .bg(t.sidebar_bg)
            .border_r_1()
            .border_color(t.border)
            .flex()
            .flex_col()
            .min_h_0()
            .relative()
            .child(header)
            .child(body)
            .child(
                div()
                    .id("file-manager-sidebar-resize-handle")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(-3.0))
                    .w(px(6.0))
                    .cursor_col_resize()
                    .bg(if resizing {
                        t.accent
                    } else {
                        gpui::transparent_black()
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            window.prevent_default();
                            cx.stop_propagation();
                            this.data.sidebar_resizing = true;
                            cx.notify();
                        }),
                    ),
            )
            .into_any_element()
    }
}

fn section_label(label: &str, t: &VeloTheme) -> AnyElement {
    div()
        .px(px(12.0))
        .pt(px(12.0))
        .pb(px(4.0))
        .text_size(t.fs_xs())
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .text_color(t.text_3)
        .child(label.to_owned())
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
