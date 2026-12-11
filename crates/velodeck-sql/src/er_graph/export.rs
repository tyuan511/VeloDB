use super::*;

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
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
pub fn export_svg_er(nodes: &[ErNode], edges: &[ErEdge]) -> String {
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

pub fn export_mermaid_er(nodes: &[ErNode], edges: &[ErEdge]) -> String {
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
