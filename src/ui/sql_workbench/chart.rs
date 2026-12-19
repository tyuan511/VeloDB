use super::*;
use crate::ui::state::SqlChartType;
use gpui::{canvas, point, PathBuilder, Point};

impl VeloDbApp {
    pub(super) fn render_sql_chart_pane(
        &self,
        ss: &SqlTabState,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(res) = ss.active_result().filter(|r| !r.columns.is_empty()) else {
            return div()
                .p(px(20.0))
                .text_size(t.fs_md())
                .text_color(t.text_3)
                .child(tr("暂无可用于绘图的查询结果", "No tabular query result to plot"))
                .into_any_element();
        };

        let row_order = compute_sql_result_row_order(
            &res.rows,
            ss.sort_col_idx,
            ss.sort_asc,
            &ss.result_search_query,
        );
        let sample_rows: Vec<Vec<Option<String>>> = row_order
            .iter()
            .take(25)
            .filter_map(|&ri| res.rows.get(ri).map(|r| r.to_owned_vec()))
            .collect();
        let (auto_x, auto_y) = default_chart_columns(&res.columns, &res.column_types, &sample_rows);
        let x_col = ss
            .chart_config
            .x_col
            .filter(|&i| i < res.columns.len())
            .or(auto_x);
        let y_col = ss
            .chart_config
            .y_col
            .filter(|&i| i < res.columns.len())
            .or(auto_y);

        let chart_type = ss.chart_config.chart_type;
        let col_count = res.columns.len();
        let x_label = x_col
            .and_then(|i| res.columns.get(i))
            .map(String::as_str)
            .unwrap_or("—");
        let y_label = y_col
            .and_then(|i| res.columns.get(i))
            .map(String::as_str)
            .unwrap_or("—");

        let mut points: Vec<(String, f64)> = Vec::new();
        const MAX_CHART_POINTS: usize = 60;
        if let (Some(xi), Some(yi)) = (x_col, y_col) {
            for &ri in row_order.iter().take(MAX_CHART_POINTS) {
                if let Some(row) = res.rows.get(ri) {
                    let lbl = row
                        .cell(xi)
                        .map(|s| compact_cell_preview(s, 18))
                        .unwrap_or_else(|| "NULL".into());
                    if let Some(val) = row.cell(yi).and_then(parse_chart_number) {
                        points.push((lbl, val));
                    }
                }
            }
        }

        let (min_val, max_val, sum_val, avg_val) = if points.is_empty() {
            (0.0, 1.0, 0.0, 0.0)
        } else {
            let mut mn = f64::INFINITY;
            let mut mx = f64::NEG_INFINITY;
            let mut sm = 0.0;
            for &(_, v) in &points {
                if v < mn {
                    mn = v;
                }
                if v > mx {
                    mx = v;
                }
                sm += v;
            }
            (mn, mx, sm, sm / points.len() as f64)
        };
        let baseline_min = if min_val > 0.0 && chart_type == SqlChartType::Bar {
            0.0
        } else {
            min_val
        };
        let range = (max_val - baseline_min).abs().max(1e-9);
        let total_filtered = row_order.len();
        let plotted_count = points.len();
        let truncated = total_filtered > MAX_CHART_POINTS;

        let toolbar = div()
            .px(px(12.0))
            .py(px(7.0))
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
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .p(px(2.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .child(
                                div()
                                    .id("chart-type-bar")
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_xs())
                                    .cursor_pointer()
                                    .bg(if chart_type == SqlChartType::Bar {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if chart_type == SqlChartType::Bar {
                                        t.text_1
                                    } else {
                                        t.text_2
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(ss) =
                                            this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                        {
                                            ss.chart_config.chart_type = SqlChartType::Bar;
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr("柱状图", "Bar")),
                            )
                            .child(
                                div()
                                    .id("chart-type-line")
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_xs())
                                    .cursor_pointer()
                                    .bg(if chart_type == SqlChartType::Line {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if chart_type == SqlChartType::Line {
                                        t.text_1
                                    } else {
                                        t.text_2
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(ss) =
                                            this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                        {
                                            ss.chart_config.chart_type = SqlChartType::Line;
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr("折线图", "Line")),
                            ),
                    )
                    .child(
                        div()
                            .id("chart-x-col-btn")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .text_size(t.fs_xs())
                            .text_color(t.text_2)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(ss) =
                                    this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                {
                                    if col_count > 0 {
                                        let next = x_col.map(|i| (i + 1) % col_count).unwrap_or(0);
                                        ss.chart_config.x_col = Some(next);
                                    }
                                }
                                cx.notify();
                            }))
                            .child(format!("X: {x_label} ↻")),
                    )
                    .child(
                        div()
                            .id("chart-y-col-btn")
                            .px(px(8.0))
                            .py(px(4.0))
                            .rounded(px(5.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .text_size(t.fs_xs())
                            .text_color(t.text_2)
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(ss) =
                                    this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                {
                                    if col_count > 0 {
                                        let next = y_col.map(|i| (i + 1) % col_count).unwrap_or(0);
                                        ss.chart_config.y_col = Some(next);
                                    }
                                }
                                cx.notify();
                            }))
                            .child(format!("Y: {y_label} ↻")),
                    ),
            )
            .child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(if points.is_empty() {
                        tr("当前 Y 列无数值数据", "No numeric values in selected Y column").to_string()
                    } else if truncated {
                        format!(
                            "n={plotted_count} (top {MAX_CHART_POINTS}/{total_filtered}) · SUM {} · AVG {} · MAX {}",
                            fmt_short_num(sum_val),
                            fmt_short_num(avg_val),
                            fmt_short_num(max_val)
                        )
                    } else {
                        format!(
                            "n={plotted_count} · SUM {} · AVG {} · MIN {} · MAX {}",
                            fmt_short_num(sum_val),
                            fmt_short_num(avg_val),
                            fmt_short_num(min_val),
                            fmt_short_num(max_val)
                        )
                    }),
            );

        if points.is_empty() {
            return div()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .child(toolbar)
                .child(
                    div()
                        .p(px(24.0))
                        .text_size(t.fs_md())
                        .text_color(t.text_3)
                        .child(tr(
                            "点击上方「Y」按钮切换为数值列即可生成图表",
                            "Click the Y axis button above to select a numeric column",
                        )),
                )
                .into_any_element();
        }

        let plot_body = if chart_type == SqlChartType::Bar {
            let bars: Vec<AnyElement> = points
                .iter()
                .enumerate()
                .map(|(bi, (lbl, val))| {
                    let ratio = ((*val - baseline_min) / range).clamp(0.02, 1.0);
                    let pct_h = (ratio * 100.0) as f32;
                    let tip = format!("{lbl}: {}", fmt_short_num(*val));
                    let tip_theme = *t;
                    div()
                        .id(("sql-chart-bar", bi))
                        .flex_1()
                        .min_w(px(6.0))
                        .h_full()
                        .flex()
                        .flex_col()
                        .justify_end()
                        .items_center()
                        .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                        .tooltip(move |window, cx| {
                            build_sidebar_tooltip(tip.clone(), tip_theme, window, cx)
                        })
                        .child(
                            div()
                                .w_full()
                                .max_w(px(40.0))
                                .h(gpui::relative(pct_h / 100.0))
                                .rounded_t(px(4.0))
                                .bg(t.accent)
                                .hover(|s| s.opacity(0.82)),
                        )
                        .into_any_element()
                })
                .collect();
            div()
                .flex_1()
                .min_h(px(140.0))
                .flex()
                .items_end()
                .gap(px(4.0))
                .pt(px(8.0))
                .border_b_1()
                .border_color(t.border)
                .children(bars)
                .into_any_element()
        } else {
            let values: Vec<f64> = points.iter().map(|(_, v)| *v).collect();
            let line_color = t.accent;
            let grid_color = t.border;
            div()
                .flex_1()
                .min_h(px(140.0))
                .relative()
                .child(
                    canvas(
                        move |_bounds, _window, _cx| {},
                        move |bounds, _, window, _cx| {
                            let w = f32::from(bounds.size.width).max(1.0);
                            let h = f32::from(bounds.size.height).max(1.0);
                            let pad_y = 10.0_f32;
                            let usable_h = (h - pad_y * 2.0).max(1.0);

                            // Draw subtle horizontal grid lines.
                            for step in 0..=4 {
                                let y = bounds.origin.y + px(pad_y + usable_h * (step as f32 / 4.0));
                                let mut pb = PathBuilder::stroke(px(1.0));
                                pb.move_to(point(bounds.origin.x, y));
                                pb.line_to(point(bounds.origin.x + px(w), y));
                                if let Ok(path) = pb.build() {
                                    window.paint_path(path, grid_color);
                                }
                            }

                            if values.len() == 1 {
                                let norm = ((values[0] - baseline_min) / range).clamp(0.0, 1.0) as f32;
                                let p = point(
                                    bounds.origin.x + px(w * 0.5),
                                    bounds.origin.y + px(pad_y + usable_h * (1.0 - norm)),
                                );
                                window.paint_quad(gpui::fill(
                                    gpui::Bounds::centered_at(p, gpui::size(px(8.0), px(8.0))),
                                    line_color,
                                ));
                                return;
                            }

                            let pts: Vec<Point<gpui::Pixels>> = values
                                .iter()
                                .enumerate()
                                .map(|(i, v)| {
                                    let x_ratio = i as f32 / (values.len() - 1) as f32;
                                    let norm = ((*v - baseline_min) / range).clamp(0.0, 1.0) as f32;
                                    point(
                                        bounds.origin.x + px(w * x_ratio),
                                        bounds.origin.y + px(pad_y + usable_h * (1.0 - norm)),
                                    )
                                })
                                .collect();

                            let mut pb = PathBuilder::stroke(px(2.2));
                            pb.move_to(pts[0]);
                            for p in &pts[1..] {
                                pb.line_to(*p);
                            }
                            if let Ok(path) = pb.build() {
                                window.paint_path(path, line_color);
                            }
                            for p in pts {
                                window.paint_quad(gpui::fill(
                                    gpui::Bounds::centered_at(p, gpui::size(px(5.0), px(5.0))),
                                    line_color,
                                ));
                            }
                        },
                    )
                    .size_full(),
                )
                .into_any_element()
        };

        let first_lbl = points.first().map(|(l, _)| l.clone()).unwrap_or_default();
        let mid_lbl = if points.len() > 2 {
            points[points.len() / 2].0.clone()
        } else {
            String::new()
        };
        let last_lbl = if points.len() > 1 {
            points.last().map(|(l, _)| l.clone()).unwrap_or_default()
        } else {
            String::new()
        };

        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(toolbar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(px(14.0))
                    .flex()
                    .gap(px(10.0))
                    .child(
                        // Y-axis range labels
                        div()
                            .w(px(58.0))
                            .pb(px(22.0))
                            .flex()
                            .flex_col()
                            .justify_between()
                            .items_end()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(fmt_short_num(max_val))
                            .child(fmt_short_num((max_val + baseline_min) * 0.5))
                            .child(fmt_short_num(baseline_min)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .flex()
                            .flex_col()
                            .child(plot_body)
                            .child(
                                div()
                                    .h(px(22.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(first_lbl)
                                    .child(mid_lbl)
                                    .child(last_lbl),
                            ),
                    ),
            )
            .into_any_element()
    }
}

fn fmt_short_num(v: f64) -> String {
    let abs = v.abs();
    if abs >= 1_000_000_000.0 {
        format!("{:.2}B", v / 1_000_000_000.0)
    } else if abs >= 1_000_000.0 {
        format!("{:.2}M", v / 1_000_000.0)
    } else if abs >= 10_000.0 {
        format!("{:.1}K", v / 1_000.0)
    } else if (v.fract()).abs() < 1e-9 {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    }
}
