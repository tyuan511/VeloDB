use crate::adapter::{ColumnDef, SchemaObjectType, TableStructure};
use crate::ui::app::VeloDbApp;
use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, matches_search_query, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{ErDiagramState, ErDragMode, ErEdge, ErNode, TabItem, TabKind};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    canvas, div, point, prelude::*, px, AnyElement, Bounds, Context, InteractiveElement,
    MouseButton, MouseMoveEvent, ParentElement, PathBuilder, Pixels, Styled,
};
use gpui_component::input::{Input, InputEvent, InputState};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const CARD_WIDTH: f32 = 236.0;
const CARD_HEADER_H: f32 = 34.0;
const CARD_ROW_H: f32 = 22.0;
const MAX_VISIBLE_COLS: usize = 12;
const ER_LOAD_CONCURRENCY: usize = 8;

pub(super) fn node_height(col_count: usize) -> f32 {
    let shown = col_count.min(MAX_VISIBLE_COLS);
    let extra = if col_count > MAX_VISIBLE_COLS { 1 } else { 0 };
    CARD_HEADER_H + (shown + extra) as f32 * CARD_ROW_H + 10.0
}

pub(super) fn build_er_graph(structures: &[TableStructure]) -> (Vec<ErNode>, Vec<ErEdge>) {
    let mut nodes: Vec<ErNode> = structures
        .iter()
        .map(|s| ErNode {
            schema: s.schema.clone(),
            table: s.table.clone(),
            columns: s.columns.iter().cloned().collect(),
            x: 0.0,
            y: 0.0,
        })
        .collect();

    let mut index_by_full: HashMap<(String, String), usize> = HashMap::new();
    let mut index_by_name: HashMap<String, usize> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        index_by_full.insert(
            (n.schema.to_ascii_lowercase(), n.table.to_ascii_lowercase()),
            i,
        );
        index_by_name
            .entry(n.table.to_ascii_lowercase())
            .or_insert(i);
    }

    let mut edges = Vec::new();
    for (from_idx, node) in nodes.iter().enumerate() {
        for (col_idx, col) in node.columns.iter().enumerate() {
            let Some(ref raw_target) = col.fk_table else {
                continue;
            };
            let target_trimmed = raw_target.trim();
            if target_trimmed.is_empty() {
                continue;
            }
            let to_idx = if let Some((sch, tbl)) = target_trimmed.split_once('.') {
                index_by_full
                    .get(&(sch.to_ascii_lowercase(), tbl.to_ascii_lowercase()))
                    .or_else(|| index_by_name.get(&tbl.to_ascii_lowercase()))
                    .copied()
            } else {
                index_by_full
                    .get(&(
                        node.schema.to_ascii_lowercase(),
                        target_trimmed.to_ascii_lowercase(),
                    ))
                    .or_else(|| index_by_name.get(&target_trimmed.to_ascii_lowercase()))
                    .copied()
            };
            let Some(to_idx) = to_idx else {
                continue;
            };
            let to_col = col
                .fk_column
                .clone()
                .filter(|c| !c.trim().is_empty())
                .unwrap_or_else(|| "id".to_string());
            let to_col_idx = nodes[to_idx]
                .columns
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(&to_col))
                .unwrap_or(0);
            edges.push(ErEdge {
                from_idx,
                from_col: col.name.clone(),
                from_col_idx: col_idx,
                to_idx,
                to_col,
                to_col_idx,
            });
        }
    }

    layout_er_graph(&mut nodes, &edges);
    (nodes, edges)
}

pub(super) fn layout_er_graph(nodes: &mut [ErNode], edges: &[ErEdge]) {
    if nodes.is_empty() {
        return;
    }
    let n = nodes.len();
    let mut in_deg = vec![0usize; n];
    let mut out_deg = vec![0usize; n];
    for e in edges {
        if e.from_idx != e.to_idx {
            out_deg[e.from_idx] += 1;
            in_deg[e.to_idx] += 1;
        }
    }

    // Group related tables first (parents with highest in-degree on the left), isolated below.
    let mut related: Vec<usize> = (0..n)
        .filter(|&i| in_deg[i] > 0 || out_deg[i] > 0)
        .collect();
    related.sort_by(|&a, &b| {
        in_deg[b]
            .cmp(&in_deg[a])
            .then_with(|| out_deg[a].cmp(&out_deg[b]))
            .then_with(|| nodes[a].table.cmp(&nodes[b].table))
    });

    let mut isolated: Vec<usize> = (0..n)
        .filter(|&i| in_deg[i] == 0 && out_deg[i] == 0)
        .collect();
    isolated.sort_by(|&a, &b| nodes[a].table.cmp(&nodes[b].table));

    let gap_x = 76.0;
    let gap_y = 44.0;
    let start_x = 40.0;
    let mut cur_y = 40.0;

    let place_grid = |indices: &[usize], nodes: &mut [ErNode], start_y: f32| -> f32 {
        if indices.is_empty() {
            return start_y;
        }
        let cols_per_row = (indices.len() as f32).sqrt().ceil().clamp(2.0, 5.0) as usize;
        let mut y = start_y;
        for row_chunk in indices.chunks(cols_per_row) {
            let mut max_h = 0.0_f32;
            for (ci, &idx) in row_chunk.iter().enumerate() {
                nodes[idx].x = start_x + ci as f32 * (CARD_WIDTH + gap_x);
                nodes[idx].y = y;
                max_h = max_h.max(node_height(nodes[idx].columns.len()));
            }
            y += max_h + gap_y;
        }
        y
    };

    cur_y = place_grid(&related, nodes, cur_y);
    if !related.is_empty() && !isolated.is_empty() {
        cur_y += 24.0;
    }
    let _ = place_grid(&isolated, nodes, cur_y);
}

pub(super) fn export_mermaid_er(nodes: &[ErNode], edges: &[ErEdge]) -> String {
    let mut lines = vec!["erDiagram".to_string()];
    let sanitize = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '_'
                }
            })
            .collect()
    };
    for node in nodes {
        lines.push(format!("    {} {{", sanitize(&node.table)));
        for col in &node.columns {
            let dtype = sanitize(col.data_type.split('(').next().unwrap_or("text"));
            let cname = sanitize(&col.name);
            let mut tags = Vec::new();
            if col.is_pk {
                tags.push("PK");
            }
            if col.fk_table.is_some() {
                tags.push("FK");
            }
            if tags.is_empty() {
                lines.push(format!("        {dtype} {cname}"));
            } else {
                lines.push(format!("        {dtype} {cname} {}", tags.join(",")));
            }
        }
        lines.push("    }".to_string());
    }
    for edge in edges {
        if let (Some(from), Some(to)) = (nodes.get(edge.from_idx), nodes.get(edge.to_idx)) {
            lines.push(format!(
                "    {} }}o--|| {} : \"{} -> {}\"",
                sanitize(&from.table),
                sanitize(&to.table),
                edge.from_col,
                edge.to_col
            ));
        }
    }
    lines.join("\n")
}

fn col_anchor_y(node: &ErNode, col_idx: usize, zoom: f32) -> f32 {
    let clamped = col_idx.min(MAX_VISIBLE_COLS.saturating_sub(1));
    (node.y + CARD_HEADER_H + clamped as f32 * CARD_ROW_H + CARD_ROW_H * 0.5) * zoom
}

impl VeloDbApp {
    pub fn open_er_diagram_tab(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.active_driver().uses_json() {
            self.show_toast("当前文档/键值数据库不支持关系型 ER 图", cx);
            return;
        }
        if let Some(existing) = self.data.tabs.iter().find(|t| t.kind == TabKind::ErDiagram) {
            self.data.active_tab_id = existing.id.clone();
            cx.notify();
            return;
        }
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索高亮数据表…"));
        cx.subscribe(&search_input, |_, _, ev: &InputEvent, cx| {
            if matches!(ev, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();

        let id = "tab-er-diagram".to_string();
        self.er_diagram_state = Some(ErDiagramState {
            nodes: Vec::new(),
            edges: Vec::new(),
            search_input,
            selected_node: None,
            only_related: false,
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            drag: None,
            loading: false,
            loaded_count: 0,
            total_count: 0,
            error: None,
            req_id: 0,
        });
        self.data.tabs.push(TabItem {
            id: id.clone(),
            title: "ER 关系图".to_string(),
            kind: TabKind::ErDiagram,
            table_state: None,
            sql_state: None,
        });
        self.data.active_tab_id = id;
        self.refresh_er_diagram(cx);
    }

    pub fn refresh_er_diagram(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let tables: Vec<(String, String)> = self
            .data
            .schema_objects
            .values()
            .flat_map(|v| v.iter())
            .filter(|o| o.object_type == SchemaObjectType::Table)
            .map(|o| (o.schema.clone(), o.name.clone()))
            .collect();

        let req_id = {
            let Some(st) = self.er_diagram_state.as_mut() else {
                return;
            };
            st.req_id = st.req_id.wrapping_add(1);
            st.loading = true;
            st.error = None;
            st.loaded_count = 0;
            st.total_count = tables.len();
            st.selected_node = None;
            st.drag = None;
            st.req_id
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        if tables.is_empty() {
            if let Some(st) = self.er_diagram_state.as_mut() {
                st.loading = false;
                st.nodes.clear();
                st.edges.clear();
            }
            cx.notify();
            return;
        }

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Option<TableStructure>>();
        let bg_rt = rt.clone();
        rt.spawn(async move {
            let sem = Arc::new(tokio::sync::Semaphore::new(ER_LOAD_CONCURRENCY));
            let mut join_set = tokio::task::JoinSet::new();
            for (sch, tbl) in tables {
                let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                    break;
                };
                let adapter = Arc::clone(&adapter);
                let tx = tx.clone();
                join_set.spawn_on(
                    async move {
                        let _permit = permit;
                        let st = adapter.get_table_structure(&sch, &tbl).await.ok();
                        let _ = tx.send(st);
                    },
                    &bg_rt,
                );
            }
            while join_set.join_next().await.is_some() {}
        });

        cx.spawn(async move |this, cx| {
            let mut structures = Vec::new();
            while let Some(item) = rx.recv().await {
                if let Some(s) = item {
                    structures.push(s);
                }
                let count = structures.len();
                let keep = this
                    .update(cx, |app, cx| {
                        if app.session_generation != session {
                            return false;
                        }
                        let Some(st) = app.er_diagram_state.as_mut() else {
                            return false;
                        };
                        if st.req_id != req_id {
                            return false;
                        }
                        st.loaded_count = count;
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    return;
                }
            }

            structures.sort_by(|a, b| a.schema.cmp(&b.schema).then_with(|| a.table.cmp(&b.table)));
            let (nodes, edges) = build_er_graph(&structures);
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let Some(st) = app.er_diagram_state.as_mut() else {
                    return;
                };
                if st.req_id != req_id {
                    return;
                }
                st.loading = false;
                st.nodes = nodes;
                st.edges = edges;
                st.pan_x = 0.0;
                st.pan_y = 0.0;
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn handle_er_mouse_move(&mut self, ev: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let Some(st) = self.er_diagram_state.as_mut() else {
            return false;
        };
        let Some(drag) = st.drag else {
            return false;
        };
        let mx = f32::from(ev.position.x);
        let my = f32::from(ev.position.y);
        let dx = mx - drag.start_mouse_x;
        let dy = my - drag.start_mouse_y;
        match drag.mode {
            ErDragMode::Pan { orig_pan_x, orig_pan_y } => {
                st.pan_x = orig_pan_x + dx;
                st.pan_y = orig_pan_y + dy;
            }
            ErDragMode::Node { node_idx, orig_x, orig_y } => {
                if let Some(node) = st.nodes.get_mut(node_idx) {
                    node.x = (orig_x + dx / st.zoom).max(0.0);
                    node.y = (orig_y + dy / st.zoom).max(0.0);
                }
            }
        }
        cx.notify();
        true
    }

    pub(super) fn clear_er_drag(&mut self) {
        if let Some(st) = self.er_diagram_state.as_mut() {
            st.drag = None;
        }
    }

    pub(super) fn render_er_diagram_view(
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
                .child("未加载 ER 图")
                .into_any_element();
        };

        let query = st.search_input.read(cx).value();
        let zoom = st.zoom;
        let pan_x = st.pan_x;
        let pan_y = st.pan_y;
        let only_related = st.only_related;
        let selected = st.selected_node;

        let mut related_indices: HashSet<usize> = HashSet::new();
        for e in &st.edges {
            related_indices.insert(e.from_idx);
            related_indices.insert(e.to_idx);
        }

        let mut visible_set: HashSet<usize> = HashSet::new();
        for (i, n) in st.nodes.iter().enumerate() {
            if only_related && !related_indices.contains(&i) {
                continue;
            }
            if !query.trim().is_empty() && !matches_search_query(&n.schema, &n.table, &query) {
                continue;
            }
            visible_set.insert(i);
        }

        // Highlight set when a table is selected: itself + directly connected neighbors.
        let mut highlighted_nodes: HashSet<usize> = HashSet::new();
        if let Some(sel) = selected {
            highlighted_nodes.insert(sel);
            for e in &st.edges {
                if e.from_idx == sel {
                    highlighted_nodes.insert(e.to_idx);
                }
                if e.to_idx == sel {
                    highlighted_nodes.insert(e.from_idx);
                }
            }
        }

        let edge_draw_list: Vec<(f32, f32, f32, f32, bool, bool)> = st
            .edges
            .iter()
            .filter(|e| visible_set.contains(&e.from_idx) && visible_set.contains(&e.to_idx))
            .filter_map(|e| {
                let from = st.nodes.get(e.from_idx)?;
                let to = st.nodes.get(e.to_idx)?;
                let from_left = from.x * zoom + pan_x;
                let from_right = (from.x + CARD_WIDTH) * zoom + pan_x;
                let to_left = to.x * zoom + pan_x;
                let to_right = (to.x + CARD_WIDTH) * zoom + pan_x;

                let (x1, x2, same_right_side) = if e.from_idx == e.to_idx {
                    (from_right, to_right, true)
                } else if from_right + 12.0 <= to_left {
                    (from_right, to_left, false)
                } else if to_right + 12.0 <= from_left {
                    (from_left, to_right, false)
                } else {
                    (from_right, to_right, true)
                };
                let y1 = col_anchor_y(from, e.from_col_idx, zoom) + pan_y;
                let y2 = col_anchor_y(to, e.to_col_idx, zoom) + pan_y;
                let is_hi = selected.is_some_and(|s| e.from_idx == s || e.to_idx == s);
                Some((x1, y1, x2, y2, is_hi, same_right_side))
            })
            .collect();

        let accent_color = t.accent;
        let line_color = if selected.is_some() {
            with_alpha(t.border_strong, 0.35)
        } else {
            t.border_strong
        };
        let multi_schema = st
            .nodes
            .first()
            .is_some_and(|first| st.nodes.iter().any(|n| n.schema != first.schema));

        let toolbar_btn = |id: &'static str, label: String, active: bool| {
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
        };

        let toolbar = div()
            .px(px(12.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .w(px(220.0))
                            .h(px(26.0))
                            .px(px(8.0))
                            .rounded(px(5.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(hgi("search", 12.0, t.text_3))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&st.search_input)
                                        .appearance(false)
                                        .cleanable(true)
                                        .px_0()
                                        .py_0()
                                        .h(px(22.0))
                                        .text_size(t.fs_sm()),
                                ),
                            ),
                    )
                    .child(
                        toolbar_btn(
                            "er-only-related",
                            format!(
                                "{} 仅看有关联的表",
                                if only_related { "☑" } else { "☐" }
                            ),
                            only_related,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(st) = this.er_diagram_state.as_mut() {
                                st.only_related = !st.only_related;
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(if st.loading {
                                format!("正在加载表结构 {} / {}…", st.loaded_count, st.total_count)
                            } else {
                                format!(
                                    "共 {} 张表 · {} 条外键关系（拖拽空白平移，拖拽表头调整位置）",
                                    visible_set.len(),
                                    edge_draw_list.len()
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        toolbar_btn("er-zoom-out", "−".into(), false).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    st.zoom = (st.zoom - 0.1).clamp(0.5, 1.5);
                                }
                                cx.notify();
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
                                st.zoom = 1.0;
                                st.pan_x = 0.0;
                                st.pan_y = 0.0;
                            }
                            cx.notify();
                        })),
                    )
                    .child(
                        toolbar_btn("er-zoom-in", "+".into(), false).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    st.zoom = (st.zoom + 0.1).clamp(0.5, 1.5);
                                }
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        toolbar_btn("er-relayout", "自动排版".into(), false).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    let edges = st.edges.clone();
                                    layout_er_graph(&mut st.nodes, &edges);
                                    st.pan_x = 0.0;
                                    st.pan_y = 0.0;
                                }
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        toolbar_btn("er-copy-mermaid", "复制 Mermaid".into(), false).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_ref() {
                                    let md = export_mermaid_er(&st.nodes, &st.edges);
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(md));
                                    this.show_toast("已复制 Mermaid ER 图代码", cx);
                                }
                            }),
                        ),
                    )
                    .child(
                        toolbar_btn("er-refresh", "刷新".into(), false).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.refresh_er_diagram(cx);
                            },
                        )),
                    ),
            );

        let lines_canvas = canvas(
            |_bounds, _window, _cx| {},
            move |bounds: Bounds<Pixels>, _, window, _| {
                let ox = f32::from(bounds.origin.x);
                let oy = f32::from(bounds.origin.y);
                for (x1, y1, x2, y2, is_hi, same_right_side) in &edge_draw_list {
                    let p1 = point(px(ox + x1), px(oy + y1));
                    let p2 = point(px(ox + x2), px(oy + y2));
                    let (c1, c2) = if *same_right_side {
                        let arch = ((y2 - y1).abs() * 0.25).clamp(48.0, 110.0);
                        let ctrl_x = ox + x1.max(*x2) + arch;
                        (point(px(ctrl_x), px(oy + y1)), point(px(ctrl_x), px(oy + y2)))
                    } else {
                        let dx = (x2 - x1).abs();
                        let curve = (dx * 0.45).clamp(42.0, 140.0);
                        let (c1x, c2x) = if x2 >= x1 {
                            (ox + x1 + curve, ox + x2 - curve)
                        } else {
                            (ox + x1 - curve, ox + x2 + curve)
                        };
                        (point(px(c1x), px(oy + y1)), point(px(c2x), px(oy + y2)))
                    };
                    let mut pb = PathBuilder::stroke(px(if *is_hi { 2.2 } else { 1.3 }));
                    pb.move_to(p1);
                    pb.cubic_bezier_to(p2, c1, c2);
                    if let Ok(path) = pb.build() {
                        window.paint_path(path, if *is_hi { accent_color } else { line_color });
                    }
                }
            },
        )
        .absolute()
        .inset_0();

        let cards: Vec<AnyElement> = st
            .nodes
            .iter()
            .enumerate()
            .filter(|(i, _)| visible_set.contains(i))
            .map(|(i, node)| {
                let is_selected = selected == Some(i);
                let is_connected = selected.is_none() || highlighted_nodes.contains(&i);
                let card_x = node.x * zoom + pan_x;
                let card_y = node.y * zoom + pan_y;
                let card_w = CARD_WIDTH * zoom;
                let orig_x = node.x;
                let orig_y = node.y;
                let title = if multi_schema && !node.schema.is_empty() {
                    format!("{}.{}", node.schema, node.table)
                } else {
                    node.table.clone()
                };
                let open_sch = node.schema.clone();
                let open_tbl = node.table.clone();
                let open_tip_theme = *t;
                let hidden_cols = node.columns.len().saturating_sub(MAX_VISIBLE_COLS);

                div()
                    .id(("er-node", i))
                    .absolute()
                    .left(px(card_x))
                    .top(px(card_y))
                    .w(px(card_w))
                    .rounded(px(8.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(if is_selected {
                        t.accent
                    } else if selected.is_some() && is_connected {
                        with_alpha(t.accent, 0.55)
                    } else {
                        t.border_strong
                    })
                    .shadow_md()
                    .overflow_hidden()
                    .when(!is_connected, |d| d.opacity(0.4))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                            cx.stop_propagation();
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
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .h(px(CARD_HEADER_H * zoom))
                            .px(px(10.0 * zoom))
                            .bg(if is_selected {
                                t.accent_soft
                            } else {
                                t.surface_1
                            })
                            .border_b_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .cursor_grab()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(hgi(
                                        "table",
                                        (12.0 * zoom).clamp(9.0, 15.0),
                                        if is_selected { t.accent } else { t.text_2 },
                                    ))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px((12.5 * zoom).clamp(9.0, 16.0)))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(if is_selected { t.accent } else { t.text_1 })
                                            .child(title),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("er-open-tbl", i))
                                    .w(px(20.0 * zoom))
                                    .h(px(20.0 * zoom))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            "打开数据表".to_string(),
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
                                        this.open_table_tab(&open_sch, &open_tbl, None, window, cx);
                                    }))
                                    .child(hgi("link-up", (11.0 * zoom).clamp(8.0, 14.0), t.text_3)),
                            ),
                    )
                    .child(
                        div()
                            .py(px(4.0 * zoom))
                            .flex()
                            .flex_col()
                            .children(node.columns.iter().take(MAX_VISIBLE_COLS).map(|c: &ColumnDef| {
                                let is_fk = c.fk_table.is_some();
                                div()
                                    .h(px(CARD_ROW_H * zoom))
                                    .px(px(10.0 * zoom))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .text_size(px((11.5 * zoom).clamp(8.5, 14.5)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .when(c.is_pk, |d| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(px((9.5 * zoom).clamp(7.5, 12.0)))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(t.amber)
                                                        .child("PK"),
                                                )
                                            })
                                            .when(is_fk, |d| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(px((9.5 * zoom).clamp(7.5, 12.0)))
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(t.accent)
                                                        .child("FK"),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_color(if c.is_pk || is_fk {
                                                        t.text_1
                                                    } else {
                                                        t.text_2
                                                    })
                                                    .child(c.name.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px((10.0 * zoom).clamp(7.5, 13.0)))
                                            .text_color(t.text_3)
                                            .child(
                                                c.data_type
                                                    .split('(')
                                                    .next()
                                                    .unwrap_or(&c.data_type)
                                                    .to_string(),
                                            ),
                                    )
                            }))
                            .when(hidden_cols > 0, |d| {
                                d.child(
                                    div()
                                        .h(px(CARD_ROW_H * zoom))
                                        .px(px(10.0 * zoom))
                                        .flex()
                                        .items_center()
                                        .text_size(px((10.5 * zoom).clamp(8.0, 13.0)))
                                        .text_color(t.text_3)
                                        .child(format!("… 其余 {hidden_cols} 列")),
                                )
                            }),
                    )
                    .into_any_element()
            })
            .collect();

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
                    .cursor_grab()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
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
                            cx.notify();
                        }),
                    )
                    .child(lines_canvas)
                    .children(cards)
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
                                    "当前库暂无可展示的数据表"
                                } else if only_related {
                                    "当前库中没有检测到外键关联的表（可取消勾选「仅看有关联的表」）"
                                } else {
                                    "没有匹配的表"
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn col(name: &str, data_type: &str, is_pk: bool, fk: Option<(&str, &str)>) -> ColumnDef {
        ColumnDef {
            name: name.into(),
            data_type: data_type.into(),
            is_pk,
            fk_table: fk.map(|(t, _)| t.into()),
            fk_column: fk.map(|(_, c)| c.into()),
            nullable: false,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }
    }

    #[test]
    fn builds_er_graph_layout_and_mermaid_export() {
        let users = TableStructure {
            schema: "public".into(),
            table: "users".into(),
            columns: vec![col("id", "bigint", true, None), col("email", "varchar(255)", false, None)].into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: String::new(),
        };
        let orders = TableStructure {
            schema: "public".into(),
            table: "orders".into(),
            columns: vec![
                col("id", "bigint", true, None),
                col("user_id", "bigint", false, Some(("users", "id"))),
            ]
            .into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: String::new(),
        };
        let (nodes, edges) = build_er_graph(&[users, orders]);
        assert_eq!(nodes.len(), 2);
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].from_idx, 1);
        assert_eq!(edges[0].to_idx, 0);
        assert_ne!((nodes[0].x, nodes[0].y), (nodes[1].x, nodes[1].y));

        let md = export_mermaid_er(&nodes, &edges);
        assert!(md.starts_with("erDiagram"));
        assert!(md.contains("bigint id PK"));
        assert!(md.contains("orders }o--|| users : \"user_id -> id\""));

        // Self-referencing FK and schema-qualified FK target
        let categories = TableStructure {
            schema: "catalog".into(),
            table: "categories".into(),
            columns: vec![
                col("id", "int", true, None),
                col("parent_id", "int", false, Some(("catalog.categories", "id"))),
            ]
            .into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: String::new(),
        };
        let (self_nodes, self_edges) = build_er_graph(&[categories]);
        assert_eq!(self_nodes.len(), 1);
        assert_eq!(self_edges.len(), 1);
        assert_eq!(self_edges[0].from_idx, 0);
        assert_eq!(self_edges[0].to_idx, 0);
    }
}
