use std::collections::HashMap;

use gpui::{
    div, prelude::*, px, AnyElement, Entity, Focusable, MouseButton, ParentElement, Styled, Window,
};
use gpui_component::input::{Input, InputState};
use gpui_component::scroll::ScrollableElement;
use velodeck_config::{save_port_forwards, save_shell_snippets};
use velodeck_core::i18n::tr;
use velodeck_core::resource::{PortForwardRule, ShellSnippet, TunnelKind};

use super::session::{TerminalPaneEvent, TerminalPaneView, TerminalStatus, TerminalTarget};
use super::{pane_tree::{PaneId, PaneNode, SplitAxis}};
use crate::ui::app::VeloDbApp;
use crate::ui::icons::hgi;
use crate::ui::kit::{badge_pill, icon_action_btn, small_action_btn, toggle_chip};
use crate::ui::state::TerminalDrawerTab;
use crate::ui::theme::{with_alpha, VeloTheme};

pub struct TerminalDrawerInputs {
    pub snippet_name: Entity<InputState>,
    pub snippet_cmd: Entity<InputState>,
    pub tunnel_name: Entity<InputState>,
    pub tunnel_bind_port: Entity<InputState>,
    pub tunnel_target_host: Entity<InputState>,
    pub tunnel_target_port: Entity<InputState>,
    pub snippet_auto_enter: bool,
    pub snippet_form_open: bool,
    pub tunnel_form_open: bool,
    pub tunnel_kind: TunnelKind,
    pub tunnel_host_id: Option<String>,
}

impl TerminalDrawerInputs {
    pub fn new(window: &mut Window, cx: &mut gpui::App) -> Self {
        let snippet_name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("片段名称，如 查看端口", "Snippet name"))
        });
        let snippet_cmd = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("命令，如 ss -tulpn", "Command, e.g. ss -tulpn"))
        });
        let tunnel_name = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("隧道名称，如Prod DB", "Tunnel name"))
        });
        let tunnel_bind_port = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("15432")
                .placeholder("15432")
        });
        let tunnel_target_host = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("127.0.0.1")
                .placeholder("127.0.0.1")
        });
        let tunnel_target_port = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value("5432")
                .placeholder("5432")
        });

        Self {
            snippet_name,
            snippet_cmd,
            tunnel_name,
            tunnel_bind_port,
            tunnel_target_host,
            tunnel_target_port,
            snippet_auto_enter: true,
            snippet_form_open: false,
            tunnel_form_open: false,
            tunnel_kind: TunnelKind::Local,
            tunnel_host_id: None,
        }
    }
}

impl VeloDbApp {
    pub fn render_terminal_workspace(
        &self,
        tab_id: &str,
        term_view: &Entity<super::TerminalTabView>,
        t: &VeloTheme,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let tv = term_view.read(cx);
        let target = tv.target.clone();
        let active_status = tv.active_status(cx);
        let active_cwd = tv.active_cwd(cx);
        let cwd_for_files = active_cwd.clone();
        let telemetry = tv.active_telemetry(cx);
        let split_count = tv.pane_count();
        let can_search = true;
        let is_ssh = target.is_ssh();
        let is_exited = matches!(
            active_status,
            Some(TerminalStatus::Exited(_)) | Some(TerminalStatus::Error(_))
        );

        let (dot_color, status_text) = match active_status {
            Some(TerminalStatus::Connected) => (t.green, tr("已连接", "Connected").to_owned()),
            Some(TerminalStatus::Connecting(msg)) => (t.amber, format!("Connecting: {msg}")),
            Some(TerminalStatus::Exited(Some(code))) => {
                (t.text_3, format!("Exited ({code})"))
            }
            Some(TerminalStatus::Exited(None)) => (t.text_3, tr("已断开", "Disconnected").to_owned()),
            Some(TerminalStatus::Error(_)) => (t.red, tr("连接失败", "Error").to_owned()),
            None => (t.text_3, String::new()),
        };

        let subtitle = match &target {
            TerminalTarget::Ssh { host, .. } => format!(
                "{} · {}{}",
                host.endpoint(),
                if host.read_only { "RO · " } else { "" },
                active_cwd.as_deref().unwrap_or("")
            ),
            TerminalTarget::Local { .. } => active_cwd
                .unwrap_or_else(|| tr("本地 Shell 会话", "Local Shell Session").to_owned()),
        };

        let term_view_split_h = term_view.clone();
        let term_view_split_v = term_view.clone();
        let term_view_close_pane = term_view.clone();
        let term_view_search = term_view.clone();
        let term_view_reconnect = term_view.clone();
        let term_view_files = term_view.clone();
        let term_view_log = term_view.clone();
        let broadcast_on = self.data.terminal_broadcast_input;
        let broadcast_panes = if broadcast_on {
            self.total_connected_terminal_panes(cx)
        } else {
            0
        };
        let target_for_cwd_files = target.clone();
        let file_manager_entity = tv.file_manager.clone();

        let toolbar = div()
            .h(px(36.0))
            .px(px(12.0))
            .bg(t.surface_1)
            .border_b_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().size(px(7.0)).rounded_full().flex_shrink_0().bg(dot_color))
                    .child(hgi(
                        if is_ssh { "server" } else { "terminal" },
                        14.0,
                        if is_ssh { t.cyan } else { t.green },
                    ))
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_1)
                            .truncate()
                            .child(target.default_title()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(subtitle),
                    )
                    .when_some(telemetry, |row, tele| {
                        row.child(badge_pill(
                            format!("{}ms · CPU {}%", tele.latency_ms, tele.cpu_pct),
                            t.surface_2,
                            t.text_2,
                            t,
                        ))
                    })
                    .child(badge_pill(status_text, t.surface_2, t.text_2, t)),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .when(is_exited, |row| {
                        row.child(
                            icon_action_btn(
                                "term-tb-reconnect",
                                "refresh",
                                12.5,
                                t.amber,
                                tr("重新连接", "Reconnect"),
                                false,
                                t,
                            )
                            .on_click(move |_, window, cx| {
                                term_view_reconnect.update(cx, |tv, cx| {
                                    tv.reconnect_focused(window, cx);
                                });
                            }),
                        )
                    })
                    .child(
                        icon_action_btn(
                            "term-tb-split-h",
                            "split-horizontal",
                            13.0,
                            t.text_2,
                            tr("左右分屏 (⌘D)", "Split Right (⌘D)"),
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let settings = this.data.settings.clone();
                            let is_dark = this.theme(window).is_dark;
                            term_view_split_h.update(cx, |tv, cx| {
                                tv.split_focused(
                                    SplitAxis::Horizontal,
                                    &settings,
                                    is_dark,
                                    window,
                                    cx,
                                );
                            });
                        })),
                    )
                    .child(
                        icon_action_btn(
                            "term-tb-split-v",
                            "split-vertical",
                            13.0,
                            t.text_2,
                            tr("上下分屏 (⌘⇧D)", "Split Down (⌘⇧D)"),
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let settings = this.data.settings.clone();
                            let is_dark = this.theme(window).is_dark;
                            term_view_split_v.update(cx, |tv, cx| {
                                tv.split_focused(
                                    SplitAxis::Vertical,
                                    &settings,
                                    is_dark,
                                    window,
                                    cx,
                                );
                            });
                        })),
                    )
                    .when(split_count > 1, |row| {
                        let tab_id = tab_id.to_owned();
                        row.child(
                            icon_action_btn(
                                "term-tb-close-pane",
                                "cancel",
                                12.0,
                                t.text_2,
                                tr("关闭当前分屏", "Close Pane"),
                                false,
                                t,
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let closed_split = term_view_close_pane.update(cx, |tv, cx| {
                                    tv.close_focused_pane(window, cx)
                                });
                                if !closed_split {
                                    this.close_tab(&tab_id, window, cx);
                                }
                            })),
                        )
                    })
                    .when(can_search, |row| {
                        row.child(
                            icon_action_btn(
                                "term-tb-find",
                                "search",
                                12.5,
                                t.text_2,
                                tr("查找 (⌘F)", "Find (⌘F)"),
                                false,
                                t,
                            )
                            .on_click(move |_, window, cx| {
                                term_view_search.update(cx, |tv, cx| {
                                    tv.toggle_search_focused(window, cx);
                                });
                            }),
                        )
                    })
                    .child(
                        icon_action_btn(
                            "term-tb-open-cwd-files",
                            "folder",
                            12.5,
                            t.text_2,
                            tr("在文件管理标签页中打开当前目录", "Open CWD in File Manager Tab"),
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            match &target_for_cwd_files {
                                TerminalTarget::Ssh { host, .. } => {
                                    this.open_sftp_files_tab(
                                        host.clone(),
                                        cwd_for_files.clone(),
                                        window,
                                        cx,
                                    );
                                }
                                TerminalTarget::Local { working_dir } => {
                                    let dir = cwd_for_files
                                        .as_deref()
                                        .map(std::path::PathBuf::from)
                                        .or_else(|| working_dir.clone());
                                    this.open_local_files_tab(dir, window, cx);
                                }
                            }
                        })),
                    )
                    .child(
                        icon_action_btn(
                            "term-tb-export-log",
                            "download",
                            12.5,
                            t.text_2,
                            tr("导出终端滚动日志", "Export Terminal Log"),
                            false,
                            t,
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.export_active_terminal_log(term_view_log.clone(), cx);
                        })),
                    )
                    .child(
                        toggle_chip(
                            "term-tb-broadcast",
                            tr("广播", "Broadcast"),
                            broadcast_on,
                            t,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.toggle_terminal_broadcast(cx);
                        })),
                    )
                    .child(div().w(px(1.0)).h(px(14.0)).bg(t.border).mx(px(2.0)))
                    .child({
                        let files_active = self.data.terminal_drawer_open
                            && self.data.terminal_drawer_tab == TerminalDrawerTab::Files;
                        let snippets_active = self.data.terminal_drawer_open
                            && self.data.terminal_drawer_tab == TerminalDrawerTab::Snippets;
                        let tunnels_active = self.data.terminal_drawer_open
                            && self.data.terminal_drawer_tab == TerminalDrawerTab::Tunnels;
                        let active_tunnels = self.data.active_tunnel_ids.len();

                        div()
                            .flex()
                            .items_center()
                            .gap(px(2.0))
                            .p(px(2.0))
                            .rounded(px(7.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .child(
                                div()
                                    .id("term-drawer-files")
                                    .h(px(22.0))
                                    .px(px(8.0))
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(if files_active {
                                        t.border_strong
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .when(files_active, |d| d.bg(t.panel_bg).shadow_sm())
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(t.fs_xs())
                                    .font_weight(if files_active {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if files_active { t.text_1 } else { t.text_2 })
                                    .cursor_pointer()
                                    .when(!files_active, |d| {
                                        d.hover(|s| s.bg(t.row_hover).text_color(t.text_1))
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_terminal_drawer(
                                            TerminalDrawerTab::Files,
                                            Some(&term_view_files),
                                            cx,
                                        );
                                    }))
                                    .child(hgi("folder", 11.5, if files_active { t.amber } else { t.text_3 }))
                                    .child(tr("文件", "Files")),
                            )
                            .child(
                                div()
                                    .id("term-drawer-snippets")
                                    .h(px(22.0))
                                    .px(px(8.0))
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(if snippets_active {
                                        t.border_strong
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .when(snippets_active, |d| d.bg(t.panel_bg).shadow_sm())
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(t.fs_xs())
                                    .font_weight(if snippets_active {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if snippets_active { t.text_1 } else { t.text_2 })
                                    .cursor_pointer()
                                    .when(!snippets_active, |d| {
                                        d.hover(|s| s.bg(t.row_hover).text_color(t.text_1))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_terminal_drawer(
                                            TerminalDrawerTab::Snippets,
                                            None,
                                            cx,
                                        );
                                    }))
                                    .child(hgi(
                                        "code",
                                        11.5,
                                        if snippets_active { t.accent } else { t.text_3 },
                                    ))
                                    .child(tr("片段", "Snippets")),
                            )
                            .child(
                                div()
                                    .id("term-drawer-tunnels")
                                    .h(px(22.0))
                                    .px(px(8.0))
                                    .rounded(px(5.0))
                                    .border_1()
                                    .border_color(if tunnels_active {
                                        t.border_strong
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .when(tunnels_active, |d| d.bg(t.panel_bg).shadow_sm())
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(t.fs_xs())
                                    .font_weight(if tunnels_active {
                                        gpui::FontWeight::SEMIBOLD
                                    } else {
                                        gpui::FontWeight::MEDIUM
                                    })
                                    .text_color(if tunnels_active { t.text_1 } else { t.text_2 })
                                    .cursor_pointer()
                                    .when(!tunnels_active, |d| {
                                        d.hover(|s| s.bg(t.row_hover).text_color(t.text_1))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_terminal_drawer(
                                            TerminalDrawerTab::Tunnels,
                                            None,
                                            cx,
                                        );
                                    }))
                                    .child(hgi(
                                        "network",
                                        11.5,
                                        if tunnels_active { t.cyan } else { t.text_3 },
                                    ))
                                    .child(tr("隧道", "Tunnels"))
                                    .when(active_tunnels > 0, |pill| {
                                        pill.child(
                                            div()
                                                .px(px(4.5))
                                                .py(px(0.5))
                                                .rounded(px(999.0))
                                                .bg(t.green_soft)
                                                .text_size(t.fs_xs())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.green)
                                                .child(active_tunnels.to_string()),
                                        )
                                    }),
                            )
                    })
                    .when(self.data.terminal_drawer_open, |row| {
                        row.child(
                            icon_action_btn(
                                "term-drawer-close",
                                "cancel",
                                11.0,
                                t.text_3,
                                tr("收起底栏", "Close Drawer"),
                                false,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.terminal_drawer_open = false;
                                this.notify_workspace(cx);
                            })),
                        )
                    }),
            );

        let drawer = if self.data.terminal_drawer_open {
            let content = match self.data.terminal_drawer_tab {
                TerminalDrawerTab::Files => file_manager_entity.into_any_element(),
                TerminalDrawerTab::Snippets => self.render_snippets_drawer(term_view, t, cx),
                TerminalDrawerTab::Tunnels => self.render_tunnels_drawer(t, cx),
            };
            let drawer_h = self.data.terminal_drawer_height.clamp(160.0, 520.0);
            Some(
                div()
                    .h(px(drawer_h))
                    .w_full()
                    .flex_shrink_0()
                    .bg(t.panel_bg)
                    .border_t_1()
                    .border_color(t.border_strong)
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .id("term-drawer-resize-handle")
                            .h(px(6.0))
                            .w_full()
                            .flex_shrink_0()
                            .cursor_row_resize()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(t.surface_2))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                    this.data.terminal_drawer_resizing = Some((
                                        f32::from(ev.position.y),
                                        this.data.terminal_drawer_height,
                                    ));
                                    cx.stop_propagation();
                                }),
                            )
                            .child(div().w(px(36.0)).h(px(2.5)).rounded_full().bg(t.border_strong)),
                    )
                    .child(div().flex_1().min_h_0().flex().flex_col().child(content)),
            )
        } else {
            None
        };

        div()
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .when(broadcast_on, |root| {
                root.child(
                    div()
                        .h(px(28.0))
                        .px(px(12.0))
                        .bg(t.amber_soft)
                        .border_b_1()
                        .border_color(with_alpha(t.amber, 0.35))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(hgi("terminal", 12.0, t.amber))
                                .child(
                                    div()
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.amber)
                                        .child(crate::tf!(
                                            "广播输入已开启：按键与粘贴将同步发送到全部 {broadcast_panes} 个已连接终端窗格",
                                            "Broadcast input ON: keystrokes & pastes sent to all {broadcast_panes} connected terminal panes"
                                        )),
                                ),
                        )
                        .child(
                            small_action_btn("term-broadcast-off", tr("关闭广播", "Stop Broadcast"), t)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.toggle_terminal_broadcast(cx);
                                })),
                        ),
                )
            })
            .child(div().flex_1().min_w_0().min_h_0().child(term_view.clone()))
            .when_some(drawer, |root, d| root.child(d))
            .into_any_element()
    }

    pub fn toggle_terminal_drawer(
        &mut self,
        tab: TerminalDrawerTab,
        term_view: Option<&Entity<super::TerminalTabView>>,
        cx: &mut gpui::Context<Self>,
    ) {
        if self.data.terminal_drawer_open && self.data.terminal_drawer_tab == tab {
            self.data.terminal_drawer_open = false;
        } else {
            self.data.terminal_drawer_open = true;
            self.data.terminal_drawer_tab = tab;
            if tab == TerminalDrawerTab::Files {
                if let Some(view) = term_view {
                    view.update(cx, |tv, cx| tv.ensure_files_connected(cx));
                } else if let Some(view) = self.active_terminal_view().cloned() {
                    view.update(cx, |tv, cx| tv.ensure_files_connected(cx));
                }
            }
        }
        cx.notify();
    }

    fn render_snippets_drawer(
        &self,
        term_view: &Entity<super::TerminalTabView>,
        t: &VeloTheme,
        cx: &mut gpui::Context<Self>,
    ) -> AnyElement {
        let form_open = self.terminal_drawer_inputs.snippet_form_open;
        let auto_enter = self.terminal_drawer_inputs.snippet_auto_enter;
        let tv_for_send = term_view.clone();

        let header = div()
            .h(px(32.0))
            .px(px(10.0))
            .border_b_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(t.fs_xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_2)
                    .child(tr("Shell 命令片段（点击发送至当前终端）", "Shell Snippets (Click to run)")),
            )
            .child(
                small_action_btn("snip-toggle-new", tr("+ 新增片段", "+ New Snippet"), t)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.terminal_drawer_inputs.snippet_form_open =
                            !this.terminal_drawer_inputs.snippet_form_open;
                        if this.terminal_drawer_inputs.snippet_form_open {
                            this.terminal_drawer_inputs
                                .snippet_name
                                .focus_handle(cx)
                                .focus(window, cx);
                        }
                        cx.notify();
                    })),
            );

        let form = form_open.then(|| {
            div()
                .px(px(10.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(t.border)
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .w(px(140.0))
                        .rounded(px(5.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border_strong)
                        .px(px(6.0))
                        .child(
                            Input::new(&self.terminal_drawer_inputs.snippet_name)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(px(24.0))
                                .text_size(t.fs_xs()),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .rounded(px(5.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border_strong)
                        .px(px(6.0))
                        .child(
                            Input::new(&self.terminal_drawer_inputs.snippet_cmd)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(px(24.0))
                                .text_size(t.fs_xs()),
                        ),
                )
                .child(
                    toggle_chip("snip-auto-enter", "Enter", auto_enter, t).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.terminal_drawer_inputs.snippet_auto_enter =
                                !this.terminal_drawer_inputs.snippet_auto_enter;
                            cx.notify();
                        }),
                    ),
                )
                .child(small_action_btn("snip-save", tr("保存", "Save"), t).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.add_shell_snippet_from_drawer(window, cx);
                    }),
                ))
        });

        let list = div()
            .id("shell-snippets-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p(px(8.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(self.data.shell_snippets.iter().enumerate().map(|(i, snip)| {
                let payload = snip.payload();
                let snip_id = snip.id.clone();
                let tv = tv_for_send.clone();
                div()
                    .id(("shell-snip-row", i))
                    .px(px(8.0))
                    .py(px(5.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent).bg(t.surface_2))
                    .on_click(move |_, _, cx| {
                        tv.update(cx, |v, cx| v.write_to_focused(&payload, cx));
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_1)
                                    .child(snip.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(snip.command.clone()),
                            ),
                    )
                    .child(
                        div()
                            .id(("shell-snip-del", i))
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .hover(|s| s.bg(t.red_soft).text_color(t.red))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.delete_shell_snippet(&snip_id, cx);
                            }))
                            .child("×"),
                    )
            }))
            .when(self.data.shell_snippets.is_empty(), |d| {
                d.child(
                    div()
                        .py(px(24.0))
                        .text_center()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(tr("暂无 Shell 片段，点击右上角创建常用命令。", "No shell snippets yet.")),
                )
            });

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(header)
            .when_some(form, |d, f| d.child(f))
            .child(list)
            .into_any_element()
    }

    fn render_tunnels_drawer(&self, t: &VeloTheme, cx: &mut gpui::Context<Self>) -> AnyElement {
        let form_open = self.terminal_drawer_inputs.tunnel_form_open;
        let selected_kind = self.terminal_drawer_inputs.tunnel_kind;
        let selected_host_label = self
            .terminal_drawer_inputs
            .tunnel_host_id
            .as_deref()
            .and_then(|id| self.data.ssh_resources.iter().find(|h| h.id == id))
            .or_else(|| self.data.ssh_resources.first())
            .map(|h| h.display_title().to_owned())
            .unwrap_or_else(|| tr("无 SSH 主机", "No SSH Host").to_owned());

        let header = div()
            .h(px(32.0))
            .px(px(10.0))
            .border_b_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .text_size(t.fs_xs())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(t.text_2)
                    .child(tr("SSH 端口转发隧道", "SSH Port Forwarding Tunnels")),
            )
            .child(
                small_action_btn("tun-toggle-new", tr("+ 新增隧道", "+ New Tunnel"), t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.terminal_drawer_inputs.tunnel_form_open =
                            !this.terminal_drawer_inputs.tunnel_form_open;
                        if this.terminal_drawer_inputs.tunnel_host_id.is_none() {
                            this.terminal_drawer_inputs.tunnel_host_id =
                                this.data.ssh_resources.first().map(|h| h.id.clone());
                        }
                        cx.notify();
                    }),
                ),
            );

        let form = form_open.then(|| {
            div()
                .px(px(10.0))
                .py(px(6.0))
                .border_b_1()
                .border_color(t.border)
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0))
                .child(
                    div()
                        .w(px(110.0))
                        .rounded(px(5.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border_strong)
                        .px(px(6.0))
                        .child(
                            Input::new(&self.terminal_drawer_inputs.tunnel_name)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(px(24.0))
                                .text_size(t.fs_xs()),
                        ),
                )
                .child(
                    small_action_btn("tun-cycle-host", selected_host_label, t).on_click(
                        cx.listener(|this, _, _, cx| {
                            if this.data.ssh_resources.is_empty() {
                                return;
                            }
                            let cur = this.terminal_drawer_inputs.tunnel_host_id.as_deref();
                            let next_idx = cur
                                .and_then(|id| {
                                    this.data.ssh_resources.iter().position(|h| h.id == id)
                                })
                                .map(|i| (i + 1) % this.data.ssh_resources.len())
                                .unwrap_or(0);
                            this.terminal_drawer_inputs.tunnel_host_id =
                                Some(this.data.ssh_resources[next_idx].id.clone());
                            cx.notify();
                        }),
                    ),
                )
                .child(
                    toggle_chip("tun-kind-local", "Local (-L)", selected_kind == TunnelKind::Local, t)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.terminal_drawer_inputs.tunnel_kind = TunnelKind::Local;
                            cx.notify();
                        })),
                )
                .child(
                    toggle_chip(
                        "tun-kind-remote",
                        "Remote (-R)",
                        selected_kind == TunnelKind::Remote,
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.terminal_drawer_inputs.tunnel_kind = TunnelKind::Remote;
                        cx.notify();
                    })),
                )
                .child(
                    toggle_chip(
                        "tun-kind-dyn",
                        "SOCKS5 (-D)",
                        selected_kind == TunnelKind::Dynamic,
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.terminal_drawer_inputs.tunnel_kind = TunnelKind::Dynamic;
                        cx.notify();
                    })),
                )
                .child(
                    div()
                        .w(px(64.0))
                        .rounded(px(5.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border_strong)
                        .px(px(6.0))
                        .child(
                            Input::new(&self.terminal_drawer_inputs.tunnel_bind_port)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(px(24.0))
                                .text_size(t.fs_xs()),
                        ),
                )
                .when(selected_kind != TunnelKind::Dynamic, |row| {
                    row.child(
                        div()
                            .w(px(110.0))
                            .rounded(px(5.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border_strong)
                            .px(px(6.0))
                            .child(
                                Input::new(&self.terminal_drawer_inputs.tunnel_target_host)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(px(24.0))
                                    .text_size(t.fs_xs()),
                            ),
                    )
                    .child(
                        div()
                            .w(px(58.0))
                            .rounded(px(5.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border_strong)
                            .px(px(6.0))
                            .child(
                                Input::new(&self.terminal_drawer_inputs.tunnel_target_port)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(px(24.0))
                                    .text_size(t.fs_xs()),
                            ),
                    )
                })
                .child(small_action_btn("tun-save", tr("保存", "Save"), t).on_click(
                    cx.listener(|this, _, window, cx| {
                        this.add_port_forward_from_drawer(window, cx);
                    }),
                ))
        });

        let list = div()
            .id("tunnels-drawer-scroll")
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p(px(8.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .children(self.data.port_forwards.iter().enumerate().map(|(i, rule)| {
                let is_active = self.data.active_tunnel_ids.contains(&rule.id);
                let host_label = self
                    .data
                    .ssh_resources
                    .iter()
                    .find(|h| h.id == rule.resource_id)
                    .map(|h| h.display_title().to_owned())
                    .unwrap_or_else(|| rule.resource_id.clone());
                let err_msg = self.data.tunnel_errors.get(&rule.id).cloned();
                let rule_id = rule.id.clone();
                let rule_id_del = rule.id.clone();

                div()
                    .id(("tun-rule-row", i))
                    .px(px(8.0))
                    .py(px(6.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(if is_active { with_alpha(t.green, 0.45) } else { t.border })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(badge_pill(rule.kind.label(), t.surface_2, t.text_2, t))
                                    .child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .child(rule.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_3)
                                            .child(format!("{host_label} · {}", rule.summary())),
                                    ),
                            )
                            .when_some(err_msg, |col, err| {
                                col.child(div().text_size(t.fs_xs()).text_color(t.red).child(err))
                            }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(is_active, |acts| {
                                acts.child(badge_pill(tr("运行中", "Active"), t.green_soft, t.green, t))
                            })
                            .child(
                                small_action_btn(
                                    ("tun-toggle", i),
                                    if is_active {
                                        tr("停止", "Stop")
                                    } else {
                                        tr("启动", "Start")
                                    },
                                    t,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if is_active {
                                        this.stop_port_forward(&rule_id, cx);
                                    } else {
                                        this.start_port_forward(&rule_id, cx);
                                    }
                                })),
                            )
                            .child(
                                div()
                                    .id(("tun-del", i))
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .cursor_pointer()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.delete_port_forward(&rule_id_del, cx);
                                    }))
                                    .child("×"),
                            ),
                    )
            }))
            .when(self.data.port_forwards.is_empty(), |d| {
                d.child(
                    div()
                        .py(px(24.0))
                        .text_center()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(tr("暂无端口转发规则，点击右上角新建。", "No port forwarding rules configured.")),
                )
            });

        div()
            .size_full()
            .flex()
            .flex_col()
            .min_h_0()
            .child(header)
            .when_some(form, |d, f| d.child(f))
            .child(list)
            .into_any_element()
    }

    fn add_shell_snippet_from_drawer(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let name = self
            .terminal_drawer_inputs
            .snippet_name
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let command = self
            .terminal_drawer_inputs
            .snippet_cmd
            .read(cx)
            .value()
            .trim()
            .to_owned();
        if command.is_empty() {
            return;
        }
        let final_name = if name.is_empty() {
            command.clone()
        } else {
            name
        };
        self.data.shell_snippets.push(ShellSnippet {
            id: uuid::Uuid::new_v4().to_string(),
            name: final_name,
            command,
            group: String::new(),
            tags: Vec::new(),
            auto_enter: self.terminal_drawer_inputs.snippet_auto_enter,
        });
        let _ = save_shell_snippets(&self.data.shell_snippets);
        self.terminal_drawer_inputs
            .snippet_name
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.terminal_drawer_inputs
            .snippet_cmd
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.terminal_drawer_inputs.snippet_form_open = false;
        cx.notify();
    }

    fn delete_shell_snippet(&mut self, id: &str, cx: &mut gpui::Context<Self>) {
        self.data.shell_snippets.retain(|s| s.id != id);
        let _ = save_shell_snippets(&self.data.shell_snippets);
        cx.notify();
    }

    fn add_port_forward_from_drawer(&mut self, window: &mut Window, cx: &mut gpui::Context<Self>) {
        let Some(host_id) = self
            .terminal_drawer_inputs
            .tunnel_host_id
            .clone()
            .or_else(|| self.data.ssh_resources.first().map(|h| h.id.clone()))
        else {
            self.show_toast(tr("请先添加一个 SSH 主机", "Add an SSH host first"), cx);
            return;
        };
        let bind_port = self
            .terminal_drawer_inputs
            .tunnel_bind_port
            .read(cx)
            .value()
            .trim()
            .parse::<u16>()
            .unwrap_or(0);
        if bind_port == 0 {
            self.show_toast(tr("请输入有效的本地绑定端口", "Enter a valid bind port"), cx);
            return;
        }
        let kind = self.terminal_drawer_inputs.tunnel_kind;
        let target_host = self
            .terminal_drawer_inputs
            .tunnel_target_host
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let target_port = self
            .terminal_drawer_inputs
            .tunnel_target_port
            .read(cx)
            .value()
            .trim()
            .parse::<u16>()
            .unwrap_or(0);
        if kind != TunnelKind::Dynamic && (target_host.is_empty() || target_port == 0) {
            self.show_toast(
                tr("请输入有效的目标主机与端口", "Enter a valid target host and port"),
                cx,
            );
            return;
        }
        let raw_name = self
            .terminal_drawer_inputs
            .tunnel_name
            .read(cx)
            .value()
            .trim()
            .to_owned();
        let name = if raw_name.is_empty() {
            format!("Tunnel :{bind_port}")
        } else {
            raw_name
        };

        self.data.port_forwards.push(PortForwardRule {
            id: uuid::Uuid::new_v4().to_string(),
            name,
            kind,
            resource_id: host_id,
            bind_address: "127.0.0.1".to_owned(),
            bind_port,
            target_host: if kind == TunnelKind::Dynamic {
                String::new()
            } else {
                target_host
            },
            target_port: if kind == TunnelKind::Dynamic {
                0
            } else {
                target_port
            },
        });
        let _ = save_port_forwards(&self.data.port_forwards);
        self.terminal_drawer_inputs
            .tunnel_name
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.terminal_drawer_inputs.tunnel_form_open = false;
        cx.notify();
    }

    fn delete_port_forward(&mut self, id: &str, cx: &mut gpui::Context<Self>) {
        self.stop_port_forward(id, cx);
        self.data.port_forwards.retain(|r| r.id != id);
        self.data.tunnel_errors.remove(id);
        let _ = save_port_forwards(&self.data.port_forwards);
        cx.notify();
    }
}

pub fn render_pane_tree(
    node: &PaneNode,
    panes: &HashMap<PaneId, Entity<TerminalPaneView>>,
    t: &VeloTheme,
) -> AnyElement {
    match node {
        PaneNode::Leaf(id) => {
            if let Some(pane) = panes.get(id) {
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(pane.clone())
                    .into_any_element()
            } else {
                div().flex_1().into_any_element()
            }
        }
        PaneNode::Split {
            axis,
            first,
            second,
        } => {
            let divider = match axis {
                SplitAxis::Horizontal => div().w(px(1.0)).h_full().bg(t.border_strong),
                SplitAxis::Vertical => div().h(px(1.0)).w_full().bg(t.border_strong),
            };
            let container = match axis {
                SplitAxis::Horizontal => div().flex().flex_row(),
                SplitAxis::Vertical => div().flex().flex_col(),
            };
            container
                .size_full()
                .min_w_0()
                .min_h_0()
                .child(render_pane_tree(first, panes, t))
                .child(divider)
                .child(render_pane_tree(second, panes, t))
                .into_any_element()
        }
    }
}

pub fn subscribe_pane_events(
    pane: &Entity<TerminalPaneView>,
    pane_id: PaneId,
    cx: &mut gpui::Context<super::TerminalTabView>,
) -> gpui::Subscription {
    cx.subscribe(pane, move |this, _, event: &TerminalPaneEvent, cx| {
        this.handle_pane_event(pane_id, event, cx);
    })
}
