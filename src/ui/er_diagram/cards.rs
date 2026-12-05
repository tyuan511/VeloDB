use super::*;

impl VeloDbApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_er_cards(
        &self,
        st: &ErDiagramState,
        visible_set: &HashSet<usize>,
        highlighted_nodes: &HashSet<usize>,
        highlighted_cols: &HashMap<(usize, usize), bool>,
        inferred_fk_cols: &HashSet<(usize, usize)>,
        selected: Option<usize>,
        hovered: Option<usize>,
        active_focus: Option<usize>,
        zoom: f32,
        pan_x: f32,
        pan_y: f32,
        compact_cards: bool,
        multi_schema: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
        let dragging_node_idx = st.drag.and_then(|d| match d.mode {
            ErDragMode::Node { node_idx, .. } => Some(node_idx),
            ErDragMode::Pan { .. } => None,
        });
        let card_cull_pad = 64.0_f32;

        let cards: Vec<AnyElement> = st
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| visible_set.contains(i))
            .filter_map(|(i, node)| {
                let card_x = node.x * zoom + pan_x;
                let card_y = node.y * zoom + pan_y;
                let card_w = CARD_WIDTH * zoom;
                let card_h = node_height(node.columns.len()) * zoom;
                if dragging_node_idx != Some(i)
                    && vp_w > 40.0
                    && vp_h > 40.0
                    && (card_x + card_w < -card_cull_pad
                        || card_x > vp_w + card_cull_pad
                        || card_y + card_h < -card_cull_pad
                        || card_y > vp_h + card_cull_pad)
                {
                    return None;
                }
                let is_selected = selected == Some(i);
                let is_hovered = selected.is_none() && hovered == Some(i);
                let is_focused = is_selected || is_hovered;
                let is_connected = active_focus.is_none() || highlighted_nodes.contains(&i);
                let orig_x = node.x;
                let orig_y = node.y;
                let title = if multi_schema && !node.schema.is_empty() {
                    format!("{}.{}", node.schema, node.table)
                } else {
                    node.table.clone()
                };
                let open_sch = node.schema.clone();
                let open_tbl = node.table.clone();
                let dbl_sch = node.schema.clone();
                let dbl_tbl = node.table.clone();
                let open_tip_theme = *t;
                let hidden_cols = node.columns.len().saturating_sub(MAX_VISIBLE_COLS);
                let total_cols = node.columns.len();

                let el = div()
                    .id(("er-node", i))
                    .absolute()
                    .left(px(card_x))
                    .top(px(card_y))
                    .w(px(card_w))
                    .when(compact_cards, |d| d.h(px(card_h.max(26.0))))
                    .rounded(px((8.0 * zoom).clamp(4.0, 12.0)))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(if is_focused {
                        t.accent
                    } else if active_focus.is_some() && is_connected {
                        with_alpha(t.accent, 0.55)
                    } else {
                        t.border_strong
                    })
                    .shadow_md()
                    .overflow_hidden()
                    .when(!is_connected, |d| {
                        d.opacity(if selected.is_some() { 0.36 } else { 0.52 })
                    })
                    .on_hover(cx.listener(move |this, hovered_now: &bool, _, cx| {
                        if let Some(st) = this.er_diagram_state.as_mut() {
                            if st.drag.is_some() {
                                return;
                            }
                            let next = if *hovered_now {
                                Some(i)
                            } else if st.hovered_node == Some(i) {
                                None
                            } else {
                                return;
                            };
                            if st.hovered_node != next {
                                st.hovered_node = next;
                                this.notify_workspace(cx);
                            }
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if this.data.open_dropdown == Some(ER_TABLE_PICKER_ID) {
                                this.data.open_dropdown = None;
                            }
                            if ev.click_count >= 2 {
                                this.open_table_tab(&dbl_sch, &dbl_tbl, None, window, cx);
                                return;
                            }
                            if let Some(st) = this.er_diagram_state.as_mut() {
                                st.selected_node = Some(i);
                                st.drag = Some(crate::ui::state::ErDragState {
                                    start_mouse_x: f32::from(ev.position.x),
                                    start_mouse_y: f32::from(ev.position.y),
                                    mode: ErDragMode::Node {
                                        node_idx: i,
                                        orig_x,
                                        orig_y,
                                    },
                                });
                            }
                            this.notify_workspace(cx);
                        }),
                    )
                    .child(
                        div()
                            .h(px(if compact_cards {
                                (CARD_HEADER_H * zoom).max(16.0)
                            } else {
                                CARD_HEADER_H * zoom
                            }))
                            .px(px((10.0 * zoom).clamp(4.0, 14.0)))
                            .bg(if is_focused {
                                t.accent_soft
                            } else {
                                t.surface_1
                            })
                            .border_b_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(4.0))
                            .cursor_grab()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .when(!compact_cards, |d| {
                                        d.child(hgi(
                                            "table",
                                            (12.0 * zoom).clamp(8.5, 16.0),
                                            if is_focused { t.accent } else { t.text_2 },
                                        ))
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px((12.5 * zoom).clamp(8.5, 18.0)))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(if is_focused { t.accent } else { t.text_1 })
                                            .child(title),
                                    ),
                            )
                            .when(!compact_cards, |d| {
                                d.child(
                                    div()
                                        .id(("er-open-tbl", i))
                                        .w(px((20.0 * zoom).clamp(14.0, 26.0)))
                                        .h(px((20.0 * zoom).clamp(14.0, 26.0)))
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_2))
                                        .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                        .tooltip(move |window, cx| {
                                            build_sidebar_tooltip(
                                                tr(
                                                    "打开数据表（或双击卡片）",
                                                    "Open table (or double-click card)",
                                                )
                                                .to_string(),
                                                open_tip_theme,
                                                window,
                                                cx,
                                            )
                                        })
                                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                            cx.stop_propagation();
                                        })
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.open_table_tab(
                                                &open_sch, &open_tbl, None, window, cx,
                                            );
                                        }))
                                        .child(hgi(
                                            "link-up",
                                            (11.0 * zoom).clamp(7.5, 14.0),
                                            t.text_3,
                                        )),
                                )
                            }),
                    )
                    .when(compact_cards, |card| {
                        card.child(
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .px(px(4.0))
                                .text_size(px((10.0 * zoom).clamp(7.5, 11.0)))
                                .text_color(t.text_3)
                                .child(tf!("{total_cols} 列", "{total_cols} cols")),
                        )
                    })
                    .when(!compact_cards, |card| {
                        card.child(
                            div()
                                .py(px(CARD_BODY_PAD_Y * zoom))
                                .flex()
                                .flex_col()
                                .children(node.columns.iter().take(MAX_VISIBLE_COLS).enumerate().map(
                                    |(col_idx, c): (usize, &ColumnDef)| {
                                        let is_fk = c.fk_table.is_some();
                                        let is_inferred_fk =
                                            !is_fk && inferred_fk_cols.contains(&(i, col_idx));
                                        let col_hi = highlighted_cols.get(&(i, col_idx)).copied();
                                        let badge_fs = (8.5 * zoom).clamp(6.5, 12.0);
                                        div()
                                            .h(px(CARD_ROW_H * zoom))
                                            .px(px((10.0 * zoom).clamp(4.0, 14.0)))
                                            .when_some(col_hi, |d, is_inf| {
                                                d.bg(if is_inf {
                                                    t.purple_soft
                                                } else {
                                                    t.accent_soft
                                                })
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(5.0))
                                            .text_size(px((11.5 * zoom).clamp(7.0, 16.0)))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px((4.0 * zoom).clamp(2.0, 6.0)))
                                                    .when(c.is_pk, |d| {
                                                        d.child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .px(px((3.5 * zoom).clamp(2.0, 5.0)))
                                                                .rounded(px(3.0))
                                                                .bg(t.amber_soft)
                                                                .text_size(px(badge_fs))
                                                                .font_weight(
                                                                    gpui::FontWeight::BOLD,
                                                                )
                                                                .text_color(t.amber)
                                                                .child("PK"),
                                                        )
                                                    })
                                                    .when(is_fk, |d| {
                                                        d.child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .px(px((3.5 * zoom).clamp(2.0, 5.0)))
                                                                .rounded(px(3.0))
                                                                .bg(t.accent_soft)
                                                                .text_size(px(badge_fs))
                                                                .font_weight(
                                                                    gpui::FontWeight::BOLD,
                                                                )
                                                                .text_color(t.accent)
                                                                .child("FK"),
                                                        )
                                                    })
                                                    .when(is_inferred_fk, |d| {
                                                        d.child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .px(px((3.5 * zoom).clamp(2.0, 5.0)))
                                                                .rounded(px(3.0))
                                                                .bg(t.purple_soft)
                                                                .text_size(px(badge_fs))
                                                                .font_weight(
                                                                    gpui::FontWeight::BOLD,
                                                                )
                                                                .text_color(t.purple)
                                                                .child("FK"),
                                                        )
                                                    })
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_color(
                                                                if col_hi.is_some()
                                                                    || c.is_pk
                                                                    || is_fk
                                                                    || is_inferred_fk
                                                                {
                                                                    t.text_1
                                                                } else {
                                                                    t.text_2
                                                                },
                                                            )
                                                            .child(c.name.clone()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex_shrink_0()
                                                    .text_size(px((10.0 * zoom).clamp(6.5, 14.0)))
                                                    .text_color(t.text_3)
                                                    .child(
                                                        c.data_type
                                                            .split('(')
                                                            .next()
                                                            .unwrap_or(&c.data_type)
                                                            .to_string(),
                                                    ),
                                            )
                                    },
                                ))
                                .when(hidden_cols > 0, |d| {
                                    d.child(
                                        div()
                                            .h(px(CARD_ROW_H * zoom))
                                            .px(px((10.0 * zoom).clamp(4.0, 14.0)))
                                            .flex()
                                            .items_center()
                                            .text_size(px((10.5 * zoom).clamp(6.5, 14.0)))
                                            .text_color(t.text_3)
                                            .child(tf!(
                                                "… 其余 {hidden_cols} 列",
                                                "… {hidden_cols} more cols"
                                            )),
                                    )
                                }),
                        )
                    })
                    .into_any_element();
                Some(el)
            })
            .collect();
        cards
    }
}
