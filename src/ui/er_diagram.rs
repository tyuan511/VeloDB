use crate::adapter::{ColumnDef, SchemaObjectType, TableStructure};
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, matches_search_query, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{ErDiagramState, ErDragMode, ErEdge, ErNode, TabItem, TabKind};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    canvas, div, point, prelude::*, px, size, AnyElement, Bounds, Context, InteractiveElement,
    MouseButton, MouseMoveEvent, ParentElement, PathBuilder, PinchEvent, Pixels, ScrollDelta,
    ScrollEvent, Styled,
};
use gpui_component::input::{Input, InputEvent, InputState};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

const CARD_WIDTH: f32 = 236.0;
const CARD_HEADER_H: f32 = 34.0;
const CARD_ROW_H: f32 = 22.0;
const MAX_VISIBLE_COLS: usize = 12;
const ER_LOAD_CONCURRENCY: usize = 8;
const ER_MIN_ZOOM: f32 = 0.20;
const ER_MAX_ZOOM: f32 = 2.50;
const ER_COMPACT_ZOOM_THRESHOLD: f32 = 0.42;

pub(super) fn node_height(col_count: usize) -> f32 {
    let shown = col_count.min(MAX_VISIBLE_COLS);
    let extra = if col_count > MAX_VISIBLE_COLS { 1 } else { 0 };
    CARD_HEADER_H + (shown + extra) as f32 * CARD_ROW_H + 10.0
}

/// Computes the new `(zoom, pan_x, pan_y)` after scaling by `factor` while keeping
/// the world point under viewport-local cursor `(anchor_x, anchor_y)` stationary.
pub(super) fn zoom_at_point(
    old_zoom: f32,
    pan_x: f32,
    pan_y: f32,
    anchor_x: f32,
    anchor_y: f32,
    factor: f32,
) -> (f32, f32, f32) {
    let new_zoom = (old_zoom * factor).clamp(ER_MIN_ZOOM, ER_MAX_ZOOM);
    if (new_zoom - old_zoom).abs() < 1e-5 {
        return (old_zoom, pan_x, pan_y);
    }
    let world_x = (anchor_x - pan_x) / old_zoom;
    let world_y = (anchor_y - pan_y) / old_zoom;
    let new_pan_x = anchor_x - world_x * new_zoom;
    let new_pan_y = anchor_y - world_y * new_zoom;
    (new_zoom, new_pan_x, new_pan_y)
}

/// Computes `(zoom, pan_x, pan_y)` so the given visible nodes fit centered inside `(vp_w, vp_h)`.
pub(super) fn compute_fit_transform(
    nodes: &[ErNode],
    visible_indices: &[usize],
    vp_w: f32,
    vp_h: f32,
) -> Option<(f32, f32, f32)> {
    if visible_indices.is_empty() || vp_w <= 40.0 || vp_h <= 40.0 {
        return None;
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &i in visible_indices {
        let Some(n) = nodes.get(i) else { continue };
        let h = node_height(n.columns.len());
        min_x = min_x.min(n.x);
        min_y = min_y.min(n.y);
        max_x = max_x.max(n.x + CARD_WIDTH);
        max_y = max_y.max(n.y + h);
    }
    if !min_x.is_finite() || !min_y.is_finite() {
        return None;
    }
    let padding = 48.0;
    let content_w = (max_x - min_x).max(CARD_WIDTH);
    let content_h = (max_y - min_y).max(80.0);
    let avail_w = (vp_w - padding * 2.0).max(120.0);
    let avail_h = (vp_h - padding * 2.0).max(120.0);
    let zoom = (avail_w / content_w)
        .min(avail_h / content_h)
        .clamp(ER_MIN_ZOOM, 1.15);
    let center_x = (min_x + max_x) * 0.5;
    let center_y = (min_y + max_y) * 0.5;
    let pan_x = vp_w * 0.5 - center_x * zoom;
    let pan_y = vp_h * 0.5 - center_y * zoom;
    Some((zoom, pan_x, pan_y))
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
                inferred: false,
            });
        }
    }

    layout_er_graph(&mut nodes, &edges);
    (nodes, edges)
}

/// Infers logical foreign-key relationships from `*_id` naming conventions when no physical FK exists.
pub(super) fn infer_logical_edges(nodes: &[ErNode], existing: &[ErEdge]) -> Vec<ErEdge> {
    let mut index_by_name: HashMap<String, usize> = HashMap::new();
    for (i, n) in nodes.iter().enumerate() {
        let lower = n.table.to_ascii_lowercase();
        index_by_name.entry(lower.clone()).or_insert(i);
        for prefix in ["t_", "tb_", "tbl_"] {
            if let Some(stripped) = lower.strip_prefix(prefix) {
                index_by_name.entry(stripped.to_string()).or_insert(i);
            }
        }
    }

    let existing_pairs: HashSet<(usize, String)> = existing
        .iter()
        .map(|e| (e.from_idx, e.from_col.to_ascii_lowercase()))
        .collect();

    let mut inferred = Vec::new();
    for (from_idx, node) in nodes.iter().enumerate() {
        for (col_idx, col) in node.columns.iter().enumerate() {
            if col.fk_table.is_some() {
                continue;
            }
            let lower_col = col.name.to_ascii_lowercase();
            let Some(stem) = lower_col.strip_suffix("_id") else {
                continue;
            };
            if stem.is_empty() || existing_pairs.contains(&(from_idx, lower_col.clone())) {
                continue;
            }
            let mut candidates = vec![stem.to_string(), format!("{stem}s"), format!("{stem}es")];
            if let Some(base) = stem.strip_suffix('y') {
                candidates.push(format!("{base}ies"));
            }
            let to_idx = candidates
                .iter()
                .find_map(|cand| index_by_name.get(cand).copied())
                .filter(|&idx| idx != from_idx);
            let Some(to_idx) = to_idx else {
                continue;
            };
            // Target table should have a primary key or `id` column
            let target_col = nodes[to_idx]
                .columns
                .iter()
                .enumerate()
                .find(|(_, c)| c.name.eq_ignore_ascii_case("id"))
                .or_else(|| {
                    nodes[to_idx]
                        .columns
                        .iter()
                        .enumerate()
                        .find(|(_, c)| c.is_pk)
                });
            let Some((to_col_idx, target_col_def)) = target_col else {
                continue;
            };
            inferred.push(ErEdge {
                from_idx,
                from_col: col.name.clone(),
                from_col_idx: col_idx,
                to_idx,
                to_col: target_col_def.name.clone(),
                to_col_idx,
                inferred: true,
            });
        }
    }
    inferred
}

fn er_layout_store_path() -> std::path::PathBuf {
    crate::config::config_dir().join("er_layouts.json")
}

fn load_er_layout_map(scope_key: &str) -> HashMap<String, (f32, f32)> {
    let Ok(raw) = std::fs::read_to_string(er_layout_store_path()) else {
        return HashMap::new();
    };
    let Ok(all) =
        serde_json::from_str::<HashMap<String, HashMap<String, [f32; 2]>>>(&raw)
    else {
        return HashMap::new();
    };
    all.get(scope_key)
        .map(|m| m.iter().map(|(k, &[x, y])| (k.clone(), (x, y))).collect())
        .unwrap_or_default()
}

fn save_er_layout_map(scope_key: &str, nodes: &[ErNode]) {
    let path = er_layout_store_path();
    let mut all: HashMap<String, HashMap<String, [f32; 2]>> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let mut coords = HashMap::new();
    for n in nodes {
        let key = format!("{}.{}", n.schema, n.table);
        coords.insert(key, [n.x, n.y]);
    }
    all.insert(scope_key.to_string(), coords);
    if let Ok(json) = serde_json::to_string_pretty(&all) {
        let _ = std::fs::write(path, json);
    }
}

pub(super) fn apply_saved_er_layout(nodes: &mut [ErNode], saved: &HashMap<String, (f32, f32)>) {
    if saved.is_empty() {
        return;
    }
    let mut max_saved_y = 40.0_f32;
    let mut has_any_saved = false;
    for n in nodes.iter_mut() {
        let key = format!("{}.{}", n.schema, n.table);
        if let Some(&(x, y)) = saved.get(&key) {
            n.x = x;
            n.y = y;
            max_saved_y = max_saved_y.max(y + node_height(n.columns.len()));
            has_any_saved = true;
        }
    }
    if !has_any_saved {
        return;
    }
    // Place newly added tables cleanly below the existing layout
    let mut new_col = 0usize;
    let mut cur_y = max_saved_y + 56.0;
    let mut row_max_h = 0.0_f32;
    for n in nodes.iter_mut() {
        let key = format!("{}.{}", n.schema, n.table);
        if saved.contains_key(&key) {
            continue;
        }
        n.x = 40.0 + new_col as f32 * (CARD_WIDTH + 84.0);
        n.y = cur_y;
        row_max_h = row_max_h.max(node_height(n.columns.len()));
        new_col += 1;
        if new_col >= 4 {
            new_col = 0;
            cur_y += row_max_h + 48.0;
            row_max_h = 0.0;
        }
    }
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

/// Exports the ER diagram nodes and edges as a crisp scalable SVG vector document.
pub(super) fn export_svg_er(nodes: &[ErNode], edges: &[ErEdge]) -> String {
    if nodes.is_empty() {
        return "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"400\" height=\"120\"><text x=\"20\" y=\"60\" font-family=\"sans-serif\" font-size=\"14\" fill=\"#888\">Empty ER Diagram</text></svg>".into();
    }
    let pad = 48.0_f32;
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for n in nodes {
        let h = node_height(n.columns.len());
        min_x = min_x.min(n.x);
        min_y = min_y.min(n.y);
        max_x = max_x.max(n.x + CARD_WIDTH);
        max_y = max_y.max(n.y + h);
    }
    let width = ((max_x - min_x) + pad * 2.0).max(400.0);
    let height = ((max_y - min_y) + pad * 2.0).max(240.0);
    let ox = pad - min_x;
    let oy = pad - min_y;

    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{width:.0}\" height=\"{height:.0}\" viewBox=\"0 0 {width:.0} {height:.0}\">\n\
         <defs>\n\
         <style>\n\
         .title {{ font: 600 13px -apple-system, BlinkMacSystemFont, 'SF Pro Text', sans-serif; fill: #f1f5f9; }}\n\
         .col {{ font: 400 11.5px ui-monospace, SFMono-Regular, Menlo, monospace; fill: #cbd5e1; }}\n\
         .typ {{ font: 400 10.5px ui-monospace, SFMono-Regular, Menlo, monospace; fill: #94a3b8; }}\n\
         .pk {{ font: 700 9.5px sans-serif; fill: #f59e0b; }}\n\
         .fk {{ font: 700 9.5px sans-serif; fill: #38bdf8; }}\n\
         </style>\n\
         </defs>\n\
         <rect width=\"100%\" height=\"100%\" fill=\"#0f172a\"/>\n"
    );

    // Draw edges first
    for e in edges {
        let (Some(from), Some(to)) = (nodes.get(e.from_idx), nodes.get(e.to_idx)) else {
            continue;
        };
        let fl = from.x + ox;
        let fr = fl + CARD_WIDTH;
        let tl = to.x + ox;
        let tr = tl + CARD_WIDTH;
        let (x1, x2, same_right) = if fr + 12.0 <= tl {
            (fr, tl, false)
        } else if tr + 12.0 <= fl {
            (fl, tr, false)
        } else {
            (fr, tr, true)
        };
        let y1 = from.y + oy + CARD_HEADER_H + (e.from_col_idx.min(MAX_VISIBLE_COLS - 1) as f32 + 0.5) * CARD_ROW_H;
        let y2 = to.y + oy + CARD_HEADER_H + (e.to_col_idx.min(MAX_VISIBLE_COLS - 1) as f32 + 0.5) * CARD_ROW_H;
        let (c1x, c2x) = if same_right {
            let arch = ((y2 - y1).abs() * 0.28).clamp(48.0, 120.0);
            let cx = x1.max(x2) + arch;
            (cx, cx)
        } else {
            let curve = ((x2 - x1).abs() * 0.45).clamp(38.0, 140.0);
            if x2 >= x1 {
                (x1 + curve, x2 - curve)
            } else {
                (x1 - curve, x2 + curve)
            }
        };
        let (stroke, dash) = if e.inferred {
            ("#a78bfa", " stroke-dasharray=\"6,4\"")
        } else {
            ("#38bdf8", "")
        };
        svg.push_str(&format!(
            "<path d=\"M {x1:.1} {y1:.1} C {c1x:.1} {y1:.1}, {c2x:.1} {y2:.1}, {x2:.1} {y2:.1}\" fill=\"none\" stroke=\"{stroke}\" stroke-width=\"1.6\"{dash}/>\n\
             <circle cx=\"{x1:.1}\" cy=\"{y1:.1}\" r=\"3\" fill=\"{stroke}\"/>\n\
             <circle cx=\"{x2:.1}\" cy=\"{y2:.1}\" r=\"3\" fill=\"{stroke}\"/>\n"
        ));
    }

    // Draw table cards
    let multi_schema = nodes
        .first()
        .is_some_and(|first| nodes.iter().any(|n| n.schema != first.schema));
    for n in nodes {
        let x = n.x + ox;
        let y = n.y + oy;
        let h = node_height(n.columns.len());
        let title_text = if multi_schema && !n.schema.is_empty() {
            format!("{}.{}", n.schema, n.table)
        } else {
            n.table.clone()
        };
        svg.push_str(&format!(
            "<rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{CARD_WIDTH:.1}\" height=\"{h:.1}\" rx=\"8\" fill=\"#1e293b\" stroke=\"#334155\" stroke-width=\"1.2\"/>\n\
             <rect x=\"{x:.1}\" y=\"{y:.1}\" width=\"{CARD_WIDTH:.1}\" height=\"{CARD_HEADER_H:.1}\" rx=\"8\" fill=\"#273449\"/>\n\
             <line x1=\"{x:.1}\" y1=\"{hy:.1}\" x2=\"{rx:.1}\" y2=\"{hy:.1}\" stroke=\"#334155\" stroke-width=\"1\"/>\n\
             <text x=\"{tx:.1}\" y=\"{ty:.1}\" class=\"title\">{title}</text>\n",
            hy = y + CARD_HEADER_H,
            rx = x + CARD_WIDTH,
            tx = x + 12.0,
            ty = y + 22.0,
            title = xml_escape(&title_text),
        ));
        for (ci, col) in n.columns.iter().take(MAX_VISIBLE_COLS).enumerate() {
            let cy = y + CARD_HEADER_H + (ci as f32 + 0.72) * CARD_ROW_H;
            let badge = if col.is_pk {
                format!("<text x=\"{:.1}\" y=\"{cy:.1}\" class=\"pk\">PK</text>", x + 10.0)
            } else if col.fk_table.is_some() {
                format!("<text x=\"{:.1}\" y=\"{cy:.1}\" class=\"fk\">FK</text>", x + 10.0)
            } else {
                String::new()
            };
            let name_x = if col.is_pk || col.fk_table.is_some() {
                x + 30.0
            } else {
                x + 12.0
            };
            svg.push_str(&format!(
                "{badge}<text x=\"{name_x:.1}\" y=\"{cy:.1}\" class=\"col\">{name}</text>\
                 <text x=\"{type_x:.1}\" y=\"{cy:.1}\" text-anchor=\"end\" class=\"typ\">{dtype}</text>\n",
                name = xml_escape(&col.name),
                type_x = x + CARD_WIDTH - 10.0,
                dtype = xml_escape(&col.data_type),
            ));
        }
        if n.columns.len() > MAX_VISIBLE_COLS {
            let cy = y + CARD_HEADER_H + (MAX_VISIBLE_COLS as f32 + 0.72) * CARD_ROW_H;
            svg.push_str(&format!(
                "<text x=\"{:.1}\" y=\"{cy:.1}\" class=\"typ\">+{} more columns…</text>\n",
                x + 12.0,
                n.columns.len() - MAX_VISIBLE_COLS
            ));
        }
    }

    svg.push_str("</svg>\n");
    svg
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

    let gap_x = 84.0;
    let gap_y = 48.0;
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
        cur_y += 28.0;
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
            let connector = if edge.inferred { "}o..||" } else { "}o--||" };
            lines.push(format!(
                "    {} {connector} {} : \"{} -> {}\"",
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
    if zoom < ER_COMPACT_ZOOM_THRESHOLD {
        return (node.y + CARD_HEADER_H * 0.5) * zoom;
    }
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
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索表名（回车定位）…"));
        cx.subscribe_in(&search_input, window, |this, _, ev: &InputEvent, _, cx| {
            match ev {
                InputEvent::Change => cx.notify(),
                InputEvent::PressEnter { .. } => {
                    this.focus_first_matching_er_node(cx);
                }
                _ => {}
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
            infer_logical_fks: false,
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            viewport_bounds: Rc::new(Cell::new((0.0, 0.0, 1000.0, 640.0))),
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
            let (mut nodes, edges) = build_er_graph(&structures);
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let scope_key = app.er_layout_scope_key();
                let saved = load_er_layout_map(&scope_key);
                apply_saved_er_layout(&mut nodes, &saved);
                let Some(st) = app.er_diagram_state.as_mut() else {
                    return;
                };
                if st.req_id != req_id {
                    return;
                }
                st.loading = false;
                st.nodes = nodes;
                let mut all_edges = edges;
                if st.infer_logical_fks {
                    all_edges.extend(infer_logical_edges(&st.nodes, &all_edges));
                }
                st.edges = all_edges;
                app.fit_er_diagram_to_view(cx);
            });
        })
        .detach();
    }

    fn er_visible_indices(&self, cx: &gpui::App) -> Vec<usize> {
        let Some(st) = self.er_diagram_state.as_ref() else {
            return Vec::new();
        };
        let query = st.search_input.read(cx).value();
        let mut related_indices: HashSet<usize> = HashSet::new();
        if st.only_related {
            for e in &st.edges {
                related_indices.insert(e.from_idx);
                related_indices.insert(e.to_idx);
            }
        }
        st.nodes
            .iter()
            .enumerate()
            .filter(|(i, n)| {
                (!st.only_related || related_indices.contains(i))
                    && (query.trim().is_empty()
                        || matches_search_query(&n.schema, &n.table, &query))
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn zoom_er_around_window_pos(
        &mut self,
        win_x: f32,
        win_y: f32,
        factor: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(st) = self.er_diagram_state.as_mut() else {
            return;
        };
        let (vp_x, vp_y, _, _) = st.viewport_bounds.get();
        let anchor_x = win_x - vp_x;
        let anchor_y = win_y - vp_y;
        let (z, px_val, py_val) =
            zoom_at_point(st.zoom, st.pan_x, st.pan_y, anchor_x, anchor_y, factor);
        st.zoom = z;
        st.pan_x = px_val;
        st.pan_y = py_val;
        cx.notify();
    }

    fn zoom_er_around_center(&mut self, factor: f32, cx: &mut Context<Self>) {
        let Some(st) = self.er_diagram_state.as_mut() else {
            return;
        };
        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
        let (z, px_val, py_val) =
            zoom_at_point(st.zoom, st.pan_x, st.pan_y, vp_w * 0.5, vp_h * 0.5, factor);
        st.zoom = z;
        st.pan_x = px_val;
        st.pan_y = py_val;
        cx.notify();
    }

    fn fit_er_diagram_to_view(&mut self, cx: &mut Context<Self>) {
        let visible = self.er_visible_indices(cx);
        let Some(st) = self.er_diagram_state.as_mut() else {
            return;
        };
        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
        if let Some((z, px_val, py_val)) = compute_fit_transform(&st.nodes, &visible, vp_w, vp_h) {
            st.zoom = z;
            st.pan_x = px_val;
            st.pan_y = py_val;
        } else {
            st.zoom = 1.0;
            st.pan_x = 0.0;
            st.pan_y = 0.0;
        }
        cx.notify();
    }

    fn focus_er_node(&mut self, node_idx: usize, cx: &mut Context<Self>) {
        let Some(st) = self.er_diagram_state.as_mut() else {
            return;
        };
        let Some(node) = st.nodes.get(node_idx) else {
            return;
        };
        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
        let target_zoom = st.zoom.clamp(0.75, 1.25);
        let h = node_height(node.columns.len());
        let center_x = node.x + CARD_WIDTH * 0.5;
        let center_y = node.y + h * 0.5;
        st.selected_node = Some(node_idx);
        st.zoom = target_zoom;
        st.pan_x = vp_w * 0.5 - center_x * target_zoom;
        st.pan_y = vp_h * 0.5 - center_y * target_zoom;
        cx.notify();
    }

    fn focus_first_matching_er_node(&mut self, cx: &mut Context<Self>) {
        let visible = self.er_visible_indices(cx);
        if let Some(&first) = visible.first() {
            self.focus_er_node(first, cx);
        }
    }

    pub(super) fn handle_er_key_down(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        if self.active_tab().map(|t| t.kind) != Some(TabKind::ErDiagram) {
            return false;
        }
        match key {
            "=" | "+" => {
                self.zoom_er_around_center(1.15, cx);
                true
            }
            "-" => {
                self.zoom_er_around_center(1.0 / 1.15, cx);
                true
            }
            "0" => {
                self.fit_er_diagram_to_view(cx);
                true
            }
            "1" => {
                if let Some(st) = self.er_diagram_state.as_mut() {
                    let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
                    let factor = 1.0 / st.zoom;
                    let (z, px_val, py_val) =
                        zoom_at_point(st.zoom, st.pan_x, st.pan_y, vp_w * 0.5, vp_h * 0.5, factor);
                    st.zoom = z;
                    st.pan_x = px_val;
                    st.pan_y = py_val;
                }
                cx.notify();
                true
            }
            "escape" => {
                if let Some(st) = self.er_diagram_state.as_mut() {
                    if st.selected_node.is_some() {
                        st.selected_node = None;
                        cx.notify();
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }

    pub(super) fn handle_er_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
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
            ErDragMode::Pan {
                orig_pan_x,
                orig_pan_y,
            } => {
                st.pan_x = orig_pan_x + dx;
                st.pan_y = orig_pan_y + dy;
            }
            ErDragMode::Node {
                node_idx,
                orig_x,
                orig_y,
            } => {
                if let Some(node) = st.nodes.get_mut(node_idx) {
                    node.x = orig_x + dx / st.zoom;
                    node.y = orig_y + dy / st.zoom;
                }
            }
        }
        cx.notify();
        true
    }

    fn er_layout_scope_key(&self) -> String {
        let conn_id = self
            .data
            .active_conn
            .as_ref()
            .map(|c| c.id.as_str())
            .unwrap_or("default");
        format!("{}::{}::{}", conn_id, self.data.current_db, self.data.current_schema)
    }

    fn persist_er_layout(&self) {
        if let Some(st) = self.er_diagram_state.as_ref() {
            if !st.nodes.is_empty() {
                save_er_layout_map(&self.er_layout_scope_key(), &st.nodes);
            }
        }
    }

    pub(super) fn clear_er_drag(&mut self) {
        let was_node_drag = self
            .er_diagram_state
            .as_ref()
            .and_then(|st| st.drag)
            .is_some_and(|d| matches!(d.mode, ErDragMode::Node { .. }));
        if let Some(st) = self.er_diagram_state.as_mut() {
            st.drag = None;
        }
        if was_node_drag {
            self.persist_er_layout();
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
        let is_dragging = st.drag.is_some();
        let compact_cards = zoom < ER_COMPACT_ZOOM_THRESHOLD;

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

        let mut highlighted_nodes: HashSet<usize> = HashSet::new();
        let mut outgoing_neighbors: Vec<(usize, String, String)> = Vec::new();
        let mut incoming_neighbors: Vec<(usize, String, String)> = Vec::new();
        if let Some(sel) = selected {
            highlighted_nodes.insert(sel);
            for e in &st.edges {
                if e.from_idx == sel {
                    highlighted_nodes.insert(e.to_idx);
                    if let Some(target) = st.nodes.get(e.to_idx) {
                        outgoing_neighbors.push((e.to_idx, target.table.clone(), e.from_col.clone()));
                    }
                }
                if e.to_idx == sel && e.from_idx != sel {
                    highlighted_nodes.insert(e.from_idx);
                    if let Some(src) = st.nodes.get(e.from_idx) {
                        incoming_neighbors.push((e.from_idx, src.table.clone(), e.from_col.clone()));
                    }
                }
            }
        }

        // (x1, y1, x2, y2, is_highlighted, same_right_side, arrow_dir_x)
        let edge_draw_list: Vec<(f32, f32, f32, f32, bool, bool, f32, bool)> = st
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

                let (x1, x2, same_right_side, arrow_dir_x) = if e.from_idx == e.to_idx {
                    (from_right, to_right, true, -1.0)
                } else if from_right + 12.0 <= to_left {
                    (from_right, to_left, false, 1.0)
                } else if to_right + 12.0 <= from_left {
                    (from_left, to_right, false, -1.0)
                } else {
                    (from_right, to_right, true, -1.0)
                };
                let y1 = col_anchor_y(from, e.from_col_idx, zoom) + pan_y;
                let y2 = col_anchor_y(to, e.to_col_idx, zoom) + pan_y;
                let is_hi = selected.is_some_and(|s| e.from_idx == s || e.to_idx == s);
                Some((
                    x1,
                    y1,
                    x2,
                    y2,
                    is_hi,
                    same_right_side,
                    arrow_dir_x,
                    e.inferred,
                ))
            })
            .collect();

        let accent_color = t.accent;
        let inferred_color = t.purple;
        let line_color = if selected.is_some() {
            with_alpha(t.border_strong, 0.30)
        } else {
            with_alpha(t.border_strong, 0.85)
        };
        let dot_color = with_alpha(t.text_3, if t.is_dark { 0.16 } else { 0.20 });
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
                        checkbox_control(
                            "er-only-related",
                            "仅看有关联的表",
                            only_related,
                            t,
                            cx.listener(|this, &checked, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    st.only_related = checked;
                                }
                                this.fit_er_diagram_to_view(cx);
                            }),
                        )
                        .h(px(26.0))
                        .px(px(6.0))
                        .text_size(t.fs_xs())
                        .hover(|s| s.bg(t.surface_2)),
                    )
                    .child(
                        checkbox_control(
                            "er-infer-logical-fk",
                            "推断同名逻辑外键",
                            st.infer_logical_fks,
                            t,
                            cx.listener(|this, &checked, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    st.infer_logical_fks = checked;
                                    st.edges.retain(|e| !e.inferred);
                                    if checked {
                                        let extra = infer_logical_edges(&st.nodes, &st.edges);
                                        st.edges.extend(extra);
                                    }
                                }
                                cx.notify();
                            }),
                        )
                        .h(px(26.0))
                        .px(px(6.0))
                        .text_size(t.fs_xs())
                        .hover(|s| s.bg(t.surface_2)),
                    )
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(if st.loading {
                                format!("正在加载表结构 {} / {}…", st.loaded_count, st.total_count)
                            } else {
                                format!(
                                    "{} 张表 · {} 条外键 · 滚轮/双指缩放 · 双指/拖拽平移 · 双击卡片打开表",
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
                        toolbar_btn("er-relayout", "自动排版".into(), false).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    let edges = st.edges.clone();
                                    layout_er_graph(&mut st.nodes, &edges);
                                }
                                this.persist_er_layout();
                                this.fit_er_diagram_to_view(cx);
                            },
                        )),
                    )
                    .child(
                        toolbar_btn("er-export-svg", "导出 SVG".into(), false).on_click(
                            cx.listener(|this, _, _, cx| {
                                let Some(st) = this.er_diagram_state.as_ref() else {
                                    return;
                                };
                                let svg = export_svg_er(&st.nodes, &st.edges);
                                let db_name = if this.data.current_db.is_empty() {
                                    "er_diagram".to_string()
                                } else {
                                    format!("{}_er.svg", this.data.current_db)
                                };
                                let start_dir = dirs::download_dir()
                                    .or_else(dirs::home_dir)
                                    .unwrap_or_else(|| std::path::PathBuf::from("."));
                                let picker = cx.prompt_for_new_path(&start_dir, Some(&db_name));
                                cx.spawn(async move |this, cx| {
                                    if let Ok(Ok(Some(path))) = picker.await {
                                        let write_res = std::fs::write(&path, svg.as_bytes());
                                        let _ = this.update(cx, |app, cx| match write_res {
                                            Ok(_) => app.show_toast(
                                                format!("已导出 ER 矢量图到 {}", path.display()),
                                                cx,
                                            ),
                                            Err(e) => app.show_toast(
                                                format!("导出 SVG 失败：{e}"),
                                                cx,
                                            ),
                                        });
                                    }
                                })
                                .detach();
                            }),
                        ),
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

                // Subtle dot-grid background scaled with zoom
                let mut step = 28.0 * zoom;
                while step < 18.0 {
                    step *= 2.0;
                }
                while step > 64.0 {
                    step *= 0.5;
                }
                if step >= 16.0 && bw > 0.0 && bh > 0.0 {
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

                // FK relationship curves, anchor dots, and target arrowheads
                for (x1, y1, x2, y2, is_hi, same_right_side, arrow_dir_x, is_inferred) in
                    &edge_draw_list
                {
                    let stroke_color = if *is_hi {
                        if *is_inferred {
                            inferred_color
                        } else {
                            accent_color
                        }
                    } else if *is_inferred {
                        with_alpha(inferred_color, 0.72)
                    } else {
                        line_color
                    };
                    let stroke_w = if *is_hi { 2.2 } else { 1.35 };
                    let p1 = point(px(ox + x1), px(oy + y1));
                    let p2 = point(px(ox + x2), px(oy + y2));
                    let (c1, c2) = if *same_right_side {
                        let arch = ((y2 - y1).abs() * 0.28).clamp(48.0, 120.0) * zoom.clamp(0.6, 1.3);
                        let ctrl_x = ox + x1.max(*x2) + arch;
                        (point(px(ctrl_x), px(oy + y1)), point(px(ctrl_x), px(oy + y2)))
                    } else {
                        let dx = (x2 - x1).abs();
                        let curve = (dx * 0.45).clamp(38.0, 140.0);
                        let (c1x, c2x) = if x2 >= x1 {
                            (ox + x1 + curve, ox + x2 - curve)
                        } else {
                            (ox + x1 - curve, ox + x2 + curve)
                        };
                        (point(px(c1x), px(oy + y1)), point(px(c2x), px(oy + y2)))
                    };

                    if *is_inferred {
                        // Draw dashed cubic bezier segments for inferred logical foreign keys
                        let eval = |t: f32| {
                            let mt = 1.0 - t;
                            let x = mt * mt * mt * (ox + x1)
                                + 3.0 * mt * mt * t * f32::from(c1.x)
                                + 3.0 * mt * t * t * f32::from(c2.x)
                                + t * t * t * (ox + x2);
                            let y = mt * mt * mt * (oy + y1)
                                + 3.0 * mt * mt * t * f32::from(c1.y)
                                + 3.0 * mt * t * t * f32::from(c2.y)
                                + t * t * t * (oy + y2);
                            point(px(x), px(y))
                        };
                        let segments = 24usize;
                        for s in (0..segments).step_by(2) {
                            let t0 = s as f32 / segments as f32;
                            let t1 = (s + 1) as f32 / segments as f32;
                            let mut seg = PathBuilder::stroke(px(stroke_w));
                            seg.move_to(eval(t0));
                            seg.line_to(eval(t1));
                            if let Ok(path) = seg.build() {
                                window.paint_path(path, stroke_color);
                            }
                        }
                    } else {
                        let mut pb = PathBuilder::stroke(px(stroke_w));
                        pb.move_to(p1);
                        pb.cubic_bezier_to(p2, c1, c2);
                        if let Ok(path) = pb.build() {
                            window.paint_path(path, stroke_color);
                        }
                    }

                    // Source anchor dot
                    let dot_r = (3.0 * zoom.clamp(0.65, 1.2)).max(2.0);
                    window.paint_quad(
                        gpui::fill(
                            Bounds::new(
                                point(px(ox + x1 - dot_r), px(oy + y1 - dot_r)),
                                size(px(dot_r * 2.0), px(dot_r * 2.0)),
                            ),
                            stroke_color,
                        )
                        .corner_radii(px(dot_r)),
                    );

                    // Target arrowhead pointing into referenced table edge
                    let ah = (6.0 * zoom.clamp(0.65, 1.2)).max(4.0);
                    let aw = ah * 0.65;
                    let tip = p2;
                    let back_x = ox + x2 - arrow_dir_x * ah;
                    let mut arrow = PathBuilder::stroke(px(stroke_w));
                    arrow.move_to(point(px(back_x), px(oy + y2 - aw)));
                    arrow.line_to(tip);
                    arrow.line_to(point(px(back_x), px(oy + y2 + aw)));
                    if let Ok(path) = arrow.build() {
                        window.paint_path(path, stroke_color);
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
                let dbl_sch = node.schema.clone();
                let dbl_tbl = node.table.clone();
                let open_tip_theme = *t;
                let hidden_cols = node.columns.len().saturating_sub(MAX_VISIBLE_COLS);

                div()
                    .id(("er-node", i))
                    .absolute()
                    .left(px(card_x))
                    .top(px(card_y))
                    .w(px(card_w))
                    .rounded(px((8.0 * zoom).clamp(4.0, 12.0)))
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
                    .when(!is_connected, |d| d.opacity(0.35))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                            cx.stop_propagation();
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
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .h(px((CARD_HEADER_H * zoom).max(20.0)))
                            .px(px((10.0 * zoom).clamp(4.0, 14.0)))
                            .bg(if is_selected {
                                t.accent_soft
                            } else {
                                t.surface_1
                            })
                            .when(!compact_cards, |d| d.border_b_1().border_color(t.border))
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
                                            (12.0 * zoom).clamp(9.0, 16.0),
                                            if is_selected { t.accent } else { t.text_2 },
                                        ))
                                    })
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(px((12.5 * zoom).clamp(9.5, 18.0)))
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(if is_selected { t.accent } else { t.text_1 })
                                            .child(title),
                                    ),
                            )
                            .when(!compact_cards, |d| {
                                d.child(
                                    div()
                                        .id(("er-open-tbl", i))
                                        .w(px((20.0 * zoom).clamp(16.0, 26.0)))
                                        .h(px((20.0 * zoom).clamp(16.0, 26.0)))
                                        .rounded(px(4.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_2))
                                        .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                        .tooltip(move |window, cx| {
                                            build_sidebar_tooltip(
                                                "打开数据表（或双击卡片）".to_string(),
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
                                            (11.0 * zoom).clamp(8.0, 14.0),
                                            t.text_3,
                                        )),
                                )
                            }),
                    )
                    .when(!compact_cards, |card| {
                        card.child(
                            div()
                                .py(px((4.0 * zoom).clamp(2.0, 8.0)))
                                .flex()
                                .flex_col()
                                .children(node.columns.iter().take(MAX_VISIBLE_COLS).map(
                                    |c: &ColumnDef| {
                                        let is_fk = c.fk_table.is_some();
                                        div()
                                            .h(px(CARD_ROW_H * zoom))
                                            .px(px((10.0 * zoom).clamp(5.0, 14.0)))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(6.0))
                                            .text_size(px((11.5 * zoom).clamp(8.5, 16.0)))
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
                                                                .text_size(px(
                                                                    (9.5 * zoom).clamp(7.5, 13.0),
                                                                ))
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
                                                                .text_size(px(
                                                                    (9.5 * zoom).clamp(7.5, 13.0),
                                                                ))
                                                                .font_weight(
                                                                    gpui::FontWeight::BOLD,
                                                                )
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
                                                    .text_size(px((10.0 * zoom).clamp(7.5, 14.0)))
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
                                            .px(px((10.0 * zoom).clamp(5.0, 14.0)))
                                            .flex()
                                            .items_center()
                                            .text_size(px((10.5 * zoom).clamp(8.0, 14.0)))
                                            .text_color(t.text_3)
                                            .child(format!("… 其余 {hidden_cols} 列")),
                                    )
                                }),
                        )
                    })
                    .into_any_element()
            })
            .collect();

        // Bottom-left selected table relationship HUD
        let selected_hud = selected.and_then(|sel_idx| st.nodes.get(sel_idx)).map(|node| {
            let tbl_name = node.table.clone();
            let sch_open = node.schema.clone();
            let tbl_open = node.table.clone();
            let col_count = node.columns.len();
            div()
                .id("er-selected-hud")
                .absolute()
                .left(px(14.0))
                .bottom(px(14.0))
                .max_w(px(520.0))
                .px(px(10.0))
                .py(px(7.0))
                .rounded(px(8.0))
                .bg(with_alpha(t.panel_bg, 0.94))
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
                        .child(format!("{tbl_name} ({col_count} 列)")),
                )
                .when(!outgoing_neighbors.is_empty(), |d| {
                    d.child(div().text_color(t.text_3).child("→ 引用"))
                        .children(outgoing_neighbors.into_iter().take(5).enumerate().map(
                            |(idx, (target_idx, name, col_name))| {
                                div()
                                    .id(("er-out-chip", idx))
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_color(t.text_1)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.accent).text_color(t.accent))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.focus_er_node(target_idx, cx);
                                    }))
                                    .child(format!("{name} ({col_name})"))
                            },
                        ))
                })
                .when(!incoming_neighbors.is_empty(), |d| {
                    d.child(div().text_color(t.text_3).child("← 被引用"))
                        .children(incoming_neighbors.into_iter().take(5).enumerate().map(
                            |(idx, (src_idx, name, col_name))| {
                                div()
                                    .id(("er-in-chip", idx))
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_color(t.text_1)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.accent).text_color(t.accent))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.focus_er_node(src_idx, cx);
                                    }))
                                    .child(format!("{name}.{col_name}"))
                            },
                        ))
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
                        .child("打开表 ↗"),
                )
        });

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
                toolbar_btn("er-fit-view", "适应画布".into(), false).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.fit_er_diagram_to_view(cx);
                    },
                )),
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
                                    cx.notify();
                                }
                            }
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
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
                            cx.notify();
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
                            cx.notify();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Middle,
                        cx.listener(|this, _, _, cx| {
                            this.clear_er_drag();
                            cx.notify();
                        }),
                    )
                    .child(lines_canvas)
                    .children(cards)
                    .when_some(selected_hud, |d, hud| d.child(hud))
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
            is_auto_increment: false,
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
            columns: vec![
                col("id", "bigint", true, None),
                col("email", "varchar(255)", false, None),
            ]
            .into(),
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

    #[test]
    fn zoom_at_point_preserves_world_coordinate_under_cursor_and_fits_view() {
        let (z1, px1, py1) = (1.0, 40.0, -20.0);
        let (ax, ay) = (320.0, 240.0);
        let world_before = ((ax - px1) / z1, (ay - py1) / z1);

        let (z2, px2, py2) = zoom_at_point(z1, px1, py1, ax, ay, 1.5);
        assert!((z2 - 1.5).abs() < 1e-4);
        let world_after = ((ax - px2) / z2, (ay - py2) / z2);
        assert!((world_before.0 - world_after.0).abs() < 1e-3);
        assert!((world_before.1 - world_after.1).abs() < 1e-3);

        // Clamps within [ER_MIN_ZOOM, ER_MAX_ZOOM]
        let (z_min, _, _) = zoom_at_point(0.25, 0.0, 0.0, 0.0, 0.0, 0.1);
        assert!((z_min - ER_MIN_ZOOM).abs() < 1e-4);
        let (z_max, _, _) = zoom_at_point(2.0, 0.0, 0.0, 0.0, 0.0, 5.0);
        assert!((z_max - ER_MAX_ZOOM).abs() < 1e-4);

        // Fit transform centers nodes within viewport
        let nodes = vec![
            ErNode {
                schema: "public".into(),
                table: "a".into(),
                columns: vec![col("id", "int", true, None)],
                x: 0.0,
                y: 0.0,
            },
            ErNode {
                schema: "public".into(),
                table: "b".into(),
                columns: vec![col("id", "int", true, None)],
                x: 1200.0,
                y: 800.0,
            },
        ];
        let (fz, fpx, fpy) = compute_fit_transform(&nodes, &[0, 1], 1000.0, 600.0).unwrap();
        assert!(fz < 1.0 && fz >= ER_MIN_ZOOM);
        // Leftmost card is inside viewport horizontally
        assert!(nodes[0].x * fz + fpx >= 0.0);
        // Rightmost card fits within viewport horizontally
        assert!((nodes[1].x + CARD_WIDTH) * fz + fpx <= 1000.5);
        assert!(nodes[0].y * fz + fpy >= 0.0);
    }

    #[test]
    fn logical_fk_inference_layout_persistence_and_svg_export() {
        let mut nodes = vec![
            ErNode {
                schema: "public".into(),
                table: "users".into(),
                columns: vec![col("id", "bigint", true, None)],
                x: 10.0,
                y: 20.0,
            },
            ErNode {
                schema: "public".into(),
                table: "orders".into(),
                columns: vec![
                    col("id", "bigint", true, None),
                    col("user_id", "bigint", false, None),
                ],
                x: 320.0,
                y: 20.0,
            },
            ErNode {
                schema: "public".into(),
                table: "audit_logs".into(),
                columns: vec![col("id", "bigint", true, None)],
                x: 640.0,
                y: 20.0,
            },
        ];

        let inferred = infer_logical_edges(&nodes, &[]);
        assert_eq!(inferred.len(), 1);
        assert_eq!(inferred[0].from_idx, 1);
        assert_eq!(inferred[0].to_idx, 0);
        assert!(inferred[0].inferred);

        let svg = export_svg_er(&nodes, &inferred);
        assert!(svg.starts_with("<svg"));
        assert!(svg.contains("users"));
        assert!(svg.contains("orders"));
        assert!(svg.contains("stroke-dasharray"));

        let saved = HashMap::from([("public.users".to_string(), (500.0, 250.0))]);
        apply_saved_er_layout(&mut nodes, &saved);
        assert_eq!((nodes[0].x, nodes[0].y), (500.0, 250.0));
        assert!(nodes[1].y > nodes[0].y);
    }
}
