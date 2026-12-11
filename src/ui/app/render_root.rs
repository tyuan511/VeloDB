use super::*;

impl Render for VeloDbApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current_lang = crate::i18n::current();
        if self.last_rendered_language != current_lang {
            self.last_rendered_language = current_lang;
            self.data.settings.language = load_settings().language;
            self.sidebar_tree = None;
            self.refresh_localized_placeholders(window, cx);
            self.notify_all_views(cx);
        }
        if !self.data.drawer_open || !self.data.is_connected {
            self.release_inspector_cache();
        }
        let t = self.theme(window);

        let is_home_view = self.is_home_view();
        let active_kind = (!is_home_view)
            .then(|| self.active_tab().map(|tab| tab.kind))
            .flatten();
        let sidebar_w = self.data.settings.sidebar_width.clamp(180.0, 520.0);
        let inspector_w = self.data.settings.inspector_width.clamp(260.0, 900.0);
        let resizing_sidebar = self.data.sidebar_resizing;

        let main_content = div()
            .flex_1()
            .flex()
            .min_h_0()
            .relative()
            .when(self.data.sidebar_open, |d| {
                d.child(
                    div()
                        .w(px(sidebar_w))
                        .h_full()
                        .flex_shrink_0()
                        .relative()
                        .child(
                            self.sidebar_view
                                .clone()
                                .cached(gpui::StyleRefinement::default().absolute().size_full()),
                        )
                        // Shared right-edge draggable resize handle across all sidebar modes
                        .child(
                            div()
                                .id("sidebar-resize-handle")
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .right(px(-3.0))
                                .w(px(6.0))
                                .cursor_col_resize()
                                .flex()
                                .justify_center()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, window, cx| {
                                        window.prevent_default();
                                        cx.stop_propagation();
                                        this.data.sidebar_resizing = true;
                                        cx.notify();
                                    }),
                                )
                                .child(
                                    div()
                                        .w(px(2.0))
                                        .h_full()
                                        .bg(if resizing_sidebar {
                                            t.accent
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(|s| s.bg(t.accent)),
                                ),
                        ),
                )
            })
            .child(
                div()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .min_w_0()
                    .min_h_0()
                    .relative()
                    .child(self.render_tabbar(&t, cx))
                    .child(if is_home_view {
                        div()
                            .flex_1()
                            .flex()
                            .min_w_0()
                            .min_h_0()
                            .child(self.render_launcher_canvas(&t, window, cx))
                            .into_any_element()
                    } else {
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .relative()
                            .child(
                                self.workspace_view
                                    .clone()
                                    .cached(gpui::StyleRefinement::default().absolute().size_full()),
                            )
                            .into_any_element()
                    })
                    .when(!is_home_view && !self.data.staged_changes.is_empty(), |d| {
                        d.child(self.render_staged_bar(&t, cx))
                    }),
            )
            .when(
                !is_home_view
                    && self.data.drawer_open
                    && matches!(active_kind, Some(TabKind::Table | TabKind::Sql)),
                |d| {
                    d.child(
                        self.inspector_view.clone().cached(
                            gpui::StyleRefinement::default()
                                .absolute()
                                .top_0()
                                .right_0()
                                .bottom_0()
                                .w(px(inspector_w)),
                        ),
                    )
                },
            )
            .into_any_element();

        div()
            .id("velodeck-root")
            .track_focus(&self.focus_handle)
            .map(|root| self.menu_actions(root, cx))
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    let mut changed = false;
                    if this.data.ctx_menu.open {
                        this.data.ctx_menu.open = false;
                        changed = true;
                    }
                    if this.data.header_ctx_menu.open {
                        this.data.header_ctx_menu.open = false;
                        changed = true;
                    }
                    if this.data.sidebar_ctx_menu.open {
                        this.data.sidebar_ctx_menu.open = false;
                        changed = true;
                    }
                    if this.data.tab_ctx_menu.open {
                        this.data.tab_ctx_menu.open = false;
                        changed = true;
                    }
                    if this.data.db_dropdown_open {
                        this.data.db_dropdown_open = false;
                        this.redis_browser.type_dropdown_open = false;
                        changed = true;
                    }
                    if this.data.schema_dropdown_open {
                        this.data.schema_dropdown_open = false;
                        changed = true;
                    }
                    if this.data.open_dropdown.is_some() {
                        this.data.open_dropdown = None;
                        changed = true;
                    }
                    if this.data.monitor_armed_terminate_pid.is_some() {
                        this.data.monitor_armed_terminate_pid = None;
                        changed = true;
                    }
                    if this.where_autocomplete.close() {
                        changed = true;
                    }
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        if ts.filter_dropdown.is_some() {
                            ts.filter_dropdown = None;
                            changed = true;
                        }
                        if ts.page_jump_open {
                            ts.page_jump_open = false;
                            changed = true;
                        }
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if this.handle_er_mouse_move(ev, cx) {
                    return;
                }
                if this.has_active_resize() && !ev.dragging() {
                    this.finish_active_resizes(false, cx);
                    return;
                }
                if this.data.sidebar_resizing {
                    let new_w = f32::from(ev.position.x).clamp(180.0, 520.0);
                    if (new_w - this.data.settings.sidebar_width).abs() > 0.5 {
                        this.data.settings.sidebar_width = new_w;
                        cx.notify();
                    }
                } else if this.data.inspector_resizing {
                    let win_w = f32::from(window.viewport_size().width);
                    let new_w = (win_w - f32::from(ev.position.x)).clamp(260.0, 900.0);
                    if (new_w - this.data.settings.inspector_width).abs() > 0.5 {
                        this.data.settings.inspector_width = new_w;
                        cx.notify();
                    }
                } else if let Some((start_y, start_h)) = this.data.sql_split_resizing {
                    let new_h = (start_h + (f32::from(ev.position.y) - start_y)).clamp(120.0, 560.0);
                    if (new_h - this.data.settings.sql_editor_height).abs() > 0.5 {
                        this.data.settings.sql_editor_height = new_h;
                        this.notify_workspace(cx);
                    }
                } else if let Some((start_y, start_h)) = this.data.terminal_drawer_resizing {
                    let new_h = (start_h + (start_y - f32::from(ev.position.y))).clamp(160.0, 520.0);
                    if (new_h - this.data.terminal_drawer_height).abs() > 0.5 {
                        this.data.terminal_drawer_height = new_h;
                        this.notify_workspace(cx);
                    }
                } else if let Some(rs) = this.data.col_resizing.clone() {
                    let delta = f32::from(ev.position.x) - rs.start_x;
                    let new_w = (rs.start_width + delta).clamp(64.0, 800.0);
                    match rs.target {
                        crate::ui::state::ColResizeTarget::Table { col_name } => {
                            if let Some(ts) =
                                this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                            {
                                let cur = ts
                                    .col_widths
                                    .get(&col_name)
                                    .copied()
                                    .unwrap_or(rs.start_width);
                                if (new_w - cur).abs() > 0.5 {
                                    ts.col_widths.insert(col_name, new_w);
                                    this.notify_workspace(cx);
                                }
                            }
                        }
                        crate::ui::state::ColResizeTarget::Sql { col_idx } => {
                            if let Some(ss) =
                                this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                            {
                                let cur = ss
                                    .col_widths
                                    .get(&col_idx)
                                    .copied()
                                    .unwrap_or(rs.start_width);
                                if (new_w - cur).abs() > 0.5 {
                                    ss.col_widths.insert(col_idx, new_w);
                                    this.notify_workspace(cx);
                                }
                            }
                        }
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.finish_active_resizes(true, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.finish_active_resizes(true, cx);
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .font_family(cx.theme().font_family.clone())
            .bg(t.window_bg)
            .text_color(t.text_1)
            .text_size(t.fs_md())
            .child(self.render_titlebar(&t, cx))
            .child(main_content)
            .child(self.render_statusbar(&t, cx))
            .when(self.data.ctx_menu.open, |d| {
                d.child(self.render_context_menu(&t, window, cx))
            })
            .when(self.data.header_ctx_menu.open, |d| {
                d.child(self.render_header_context_menu(&t, window, cx))
            })
            .when(self.data.sidebar_ctx_menu.open, |d| {
                d.child(self.render_sidebar_context_menu(&t, window, cx))
            })
            .when(self.data.tab_ctx_menu.open, |d| {
                d.child(self.render_tab_context_menu(&t, window, cx))
            })
            .when(self.data.active_modal != ActiveModal::None, |d| {
                d.child(
                    self.modal_view
                        .clone()
                        .cached(gpui::StyleRefinement::default().absolute().inset_0()),
                )
            })
            .when(
                self.pending_connection
                    .as_ref()
                    .is_some_and(|load| !load.kind.is_sidebar_inline())
                    || self.crash_notice.is_some()
                    || self.data.toast.is_some(),
                |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px(44.0))
                            .right(px(24.0))
                            .flex()
                            .flex_col()
                            .items_end()
                            .gap(px(8.0))
                            .when_some(self.crash_notice.clone(), |d, notice| {
                                use gpui_component::{
                                    button::{Button, ButtonVariants as _},
                                    Sizable as _,
                                };
                                let open_path = notice.log_path.clone();
                                let copy_path = notice.log_path.clone();
                                d.child(
                                    div()
                                        .id("crash-notice")
                                        .w(px(340.0))
                                        .px(px(14.0))
                                        .py(px(11.0))
                                        .rounded(px(9.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.amber)
                                        .shadow_lg()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .w(px(7.0))
                                                        .h(px(7.0))
                                                        .rounded_full()
                                                        .bg(t.amber),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(t.fs_md())
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(t.text_1)
                                                        .child(tr(
                                                            "上次会话异常退出",
                                                            "Previous session exited unexpectedly",
                                                        )),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_2)
                                                .truncate()
                                                .child(notice.summary),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .truncate()
                                                .child(notice.log_path.display().to_string()),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_end()
                                                .gap(px(6.0))
                                                .pt(px(2.0))
                                                .child(
                                                    Button::new("crash-open-log")
                                                        .xsmall()
                                                        .ghost()
                                                        .label(tr("打开日志", "Open Log"))
                                                        .on_click(cx.listener(move |_, _, _, _| {
                                                            crate::crash::open_crash_log(&open_path);
                                                        })),
                                                )
                                                .child(
                                                    Button::new("crash-copy-path")
                                                        .xsmall()
                                                        .ghost()
                                                        .label(tr("复制路径", "Copy Path"))
                                                        .on_click(cx.listener(move |this, _, _, cx| {
                                                            cx.write_to_clipboard(
                                                                gpui::ClipboardItem::new_string(
                                                                    copy_path.display().to_string(),
                                                                ),
                                                            );
                                                            this.show_toast(
                                                                tr(
                                                                    "已复制日志路径",
                                                                    "Copied crash log path",
                                                                ),
                                                                cx,
                                                            );
                                                        })),
                                                )
                                                .child(
                                                    Button::new("crash-dismiss")
                                                        .xsmall()
                                                        .ghost()
                                                        .label(tr("关闭", "Dismiss"))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.crash_notice = None;
                                                            cx.notify();
                                                        })),
                                                ),
                                        ),
                                )
                            })
                            .when_some(
                                self.pending_connection
                                    .as_ref()
                                    .filter(|load| !load.kind.is_sidebar_inline()),
                                |d, load| {
                                    d.child(
                                        div()
                                            .w(px(258.0))
                                            .px(px(14.0))
                                            .py(px(9.0))
                                            .rounded(px(9.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .shadow_lg()
                                            .flex()
                                            .flex_col()
                                            .gap(px(6.0))
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(t.fs_md())
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(t.text_1)
                                                    .child(tf!("正在{}…", "{}…", load.label)),
                                            )
                                            .child(load.bar.clone()),
                                    )
                                },
                            )
                            .when_some(self.data.toast.clone(), |d, msg| {
                                d.child(
                                    div()
                                        .id("toast")
                                        .role(gpui::Role::Status)
                                        .aria_label(msg.clone())
                                        .px(px(14.0))
                                        .py(px(9.0))
                                        .rounded(px(9.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.border_strong)
                                        .shadow_lg()
                                        .text_size(t.fs_md())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.text_1)
                                        .child(msg),
                                )
                            }),
                    )
                },
            )
    }
}

