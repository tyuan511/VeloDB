use super::*;

#[derive(Clone, Copy, Debug)]
pub(super) struct NodeRect {
    idx: usize,
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

pub type RoutedEdge = ErRoutedEdge;

pub fn world_col_anchor_y(node: &ErNode, col_idx: usize, compact: bool) -> f32 {
    if compact {
        return node.y + node_height(node.columns.len()) * 0.5;
    }
    let clamped = col_idx.min(MAX_VISIBLE_COLS.saturating_sub(1));
    node.y + CARD_HEADER_H + CARD_BODY_PAD_Y + (clamped as f32 + 0.5) * CARD_ROW_H + 1.0
}

pub(super) fn v_seg_hits_any(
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

pub(super) fn h_seg_hits_any(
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
pub fn route_er_edges(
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


