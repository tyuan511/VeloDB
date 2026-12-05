use super::*;

pub(super) fn paint_orthogonal_edge_quads(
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

pub(super) fn append_crows_foot_prongs(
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

