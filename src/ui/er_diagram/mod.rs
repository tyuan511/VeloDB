use crate::adapter::{ColumnDef, SchemaObjectType, TableStructure};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{ErDiagramState, ErDragMode, ErRouteCache, TabItem, TabKind};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    canvas, deferred, div, point, prelude::*, px, size, AnyElement, Bounds, Context, Focusable,
    InteractiveElement, LineCap, LineJoin, MouseButton, MouseMoveEvent, ParentElement, PathBuilder,
    PathStyle, PinchEvent, Pixels, ScrollDelta, ScrollEvent, StrokeOptions, Styled,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

pub(super) const ER_TABLE_PICKER_ID: &str = "er-table-picker";
pub(super) use velodeck_sql::er_graph::*;


mod actions;
mod cards;
mod huds;
mod paint;
mod toolbar;
#[allow(unused_imports)]
use paint::*;

pub(super) fn er_toolbar_btn(
    id: &'static str,
    label: String,
    active: bool,
    t: &VeloTheme,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(26.0))
        .px(px(9.0))
        .rounded(px(5.0))
        .bg(if active { t.accent_soft } else { t.panel_bg })
        .border_1()
        .border_color(if active { t.accent } else { t.border })
        .text_size(t.fs_xs())
        .text_color(if active { t.accent } else { t.text_1 })
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.border_color(t.border_strong))
        .child(label)
}

impl VeloDbApp {
    pub(in crate::ui) fn render_er_diagram_view(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.er_diagram_state.as_ref() else {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.text_3)
                .child(tr("未加载 ER 图", "ER diagram not loaded"))
                .into_any_element();
        };

        let query = st.search_input.read(cx).value();
        let zoom = st.zoom;
        let pan_x = st.pan_x;
        let pan_y = st.pan_y;
        let only_related = st.only_related;
        let selected = st.selected_node;
        let hovered = st.hovered_node;
        let active_focus = selected.or(hovered);
        let is_dragging = st.drag.is_some();
        let compact_cards = zoom < ER_COMPACT_ZOOM_THRESHOLD;

        let mut related_indices: HashSet<usize> = HashSet::new();
        let mut inferred_fk_cols: HashSet<(usize, usize)> = HashSet::new();
        for e in &st.edges {
            related_indices.insert(e.from_idx);
            related_indices.insert(e.to_idx);
            if e.inferred {
                inferred_fk_cols.insert((e.from_idx, e.from_col_idx));
            }
        }

        let mut visible_set: HashSet<usize> = HashSet::new();
        for i in 0..st.nodes.len() {
            if only_related && !related_indices.contains(&i) {
                continue;
            }
            visible_set.insert(i);
        }

        let picker_open = self.data.open_dropdown == Some(ER_TABLE_PICKER_ID);
        let picker_options = if picker_open {
            self.er_picker_options(cx)
        } else {
            Vec::new()
        };
        let picker_hi = if picker_options.is_empty() {
            0
        } else {
            st.picker_highlight.min(picker_options.len() - 1)
        };
        let mut edge_count_by_node: Vec<usize> = if picker_open {
            let mut cnt = vec![0usize; st.nodes.len()];
            for e in &st.edges {
                if e.from_idx < cnt.len() {
                    cnt[e.from_idx] += 1;
                }
                if e.to_idx < cnt.len() && e.to_idx != e.from_idx {
                    cnt[e.to_idx] += 1;
                }
            }
            cnt
        } else {
            Vec::new()
        };
        let _ = &mut edge_count_by_node;

        let mut highlighted_nodes: HashSet<usize> = HashSet::new();
        // (node_idx, col_idx) -> is_inferred (physical wins over inferred if both hit same col)
        let mut highlighted_cols: HashMap<(usize, usize), bool> = HashMap::new();
        let mut outgoing_neighbors: Vec<(usize, String, String, bool)> = Vec::new();
        let mut incoming_neighbors: Vec<(usize, String, String, bool)> = Vec::new();
        if let Some(focus_idx) = active_focus {
            highlighted_nodes.insert(focus_idx);
            for e in &st.edges {
                if !visible_set.contains(&e.from_idx) || !visible_set.contains(&e.to_idx) {
                    continue;
                }
                if e.from_idx == focus_idx || e.to_idx == focus_idx {
                    highlighted_nodes.insert(e.from_idx);
                    highlighted_nodes.insert(e.to_idx);
                    highlighted_cols
                        .entry((e.from_idx, e.from_col_idx))
                        .and_modify(|inf| *inf &= e.inferred)
                        .or_insert(e.inferred);
                    highlighted_cols
                        .entry((e.to_idx, e.to_col_idx))
                        .and_modify(|inf| *inf &= e.inferred)
                        .or_insert(e.inferred);
                }
                if selected == Some(focus_idx) {
                    if e.from_idx == focus_idx {
                        if let Some(target) = st.nodes.get(e.to_idx) {
                            outgoing_neighbors.push((
                                e.to_idx,
                                target.table.clone(),
                                e.from_col.clone(),
                                e.inferred,
                            ));
                        }
                    }
                    if e.to_idx == focus_idx && e.from_idx != focus_idx {
                        if let Some(src) = st.nodes.get(e.from_idx) {
                            incoming_neighbors.push((
                                e.from_idx,
                                src.table.clone(),
                                e.from_col.clone(),
                                e.inferred,
                            ));
                        }
                    }
                }
            }
        }

        // Obstacle-aware orthogonal routed edges in world space (O(1) cached across pan/zoom/hover/search)
        let routed_edges: Rc<Vec<RoutedEdge>> = {
            let mut cache = st.route_cache.borrow_mut();
            if cache.rev == st.route_rev
                && cache.compact == compact_cards
                && cache.only_related == only_related
            {
                Rc::clone(&cache.routes)
            } else {
                let computed = Rc::new(route_er_edges(
                    &st.nodes,
                    &visible_set,
                    &st.edges,
                    compact_cards,
                ));
                cache.rev = st.route_rev;
                cache.compact = compact_cards;
                cache.only_related = only_related;
                cache.routes = Rc::clone(&computed);
                computed
            }
        };
        let visible_edge_count = routed_edges.len();
        let has_physical_edges = routed_edges.iter().any(|r| !r.inferred);
        let has_inferred_edges = routed_edges.iter().any(|r| r.inferred);
        let dense_edges = visible_edge_count > 24;

        // Lightweight highlight bitmask matching `routed_edges` indices so canvas paint closure
        // reuses the cached `Rc<Vec<RoutedEdge>>` with zero polyline cloning.
        let edge_highlights: Vec<bool> = routed_edges
            .iter()
            .map(|r| {
                let Some(e) = st.edges.get(r.edge_idx) else {
                    return false;
                };
                active_focus.is_some_and(|f| e.from_idx == f || e.to_idx == f)
            })
            .collect();
        let routed_edges_for_canvas = Rc::clone(&routed_edges);

        let accent_color = t.accent;
        let inferred_color = t.purple;
        let muted_phys_color = if selected.is_some() {
            with_alpha(t.text_3, if t.is_dark { 0.16 } else { 0.14 })
        } else if active_focus.is_some() {
            with_alpha(t.text_3, if t.is_dark { 0.22 } else { 0.18 })
        } else if dense_edges {
            with_alpha(t.text_3, if t.is_dark { 0.44 } else { 0.40 })
        } else {
            with_alpha(t.text_3, if t.is_dark { 0.58 } else { 0.52 })
        };
        let muted_inf_color = if selected.is_some() {
            with_alpha(inferred_color, if t.is_dark { 0.14 } else { 0.11 })
        } else if active_focus.is_some() {
            with_alpha(inferred_color, if t.is_dark { 0.19 } else { 0.15 })
        } else if dense_edges {
            with_alpha(inferred_color, if t.is_dark { 0.34 } else { 0.28 })
        } else {
            with_alpha(inferred_color, if t.is_dark { 0.46 } else { 0.40 })
        };
        let dot_color = with_alpha(t.text_3, if t.is_dark { 0.15 } else { 0.18 });
        let multi_schema = st
            .nodes
            .first()
            .is_some_and(|first| st.nodes.iter().any(|n| n.schema != first.schema));

        let toolbar = self.render_er_toolbar(
            st, &query, selected, picker_open, &picker_options, picker_hi,
            &edge_count_by_node, multi_schema, only_related, visible_set.len(), visible_edge_count, t, cx,
        );
        let vp_bounds_cell = Rc::clone(&st.viewport_bounds);
        let lines_canvas = canvas(
            move |bounds: Bounds<Pixels>, _window, _cx| {
                vp_bounds_cell.set((
                    f32::from(bounds.origin.x),
                    f32::from(bounds.origin.y),
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                ));
            },
            move |bounds: Bounds<Pixels>, _, window, _| {
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                let bw = f32::from(bounds.size.width);
                let bh = f32::from(bounds.size.height);

                // Subtle dot-grid background scaled with zoom (kept >= 28px pitch for low quad count)
                let mut step = 32.0 * zoom;
                while step < 28.0 {
                    step *= 2.0;
                }
                while step > 64.0 {
                    step *= 0.5;
                }
                if step >= 24.0 && bw > 0.0 && bh > 0.0 {
                    let dot_sz = if zoom >= 0.7 { 2.0 } else { 1.5 };
                    let start_x = pan_x.rem_euclid(step);
                    let start_y = pan_y.rem_euclid(step);
                    let mut gy = start_y;
                    while gy < bh {
                        let mut gx = start_x;
                        while gx < bw {
                            window.paint_quad(
                                gpui::fill(
                                    Bounds::new(
                                        point(px(ox + gx), px(oy + gy)),
                                        size(px(dot_sz), px(dot_sz)),
                                    ),
                                    dot_color,
                                )
                                .corner_radii(px(dot_sz * 0.5)),
                            );
                            gx += step;
                        }
                        gy += step;
                    }
                }

                // Paint orthogonal connectors directly with viewport-clipped GPU quads
                // (muted pass first, then highlighted pass on top) — zero CPU path dashing.
                let dash_scale = zoom.clamp(0.65, 1.25);
                let dash_len = (6.0 * dash_scale).clamp(4.0, 9.0);
                let gap_len = (4.5 * dash_scale).clamp(3.0, 7.0);
                let marker_scale = zoom.clamp(0.55, 1.20);
                let draw_markers = zoom >= 0.42;

                let make_prong_pb = |width: f32| {
                    PathBuilder::stroke(px(width)).with_style(PathStyle::Stroke(StrokeOptions {
                        line_width: width,
                        line_cap: LineCap::Butt,
                        line_join: LineJoin::Miter,
                        miter_limit: 4.0,
                    }))
                };
                let mut mk_muted_phys = make_prong_pb(1.25);
                let mut mk_muted_inf = make_prong_pb(1.15);
                let mut mk_hi_phys = make_prong_pb(1.75);
                let mut mk_hi_inf = make_prong_pb(1.70);
                let mut any_mk_muted_phys = false;
                let mut any_mk_muted_inf = false;
                let mut any_mk_hi_phys = false;
                let mut any_mk_hi_inf = false;

                let mut hi_dots: Vec<(f32, f32, gpui::Hsla)> = Vec::new();
                let ep_pad = 16.0_f32;
                let bar_h = 8.4 * marker_scale;
                let bar_w_muted = 1.35_f32;
                let bar_w_hi = 1.85_f32;

                // Pass 0: muted edges; Pass 1: highlighted edges on top
                for want_hi in [false, true] {
                    for (idx, r) in routed_edges_for_canvas.iter().enumerate() {
                        let is_hi = edge_highlights.get(idx).copied().unwrap_or(false);
                        if is_hi != want_hi || r.points.len() < 2 {
                            continue;
                        }
                        let (color, stroke_w) = match (is_hi, r.inferred) {
                            (false, false) => (muted_phys_color, 1.3),
                            (false, true) => (muted_inf_color, 1.2),
                            (true, false) => (accent_color, 2.0),
                            (true, true) => (inferred_color, 1.9),
                        };
                        paint_orthogonal_edge_quads(
                            window,
                            &r.points,
                            zoom,
                            pan_x,
                            pan_y,
                            ox,
                            oy,
                            bw,
                            bh,
                            stroke_w,
                            color,
                            r.inferred,
                            dash_len,
                            gap_len,
                        );

                        let (Some(&(wsx, wsy)), Some(&(wtx, wty))) =
                            (r.points.first(), r.points.last())
                        else {
                            continue;
                        };
                        let sx = wsx * zoom + pan_x;
                        let sy = wsy * zoom + pan_y;
                        let tx = wtx * zoom + pan_x;
                        let ty = wty * zoom + pan_y;

                        let src_vis = sx >= -ep_pad
                            && sx <= bw + ep_pad
                            && sy >= -ep_pad
                            && sy <= bh + ep_pad;
                        let dst_vis = tx >= -ep_pad
                            && tx <= bw + ep_pad
                            && ty >= -ep_pad
                            && ty <= bh + ep_pad;

                        if draw_markers {
                            if src_vis {
                                match (is_hi, r.inferred) {
                                    (false, false) => {
                                        append_crows_foot_prongs(
                                            &mut mk_muted_phys,
                                            ox + sx,
                                            oy + sy,
                                            r.from_out_dir,
                                            marker_scale,
                                        );
                                        any_mk_muted_phys = true;
                                    }
                                    (false, true) => {
                                        append_crows_foot_prongs(
                                            &mut mk_muted_inf,
                                            ox + sx,
                                            oy + sy,
                                            r.from_out_dir,
                                            marker_scale,
                                        );
                                        any_mk_muted_inf = true;
                                    }
                                    (true, false) => {
                                        append_crows_foot_prongs(
                                            &mut mk_hi_phys,
                                            ox + sx,
                                            oy + sy,
                                            r.from_out_dir,
                                            marker_scale,
                                        );
                                        any_mk_hi_phys = true;
                                    }
                                    (true, true) => {
                                        append_crows_foot_prongs(
                                            &mut mk_hi_inf,
                                            ox + sx,
                                            oy + sy,
                                            r.from_out_dir,
                                            marker_scale,
                                        );
                                        any_mk_hi_inf = true;
                                    }
                                }
                            }
                            if dst_vis {
                                // PK target ("one" side) perpendicular tick bar as a single quad
                                let bw_tick = if is_hi { bar_w_hi } else { bar_w_muted };
                                let bar_x = ox + tx + r.to_out_dir * (6.5 * marker_scale);
                                window.paint_quad(
                                    gpui::fill(
                                        Bounds::new(
                                            point(
                                                px(bar_x - bw_tick * 0.5),
                                                px(oy + ty - bar_h * 0.5),
                                            ),
                                            size(px(bw_tick), px(bar_h)),
                                        ),
                                        color,
                                    )
                                    .corner_radii(px(bw_tick * 0.5)),
                                );
                            }
                        }

                        if is_hi {
                            if src_vis {
                                hi_dots.push((ox + sx, oy + sy, color));
                            }
                            if dst_vis {
                                hi_dots.push((ox + tx, oy + ty, color));
                            }
                        }
                    }
                }

                if any_mk_muted_phys {
                    if let Ok(path) = mk_muted_phys.build() {
                        window.paint_path(path, muted_phys_color);
                    }
                }
                if any_mk_muted_inf {
                    if let Ok(path) = mk_muted_inf.build() {
                        window.paint_path(path, muted_inf_color);
                    }
                }
                if any_mk_hi_phys {
                    if let Ok(path) = mk_hi_phys.build() {
                        window.paint_path(path, accent_color);
                    }
                }
                if any_mk_hi_inf {
                    if let Ok(path) = mk_hi_inf.build() {
                        window.paint_path(path, inferred_color);
                    }
                }
                if !hi_dots.is_empty() {
                    let dot_r = (2.8 * zoom.clamp(0.65, 1.2)).max(2.0);
                    for (dx, dy, col) in hi_dots {
                        window.paint_quad(
                            gpui::fill(
                                Bounds::new(
                                    point(px(dx - dot_r), px(dy - dot_r)),
                                    size(px(dot_r * 2.0), px(dot_r * 2.0)),
                                ),
                                col,
                            )
                            .corner_radii(px(dot_r)),
                        );
                    }
                }
            },
        )
        .absolute()
        .inset_0();

        let cards = self.render_er_cards(
            st, &visible_set, &highlighted_nodes, &highlighted_cols, &inferred_fk_cols,
            selected, hovered, active_focus, zoom, pan_x, pan_y, compact_cards, multi_schema, t, cx,
        );
        let (bottom_left_hud, zoom_hud) = self.render_er_huds(
            st, selected, outgoing_neighbors, incoming_neighbors,
            has_physical_edges, has_inferred_edges, zoom, t, cx,
        );
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(
                div()
                    .id("er-canvas-viewport")
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .bg(t.window_bg)
                    .when(is_dragging, |d| d.cursor_grabbing())
                    .when(!is_dragging, |d| d.cursor_grab())
                    .on_pinch(cx.listener(|this, ev: &PinchEvent, _, cx| {
                        cx.stop_propagation();
                        let factor = (1.0 + ev.delta).clamp(0.70, 1.40);
                        this.zoom_er_around_window_pos(
                            f32::from(ev.position.x),
                            f32::from(ev.position.y),
                            factor,
                            cx,
                        );
                    }))
                    .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                        cx.stop_propagation();
                        let zoom_modifier = ev.modifiers.platform || ev.modifiers.control;
                        match ev.delta {
                            ScrollDelta::Lines(delta) => {
                                // Standard mouse scroll wheel -> free zoom centered at cursor
                                if delta.y.abs() > f32::EPSILON {
                                    let factor = (1.0 + delta.y * 0.12).clamp(0.72, 1.38);
                                    this.zoom_er_around_window_pos(
                                        f32::from(ev.position.x),
                                        f32::from(ev.position.y),
                                        factor,
                                        cx,
                                    );
                                }
                            }
                            ScrollDelta::Pixels(delta) => {
                                let dx = f32::from(delta.x);
                                let dy = f32::from(delta.y);
                                if zoom_modifier {
                                    // Cmd/Ctrl + Trackpad scroll -> smooth zoom centered at cursor
                                    if dy.abs() > f32::EPSILON {
                                        let factor = (1.0 + dy * 0.008).clamp(0.80, 1.25);
                                        this.zoom_er_around_window_pos(
                                            f32::from(ev.position.x),
                                            f32::from(ev.position.y),
                                            factor,
                                            cx,
                                        );
                                    }
                                } else if let Some(st) = this.er_diagram_state.as_mut() {
                                    // Two-finger trackpad scroll -> smooth pan
                                    st.pan_x += dx;
                                    st.pan_y += dy;
                                    this.notify_workspace(cx);
                                }
                            }
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, window, cx| {
                            if this.data.open_dropdown == Some(ER_TABLE_PICKER_ID) {
                                this.data.open_dropdown = None;
                                this.focus_handle.focus(window, cx);
                                this.notify_workspace(cx);
                                return;
                            }
                            if ev.click_count >= 2 {
                                this.fit_er_diagram_to_view(cx);
                                return;
                            }
                            if let Some(st) = this.er_diagram_state.as_mut() {
                                st.selected_node = None;
                                st.drag = Some(crate::ui::state::ErDragState {
                                    start_mouse_x: f32::from(ev.position.x),
                                    start_mouse_y: f32::from(ev.position.y),
                                    mode: ErDragMode::Pan {
                                        orig_pan_x: st.pan_x,
                                        orig_pan_y: st.pan_y,
                                    },
                                });
                            }
                            this.notify_workspace(cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            if let Some(st) = this.er_diagram_state.as_mut() {
                                st.drag = Some(crate::ui::state::ErDragState {
                                    start_mouse_x: f32::from(ev.position.x),
                                    start_mouse_y: f32::from(ev.position.y),
                                    mode: ErDragMode::Pan {
                                        orig_pan_x: st.pan_x,
                                        orig_pan_y: st.pan_y,
                                    },
                                });
                            }
                            this.notify_workspace(cx);
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Middle,
                        cx.listener(|this, _, _, cx| {
                            this.clear_er_drag();
                            this.notify_workspace(cx);
                        }),
                    )
                    .child(lines_canvas)
                    .children(cards)
                    .when_some(bottom_left_hud, |d, hud| d.child(hud))
                    .child(zoom_hud)
                    .when(!st.loading && visible_set.is_empty(), |d| {
                        d.child(
                            div()
                                .absolute()
                                .inset_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(t.fs_md())
                                .text_color(t.text_3)
                                .child(if st.nodes.is_empty() {
                                    tr("当前库暂无可展示的数据表", "No tables to display in this database")
                                } else if only_related {
                                    tr(
                                        "当前库中没有检测到外键关联的表（可取消勾选「仅看有关联的表」）",
                                        "No tables with foreign keys detected (uncheck \"Related Only\" to show all)",
                                    )
                                } else {
                                    tr("没有匹配的表", "No matching tables")
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}

