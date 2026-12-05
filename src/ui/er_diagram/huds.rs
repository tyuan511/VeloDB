use super::*;

impl VeloDbApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_er_huds(
        &self,
        st: &ErDiagramState,
        selected: Option<usize>,
        outgoing_neighbors: Vec<(usize, String, String, bool)>,
        incoming_neighbors: Vec<(usize, String, String, bool)>,
        has_physical_edges: bool,
        has_inferred_edges: bool,
        zoom: f32,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> (Option<AnyElement>, AnyElement) {
        let toolbar_btn = |id: &'static str, label: String, active: bool| er_toolbar_btn(id, label, active, t);
        // Bottom-left HUD: selected table relationship inspector, or subtle legend pill when idle
        let bottom_left_hud = if let Some(node) = selected.and_then(|sel_idx| st.nodes.get(sel_idx))
        {
            let tbl_name = node.table.clone();
            let sch_open = node.schema.clone();
            let tbl_open = node.table.clone();
            let col_count = node.columns.len();
            let out_total = outgoing_neighbors.len();
            let in_total = incoming_neighbors.len();
            Some(
                div()
                    .id("er-selected-hud")
                    .absolute()
                    .left(px(14.0))
                    .bottom(px(14.0))
                    .max_w(px(560.0))
                    .px(px(10.0))
                    .py(px(7.0))
                    .rounded(px(8.0))
                    .bg(with_alpha(t.panel_bg, 0.95))
                    .border_1()
                    .border_color(t.border_strong)
                    .shadow_md()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(t.fs_xs())
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.accent)
                            .child(tf!(
                                "{tbl_name} ({col_count} 列)",
                                "{tbl_name} ({col_count} cols)"
                            )),
                    )
                    .when(!outgoing_neighbors.is_empty(), |d| {
                        d.child(div().text_color(t.text_3).child(tr("→ 引用", "→ Refs")))
                            .children(outgoing_neighbors.into_iter().take(5).enumerate().map(
                                |(idx, (target_idx, name, col_name, is_inf))| {
                                    div()
                                        .id(("er-out-chip", idx))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(t.surface_1)
                                        .border_1()
                                        .border_color(t.border)
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .text_color(t.text_1)
                                        .cursor_pointer()
                                        .hover(|s| s.border_color(t.accent).text_color(t.accent))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.focus_er_node(target_idx, cx);
                                        }))
                                        .child(
                                            div()
                                                .w(px(5.0))
                                                .h(px(5.0))
                                                .rounded_full()
                                                .bg(if is_inf { t.purple } else { t.accent }),
                                        )
                                        .child(format!("{name} ({col_name})"))
                                },
                            ))
                            .when(out_total > 5, |d| {
                                d.child(
                                    div()
                                        .text_color(t.text_3)
                                        .child(format!("+{}", out_total - 5)),
                                )
                            })
                    })
                    .when(!incoming_neighbors.is_empty(), |d| {
                        d.child(
                            div()
                                .text_color(t.text_3)
                                .child(tr("← 被引用", "← Referenced by")),
                        )
                            .children(incoming_neighbors.into_iter().take(5).enumerate().map(
                                |(idx, (src_idx, name, col_name, is_inf))| {
                                    div()
                                        .id(("er-in-chip", idx))
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(t.surface_1)
                                        .border_1()
                                        .border_color(t.border)
                                        .flex()
                                        .items_center()
                                        .gap(px(4.0))
                                        .text_color(t.text_1)
                                        .cursor_pointer()
                                        .hover(|s| s.border_color(t.accent).text_color(t.accent))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.focus_er_node(src_idx, cx);
                                        }))
                                        .child(
                                            div()
                                                .w(px(5.0))
                                                .h(px(5.0))
                                                .rounded_full()
                                                .bg(if is_inf { t.purple } else { t.accent }),
                                        )
                                        .child(format!("{name}.{col_name}"))
                                },
                            ))
                            .when(in_total > 5, |d| {
                                d.child(
                                    div()
                                        .text_color(t.text_3)
                                        .child(format!("+{}", in_total - 5)),
                                )
                            })
                    })
                    .child(
                        div()
                            .id("er-hud-open")
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(t.accent_soft)
                            .text_color(t.accent)
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.85))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_table_tab(&sch_open, &tbl_open, None, window, cx);
                            }))
                            .child(tr("打开表 ↗", "Open Table ↗")),
                    )
                    .child(
                        div()
                            .id("er-hud-clear")
                            .px(px(5.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .text_color(t.text_3)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    st.selected_node = None;
                                }
                                cx.notify();
                            }))
                            .child("×"),
                    )
                    .into_any_element(),
            )
        } else if !st.nodes.is_empty() && !st.loading {
            Some(
                div()
                    .id("er-legend-hud")
                    .absolute()
                    .left(px(14.0))
                    .bottom(px(14.0))
                    .px(px(10.0))
                    .py(px(6.0))
                    .rounded(px(8.0))
                    .bg(with_alpha(t.panel_bg, 0.90))
                    .border_1()
                    .border_color(t.border)
                    .shadow_sm()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .when(has_physical_edges, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(div().w(px(14.0)).h(px(2.0)).rounded_full().bg(t.accent))
                                .child(tr("物理外键", "Foreign Key")),
                        )
                    })
                    .when(has_inferred_edges, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(2.0))
                                        .child(
                                            div()
                                                .w(px(5.0))
                                                .h(px(2.0))
                                                .rounded_full()
                                                .bg(t.purple),
                                        )
                                        .child(
                                            div()
                                                .w(px(5.0))
                                                .h(px(2.0))
                                                .rounded_full()
                                                .bg(t.purple),
                                        ),
                                )
                                .child(tr("推断外键", "Inferred FK")),
                        )
                    })
                    .child(tr(
                        "悬停或点击表聚焦关系 · 双击打开表",
                        "Hover or click to focus · Double-click to open",
                    ))
                    .into_any_element(),
            )
        } else {
            None
        };

        // Bottom-right floating Zoom HUD
        let zoom_hud = div()
            .id("er-zoom-hud")
            .absolute()
            .right(px(14.0))
            .bottom(px(14.0))
            .p(px(4.0))
            .rounded(px(8.0))
            .bg(with_alpha(t.panel_bg, 0.94))
            .border_1()
            .border_color(t.border_strong)
            .shadow_md()
            .flex()
            .items_center()
            .gap(px(4.0))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                toolbar_btn("er-zoom-out", "−".into(), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.zoom_er_around_center(1.0 / 1.15, cx);
                    },
                )),
            )
            .child(
                toolbar_btn(
                    "er-zoom-reset",
                    format!("{}%", (zoom * 100.0).round() as i32),
                    false,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(st) = this.er_diagram_state.as_mut() {
                        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
                        let factor = 1.0 / st.zoom;
                        let (z, px_val, py_val) = zoom_at_point(
                            st.zoom,
                            st.pan_x,
                            st.pan_y,
                            vp_w * 0.5,
                            vp_h * 0.5,
                            factor,
                        );
                        st.zoom = z;
                        st.pan_x = px_val;
                        st.pan_y = py_val;
                    }
                    cx.notify();
                })),
            )
            .child(
                toolbar_btn("er-zoom-in", "+".into(), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.zoom_er_around_center(1.15, cx);
                    },
                )),
            )
            .child(div().w(px(1.0)).h(px(16.0)).bg(t.border).mx(px(2.0)))
            .child(
                toolbar_btn("er-fit-view", tr("适应画布", "Fit View").into(), false).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.fit_er_diagram_to_view(cx);
                    }),
                ),
            );
        (bottom_left_hud, zoom_hud.into_any_element())
    }
}
