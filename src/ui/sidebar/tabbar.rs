use super::*;

impl VeloDbApp {
    pub fn render_tabbar(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let tab_count = self.data.tabs.len();
        let can_drag = tab_count > 1;
        let tabs_els: Vec<AnyElement> = self
            .data
            .tabs
            .iter()
            .enumerate()
            .map(|(idx, tab)| {
                let active = tab.id == self.data.active_tab_id;
                let tab_id = tab.id.clone();
                let mid_close_id = tab.id.clone();
                let ctx_tab_id = tab.id.clone();
                let close_id = tab.id.clone();
                let drag_over_tab_id = tab.id.clone();
                let display_title = match tab.kind {
                    TabKind::Monitor => tr("服务监控", "Server Monitor").to_string(),
                    TabKind::ErDiagram => tr("ER 关系图", "ER Diagram").to_string(),
                    _ => tab.title.clone(),
                };
                let tip_title = display_title.clone();
                let tip_theme = *t;
                let ico = match tab.kind {
                    TabKind::Table => "table",
                    TabKind::Monitor => "activity",
                    TabKind::ErDiagram => "layers",
                    TabKind::Sql => "code",
                };
                let ico_color = if active { t.text_1 } else { t.text_2 };
                let drag_payload = DraggedTab {
                    tab_id: tab.id.clone(),
                    from_idx: idx,
                    title: display_title.clone(),
                    icon: ico,
                    theme: *t,
                };
                let accent = t.accent;
                let hover_bg = t.glass_hover_pill();
                let item_id = gpui::SharedString::from(format!("tab-item-{}", tab.id));
                let close_btn_id = gpui::SharedString::from(format!("close-tab-{}", tab.id));
                let tab_group = gpui::SharedString::from(format!("velo-tab-grp-{}", tab.id));

                div()
                    .id(item_id)
                    .group(tab_group.clone())
                    .h_full()
                    .max_w(px(210.0))
                    .flex_shrink_0()
                    .px(px(11.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap(px(6.5))
                    .text_size(t.fs_sm())
                    .cursor_pointer()
                    .bg(if active {
                        t.glass_active_pill()
                    } else {
                        gpui::transparent_black()
                    })
                    .border_1()
                    .border_color(if active {
                        t.glass_rim_strong()
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if active { t.text_1 } else { t.text_2 })
                    .font_weight(if active {
                        gpui::FontWeight::MEDIUM
                    } else {
                        gpui::FontWeight::NORMAL
                    })
                    .hover(move |s| {
                        if active {
                            s
                        } else {
                            s.bg(hover_bg).text_color(t.text_1)
                        }
                    })
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(tip_title.clone(), tip_theme, window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.activate_tab(tab_id.clone(), window, cx);
                    }))
                    .when(can_drag, |d| {
                        d.on_drag(drag_payload, |drag, _, _, cx| {
                            cx.stop_propagation();
                            cx.new(|_| DraggedTabView {
                                title: drag.title.clone(),
                                icon: drag.icon,
                                theme: drag.theme,
                            })
                        })
                        .drag_over::<DraggedTab>(move |style, drag, _, _| {
                            if drag.tab_id == drag_over_tab_id {
                                return style;
                            }
                            if drag.from_idx < idx {
                                style
                                    .rounded_r(px(0.0))
                                    .border_t_0()
                                    .border_b_0()
                                    .border_l_0()
                                    .border_r_2()
                                    .border_color(accent)
                                    .bg(hover_bg)
                            } else {
                                style
                                    .rounded_l(px(0.0))
                                    .border_t_0()
                                    .border_b_0()
                                    .border_r_0()
                                    .border_l_2()
                                    .border_color(accent)
                                    .bg(hover_bg)
                            }
                        })
                        .on_drop(cx.listener(move |this, drag: &DraggedTab, _, cx| {
                            this.reorder_tab(&drag.tab_id, idx, cx);
                        }))
                    })
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.close_tab(&mid_close_id, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.data.ctx_menu.open = false;
                            this.data.header_ctx_menu.open = false;
                            this.data.sidebar_ctx_menu.open = false;
                            this.data.tab_ctx_menu.open = true;
                            this.data.tab_ctx_menu.x = f32::from(ev.position.x);
                            this.data.tab_ctx_menu.y = f32::from(ev.position.y);
                            this.data.tab_ctx_menu.tab_id = ctx_tab_id.clone();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .opacity(0.8)
                            .child(hgi(ico, 13.0, ico_color)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(display_title),
                    )
                    .child(
                        div()
                            .id(close_btn_id)
                            .flex_shrink_0()
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .opacity(if active { 0.85 } else { 0.0 })
                            .group_hover(tab_group, |s| s.opacity(1.0))
                            .hover(|s| s.bg(t.glass_hover_pill()))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.close_tab(&close_id, window, cx);
                            }))
                            .child(hgi("cancel", 9.5, t.text_3)),
                    )
                    .into_any_element()
            })
            .collect();

        let empty_accent = t.accent;
        let new_sql_tip_theme = *t;
        div()
            .h(px(38.0))
            .w_full()
            .min_w_0()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .py(px(4.0))
            .child(
                div()
                    .id("tabbar-scroll")
                    .flex_1()
                    .min_w_0()
                    .h(px(30.0))
                    .p(px(2.0))
                    .rounded_full()
                    .bg(t.glass_capsule_bg())
                    .border_1()
                    .border_color(t.glass_rim())
                    .overflow_x_scroll()
                    .lock_scroll_axis()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .children(tabs_els)
                    .when(can_drag, |d| {
                        d.child(
                            div()
                                .id("tab-bar-empty-space")
                                .h_full()
                                .flex_1()
                                .min_w(px(24.0))
                                .drag_over::<DraggedTab>(move |style, drag, _, _| {
                                    if drag.from_idx + 1 < tab_count {
                                        style.border_l_2().border_color(empty_accent)
                                    } else {
                                        style
                                    }
                                })
                                .on_drop(cx.listener(move |this, drag: &DraggedTab, _, cx| {
                                    let last = this.data.tabs.len().saturating_sub(1);
                                    this.reorder_tab(&drag.tab_id, last, cx);
                                })),
                        )
                    }),
            )
            .child(
                div()
                    .id("new-sql-tab-btn")
                    .h(px(30.0))
                    .flex_shrink_0()
                    .px(px(11.0))
                    .rounded_full()
                    .bg(t.glass_capsule_bg())
                    .border_1()
                    .border_color(t.glass_rim())
                    .flex()
                    .items_center()
                    .gap(px(4.5))
                    .text_size(t.fs_sm())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(t.text_2)
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(t.glass_hover_pill())
                            .border_color(t.glass_rim_strong())
                            .text_color(t.text_1)
                    })
                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                    .tooltip(move |window, cx| {
                        build_sidebar_tooltip(
                            tr("新建 SQL 查询 (⌘T)", "New SQL Query (⌘T)").to_string(),
                            new_sql_tip_theme,
                            window,
                            cx,
                        )
                    })
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.add_sql_tab(window, cx);
                    }))
                    .child(hgi("plus", 12.5, t.text_2))
                    .child(tr("新建 SQL", "New SQL")),
            )
            .into_any_element()
    }

}
