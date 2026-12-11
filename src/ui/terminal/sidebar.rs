use gpui::{
    div, prelude::*, px, AnyElement, Context, MouseButton, ParentElement, SharedString, Styled,
};
use gpui_component::scroll::ScrollableElement;
use velodeck_core::i18n::tr;

use crate::ui::app::VeloDbApp;
use crate::ui::icons::hgi;
use crate::ui::kit::{badge_pill, mini_progress_bar, small_action_btn};
use crate::ui::theme::{with_alpha, VeloTheme};

impl VeloDbApp {
    pub(in crate::ui) fn render_terminal_sidebar(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sidebar_w = self.data.settings.sidebar_width.clamp(180.0, 520.0);
        let resizing = self.data.sidebar_resizing;
        let active_term = self.active_terminal_view().cloned();
        let active_telemetry = active_term
            .as_ref()
            .and_then(|tv| tv.read(cx).active_telemetry(cx));
        let active_ssh_id = self
            .active_tab()
            .and_then(|tab| tab.ssh_resource_id.clone());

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
                            .child(tr("终端工作区", "TERMINAL WORKSPACE")),
                    )
                    .child(
                        small_action_btn("term-sb-home", tr("资源首页", "Home"), t).on_click(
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
                            .id("term-sb-new-local")
                            .flex_1()
                            .h(px(28.0))
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_2).border_color(t.accent))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_local_terminal_tab(None, window, cx);
                            }))
                            .child(hgi("terminal", 12.0, t.green))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_1)
                                    .child(tr("本地终端", "Local")),
                            ),
                    )
                    .child(
                        div()
                            .id("term-sb-new-ssh")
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
            );

        let telemetry_card = active_telemetry.map(|tele| {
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
                .p(px(10.0))
                .rounded(px(8.0))
                .bg(t.panel_bg)
                .border_1()
                .border_color(t.border)
                .flex()
                .flex_col()
                .gap(px(7.0))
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
                                .child(tr("主机状态", "Server Telemetry")),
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
                        .when(tele.mem_total_mb > 0, |col| col.child(mini_progress_bar(mem_pct, t))),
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
        });

        let active_rules: Vec<_> = self
            .data
            .port_forwards
            .iter()
            .filter(|r| self.data.active_tunnel_ids.contains(&r.id))
            .cloned()
            .collect();

        let body = div()
            .id("terminal-sidebar-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .pb(px(12.0))
            .flex()
            .flex_col()
            .when_some(telemetry_card, |d, card| d.child(card))
            .child(
                div()
                    .px(px(12.0))
                    .pt(px(12.0))
                    .pb(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_3)
                            .child(format!(
                                "{} ({})",
                                tr("SSH 主机", "SSH HOSTS"),
                                self.data.ssh_resources.len()
                            )),
                    ),
            )
            .children(self.data.ssh_resources.iter().enumerate().map(|(i, host)| {
                let host_conn = host.clone();
                let host_files = host.clone();
                let host_edit = host.clone();
                let is_cur = active_ssh_id.as_deref() == Some(host.id.as_str());
                let is_live = self.has_live_ssh_control(&host.id, cx);
                let row_group = SharedString::from(format!("term-sb-host-grp-{i}"));
                div()
                    .id(("term-sb-host", i))
                    .group(row_group.clone())
                    .mx(px(8.0))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(if is_cur { t.row_selected } else { gpui::transparent_black() })
                    .cursor_pointer()
                    .hover(|s| s.bg(t.row_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_ssh_tab(host_conn.clone(), window, cx);
                    }))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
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
                                            .truncate()
                                            .text_size(t.fs_sm())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .child(host.display_title().to_owned()),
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
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .opacity(0.0)
                            .group_hover(row_group, |s| s.opacity(1.0))
                            .child(
                                div()
                                    .id(("term-sb-host-files", i))
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.open_sftp_files_tab(host_files.clone(), None, window, cx);
                                    }))
                                    .child(hgi("folder", 11.5, t.amber)),
                            )
                            .child(
                                div()
                                    .id(("term-sb-host-edit", i))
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
            .when(self.data.ssh_resources.is_empty(), |d| {
                d.child(
                    div()
                        .px(px(14.0))
                        .py(px(8.0))
                        .text_size(t.fs_xs())
                        .text_color(t.text_3)
                        .child(tr("暂无已保存 SSH 主机", "No saved SSH hosts yet")),
                )
            })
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
                        .id(("term-sb-tun", i))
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
                            small_action_btn(("term-sb-tun-stop", i), tr("停", "Stop"), t)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.stop_port_forward(&rule_id, cx);
                                })),
                        )
                }))
            })
            .when(!self.data.shell_snippets.is_empty(), |d| {
                d.child(
                    div()
                        .px(px(12.0))
                        .pt(px(12.0))
                        .pb(px(4.0))
                        .text_size(t.fs_xs())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_3)
                        .child(tr("命令片段", "SNIPPETS")),
                )
                .children(self.data.shell_snippets.iter().take(12).enumerate().map(|(i, snip)| {
                    let payload = snip.payload();
                    let tv = active_term.clone();
                    div()
                        .id(("term-sb-snip", i))
                        .mx(px(8.0))
                        .px(px(8.0))
                        .py(px(4.0))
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
                                .child(snip.name.clone()),
                        )
                }))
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
                    .id("terminal-sidebar-resize-handle")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right(px(-3.0))
                    .w(px(6.0))
                    .cursor_col_resize()
                    .bg(if resizing { t.accent } else { gpui::transparent_black() })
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
