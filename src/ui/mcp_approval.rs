use crate::i18n::tr;
use crate::mcp::{McpApprovalEvent, McpApprovalMonitor, McpApprovalRequest};
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::platform;
use crate::ui::state::ActiveModal;
use gpui::{
    div, prelude::*, px, AnyWindowHandle, App, FontWeight, Global, ParentElement, Styled,
    WeakEntity, Window,
};
use gpui_component::button::{Button, ButtonVariants as _};
use gpui_component::notification::{Notification, NotificationType};
use gpui_component::{ActiveTheme as _, Sizable as _, WindowExt as _};
use std::sync::Arc;

struct McpApprovalNotification;

pub struct McpApprovalGlobal {
    pub monitor: Arc<McpApprovalMonitor>,
    windows: Vec<(AnyWindowHandle, WeakEntity<VeloDbApp>)>,
}

impl Global for McpApprovalGlobal {}

impl McpApprovalGlobal {
    pub fn monitor(cx: &App) -> Option<Arc<McpApprovalMonitor>> {
        cx.try_global::<Self>().map(|g| Arc::clone(&g.monitor))
    }

    pub fn register_window(
        window: AnyWindowHandle,
        app: WeakEntity<VeloDbApp>,
        cx: &mut App,
    ) {
        if cx.has_global::<Self>() {
            let g = cx.global_mut::<Self>();
            g.windows.retain(|(h, weak)| h != &window && weak.upgrade().is_some());
            g.windows.push((window, app));
        }
    }

    fn live_windows(cx: &mut App) -> Vec<(AnyWindowHandle, WeakEntity<VeloDbApp>)> {
        if !cx.has_global::<Self>() {
            return Vec::new();
        }
        let g = cx.global_mut::<Self>();
        g.windows.retain(|(_, weak)| weak.upgrade().is_some());
        g.windows.clone()
    }
}

pub fn init_mcp_approval_monitor(cx: &mut App) {
    let (monitor, mut rx) = McpApprovalMonitor::start_default();
    cx.set_global(McpApprovalGlobal {
        monitor,
        windows: Vec::new(),
    });

    cx.spawn(async move |cx| {
        while let Some(ev) = rx.recv().await {
            let _ = cx.update(|cx| handle_approval_event(ev, cx));
        }
    })
    .detach();
}

fn handle_approval_event(ev: McpApprovalEvent, cx: &mut App) {
    let windows = McpApprovalGlobal::live_windows(cx);
    match ev {
        McpApprovalEvent::Requested(req) => {
            if !platform::is_app_active() || windows.is_empty() {
                let title = tr(
                    "VeloDB · MCP 写入待审批",
                    "VeloDB · MCP Write Approval Needed",
                );
                let preview = truncate_single_line(&req.sql, 120);
                let body = format!("{} → {} ({}): {}", req.client, req.conn_name, req.driver, preview);
                platform::send_os_notification_with_sound(title, &body, "Glass");
                platform::request_user_attention();
            }

            for (handle, app_weak) in windows {
                let req_clone = req.clone();
                let app_for_note = app_weak.clone();
                let _ = handle.update(cx, move |_, window, cx| {
                    push_mcp_approval_notification(&req_clone, app_for_note, window, cx);
                    let _ = app_weak.update(cx, |_, cx| cx.notify());
                });
            }
        }
        McpApprovalEvent::Resolved { id, approved } => {
            for (handle, app_weak) in windows {
                let _ = handle.update(cx, move |_, window, cx| {
                    dismiss_mcp_approval_notification(id, window, cx);
                    let _ = app_weak.update(cx, |app, cx| {
                        if app.data.active_modal == (ActiveModal::McpApprovalPreview { id }) {
                            app.data.active_modal = ActiveModal::None;
                            app.notify_modal(cx);
                            app.show_toast(
                                if approved {
                                    tr("已批准执行 MCP 写入", "Approved MCP write query")
                                } else {
                                    tr("已拒绝 MCP 写入请求", "Denied MCP write query")
                                },
                                cx,
                            );
                        }
                        cx.notify();
                    });
                });
            }
        }
    }
}

pub fn push_pending_approvals_to_window(
    app_weak: WeakEntity<VeloDbApp>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(monitor) = McpApprovalGlobal::monitor(cx) else {
        return;
    };
    for req in monitor.pending_approvals().into_iter().rev() {
        push_mcp_approval_notification(&req, app_weak.clone(), window, cx);
    }
}

pub fn push_mcp_approval_notification(
    req: &McpApprovalRequest,
    app_weak: WeakEntity<VeloDbApp>,
    window: &mut Window,
    cx: &mut App,
) {
    let req_id = req.id;
    let route_label = if req.database.is_empty() {
        format!("{} → {} ({})", req.client, req.conn_name, req.driver)
    } else {
        format!(
            "{} → {} · {} ({})",
            req.client, req.conn_name, req.database, req.driver
        )
    };
    let sql_preview = truncate_single_line(&req.sql, 120);
    let hint = tr(
        "点击预览完整 SQL 并确认后才会执行",
        "Click to preview full SQL and confirm before execution",
    );
    let preview_label = tr("预览 SQL", "Preview SQL");
    let deny_label = tr("拒绝", "Deny");

    let app_for_click = app_weak.clone();
    let app_for_btn = app_weak;

    let note = Notification::new()
        .id1::<McpApprovalNotification>(("mcp-approval", req_id as usize))
        .with_type(NotificationType::Warning)
        .placement(gpui::Anchor::TopRight)
        .title(tr("MCP 写入待审批", "MCP Write Approval"))
        .autohide(false)
        .on_click(move |_, window, cx| {
            window.activate_window();
            let _ = app_for_click.update(cx, |app, cx| {
                app.open_mcp_approval_preview(req_id, cx);
            });
        })
        .content(move |_, _, cx| {
            let app_for_btn = app_for_btn.clone();
            div()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .pt(px(2.0))
                .w_full()
                .child(
                    div()
                        .text_size(px(12.0))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(cx.theme().foreground)
                        .child(route_label.clone()),
                )
                .child(
                    div()
                        .px(px(8.0))
                        .py(px(5.0))
                        .rounded(px(6.0))
                        .bg(cx.theme().secondary)
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_size(px(11.5))
                        .text_color(cx.theme().foreground)
                        .child(sql_preview.clone()),
                )
                .child(
                    div()
                        .text_size(px(11.0))
                        .text_color(cx.theme().muted_foreground)
                        .child(hint),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_end()
                        .gap(px(6.0))
                        .pt(px(2.0))
                        .child(
                            Button::new(("mcp-note-deny", req_id as usize))
                                .danger()
                                .xsmall()
                                .h(px(24.0))
                                .px(px(8.0))
                                .label(deny_label)
                                .on_click(cx.listener(move |note, _, window, cx| {
                                    cx.stop_propagation();
                                    if let Some(monitor) = McpApprovalGlobal::monitor(cx) {
                                        monitor.resolve_approval(req_id, false);
                                    }
                                    note.dismiss(window, cx);
                                })),
                        )
                        .child(
                            Button::new(("mcp-note-preview", req_id as usize))
                                .primary()
                                .xsmall()
                                .h(px(24.0))
                                .px(px(10.0))
                                .label(preview_label)
                                .on_click(cx.listener(move |_, _, window, cx| {
                                    cx.stop_propagation();
                                    window.activate_window();
                                    let _ = app_for_btn.update(cx, |app, cx| {
                                        app.open_mcp_approval_preview(req_id, cx);
                                    });
                                })),
                        ),
                )
                .into_any_element()
        });

    window.push_notification(note, cx);
}

pub fn dismiss_mcp_approval_notification(id: u64, window: &mut Window, cx: &mut App) {
    window.remove_notification1::<McpApprovalNotification>(("mcp-approval", id as usize), cx);
}

pub fn truncate_single_line(text: &str, max_chars: usize) -> String {
    let single = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut chars = single.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{prefix}…")
    } else {
        prefix
    }
}

impl VeloDbApp {
    pub fn open_mcp_approval_preview(&mut self, id: u64, cx: &mut gpui::Context<Self>) {
        self.data.open_dropdown = None;
        self.data.active_modal = ActiveModal::McpApprovalPreview { id };
        self.notify_modal(cx);
        cx.notify();
    }

    pub fn pending_mcp_approvals(&self, cx: &App) -> Vec<McpApprovalRequest> {
        McpApprovalGlobal::monitor(cx)
            .map(|m| m.pending_approvals())
            .unwrap_or_default()
    }

    pub fn resolve_mcp_approval(&mut self, id: u64, approved: bool, cx: &mut gpui::Context<Self>) {
        if let Some(monitor) = McpApprovalGlobal::monitor(cx) {
            monitor.resolve_approval(id, approved);
        }
        if self.data.active_modal == (ActiveModal::McpApprovalPreview { id }) {
            self.data.active_modal = ActiveModal::None;
            self.notify_modal(cx);
        }
        let msg = if approved {
            tf!("已批准执行 MCP 写入请求 #{id}", "Approved MCP write request #{id}")
        } else {
            tf!("已拒绝 MCP 写入请求 #{id}", "Denied MCP write request #{id}")
        };
        self.show_toast(msg, cx);
        cx.notify();
    }
}
