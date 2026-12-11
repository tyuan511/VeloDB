use super::*;

/// Topology-aware layered layout:
/// 1. Partitions tables into connected components vs. isolated tables.
/// 2. Assigns left-to-right dependency layers (referenced parent entities on the left,
///    referencing child tables to the right) with cycle-safe topological ordering.
/// 3. Minimizes crossings via multi-pass barycenter ordering.
/// 4. Wraps high fan-out layers into balanced sub-columns and vertically centers sparse layers
///    with generous gutters so orthogonal connectors run cleanly without slashing across cards.
pub fn layout_er_graph(nodes: &mut [ErNode], edges: &[ErEdge]) {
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

