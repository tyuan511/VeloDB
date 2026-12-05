use crate::types::{ErEdge, ErNode, ErRoutedEdge};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use velodb_core::{config_dir, matches_search_query, TableStructure};

pub const CARD_WIDTH: f32 = 240.0;
pub const CARD_HEADER_H: f32 = 34.0;
pub const CARD_BODY_PAD_Y: f32 = 4.0;
pub const CARD_ROW_H: f32 = 22.0;
pub const MAX_VISIBLE_COLS: usize = 12;
pub const ER_LOAD_CONCURRENCY: usize = 8;
pub const ER_MIN_ZOOM: f32 = 0.18;
pub const ER_MAX_ZOOM: f32 = 2.50;
pub const ER_COMPACT_ZOOM_THRESHOLD: f32 = 0.28;
pub const ER_READABLE_MIN_ZOOM: f32 = 0.72;
pub const ER_READABLE_DEFAULT_ZOOM: f32 = 0.85;
pub(super) const LAYOUT_COL_GAP_X: f32 = 128.0;
pub(super) const LAYOUT_ROW_GAP_Y: f32 = 52.0;
pub(super) const LAYOUT_COMP_GAP: f32 = 108.0;

pub fn node_height(col_count: usize) -> f32 {
    let shown = col_count.min(MAX_VISIBLE_COLS);
    let extra = if col_count > MAX_VISIBLE_COLS { 1 } else { 0 };
    CARD_HEADER_H + CARD_BODY_PAD_Y * 2.0 + (shown + extra) as f32 * CARD_ROW_H + 2.0
}

/// Computes `(zoom, pan_x, pan_y)` for readable framing after auto-layout or initial load:
/// fits the full graph when it remains comfortably legible, otherwise zooms to a readable
/// scale and frames the primary/top-left cluster so table columns stay crisp and visible.
pub fn compute_readable_frame_transform(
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
pub fn zoom_at_point(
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
pub fn compute_fit_transform(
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

pub fn build_er_graph(structures: &[TableStructure]) -> (Vec<ErNode>, Vec<ErEdge>) {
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
pub fn infer_logical_edges(nodes: &[ErNode], existing: &[ErEdge]) -> Vec<ErEdge> {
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
    config_dir().join("er_layouts.json")
}

pub fn load_er_layout_map(scope_key: &str) -> HashMap<String, (f32, f32)> {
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

pub fn save_er_layout_map(scope_key: &str, nodes: &[ErNode]) {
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

pub fn apply_saved_er_layout(nodes: &mut [ErNode], saved: &HashMap<String, (f32, f32)>) {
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


/// Ranks ER nodes matching `raw_query`: exact table name -> prefix -> substring -> fuzzy.
pub fn rank_er_search_matches(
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


mod export;
mod layout;
mod router;
pub use export::{export_mermaid_er, export_svg_er};
pub use layout::layout_er_graph;
pub use router::{route_er_edges, world_col_anchor_y, RoutedEdge};

#[cfg(test)]
mod tests;
