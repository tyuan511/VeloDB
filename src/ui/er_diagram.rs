use crate::adapter::{ColumnDef, SchemaObjectType, TableStructure};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, matches_search_query, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{
    ErDiagramState, ErDragMode, ErEdge, ErNode, ErRouteCache, ErRoutedEdge, TabItem, TabKind,
};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    canvas, deferred, div, point, prelude::*, px, size, AnyElement, Bounds, Context, Focusable,
    InteractiveElement, LineCap, LineJoin, MouseButton, MouseMoveEvent, ParentElement, PathBuilder,
    PathStyle, PinchEvent, Pixels, ScrollDelta, ScrollEvent, StrokeOptions, Styled,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::rc::Rc;
use std::sync::Arc;

const ER_TABLE_PICKER_ID: &str = "er-table-picker";
const CARD_WIDTH: f32 = 240.0;
const CARD_HEADER_H: f32 = 34.0;
const CARD_BODY_PAD_Y: f32 = 4.0;
const CARD_ROW_H: f32 = 22.0;
const MAX_VISIBLE_COLS: usize = 12;
const ER_LOAD_CONCURRENCY: usize = 8;
const ER_MIN_ZOOM: f32 = 0.18;
const ER_MAX_ZOOM: f32 = 2.50;
const ER_COMPACT_ZOOM_THRESHOLD: f32 = 0.28;
const ER_READABLE_MIN_ZOOM: f32 = 0.72;
const ER_READABLE_DEFAULT_ZOOM: f32 = 0.85;
const LAYOUT_COL_GAP_X: f32 = 128.0;
const LAYOUT_ROW_GAP_Y: f32 = 52.0;
const LAYOUT_COMP_GAP: f32 = 108.0;

pub(super) fn node_height(col_count: usize) -> f32 {
    let shown = col_count.min(MAX_VISIBLE_COLS);
    let extra = if col_count > MAX_VISIBLE_COLS { 1 } else { 0 };
    CARD_HEADER_H + CARD_BODY_PAD_Y * 2.0 + (shown + extra) as f32 * CARD_ROW_H + 2.0
}

/// Computes `(zoom, pan_x, pan_y)` for readable framing after auto-layout or initial load:
/// fits the full graph when it remains comfortably legible, otherwise zooms to a readable
/// scale and frames the primary/top-left cluster so table columns stay crisp and visible.
pub(super) fn compute_readable_frame_transform(
    nodes: &[ErNode],
    visible_indices: &[usize],
    vp_w: f32,
    vp_h: f32,
) -> Option<(f32, f32, f32)> {
    let fit = compute_fit_transform(nodes, visible_indices, vp_w, vp_h)?;
    if fit.0 >= ER_READABLE_MIN_ZOOM {
        return Some(fit);
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &i in visible_indices {
        let Some(n) = nodes.get(i) else { continue };
        let h = node_height(n.columns.len());
        min_x = min_x.min(n.x);
        min_y = min_y.min(n.y);
        max_y = max_y.max(n.y + h);
    }
    if !min_x.is_finite() || !min_y.is_finite() {
        return Some(fit);
    }
    let zoom = ER_READABLE_DEFAULT_ZOOM;
    let pad = 44.0;
    let pan_x = pad - min_x * zoom;
    let content_h = (max_y - min_y) * zoom;
    let pan_y = if content_h + pad * 2.0 <= vp_h {
        vp_h * 0.5 - ((min_y + max_y) * 0.5) * zoom
    } else {
        pad - min_y * zoom
    };
    Some((zoom, pan_x, pan_y))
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
            columns: Arc::clone(&s.columns),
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

#[derive(Clone, Copy, Debug)]
struct NodeRect {
    idx: usize,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

pub(super) type RoutedEdge = ErRoutedEdge;

fn world_col_anchor_y(node: &ErNode, col_idx: usize, compact: bool) -> f32 {
    if compact {
        return node.y + node_height(node.columns.len()) * 0.5;
    }
    let clamped = col_idx.min(MAX_VISIBLE_COLS.saturating_sub(1));
    node.y + CARD_HEADER_H + CARD_BODY_PAD_Y + (clamped as f32 + 0.5) * CARD_ROW_H + 1.0
}

fn v_seg_hits_any(
    x: f32,
    y_a: f32,
    y_b: f32,
    rects: &[NodeRect],
    ignore_a: usize,
    ignore_b: usize,
    pad: f32,
) -> bool {
    let ymin = y_a.min(y_b);
    let ymax = y_a.max(y_b);
    rects.iter().any(|r| {
        r.idx != ignore_a
            && r.idx != ignore_b
            && x >= r.left - pad
            && x <= r.right + pad
            && ymax >= r.top - pad
            && ymin <= r.bottom + pad
    })
}

fn h_seg_hits_any(
    y: f32,
    x_a: f32,
    x_b: f32,
    rects: &[NodeRect],
    ignore_a: usize,
    ignore_b: usize,
    pad: f32,
) -> bool {
    let xmin = x_a.min(x_b);
    let xmax = x_a.max(x_b);
    rects.iter().any(|r| {
        r.idx != ignore_a
            && r.idx != ignore_b
            && y >= r.top - pad
            && y <= r.bottom + pad
            && xmax >= r.left - pad
            && xmin <= r.right + pad
    })
}

fn simplify_orthogonal_points(raw: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    let mut dedup: Vec<(f32, f32)> = Vec::with_capacity(raw.len());
    for pt in raw {
        if let Some(&last) = dedup.last() {
            if (pt.0 - last.0).abs() < 0.5 && (pt.1 - last.1).abs() < 0.5 {
                continue;
            }
        }
        dedup.push(pt);
    }
    if dedup.len() <= 2 {
        return dedup;
    }
    let mut out = vec![dedup[0]];
    for i in 1..dedup.len() - 1 {
        let prev = *out.last().unwrap();
        let cur = dedup[i];
        let next = dedup[i + 1];
        let same_x = (prev.0 - cur.0).abs() < 0.5 && (cur.0 - next.0).abs() < 0.5;
        let same_y = (prev.1 - cur.1).abs() < 0.5 && (cur.1 - next.1).abs() < 0.5;
        if !same_x && !same_y {
            out.push(cur);
        }
    }
    out.push(*dedup.last().unwrap());
    out
}

/// Computes obstacle-aware orthogonal corridor polylines in world coordinates for all visible edges.
pub(super) fn route_er_edges(
    nodes: &[ErNode],
    visible_set: &HashSet<usize>,
    edges: &[ErEdge],
    compact: bool,
) -> Vec<RoutedEdge> {
    let rects: Vec<NodeRect> = nodes
        .iter()
        .enumerate()
        .filter(|(i, _)| visible_set.contains(i))
        .map(|(i, n)| NodeRect {
            idx: i,
            left: n.x,
            top: n.y,
            right: n.x + CARD_WIDTH,
            bottom: n.y + node_height(n.columns.len()),
        })
        .collect();

    if rects.is_empty() {
        return Vec::new();
    }

    let global_min_y = rects.iter().map(|r| r.top).fold(f32::INFINITY, f32::min);
    let global_max_y = rects
        .iter()
        .map(|r| r.bottom)
        .fold(f32::NEG_INFINITY, f32::max);

    // Pre-collect visible edge indices and group vertical corridor buckets for clean lane spreading.
    let visible_edges: Vec<usize> = edges
        .iter()
        .enumerate()
        .filter(|(_, e)| visible_set.contains(&e.from_idx) && visible_set.contains(&e.to_idx))
        .map(|(idx, _)| idx)
        .collect();

    // Assign compact lane slots per vertical corridor bucket (quantized X) sorted by source Y
    // so parallel edges travel neatly side-by-side inside the whitespace gutter without tangling.
    let mut bucket_members: HashMap<i32, Vec<(usize, f32)>> = HashMap::new();
    let mut self_loop_counts: HashMap<usize, usize> = HashMap::new();
    let mut self_loop_rank: HashMap<usize, usize> = HashMap::new();

    for &ei in &visible_edges {
        let e = &edges[ei];
        let (Some(from), Some(to)) = (nodes.get(e.from_idx), nodes.get(e.to_idx)) else {
            continue;
        };
        if e.from_idx == e.to_idx {
            let slot = self_loop_counts.entry(e.from_idx).or_insert(0);
            self_loop_rank.insert(ei, *slot);
            *slot += 1;
            continue;
        }
        let fl = from.x;
        let fr = fl + CARD_WIDTH;
        let tl = to.x;
        let tr = tl + CARD_WIDTH;
        let y1 = world_col_anchor_y(from, e.from_col_idx, compact);
        let y2 = world_col_anchor_y(to, e.to_col_idx, compact);
        let approx_vx = if fr + 24.0 <= tl {
            (fr + tl) * 0.5
        } else if tr + 24.0 <= fl {
            (tr + fl) * 0.5
        } else {
            fr.max(tr) + 32.0
        };
        let bucket = (approx_vx / 48.0).round() as i32;
        bucket_members
            .entry(bucket)
            .or_default()
            .push((ei, (y1 + y2) * 0.5));
    }

    let mut lane_offset_by_edge: HashMap<usize, f32> = HashMap::new();
    for members in bucket_members.values_mut() {
        members.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        let total = members.len().min(7);
        let step = 6.5_f32;
        for (pos, &(ei, _)) in members.iter().enumerate() {
            let slot = pos % total;
            let centered = slot as f32 - (total as f32 - 1.0) * 0.5;
            lane_offset_by_edge.insert(ei, centered * step);
        }
    }

    let stub = 22.0_f32;
    let obs_pad = 10.0_f32;
    let mut routed = Vec::with_capacity(visible_edges.len());

    for (vis_order, &ei) in visible_edges.iter().enumerate() {
        let e = &edges[ei];
        let (Some(from), Some(to)) = (nodes.get(e.from_idx), nodes.get(e.to_idx)) else {
            continue;
        };
        let fl = from.x;
        let fr = fl + CARD_WIDTH;
        let tl = to.x;
        let tr = tl + CARD_WIDTH;
        let y1 = world_col_anchor_y(from, e.from_col_idx, compact);
        let y2 = world_col_anchor_y(to, e.to_col_idx, compact);

        if e.from_idx == e.to_idx {
            let rank = self_loop_rank.get(&ei).copied().unwrap_or(0);
            let loop_x = fr + 30.0 + rank as f32 * 14.0;
            let pts = simplify_orthogonal_points(vec![
                (fr, y1),
                (loop_x, y1),
                (loop_x, y2),
                (tr, y2),
            ]);
            routed.push(RoutedEdge {
                edge_idx: ei,
                points: pts,
                from_out_dir: 1.0,
                to_out_dir: 1.0,
                inferred: e.inferred,
            });
            continue;
        }

        let lane = lane_offset_by_edge.get(&ei).copied().unwrap_or(0.0);

        let (x1, x2, from_out_dir, to_out_dir, same_column) = if fr + 24.0 <= tl {
            (fr, tl, 1.0_f32, -1.0_f32, false)
        } else if tr + 24.0 <= fl {
            (fl, tr, -1.0_f32, 1.0_f32, false)
        } else {
            // Horizontally overlapping (same column or stacked vertically): pick clearer gutter side.
            let right_base = fr.max(tr) + 28.0 + lane.abs() * 0.7;
            let left_base = fl.min(tl) - 28.0 - lane.abs() * 0.7;
            let right_blocked =
                v_seg_hits_any(right_base, y1, y2, &rects, e.from_idx, e.to_idx, obs_pad);
            let left_blocked =
                v_seg_hits_any(left_base, y1, y2, &rects, e.from_idx, e.to_idx, obs_pad);
            if right_blocked && !left_blocked {
                (fl, tl, -1.0_f32, -1.0_f32, true)
            } else {
                (fr, tr, 1.0_f32, 1.0_f32, true)
            }
        };

        let pts = if same_column {
            let mut vx = if from_out_dir > 0.0 {
                fr.max(tr) + 26.0 + lane.clamp(-8.0, 22.0)
            } else {
                fl.min(tl) - 26.0 - lane.clamp(-8.0, 22.0)
            };
            // Push past any protruding card in the same column between y1 and y2.
            let ymin = y1.min(y2);
            let ymax = y1.max(y2);
            for r in &rects {
                if r.idx == e.from_idx || r.idx == e.to_idx {
                    continue;
                }
                if ymax >= r.top - obs_pad && ymin <= r.bottom + obs_pad {
                    if from_out_dir > 0.0 && vx >= r.left - obs_pad && vx <= r.right + obs_pad {
                        vx = vx.max(r.right + 20.0);
                    } else if from_out_dir < 0.0
                        && vx >= r.left - obs_pad
                        && vx <= r.right + obs_pad
                    {
                        vx = vx.min(r.left - 20.0);
                    }
                }
            }
            vec![(x1, y1), (vx, y1), (vx, y2), (x2, y2)]
        } else {
            // Try clean 3-segment Z-route through midpoint or near-source / near-target vertical gutter.
            let lo_x = x1.min(x2) + 18.0;
            let hi_x = x1.max(x2) - 18.0;
            let clamp_corridor = |v: f32| {
                if lo_x <= hi_x {
                    v.clamp(lo_x, hi_x)
                } else {
                    (x1 + x2) * 0.5
                }
            };
            let mid_vx = clamp_corridor((x1 + x2) * 0.5 + lane);
            let near_from_vx = clamp_corridor(x1 + from_out_dir * (stub + 12.0) + lane * 0.5);
            let near_to_vx = clamp_corridor(x2 + to_out_dir * (stub + 12.0) + lane * 0.5);

            let z_clear = |vx: f32| {
                !h_seg_hits_any(y1, x1, vx, &rects, e.from_idx, e.to_idx, obs_pad)
                    && !v_seg_hits_any(vx, y1, y2, &rects, e.from_idx, e.to_idx, obs_pad)
                    && !h_seg_hits_any(y2, vx, x2, &rects, e.from_idx, e.to_idx, obs_pad)
            };

            if z_clear(mid_vx) {
                vec![(x1, y1), (mid_vx, y1), (mid_vx, y2), (x2, y2)]
            } else if z_clear(near_to_vx) {
                vec![(x1, y1), (near_to_vx, y1), (near_to_vx, y2), (x2, y2)]
            } else if z_clear(near_from_vx) {
                vec![(x1, y1), (near_from_vx, y1), (near_from_vx, y2), (x2, y2)]
            } else {
                // 5-segment obstacle-avoiding corridor route via an open horizontal gap between rows.
                let vx1 = x1 + from_out_dir * (stub + (lane * 0.45).clamp(-8.0, 16.0));
                let vx2 = x2 + to_out_dir * (stub + (lane * 0.45).clamp(-8.0, 16.0));
                let span_min_x = vx1.min(vx2);
                let span_max_x = vx1.max(vx2);

                let mut candidates: Vec<f32> = vec![
                    global_min_y - 26.0,
                    global_max_y + 26.0,
                    (y1 + y2) * 0.5,
                ];
                let mut span_rects: Vec<&NodeRect> = rects
                    .iter()
                    .filter(|r| {
                        r.idx != e.from_idx
                            && r.idx != e.to_idx
                            && r.right + obs_pad >= span_min_x
                            && r.left - obs_pad <= span_max_x
                    })
                    .collect();
                span_rects.sort_by(|a, b| a.top.total_cmp(&b.top));
                for r in &span_rects {
                    candidates.push(r.top - 20.0);
                    candidates.push(r.bottom + 20.0);
                }
                for pair in span_rects.windows(2) {
                    if pair[1].top - pair[0].bottom >= 24.0 {
                        candidates.push((pair[0].bottom + pair[1].top) * 0.5);
                    }
                }

                let h_lane = ((vis_order % 5) as f32 - 2.0) * 3.5;
                let mut best_hy = global_min_y - 26.0;
                let mut best_score = f32::INFINITY;
                for &base_hy in &candidates {
                    let hy = base_hy + h_lane;
                    let mut penalty = 0.0_f32;
                    if h_seg_hits_any(hy, vx1, vx2, &rects, e.from_idx, e.to_idx, obs_pad) {
                        penalty += 100_000.0;
                    }
                    if v_seg_hits_any(vx1, y1, hy, &rects, e.from_idx, e.to_idx, obs_pad * 0.8) {
                        penalty += 50_000.0;
                    }
                    if v_seg_hits_any(vx2, hy, y2, &rects, e.from_idx, e.to_idx, obs_pad * 0.8) {
                        penalty += 50_000.0;
                    }
                    let dist = (hy - y1).abs() + (hy - y2).abs();
                    let score = penalty + dist;
                    if score < best_score {
                        best_score = score;
                        best_hy = hy;
                    }
                }
                vec![
                    (x1, y1),
                    (vx1, y1),
                    (vx1, best_hy),
                    (vx2, best_hy),
                    (vx2, y2),
                    (x2, y2),
                ]
            }
        };

        routed.push(RoutedEdge {
            edge_idx: ei,
            points: simplify_orthogonal_points(pts),
            from_out_dir,
            to_out_dir,
            inferred: e.inferred,
        });
    }

    routed
}

/// Paints an orthogonal world-space polyline using GPU-batched axis-aligned quads
/// clipped tightly to the visible viewport — orders of magnitude faster than CPU
/// path dashing/tessellation while staying pixel-crisp at 120 FPS.
#[allow(clippy::too_many_arguments)]
fn paint_orthogonal_edge_quads(
    window: &mut gpui::Window,
    world_pts: &[(f32, f32)],
    zoom: f32,
    pan_x: f32,
    pan_y: f32,
    ox: f32,
    oy: f32,
    bw: f32,
    bh: f32,
    stroke_w: f32,
    color: gpui::Hsla,
    dashed: bool,
    dash_len: f32,
    gap_len: f32,
) {
    let half_w = stroke_w * 0.5;
    let pitch = dash_len + gap_len;
    let clip_pad = 16.0_f32;

    for seg in world_pts.windows(2) {
        let sx1 = seg[0].0 * zoom + pan_x;
        let sy1 = seg[0].1 * zoom + pan_y;
        let sx2 = seg[1].0 * zoom + pan_x;
        let sy2 = seg[1].1 * zoom + pan_y;

        if (sy1 - sy2).abs() <= (sx1 - sx2).abs() {
            // Horizontal segment
            let y = sy1;
            if y + half_w < -clip_pad || y - half_w > bh + clip_pad {
                continue;
            }
            let xa = sx1.min(sx2);
            let xb = sx1.max(sx2);
            if xb < -clip_pad || xa > bw + clip_pad || xb - xa < 0.25 {
                continue;
            }
            let cxa = xa.max(-clip_pad);
            let cxb = xb.min(bw + clip_pad);
            if !dashed {
                window.paint_quad(
                    gpui::fill(
                        Bounds::new(
                            point(px(ox + cxa - half_w), px(oy + y - half_w)),
                            size(px((cxb - cxa) + stroke_w), px(stroke_w)),
                        ),
                        color,
                    )
                    .corner_radii(px(half_w)),
                );
            } else {
                let first_k = ((cxa - xa) / pitch).floor().max(0.0) as usize;
                let mut cur = xa + first_k as f32 * pitch;
                while cur < cxb {
                    let seg_start = cur.max(cxa);
                    let seg_end = (cur + dash_len).min(xb).min(cxb);
                    if seg_end > seg_start + 0.4 {
                        window.paint_quad(
                            gpui::fill(
                                Bounds::new(
                                    point(px(ox + seg_start), px(oy + y - half_w)),
                                    size(px(seg_end - seg_start), px(stroke_w)),
                                ),
                                color,
                            )
                            .corner_radii(px(half_w)),
                        );
                    }
                    cur += pitch;
                }
            }
        } else {
            // Vertical segment
            let x = sx1;
            if x + half_w < -clip_pad || x - half_w > bw + clip_pad {
                continue;
            }
            let ya = sy1.min(sy2);
            let yb = sy1.max(sy2);
            if yb < -clip_pad || ya > bh + clip_pad || yb - ya < 0.25 {
                continue;
            }
            let cya = ya.max(-clip_pad);
            let cyb = yb.min(bh + clip_pad);
            if !dashed {
                window.paint_quad(
                    gpui::fill(
                        Bounds::new(
                            point(px(ox + x - half_w), px(oy + cya - half_w)),
                            size(px(stroke_w), px((cyb - cya) + stroke_w)),
                        ),
                        color,
                    )
                    .corner_radii(px(half_w)),
                );
            } else {
                let first_k = ((cya - ya) / pitch).floor().max(0.0) as usize;
                let mut cur = ya + first_k as f32 * pitch;
                while cur < cyb {
                    let seg_start = cur.max(cya);
                    let seg_end = (cur + dash_len).min(yb).min(cyb);
                    if seg_end > seg_start + 0.4 {
                        window.paint_quad(
                            gpui::fill(
                                Bounds::new(
                                    point(px(ox + x - half_w), px(oy + seg_start)),
                                    size(px(stroke_w), px(seg_end - seg_start)),
                                ),
                                color,
                            )
                            .corner_radii(px(half_w)),
                        );
                    }
                    cur += pitch;
                }
            }
        }
    }
}

fn append_crows_foot_prongs(
    pb: &mut PathBuilder,
    sx: f32,
    sy: f32,
    from_out_dir: f32,
    scale: f32,
) {
    let foot_len = 8.0 * scale;
    let foot_spread = 4.0 * scale;
    let base_x = sx + from_out_dir * foot_len;
    let edge_x = sx + from_out_dir * 0.5;
    pb.move_to(point(px(base_x), px(sy)));
    pb.line_to(point(px(edge_x), px(sy - foot_spread)));
    pb.move_to(point(px(base_x), px(sy)));
    pb.line_to(point(px(edge_x), px(sy + foot_spread)));
}

fn rounded_polyline_svg_d(pts: &[(f32, f32)], ox: f32, oy: f32, radius: f32) -> String {
    if pts.len() < 2 {
        return String::new();
    }
    let mut d = format!("M {:.1} {:.1}", pts[0].0 + ox, pts[0].1 + oy);
    if pts.len() == 2 {
        d.push_str(&format!(" L {:.1} {:.1}", pts[1].0 + ox, pts[1].1 + oy));
        return d;
    }
    for i in 1..pts.len() - 1 {
        let prev = pts[i - 1];
        let cur = pts[i];
        let next = pts[i + 1];
        let dx1 = cur.0 - prev.0;
        let dy1 = cur.1 - prev.1;
        let len1 = (dx1 * dx1 + dy1 * dy1).sqrt();
        let dx2 = next.0 - cur.0;
        let dy2 = next.1 - cur.1;
        let len2 = (dx2 * dx2 + dy2 * dy2).sqrt();
        let r = radius.min(len1 * 0.45).min(len2 * 0.45);
        if r < 0.75 || len1 < 1e-3 || len2 < 1e-3 {
            d.push_str(&format!(" L {:.1} {:.1}", cur.0 + ox, cur.1 + oy));
        } else {
            let bx = cur.0 - (dx1 / len1) * r + ox;
            let by = cur.1 - (dy1 / len1) * r + oy;
            let ax = cur.0 + (dx2 / len2) * r + ox;
            let ay = cur.1 + (dy2 / len2) * r + oy;
            d.push_str(&format!(
                " L {bx:.1} {by:.1} Q {:.1} {:.1} {ax:.1} {ay:.1}",
                cur.0 + ox,
                cur.1 + oy
            ));
        }
    }
    let last = pts[pts.len() - 1];
    d.push_str(&format!(" L {:.1} {:.1}", last.0 + ox, last.1 + oy));
    d
}

/// Exports the ER diagram nodes and edges as a crisp scalable SVG vector document.
pub(super) fn export_svg_er(nodes: &[ErNode], edges: &[ErEdge]) -> String {
    if nodes.is_empty() {
        return "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"400\" height=\"120\"><text x=\"20\" y=\"60\" font-family=\"sans-serif\" font-size=\"14\" fill=\"#888\">Empty ER Diagram</text></svg>".into();
    }
    let visible_all: HashSet<usize> = (0..nodes.len()).collect();
    let routed = route_er_edges(nodes, &visible_all, edges, false);

    let pad = 56.0_f32;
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
    for r in &routed {
        for &(px_v, py_v) in &r.points {
            min_x = min_x.min(px_v);
            min_y = min_y.min(py_v);
            max_x = max_x.max(px_v);
            max_y = max_y.max(py_v);
        }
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
         .ifk {{ font: 700 9.5px sans-serif; fill: #a78bfa; }}\n\
         </style>\n\
         </defs>\n\
         <rect width=\"100%\" height=\"100%\" fill=\"#0f172a\"/>\n"
    );

    let inferred_cols: HashSet<(usize, usize)> = edges
        .iter()
        .filter(|e| e.inferred)
        .map(|e| (e.from_idx, e.from_col_idx))
        .collect();

    // Draw orthogonal rounded edges with Crow's Foot markers
    for r in &routed {
        let d = rounded_polyline_svg_d(&r.points, ox, oy, 8.0);
        let (stroke, dash, opacity) = if r.inferred {
            ("#a78bfa", " stroke-dasharray=\"5,4\"", "0.72")
        } else {
            ("#38bdf8", "", "0.85")
        };
        svg.push_str(&format!(
            "<path d=\"{d}\" fill=\"none\" stroke=\"{stroke}\" stroke-opacity=\"{opacity}\" stroke-width=\"1.5\" stroke-linecap=\"round\" stroke-linejoin=\"round\"{dash}/>\n"
        ));
        if let (Some(&(sx, sy)), Some(&(tx, ty))) = (r.points.first(), r.points.last()) {
            let sx = sx + ox;
            let sy = sy + oy;
            let tx = tx + ox;
            let ty = ty + oy;
            let base_x = sx + r.from_out_dir * 8.5;
            let bar_x = tx + r.to_out_dir * 6.5;
            svg.push_str(&format!(
                "<path d=\"M {base_x:.1} {sy:.1} L {sx:.1} {:.1} M {base_x:.1} {sy:.1} L {sx:.1} {:.1} M {bar_x:.1} {:.1} L {bar_x:.1} {:.1}\" fill=\"none\" stroke=\"{stroke}\" stroke-opacity=\"{opacity}\" stroke-width=\"1.4\" stroke-linecap=\"round\"/>\n",
                sy - 4.2,
                sy + 4.2,
                ty - 4.2,
                ty + 4.2,
            ));
        }
    }

    // Draw table cards
    let multi_schema = nodes
        .first()
        .is_some_and(|first| nodes.iter().any(|n| n.schema != first.schema));
    for (ni, n) in nodes.iter().enumerate() {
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
            let cy = y + CARD_HEADER_H + CARD_BODY_PAD_Y + (ci as f32 + 0.72) * CARD_ROW_H;
            let is_inferred_fk = col.fk_table.is_none() && inferred_cols.contains(&(ni, ci));
            let badge = if col.is_pk {
                format!("<text x=\"{:.1}\" y=\"{cy:.1}\" class=\"pk\">PK</text>", x + 10.0)
            } else if col.fk_table.is_some() {
                format!("<text x=\"{:.1}\" y=\"{cy:.1}\" class=\"fk\">FK</text>", x + 10.0)
            } else if is_inferred_fk {
                format!("<text x=\"{:.1}\" y=\"{cy:.1}\" class=\"ifk\">FK</text>", x + 10.0)
            } else {
                String::new()
            };
            let name_x = if col.is_pk || col.fk_table.is_some() || is_inferred_fk {
                x + 32.0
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
            let cy = y + CARD_HEADER_H + CARD_BODY_PAD_Y + (MAX_VISIBLE_COLS as f32 + 0.72) * CARD_ROW_H;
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

/// Topology-aware layered layout:
/// 1. Partitions tables into connected components vs. isolated tables.
/// 2. Assigns left-to-right dependency layers (referenced parent entities on the left,
///    referencing child tables to the right) with cycle-safe topological ordering.
/// 3. Minimizes crossings via multi-pass barycenter ordering.
/// 4. Wraps high fan-out layers into balanced sub-columns and vertically centers sparse layers
///    with generous gutters so orthogonal connectors run cleanly without slashing across cards.
pub(super) fn layout_er_graph(nodes: &mut [ErNode], edges: &[ErEdge]) {
    let n = nodes.len();
    if n == 0 {
        return;
    }

    let mut in_deg = vec![0usize; n];
    let mut out_deg = vec![0usize; n];
    let mut has_self_loop = vec![false; n];
    let mut parents_of: Vec<HashSet<usize>> = vec![HashSet::new(); n];
    let mut children_of: Vec<HashSet<usize>> = vec![HashSet::new(); n];
    let mut undir: Vec<HashSet<usize>> = vec![HashSet::new(); n];

    for e in edges {
        if e.from_idx >= n || e.to_idx >= n {
            continue;
        }
        if e.from_idx == e.to_idx {
            has_self_loop[e.from_idx] = true;
            continue;
        }
        out_deg[e.from_idx] += 1;
        in_deg[e.to_idx] += 1;
        // Parent (to_idx, referenced entity) -> Child (from_idx, referencing table)
        parents_of[e.from_idx].insert(e.to_idx);
        children_of[e.to_idx].insert(e.from_idx);
        undir[e.from_idx].insert(e.to_idx);
        undir[e.to_idx].insert(e.from_idx);
    }

    // 1. Connected components vs isolated nodes
    let mut visited = vec![false; n];
    let mut components: Vec<Vec<usize>> = Vec::new();
    let mut isolated: Vec<usize> = Vec::new();

    for i in 0..n {
        if visited[i] {
            continue;
        }
        if undir[i].is_empty() && !has_self_loop[i] {
            visited[i] = true;
            isolated.push(i);
            continue;
        }
        let mut comp = Vec::new();
        let mut queue = VecDeque::new();
        visited[i] = true;
        queue.push_back(i);
        while let Some(u) = queue.pop_front() {
            comp.push(u);
            let mut nbrs: Vec<usize> = undir[u].iter().copied().collect();
            nbrs.sort_unstable();
            for v in nbrs {
                if !visited[v] {
                    visited[v] = true;
                    queue.push_back(v);
                }
            }
        }
        components.push(comp);
    }

    components.sort_by(|a, b| {
        let a_edges: usize = a.iter().map(|&i| in_deg[i] + out_deg[i]).sum();
        let b_edges: usize = b.iter().map(|&i| in_deg[i] + out_deg[i]).sum();
        let a_min = a.iter().map(|&i| nodes[i].table.as_str()).min().unwrap_or("");
        let b_min = b.iter().map(|&i| nodes[i].table.as_str()).min().unwrap_or("");
        b.len()
            .cmp(&a.len())
            .then_with(|| b_edges.cmp(&a_edges))
            .then_with(|| a_min.cmp(b_min))
    });
    isolated.sort_by(|&a, &b| {
        nodes[a]
            .schema
            .cmp(&nodes[b].schema)
            .then_with(|| nodes[a].table.cmp(&nodes[b].table))
    });

    // 2. Layout each component locally and collect its bounding box (w, h, placed coords)
    struct CompBox {
        w: f32,
        h: f32,
        coords: Vec<(usize, f32, f32)>,
    }
    let mut comp_boxes: Vec<CompBox> = Vec::with_capacity(components.len());
    for comp in components {
        let in_comp: HashSet<usize> = comp.iter().copied().collect();
        let mut rem_parents: HashMap<usize, usize> = comp
            .iter()
            .map(|&u| {
                let cnt = parents_of[u].iter().filter(|p| in_comp.contains(p)).count();
                (u, cnt)
            })
            .collect();

        // Cycle-safe topological longest-path layering
        let mut layer_of: HashMap<usize, usize> = HashMap::with_capacity(comp.len());
        let mut placed: HashSet<usize> = HashSet::with_capacity(comp.len());
        let mut ready: Vec<usize> = comp
            .iter()
            .copied()
            .filter(|&u| rem_parents[&u] == 0)
            .collect();
        ready.sort_by(|&a, &b| {
            in_deg[b]
                .cmp(&in_deg[a])
                .then_with(|| nodes[a].table.cmp(&nodes[b].table))
        });

        while placed.len() < comp.len() {
            let u = if !ready.is_empty() {
                ready.remove(0)
            } else {
                // Break cycles deterministically: prefer highest (in_deg - out_deg)
                comp.iter()
                    .copied()
                    .filter(|u| !placed.contains(u))
                    .max_by(|&a, &b| {
                        let sa = in_deg[a] as isize - out_deg[a] as isize;
                        let sb = in_deg[b] as isize - out_deg[b] as isize;
                        sa.cmp(&sb)
                            .then_with(|| in_deg[a].cmp(&in_deg[b]))
                            .then_with(|| nodes[b].table.cmp(&nodes[a].table))
                    })
                    .unwrap()
            };
            if !placed.insert(u) {
                continue;
            }
            let l = parents_of[u]
                .iter()
                .filter_map(|p| layer_of.get(p).map(|&pl| pl + 1))
                .max()
                .unwrap_or(0);
            layer_of.insert(u, l);

            let mut newly_ready = Vec::new();
            for &c in &children_of[u] {
                if !in_comp.contains(&c) || placed.contains(&c) {
                    continue;
                }
                if let Some(rem) = rem_parents.get_mut(&c) {
                    *rem = rem.saturating_sub(1);
                    if *rem == 0 {
                        newly_ready.push(c);
                    }
                }
            }
            newly_ready.sort_by(|&a, &b| {
                in_deg[b]
                    .cmp(&in_deg[a])
                    .then_with(|| nodes[a].table.cmp(&nodes[b].table))
            });
            ready.extend(newly_ready);
        }

        // Pull leaf parents right next to their earliest child layer so they don't float far away
        for &u in &comp {
            let has_parent = parents_of[u].iter().any(|p| in_comp.contains(p));
            if !has_parent {
                if let Some(min_child_layer) = children_of[u]
                    .iter()
                    .filter_map(|c| layer_of.get(c).copied())
                    .min()
                {
                    if min_child_layer >= 2 {
                        layer_of.insert(u, min_child_layer - 1);
                    }
                }
            }
        }

        let max_layer = layer_of.values().copied().max().unwrap_or(0);
        let mut layers: Vec<Vec<usize>> = vec![Vec::new(); max_layer + 1];
        for &u in &comp {
            layers[layer_of[&u]].push(u);
        }
        layers.retain(|l| !l.is_empty());

        for layer in &mut layers {
            layer.sort_by(|&a, &b| {
                in_deg[b]
                    .cmp(&in_deg[a])
                    .then_with(|| out_deg[a].cmp(&out_deg[b]))
                    .then_with(|| nodes[a].table.cmp(&nodes[b].table))
            });
        }

        // 3. Multi-pass barycenter crossing minimization
        if layers.len() >= 2 {
            let mut pos_in_layer: HashMap<usize, usize> = HashMap::with_capacity(comp.len());
            let refresh_pos = |layers: &[Vec<usize>], pos_map: &mut HashMap<usize, usize>| {
                for layer in layers {
                    for (idx, &u) in layer.iter().enumerate() {
                        pos_map.insert(u, idx);
                    }
                }
            };
            refresh_pos(&layers, &mut pos_in_layer);

            for _ in 0..4 {
                for l in 1..layers.len() {
                    let prev_set: HashSet<usize> = layers[l - 1].iter().copied().collect();
                    let cur_pos = pos_in_layer.clone();
                    layers[l].sort_by(|&a, &b| {
                        let score = |u: usize| {
                            let mut sum = 0.0_f32;
                            let mut cnt = 0usize;
                            for &p in &parents_of[u] {
                                if prev_set.contains(&p) {
                                    sum += cur_pos[&p] as f32;
                                    cnt += 1;
                                }
                            }
                            if cnt > 0 {
                                sum / cnt as f32
                            } else {
                                cur_pos[&u] as f32
                            }
                        };
                        score(a)
                            .total_cmp(&score(b))
                            .then_with(|| in_deg[b].cmp(&in_deg[a]))
                            .then_with(|| nodes[a].table.cmp(&nodes[b].table))
                    });
                    refresh_pos(&layers, &mut pos_in_layer);
                }
                for l in (0..layers.len() - 1).rev() {
                    let next_set: HashSet<usize> = layers[l + 1].iter().copied().collect();
                    let cur_pos = pos_in_layer.clone();
                    layers[l].sort_by(|&a, &b| {
                        let score = |u: usize| {
                            let mut sum = 0.0_f32;
                            let mut cnt = 0usize;
                            for &c in &children_of[u] {
                                if next_set.contains(&c) {
                                    sum += cur_pos[&c] as f32;
                                    cnt += 1;
                                }
                            }
                            if cnt > 0 {
                                sum / cnt as f32
                            } else {
                                cur_pos[&u] as f32
                            }
                        };
                        score(a)
                            .total_cmp(&score(b))
                            .then_with(|| in_deg[b].cmp(&in_deg[a]))
                            .then_with(|| nodes[a].table.cmp(&nodes[b].table))
                    });
                    refresh_pos(&layers, &mut pos_in_layer);
                }
            }
        }

        // 4. Wrap high fan-out layers into balanced visual sub-columns so tall columns stay legible
        let max_rows = ((comp.len() as f32 * 0.55).sqrt().ceil() as usize).clamp(3, 5);
        let mut columns: Vec<Vec<usize>> = Vec::new();
        for layer in layers {
            if layer.len() <= max_rows {
                columns.push(layer);
            } else {
                let num_subcols = layer.len().div_ceil(max_rows);
                let per_col = layer.len().div_ceil(num_subcols);
                for chunk in layer.chunks(per_col) {
                    columns.push(chunk.to_vec());
                }
            }
        }

        let col_heights: Vec<f32> = columns
            .iter()
            .map(|col| {
                let sum_h: f32 = col.iter().map(|&u| node_height(nodes[u].columns.len())).sum();
                sum_h + col.len().saturating_sub(1) as f32 * LAYOUT_ROW_GAP_Y
            })
            .collect();
        let comp_h = col_heights.iter().copied().fold(0.0_f32, f32::max);
        let comp_w = columns.len() as f32 * CARD_WIDTH
            + columns.len().saturating_sub(1) as f32 * LAYOUT_COL_GAP_X;

        let mut placed_coords = Vec::with_capacity(comp.len());
        for (ci, col) in columns.iter().enumerate() {
            let x = ci as f32 * (CARD_WIDTH + LAYOUT_COL_GAP_X);
            let mut y = ((comp_h - col_heights[ci]) * 0.5).max(0.0);
            for &u in col {
                placed_coords.push((u, x, y));
                y += node_height(nodes[u].columns.len()) + LAYOUT_ROW_GAP_Y;
            }
        }
        comp_boxes.push(CompBox {
            w: comp_w,
            h: comp_h,
            coords: placed_coords,
        });
    }

    // 5. Shelf-pack connected components cleanly, then place isolated tables below
    let start_x = 48.0_f32;
    let mut cur_y = 48.0_f32;
    let max_shelf_w = comp_boxes
        .first()
        .map(|b| b.w)
        .unwrap_or(0.0)
        .max(4.0 * (CARD_WIDTH + LAYOUT_COL_GAP_X) - LAYOUT_COL_GAP_X);

    let mut shelf_x = start_x;
    let mut shelf_h = 0.0_f32;
    for CompBox { w: cw, h: ch, coords } in comp_boxes {
        if shelf_x > start_x && (shelf_x - start_x) + cw > max_shelf_w {
            cur_y += shelf_h + LAYOUT_COMP_GAP;
            shelf_x = start_x;
            shelf_h = 0.0;
        }
        for (u, lx, ly) in coords {
            nodes[u].x = shelf_x + lx;
            nodes[u].y = cur_y + ly;
        }
        shelf_x += cw + LAYOUT_COMP_GAP;
        shelf_h = shelf_h.max(ch);
    }
    if shelf_h > 0.0 {
        cur_y += shelf_h + LAYOUT_COMP_GAP;
    }

    if !isolated.is_empty() {
        let iso_gap_x = 84.0_f32;
        let iso_gap_y = 44.0_f32;
        let cols_per_row = (isolated.len() as f32).sqrt().ceil().clamp(3.0, 5.0) as usize;
        let mut y = cur_y;
        for row_chunk in isolated.chunks(cols_per_row) {
            let mut max_h = 0.0_f32;
            for (ci, &idx) in row_chunk.iter().enumerate() {
                nodes[idx].x = start_x + ci as f32 * (CARD_WIDTH + iso_gap_x);
                nodes[idx].y = y;
                max_h = max_h.max(node_height(nodes[idx].columns.len()));
            }
            y += max_h + iso_gap_y;
        }
    }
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
        for col in node.columns.iter() {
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

/// Ranks ER nodes matching `raw_query`: exact table name -> prefix -> substring -> fuzzy.
pub(super) fn rank_er_search_matches(
    nodes: &[ErNode],
    allowed: Option<&HashSet<usize>>,
    raw_query: &str,
) -> Vec<usize> {
    let q = raw_query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let q_lower = q.to_ascii_lowercase();
    let mut scored: Vec<(u8, usize, &str, usize)> = nodes
        .iter()
        .enumerate()
        .filter(|(i, n)| {
            allowed.is_none_or(|set| set.contains(i))
                && matches_search_query(&n.schema, &n.table, q)
        })
        .map(|(i, n)| {
            let tbl_lower = n.table.to_ascii_lowercase();
            let full_lower = format!("{}.{}", n.schema.to_ascii_lowercase(), tbl_lower);
            let tier = if tbl_lower == q_lower || full_lower == q_lower {
                0
            } else if tbl_lower.starts_with(&q_lower) {
                1
            } else if tbl_lower.contains(&q_lower) {
                2
            } else {
                3
            };
            (tier, tbl_lower.len(), n.table.as_str(), i)
        })
        .collect();
    scored.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(b.2))
    });
    scored.into_iter().map(|(_, _, _, idx)| idx).collect()
}

impl VeloDbApp {
    pub fn open_er_diagram_tab(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if self.active_driver().uses_json() {
            self.show_toast(
                tr(
                    "当前文档/键值数据库不支持关系型 ER 图",
                    "Relational ER diagrams are not supported for document/key-value databases",
                ),
                cx,
            );
            return;
        }
        if let Some(existing) = self.data.tabs.iter().find(|t| t.kind == TabKind::ErDiagram) {
            self.data.active_tab_id = existing.id.clone();
            cx.notify();
            return;
        }
        let search_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入表名筛选…", "Filter tables…"))
        });
        cx.subscribe_in(&search_input, window, |this, _, ev: &InputEvent, window, cx| {
            match ev {
                InputEvent::Change => {
                    if let Some(st) = this.er_diagram_state.as_mut() {
                        st.picker_highlight = 0;
                    }
                    this.notify_workspace(cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm_highlighted_er_picker_item(window, cx);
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
            picker_highlight: 0,
            selected_node: None,
            hovered_node: None,
            has_custom_layout: false,
            only_related: false,
            infer_logical_fks: false,
            pan_x: 0.0,
            pan_y: 0.0,
            zoom: 1.0,
            viewport_bounds: Rc::new(Cell::new((0.0, 0.0, 1000.0, 640.0))),
            route_rev: 1,
            route_cache: RefCell::new(ErRouteCache::default()),
            drag: None,
            loading: false,
            loaded_count: 0,
            total_count: 0,
            error: None,
            req_id: 0,
            load_abort: None,
        });
        self.data.tabs.push(TabItem {
            id: id.clone(),
            title: tr("ER 关系图", "ER Diagram").to_string(),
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
            st.hovered_node = None;
            st.drag = None;
            st.req_id
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        if tables.is_empty() {
            if let Some(st) = self.er_diagram_state.as_mut() {
                if let Some(prev) = st.load_abort.take() {
                    prev.abort();
                }
                st.loading = false;
                st.nodes.clear();
                st.edges.clear();
                st.route_rev = st.route_rev.wrapping_add(1);
            }
            cx.notify();
            return;
        }

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Option<TableStructure>>();
        let bg_rt = rt.clone();
        let abort_handle = rt
            .spawn(async move {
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
            })
            .abort_handle();
        if let Some(st) = self.er_diagram_state.as_mut() {
            if let Some(prev) = st.load_abort.replace(abort_handle) {
                prev.abort();
            }
        }

        cx.spawn(async move |this, cx| {
            let mut structures = Vec::new();
            let mut last_notify = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_millis(100))
                .unwrap_or_else(std::time::Instant::now);
            while let Some(item) = rx.recv().await {
                if let Some(s) = item {
                    structures.push(s);
                }
                let count = structures.len();
                let should_notify = last_notify.elapsed() >= std::time::Duration::from_millis(50);
                if should_notify {
                    last_notify = std::time::Instant::now();
                }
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
                        if should_notify {
                            cx.notify();
                        }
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
                let Some(st) = app.er_diagram_state.as_mut() else {
                    return;
                };
                if st.req_id != req_id {
                    return;
                }
                let mut all_edges = edges;
                if st.infer_logical_fks {
                    all_edges.extend(infer_logical_edges(&nodes, &all_edges));
                }
                if saved.is_empty() {
                    if st.infer_logical_fks {
                        layout_er_graph(&mut nodes, &all_edges);
                    }
                    st.has_custom_layout = false;
                } else {
                    apply_saved_er_layout(&mut nodes, &saved);
                    st.has_custom_layout = true;
                }
                st.loading = false;
                st.nodes = nodes;
                st.edges = all_edges;
                st.route_rev = st.route_rev.wrapping_add(1);
                app.frame_er_diagram_readable(cx);
            });
        })
        .detach();
    }

    fn er_visible_indices(&self) -> Vec<usize> {
        let Some(st) = self.er_diagram_state.as_ref() else {
            return Vec::new();
        };
        if !st.only_related {
            return (0..st.nodes.len()).collect();
        }
        let mut related_indices: HashSet<usize> = HashSet::new();
        for e in &st.edges {
            related_indices.insert(e.from_idx);
            related_indices.insert(e.to_idx);
        }
        (0..st.nodes.len())
            .filter(|i| related_indices.contains(i))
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
        self.notify_workspace(cx);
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
        self.notify_workspace(cx);
    }

    fn fit_er_diagram_to_view(&mut self, cx: &mut Context<Self>) {
        let visible = self.er_visible_indices();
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
        self.notify_workspace(cx);
    }

    /// Frames the visible ER graph at a comfortable readable zoom (so table columns remain
    /// crisp and visible), fitting everything if it stays above `ER_READABLE_MIN_ZOOM`.
    /// Returns `true` if the whole graph fit within the viewport without clamping zoom.
    fn frame_er_diagram_readable(&mut self, cx: &mut Context<Self>) -> bool {
        let visible = self.er_visible_indices();
        let Some(st) = self.er_diagram_state.as_mut() else {
            return true;
        };
        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
        let fit = compute_fit_transform(&st.nodes, &visible, vp_w, vp_h);
        let fit_whole = fit.is_some_and(|(z, _, _)| z >= ER_READABLE_MIN_ZOOM);
        if let Some((z, px_val, py_val)) =
            compute_readable_frame_transform(&st.nodes, &visible, vp_w, vp_h)
        {
            st.zoom = z;
            st.pan_x = px_val;
            st.pan_y = py_val;
        } else {
            st.zoom = 1.0;
            st.pan_x = 0.0;
            st.pan_y = 0.0;
        }
        self.notify_workspace(cx);
        fit_whole
    }

    fn focus_er_node(&mut self, node_idx: usize, cx: &mut Context<Self>) {
        let Some(st) = self.er_diagram_state.as_mut() else {
            return;
        };
        let Some(node) = st.nodes.get(node_idx) else {
            return;
        };
        let (_, _, vp_w, vp_h) = st.viewport_bounds.get();
        let target_zoom = st.zoom.clamp(0.85, 1.25);
        let h = node_height(node.columns.len());
        let center_x = node.x + CARD_WIDTH * 0.5;
        let center_y = node.y + h * 0.5;
        st.selected_node = Some(node_idx);
        st.hovered_node = None;
        st.zoom = target_zoom;
        st.pan_x = vp_w * 0.5 - center_x * target_zoom;
        st.pan_y = vp_h * 0.5 - center_y * target_zoom;
        self.notify_workspace(cx);
    }

    fn er_picker_options(&self, cx: &gpui::App) -> Vec<usize> {
        let Some(st) = self.er_diagram_state.as_ref() else {
            return Vec::new();
        };
        let query = st.search_input.read(cx).value();
        if query.trim().is_empty() {
            let mut all: Vec<usize> = (0..st.nodes.len()).collect();
            all.sort_by(|&a, &b| {
                st.nodes[a]
                    .table
                    .cmp(&st.nodes[b].table)
                    .then_with(|| st.nodes[a].schema.cmp(&st.nodes[b].schema))
            });
            all
        } else {
            rank_er_search_matches(&st.nodes, None, &query)
        }
    }

    fn select_er_picker_node(
        &mut self,
        node_idx: usize,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        if let Some(st) = self.er_diagram_state.as_mut() {
            if st.only_related {
                let has_edge = st
                    .edges
                    .iter()
                    .any(|e| e.from_idx == node_idx || e.to_idx == node_idx);
                if !has_edge {
                    st.only_related = false;
                    st.route_rev = st.route_rev.wrapping_add(1);
                }
            }
        }
        self.focus_handle.focus(window, cx);
        self.focus_er_node(node_idx, cx);
    }

    fn confirm_highlighted_er_picker_item(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.open_dropdown != Some(ER_TABLE_PICKER_ID) {
            return;
        }
        let options = self.er_picker_options(cx);
        if options.is_empty() {
            return;
        }
        let hi = self
            .er_diagram_state
            .as_ref()
            .map(|st| st.picker_highlight.min(options.len() - 1))
            .unwrap_or(0);
        let node_idx = options[hi];
        self.select_er_picker_node(node_idx, window, cx);
    }

    pub(super) fn handle_er_picker_key(
        &mut self,
        key: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.data.open_dropdown != Some(ER_TABLE_PICKER_ID) {
            return false;
        }
        match key {
            "down" => {
                let len = self.er_picker_options(cx).len();
                if len > 0 {
                    if let Some(st) = self.er_diagram_state.as_mut() {
                        st.picker_highlight = (st.picker_highlight + 1) % len;
                    }
                    cx.notify();
                }
                true
            }
            "up" => {
                let len = self.er_picker_options(cx).len();
                if len > 0 {
                    if let Some(st) = self.er_diagram_state.as_mut() {
                        st.picker_highlight = (st.picker_highlight + len - 1) % len;
                    }
                    cx.notify();
                }
                true
            }
            "enter" => {
                self.confirm_highlighted_er_picker_item(window, cx);
                true
            }
            "escape" => {
                self.data.open_dropdown = None;
                self.focus_handle.focus(window, cx);
                cx.notify();
                true
            }
            _ => false,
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
                    st.route_rev = st.route_rev.wrapping_add(1);
                }
            }
        }
        self.notify_workspace(cx);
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

    pub(super) fn clear_er_drag(&mut self) -> bool {
        let drag = self.er_diagram_state.as_ref().and_then(|st| st.drag);
        let Some(drag) = drag else {
            return false;
        };
        let was_node_drag = matches!(drag.mode, ErDragMode::Node { .. });
        if let Some(st) = self.er_diagram_state.as_mut() {
            st.drag = None;
            if was_node_drag {
                st.has_custom_layout = true;
            }
        }
        if was_node_drag {
            self.persist_er_layout();
        }
        true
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

        let selected_trigger_label = selected
            .and_then(|idx| st.nodes.get(idx))
            .map(|n| {
                if multi_schema && !n.schema.is_empty() {
                    format!("{}.{}", n.schema, n.table)
                } else {
                    n.table.clone()
                }
            });
        let has_selected_trigger = selected_trigger_label.is_some();

        let table_picker = div()
            .relative()
            .w(px(230.0))
            .child(
                div()
                    .id("er-table-picker-trigger")
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(if picker_open { t.accent } else { t.border })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.border_strong))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            if this.data.open_dropdown == Some(ER_TABLE_PICKER_ID) {
                                this.data.open_dropdown = None;
                                this.focus_handle.focus(window, cx);
                            } else {
                                this.data.open_dropdown = Some(ER_TABLE_PICKER_ID);
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    st.picker_highlight = 0;
                                    let search_inp = st.search_input.clone();
                                    search_inp.update(cx, |s, cx| s.set_value("", window, cx));
                                    search_inp.focus_handle(cx).focus(window, cx);
                                }
                            }
                            cx.notify();
                        }),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(hgi(
                                "search",
                                12.0,
                                if picker_open || has_selected_trigger {
                                    t.accent
                                } else {
                                    t.text_3
                                },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.fs_xs())
                                    .text_color(if has_selected_trigger {
                                        t.text_1
                                    } else {
                                        t.text_3
                                    })
                                    .child(selected_trigger_label.unwrap_or_else(|| {
                                        tr("定位数据表…", "Jump to table…").to_string()
                                    })),
                            ),
                    )
                    .child(hgi("arrow-down", 11.0, t.text_3)),
            )
            .when(picker_open, |d| {
                let query_empty = query.trim().is_empty();
                d.child(
                    deferred(
                        div()
                            .id("er-table-picker-menu")
                            .absolute()
                            .top(px(30.0))
                            .left_0()
                            .w(px(280.0))
                            .occlude()
                            .rounded(px(8.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .border_b_1()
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
                                    )
                                    .when(!query_empty, |d| {
                                        let opt_count = picker_options.len();
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(10.5))
                                                .text_color(t.text_3)
                                                .child(tf!("{opt_count} 项", "{opt_count} items")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id("er-table-picker-scroll")
                                    .max_h(px(280.0))
                                    .overflow_y_scrollbar()
                                    .p(px(4.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .when(picker_options.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(14.0))
                                                .text_center()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(tr("没有匹配的数据表", "No matching tables")),
                                        )
                                    })
                                    .children(picker_options.iter().enumerate().map(
                                        |(opt_idx, &node_idx)| {
                                            let node = &st.nodes[node_idx];
                                            let is_sel = selected == Some(node_idx);
                                            let is_hi = opt_idx == picker_hi;
                                            let label = if multi_schema && !node.schema.is_empty() {
                                                format!("{}.{}", node.schema, node.table)
                                            } else {
                                                node.table.clone()
                                            };
                                            let rel_cnt = edge_count_by_node
                                                .get(node_idx)
                                                .copied()
                                                .unwrap_or(0);
                                            let col_cnt = node.columns.len();
                                            let meta = if rel_cnt > 0 {
                                                tf!(
                                                    "{col_cnt} 列 · {rel_cnt} 关联",
                                                    "{col_cnt} cols · {rel_cnt} rels"
                                                )
                                            } else {
                                                tf!("{col_cnt} 列", "{col_cnt} cols")
                                            };
                                            div()
                                                .id(("er-picker-opt", opt_idx))
                                                .px(px(8.0))
                                                .py(px(5.0))
                                                .rounded(px(5.0))
                                                .bg(if is_hi {
                                                    t.surface_2
                                                } else if is_sel {
                                                    t.accent_soft
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.0))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.select_er_picker_node(
                                                            node_idx, window, cx,
                                                        );
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(hgi(
                                                            "table",
                                                            12.0,
                                                            if is_sel {
                                                                t.accent
                                                            } else {
                                                                t.text_3
                                                            },
                                                        ))
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(t.fs_xs())
                                                                .font_weight(if is_sel {
                                                                    gpui::FontWeight::SEMIBOLD
                                                                } else {
                                                                    gpui::FontWeight::NORMAL
                                                                })
                                                                .text_color(if is_sel {
                                                                    t.accent
                                                                } else {
                                                                    t.text_1
                                                                })
                                                                .child(label),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(px(10.5))
                                                        .text_color(t.text_3)
                                                        .child(meta),
                                                )
                                        },
                                    )),
                            ),
                    )
                    .with_priority(1),
                )
            });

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
                    .child(table_picker)
                    .child(
                        checkbox_control(
                            "er-only-related",
                            tr("仅看有关联的表", "Related Only"),
                            only_related,
                            t,
                            cx.listener(|this, &checked, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    st.only_related = checked;
                                }
                                this.frame_er_diagram_readable(cx);
                            }),
                        )
                        .h(px(26.0))
                        .px(px(6.0))
                        .text_size(t.fs_xs()),
                    )
                    .child(
                        checkbox_control(
                            "er-infer-logical-fk",
                            tr("推断同名逻辑外键", "Infer Logical FKs"),
                            st.infer_logical_fks,
                            t,
                            cx.listener(|this, &checked, _, cx| {
                                let should_relayout = if let Some(st) =
                                    this.er_diagram_state.as_mut()
                                {
                                    st.infer_logical_fks = checked;
                                    st.edges.retain(|e| !e.inferred);
                                    if checked {
                                        let extra = infer_logical_edges(&st.nodes, &st.edges);
                                        st.edges.extend(extra);
                                    }
                                    st.route_rev = st.route_rev.wrapping_add(1);
                                    if !st.has_custom_layout {
                                        let edges = st.edges.clone();
                                        layout_er_graph(&mut st.nodes, &edges);
                                        true
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                };
                                if should_relayout {
                                    this.frame_er_diagram_readable(cx);
                                } else {
                                    cx.notify();
                                }
                            }),
                        )
                        .h(px(26.0))
                        .px(px(6.0))
                        .text_size(t.fs_xs()),
                    )
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(t.surface_2)
                            .text_size(t.fs_xs())
                            .text_color(t.text_2)
                            .child(if st.loading {
                                let loaded = st.loaded_count;
                                let total = st.total_count;
                                tf!(
                                    "正在加载表结构 {loaded} / {total}…",
                                    "Loading schemas {loaded} / {total}…"
                                )
                            } else {
                                let tbl_cnt = visible_set.len();
                                tf!(
                                    "{tbl_cnt} 张表 · {visible_edge_count} 条关系",
                                    "{tbl_cnt} tables · {visible_edge_count} relations"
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
                        toolbar_btn("er-relayout", tr("自动排版", "Auto Layout").into(), false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    let edges = st.edges.clone();
                                    layout_er_graph(&mut st.nodes, &edges);
                                    st.has_custom_layout = false;
                                    st.route_rev = st.route_rev.wrapping_add(1);
                                }
                                this.persist_er_layout();
                                let fit_whole = this.frame_er_diagram_readable(cx);
                                if !fit_whole {
                                    this.show_toast(
                                        tr(
                                            "已按拓扑关系重新排版并保持可读比例（按 0 或「适应画布」查看全局）",
                                            "Re-laid out by topology at readable zoom (press 0 or click Fit View to see all)",
                                        ),
                                        cx,
                                    );
                                }
                            })),
                    )
                    .child(
                        toolbar_btn("er-export-svg", tr("导出 SVG", "Export SVG").into(), false)
                            .on_click(cx.listener(|this, _, _, cx| {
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
                                            Ok(_) => {
                                                let p = path.display();
                                                app.show_toast(
                                                    tf!(
                                                        "已导出 ER 矢量图到 {p}",
                                                        "Exported ER SVG to {p}"
                                                    ),
                                                    cx,
                                                );
                                            }
                                            Err(e) => app.show_toast(
                                                tf!("导出 SVG 失败：{e}", "Failed to export SVG: {e}"),
                                                cx,
                                            ),
                                        });
                                    }
                                })
                                .detach();
                            })),
                    )
                    .child(
                        toolbar_btn(
                            "er-copy-mermaid",
                            tr("复制 Mermaid", "Copy Mermaid").into(),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(st) = this.er_diagram_state.as_ref() {
                                let md = export_mermaid_er(&st.nodes, &st.edges);
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(md));
                                this.show_toast(
                                    tr("已复制 Mermaid ER 图代码", "Mermaid ER diagram copied"),
                                    cx,
                                );
                            }
                        })),
                    )
                    .child(
                        toolbar_btn("er-refresh", tr("刷新", "Refresh").into(), false).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.refresh_er_diagram(cx);
                            }),
                        ),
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
                columns: vec![col("id", "int", true, None)].into(),
                x: 0.0,
                y: 0.0,
            },
            ErNode {
                schema: "public".into(),
                table: "b".into(),
                columns: vec![col("id", "int", true, None)].into(),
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
                columns: vec![col("id", "bigint", true, None)].into(),
                x: 10.0,
                y: 20.0,
            },
            ErNode {
                schema: "public".into(),
                table: "orders".into(),
                columns: vec![
                    col("id", "bigint", true, None),
                    col("user_id", "bigint", false, None),
                ]
                .into(),
                x: 320.0,
                y: 20.0,
            },
            ErNode {
                schema: "public".into(),
                table: "audit_logs".into(),
                columns: vec![col("id", "bigint", true, None)].into(),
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

    #[test]
    fn layered_layout_places_parents_left_of_children_without_overlap() {
        let mut nodes = vec![
            ErNode {
                schema: "public".into(),
                table: "user".into(),
                columns: vec![
                    col("id", "bigint", true, None),
                    col("email", "varchar", false, None),
                ]
                .into(),
                x: 0.0,
                y: 0.0,
            },
            ErNode {
                schema: "public".into(),
                table: "node".into(),
                columns: vec![
                    col("id", "bigint", true, None),
                    col("user_id", "bigint", false, None),
                ]
                .into(),
                x: 0.0,
                y: 0.0,
            },
            ErNode {
                schema: "public".into(),
                table: "node_log".into(),
                columns: vec![
                    col("id", "bigint", true, None),
                    col("node_id", "bigint", false, None),
                ]
                .into(),
                x: 0.0,
                y: 0.0,
            },
        ];
        // Add 10 extra child tables referencing user to exercise high fan-out wrapping
        for k in 0..10 {
            nodes.push(ErNode {
                schema: "public".into(),
                table: format!("user_ext_{k}"),
                columns: vec![
                    col("id", "bigint", true, None),
                    col("user_id", "bigint", false, None),
                ]
                .into(),
                x: 0.0,
                y: 0.0,
            });
        }
        let edges = infer_logical_edges(&nodes, &[]);
        layout_er_graph(&mut nodes, &edges);

        // Parent `user` (0) sits to the left of `node` (1), which sits left of `node_log` (2)
        assert!(nodes[0].x < nodes[1].x);
        assert!(nodes[1].x < nodes[2].x);

        // Verify zero pairwise bounding-box overlap across all cards
        for i in 0..nodes.len() {
            for j in (i + 1)..nodes.len() {
                let hi = node_height(nodes[i].columns.len());
                let hj = node_height(nodes[j].columns.len());
                let overlap_x = nodes[i].x < nodes[j].x + CARD_WIDTH
                    && nodes[j].x < nodes[i].x + CARD_WIDTH;
                let overlap_y = nodes[i].y < nodes[j].y + hj && nodes[j].y < nodes[i].y + hi;
                assert!(
                    !(overlap_x && overlap_y),
                    "nodes {} and {} overlap",
                    nodes[i].table,
                    nodes[j].table
                );
            }
        }
    }

    #[test]
    fn orthogonal_router_avoids_blocking_cards_and_keeps_segments_axis_aligned() {
        // Place A (left), Blocker (middle), B (right) on the same horizontal line
        let nodes = vec![
            ErNode {
                schema: "public".into(),
                table: "a".into(),
                columns: vec![col("id", "bigint", true, None)].into(),
                x: 40.0,
                y: 100.0,
            },
            ErNode {
                schema: "public".into(),
                table: "blocker".into(),
                columns: vec![
                    col("id", "bigint", true, None),
                    col("c1", "text", false, None),
                    col("c2", "text", false, None),
                ]
                .into(),
                x: 400.0,
                y: 100.0,
            },
            ErNode {
                schema: "public".into(),
                table: "b".into(),
                columns: vec![
                    col("id", "bigint", true, None),
                    col("a_id", "bigint", false, None),
                ]
                .into(),
                x: 760.0,
                y: 100.0,
            },
        ];
        let edges = vec![ErEdge {
            from_idx: 2,
            from_col: "a_id".into(),
            from_col_idx: 1,
            to_idx: 0,
            to_col: "id".into(),
            to_col_idx: 0,
            inferred: true,
        }];
        let vis: HashSet<usize> = [0, 1, 2].into_iter().collect();
        let routed = route_er_edges(&nodes, &vis, &edges, false);
        assert_eq!(routed.len(), 1);
        let pts = &routed[0].points;
        assert!(pts.len() >= 4, "expected detour around blocking card");
        let blocker_h = node_height(nodes[1].columns.len());
        for seg in pts.windows(2) {
            let (ax, ay) = seg[0];
            let (bx, by) = seg[1];
            // Every segment must be strictly horizontal or vertical
            assert!(
                (ax - bx).abs() < 1e-3 || (ay - by).abs() < 1e-3,
                "non-orthogonal segment: ({ax},{ay}) -> ({bx},{by})"
            );
            // Must not pass through blocker card interior
            let min_x = ax.min(bx);
            let max_x = ax.max(bx);
            let min_y = ay.min(by);
            let max_y = ay.max(by);
            let cuts_blocker = max_x > nodes[1].x + 1.0
                && min_x < nodes[1].x + CARD_WIDTH - 1.0
                && max_y > nodes[1].y + 1.0
                && min_y < nodes[1].y + blocker_h - 1.0;
            assert!(
                !cuts_blocker,
                "segment ({ax},{ay})->({bx},{by}) cuts through blocker card"
            );
        }
    }

    #[test]
    fn readable_frame_keeps_large_schemas_above_compact_threshold() {
        let mut nodes = Vec::new();
        for i in 0..24 {
            nodes.push(ErNode {
                schema: "public".into(),
                table: format!("tbl_{i}"),
                columns: vec![
                    col("id", "bigint", true, None),
                    col("name", "varchar", false, None),
                    col("status", "int", false, None),
                    col("created_at", "timestamp", false, None),
                ]
                .into(),
                x: (i % 6) as f32 * (CARD_WIDTH + LAYOUT_COL_GAP_X),
                y: (i / 6) as f32 * 220.0,
            });
        }
        let vis: Vec<usize> = (0..nodes.len()).collect();
        let (fit_z, _, _) = compute_fit_transform(&nodes, &vis, 1100.0, 680.0).unwrap();
        let (read_z, _, _) = compute_readable_frame_transform(&nodes, &vis, 1100.0, 680.0).unwrap();
        assert!(fit_z < ER_READABLE_MIN_ZOOM);
        assert!(read_z >= ER_READABLE_MIN_ZOOM);
        assert!(read_z > ER_COMPACT_ZOOM_THRESHOLD);
    }

    #[test]
    fn search_ranks_exact_then_prefix_then_substring_matches() {
        let nodes = vec![
            ErNode {
                schema: "public".into(),
                table: "admin_user_log".into(),
                columns: vec![col("id", "bigint", true, None)].into(),
                x: 0.0,
                y: 0.0,
            },
            ErNode {
                schema: "public".into(),
                table: "user_role".into(),
                columns: vec![col("id", "bigint", true, None)].into(),
                x: 0.0,
                y: 0.0,
            },
            ErNode {
                schema: "public".into(),
                table: "user".into(),
                columns: vec![col("id", "bigint", true, None)].into(),
                x: 0.0,
                y: 0.0,
            },
        ];
        let matches = rank_er_search_matches(&nodes, None, "user");
        assert_eq!(matches, vec![2, 1, 0]);
    }
}
