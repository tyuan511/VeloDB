use super::*;

impl VeloDbApp {
    pub(super) fn render_sql_result_body(
        &self,
        ss: &SqlTabState,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_res = ss.active_result();
        let is_loading = ss.is_loading;
        let result_sets_count = ss.results.len();
        let active_res_idx = ss.active_result_idx.min(result_sets_count.saturating_sub(1));
        let active_pinned_idx = ss.active_pinned_idx;
        let has_pins = !ss.pinned_results.is_empty();
        match ss.result_tab {
            SqlResultTab::Chart => self.render_sql_chart_pane(ss, t, cx),
            SqlResultTab::Result => {
                if let Some(res) = active_res {
                    let multi_bar = (result_sets_count > 1 || has_pins).then(|| {
                        let live_row_count = ss.results.get(active_res_idx).map(|r| r.rows.len());
                        div()
                            .w_full()
                            .overflow_x_scrollbar()
                            .px(px(12.0))
                            .py(px(5.0))
                            .border_b_1()
                            .border_color(t.border)
                            .bg(t.surface_1)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .children(ss.results.iter().enumerate().map(|(idx, r)| {
                                let is_cur = active_pinned_idx.is_none() && idx == active_res_idx;
                                let num = idx + 1;
                                let ms = r.elapsed_ms;
                                let label = if r.columns.is_empty() {
                                    let aff = r.affected_rows;
                                    if aff > 0 {
                                        tf!("语句 {num} ({aff} 行 · {ms:.1}ms)", "Stmt {num} ({aff} rows · {ms:.1}ms)")
                                    } else {
                                        tf!("语句 {num} (OK · {ms:.1}ms)", "Stmt {num} (OK · {ms:.1}ms)")
                                    }
                                } else {
                                    let count = r.rows.len();
                                    tf!("结果 {num} ({count} 行 · {ms:.1}ms)", "Result {num} ({count} rows · {ms:.1}ms)")
                                };
                                div()
                                    .id(("sql-res-set", idx))
                                    .flex_shrink_0()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .bg(if is_cur { t.accent_soft } else { t.surface_2 })
                                    .border_1()
                                    .border_color(if is_cur { t.accent } else { t.border })
                                    .text_color(if is_cur { t.accent } else { t.text_2 })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.commit_inline_cell_edit(window, cx);
                                        if let Some(ss) =
                                            this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                        {
                                            ss.active_pinned_idx = None;
                                            ss.active_result_idx = idx;
                                            ss.editing_cell = None;
                                            let (sel_row, sel_col) = ss
                                                .active_result()
                                                .map(|cur| {
                                                    (
                                                        (!cur.rows.is_empty()).then_some(0),
                                                        (!cur.columns.is_empty()).then_some(0),
                                                    )
                                                })
                                                .unwrap_or((None, None));
                                            ss.selected_row = sel_row;
                                            ss.selected_col_idx = sel_col;
                                            ss.col_summary_cache = None;
                                            ss.refresh_col_summary();
                                            ss.sort_col_idx = None;
                                            ss.sort_asc = true;
                                        }
                                        this.sync_inspector_for_active_cell(window, cx);
                                        cx.notify();
                                    }))
                                    .child(label)
                            }))
                            .children(ss.pinned_results.iter().enumerate().map(|(p_idx, pinned)| {
                                let is_cur = active_pinned_idx == Some(p_idx);
                                let p_rows = pinned.result.rows.len();
                                let delta_suffix = live_row_count
                                    .filter(|_| is_cur)
                                    .map(|live| {
                                        let diff = live as isize - p_rows as isize;
                                        if diff == 0 {
                                            tr(" · 与最新行数相同", " · same count").to_string()
                                        } else if diff > 0 {
                                            tf!(" · 最新 +{diff}", " · live +{diff}")
                                        } else {
                                            tf!(" · 最新 {diff}", " · live {diff}")
                                        }
                                    })
                                    .unwrap_or_default();
                                let tip_text = if pinned.sql_preview.is_empty() {
                                    pinned.pinned_at.clone()
                                } else {
                                    format!("{}\n{}", pinned.pinned_at, pinned.sql_preview)
                                };
                                let tip_theme = *t;
                                div()
                                    .id(("sql-pin-set", p_idx))
                                    .flex_shrink_0()
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .bg(if is_cur { t.amber_soft } else { t.surface_2 })
                                    .border_1()
                                    .border_color(if is_cur { t.amber } else { t.border })
                                    .text_color(if is_cur { t.amber } else { t.text_2 })
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(tip_text.clone(), tip_theme, window, cx)
                                    })
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.commit_inline_cell_edit(window, cx);
                                        if let Some(ss) =
                                            this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                        {
                                            ss.active_pinned_idx = Some(p_idx);
                                            ss.editing_cell = None;
                                            ss.sort_col_idx = None;
                                            ss.sort_asc = true;
                                            ss.col_summary_cache = None;
                                            ss.refresh_col_summary();
                                        }
                                        this.sync_inspector_for_active_cell(window, cx);
                                        cx.notify();
                                    }))
                                    .child(format!(
                                        "{} ({p_rows} 行 · {}{delta_suffix})",
                                        pinned.label, pinned.pinned_at
                                    ))
                                    .child(
                                        div()
                                            .id(("sql-pin-close", p_idx))
                                            .px(px(3.0))
                                            .rounded(px(3.0))
                                            .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                if let Some(ss) = this
                                                    .active_tab_mut()
                                                    .and_then(|t| t.sql_state.as_mut())
                                                {
                                                    if p_idx < ss.pinned_results.len() {
                                                        ss.pinned_results.remove(p_idx);
                                                    }
                                                    ss.active_pinned_idx = match ss.active_pinned_idx {
                                                        Some(cur) if cur == p_idx => None,
                                                        Some(cur) if cur > p_idx => Some(cur - 1),
                                                        other => other,
                                                    };
                                                    ss.col_summary_cache = None;
                                                    ss.refresh_col_summary();
                                                }
                                                this.sync_inspector_for_active_cell(window, cx);
                                                cx.notify();
                                            }))
                                            .child("×"),
                                    )
                            }))
                    });
                    let content = if res.columns.is_empty() {
                        div()
                            .p(px(16.0))
                            .text_size(t.fs_md())
                            .text_color(t.green)
                            .child(res.message.clone())
                            .into_any_element()
                    } else {
                        let columns = Rc::new(GridColumns::new(
                            px(ROW_NUMBER_WIDTH),
                            (0..res.columns.len()).map(|ci| (ci, px(ss.column_width_for(ci, res)))),
                        ));
                        let row_order = {
                            let mut cache = ss.row_order_cache.borrow_mut();
                            let rows_ptr = res.rows.cache_ptr();
                            let rows_len = res.rows.len();
                            if !cache.valid
                                || cache.active_result_idx != active_res_idx
                                || cache.rows_ptr != rows_ptr
                                || cache.rows_len != rows_len
                                || cache.sort_col_idx != ss.sort_col_idx
                                || cache.sort_asc != ss.sort_asc
                                || cache.search_query != ss.result_search_query
                            {
                                cache.order = Rc::new(compute_sql_result_row_order(
                                    &res.rows,
                                    ss.sort_col_idx,
                                    ss.sort_asc,
                                    &ss.result_search_query,
                                ));
                                cache.active_result_idx = active_res_idx;
                                cache.rows_ptr = rows_ptr;
                                cache.rows_len = rows_len;
                                cache.sort_col_idx = ss.sort_col_idx;
                                cache.sort_asc = ss.sort_asc;
                                cache.search_query.clone_from(&ss.result_search_query);
                                cache.valid = true;
                            }
                            Rc::clone(&cache.order)
                        };
                        let total_width = columns.width;
                        let header_h = t.table_header_h();
                        let row_h = t.table_row_h(&self.data.settings.row_density);
                        let theme = *t;
                        let header = self.grid_header(
                            header_h,
                            t,
                            &columns,
                            &ss.horizontal_scroll,
                            cx,
                            Self::sql_header_cells,
                        );
                        let sql_range_bounds = crate::ui::data_grid::sql_selection_bounds(
                            ss,
                            &row_order,
                            res.columns.len(),
                        )
                        .filter(|&(r0, r1, c0, c1)| r1 > r0 || c1 > c0)
                        .map(|(r0, r1, c0, c1)| {
                            let row_set: std::collections::HashSet<usize> =
                                (r0..=r1).map(|vr| row_order[vr]).collect();
                            Rc::new((row_set, c0, c1))
                        });
                        let order_for_list = Rc::clone(&row_order);
                        let list = grid_rows(
                            gpui::SharedString::from(format!(
                                "sql-rows-{}-{}",
                                self.data.active_tab_id, active_res_idx
                            )),
                            row_order.len(),
                            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                                let Some(ss) =
                                    this.active_tab().and_then(|tab| tab.sql_state.as_ref())
                                else {
                                    return Vec::new();
                                };
                                let Some(res) = ss.active_result() else {
                                    return Vec::new();
                                };
                                let visible = columns.visible(&ss.horizontal_scroll, window);
                                range
                                    .filter_map(|vis_i| {
                                        order_for_list.get(vis_i).copied().map(|ri| (vis_i, ri))
                                    })
                                    .filter_map(|(vis_i, ri)| {
                                        res.rows.get(ri).map(|row| (vis_i, ri, row))
                                    })
                                    .map(|(vis_i, ri, row)| {
                                        this.render_sql_row(
                                            ss,
                                            res,
                                            vis_i,
                                            ri,
                                            row,
                                            visible,
                                            sql_range_bounds.as_deref(),
                                            &theme,
                                            cx,
                                        )
                                    })
                                    .collect()
                            }),
                        )
                        .flex_1()
                        .min_h_0()
                        .track_scroll(&ss.vertical_scroll);

                        grid_viewport(
                            &self.data.active_tab_id,
                            total_width,
                            row_h + px(1.0),
                            header,
                            list,
                            &ss.vertical_scroll,
                            &ss.horizontal_scroll,
                        )
                    };
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .children(multi_bar)
                        .child(content)
                        .into_any_element()
                } else {
                    div()
                        .p(px(20.0))
                        .text_size(t.fs_md())
                        .text_color(t.text_3)
                        .child(tr("点击「运行 (⌘⏎)」执行查询", "Click Run (⌘⏎) to execute query"))
                        .into_any_element()
                }
            }
            SqlResultTab::Explain => {
                if let Some(exp) = &ss.explain {
                    let raw_json_copy = exp.raw_json.clone();
                    let total_ms = exp.total_time_ms.max(0.001);
                    div()
                        .flex_1()
                        .overflow_y_scrollbar()
                        .p(px(12.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .px(px(10.0))
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .text_size(t.fs_sm())
                                .text_color(t.text_2)
                                .child(if self.active_driver().is_postgres() {
                                    let total = exp.total_time_ms;
                                    let plan = exp.planning_time_ms;
                                    let hits = exp.shared_hit_blocks;
                                    tf!(
                                        "总耗时：{total:.2} ms · 规划：{plan:.2} ms · 缓存命中：{hits}",
                                        "Total: {total:.2} ms · Plan: {plan:.2} ms · Shared Hits: {hits}"
                                    )
                                } else {
                                    let drv = self.active_driver().display_name();
                                    let steps = exp.nodes.len();
                                    tf!(
                                        "{drv} 查询计划 · {steps} 个步骤",
                                        "{drv} Query Plan · {steps} steps"
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .when(exp.warnings > 0, |d| {
                                            let warns = exp.warnings;
                                            d.child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.amber_soft)
                                                    .text_color(t.amber)
                                                    .text_size(t.fs_xs())
                                                    .child(tf!(
                                                        "{warns} 处全表扫描",
                                                        "{warns} full scans"
                                                    )),
                                            )
                                        })
                                        .when(!raw_json_copy.is_empty(), |d| {
                                            d.child(
                                                div()
                                                    .id("explain-copy-raw")
                                                    .px(px(7.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.write_to_clipboard(
                                                            gpui::ClipboardItem::new_string(
                                                                raw_json_copy.clone(),
                                                            ),
                                                        );
                                                        this.show_toast(
                                                            tr(
                                                                "已复制原始 EXPLAIN JSON",
                                                                "Raw EXPLAIN JSON copied",
                                                            ),
                                                            cx,
                                                        );
                                                    }))
                                                    .child(tr("复制 JSON", "Copy JSON")),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .rounded(px(9.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .child(
                                    div()
                                        .flex()
                                        .px(px(10.0))
                                        .py(px(6.0))
                                        .bg(t.surface_1)
                                        .border_b_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_3)
                                        .child(div().flex_1().child(tr("执行算子与细节", "Operator & Details")))
                                        .child(div().w(px(96.0)).flex().justify_end().child(tr("实际行数", "Actual Rows")))
                                        .child(div().w(px(150.0)).flex().justify_end().child(tr("耗时 / 占比", "Time / Share"))),
                                )
                                .children(exp.nodes.iter().map(|n| {
                                    let op_lower = n.operation.to_ascii_lowercase();
                                    let badge = if n.is_warn
                                        || op_lower.contains("seq scan")
                                        || op_lower.contains("full")
                                        || op_lower == "all"
                                    {
                                        Some((tr("全表扫描", "Full Scan"), t.amber_soft, t.amber))
                                    } else if op_lower.contains("index")
                                        || op_lower.contains("ref")
                                        || op_lower.contains("const")
                                        || op_lower.contains("primary")
                                    {
                                        Some((tr("索引命中", "Index"), t.green_soft, t.green))
                                    } else if op_lower.contains("sort")
                                        || op_lower.contains("hash")
                                        || op_lower.contains("aggregate")
                                    {
                                        Some((tr("计算", "Compute"), t.purple_soft, t.purple))
                                    } else {
                                        None
                                    };
                                    let node_ms = n
                                        .time_ms
                                        .trim()
                                        .trim_end_matches("ms")
                                        .trim()
                                        .parse::<f64>()
                                        .unwrap_or(0.0);
                                    let pct = if exp.total_time_ms > 0.0 && node_ms > 0.0 {
                                        ((node_ms / total_ms) * 100.0).clamp(0.0, 100.0)
                                    } else {
                                        0.0
                                    };
                                    let bar_color = if pct >= 50.0 {
                                        t.red
                                    } else if pct >= 20.0 {
                                        t.amber
                                    } else {
                                        t.green
                                    };
                                    div()
                                        .flex()
                                        .items_center()
                                        .px(px(10.0))
                                        .py(px(7.0))
                                        .border_b_1()
                                        .border_color(t.border)
                                        .bg(if n.is_warn {
                                            t.amber_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .text_size(t.fs_md())
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .pl(px((n.depth * 16) as f32))
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .when_some(badge, |d, (lbl, bg, fg)| {
                                                    d.child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(bg)
                                                            .text_color(fg)
                                                            .text_size(px(9.5))
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .child(lbl),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(if n.is_warn {
                                                            t.amber
                                                        } else {
                                                            t.text_1
                                                        })
                                                        .child(format!(
                                                            "{}{}",
                                                            if n.depth > 0 { "└ " } else { "" },
                                                            n.operation
                                                        )),
                                                )
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(t.fs_sm())
                                                        .text_color(t.text_3)
                                                        .child(n.detail.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .w(px(96.0))
                                                .flex()
                                                .justify_end()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_2)
                                                .child(n.actual_rows.clone()),
                                        )
                                        .child(
                                            div()
                                                .w(px(150.0))
                                                .flex()
                                                .flex_col()
                                                .items_end()
                                                .gap(px(3.0))
                                                .child(
                                                    div()
                                                        .text_size(t.fs_sm())
                                                        .text_color(t.text_1)
                                                        .child(if pct > 0.0 {
                                                            format!("{} ({pct:.0}%)", n.time_ms)
                                                        } else {
                                                            n.time_ms.clone()
                                                        }),
                                                )
                                                .when(pct > 0.0, |d| {
                                                    d.child(
                                                        div()
                                                            .w(px(90.0))
                                                            .h(px(3.0))
                                                            .rounded(px(2.0))
                                                            .bg(t.surface_2)
                                                            .overflow_hidden()
                                                            .child(
                                                                div()
                                                                    .w(px((pct as f32 * 0.9).max(3.0)))
                                                                    .h_full()
                                                                    .bg(bar_color),
                                                            ),
                                                    )
                                                }),
                                        )
                                })),
                        )
                        .into_any_element()
                } else {
                    div()
                        .p(px(20.0))
                        .text_size(t.fs_md())
                        .text_color(t.text_3)
                        .child(if is_loading {
                            tr("正在生成执行计划…", "Generating query plan…")
                        } else {
                            tr(
                                "点击上方 EXPLAIN 查看当前 SQL 的执行计划",
                                "Click EXPLAIN above to inspect the query plan",
                            )
                        })
                        .into_any_element()
                }
            }
            SqlResultTab::Messages => {
                let all_logs = ss.messages.join("\n");
                let has_logs = !ss.messages.is_empty();
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(6.0))
                            .border_b_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child({
                                        let msg_count = ss.messages.len();
                                        tf!("共 {msg_count} 条消息", "{msg_count} messages")
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .when(has_logs, |d| {
                                        d.child(
                                            div()
                                                .id("sql-msg-copy-btn")
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_2)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.write_to_clipboard(
                                                        gpui::ClipboardItem::new_string(
                                                            all_logs.clone(),
                                                        ),
                                                    );
                                                    this.show_toast(
                                                        tr("已复制消息日志", "Messages copied"),
                                                        cx,
                                                    );
                                                }))
                                                .child(tr("复制日志", "Copy Logs")),
                                        )
                                        .child(
                                            div()
                                                .id("sql-msg-clear-btn")
                                                .px(px(8.0))
                                                .py(px(3.0))
                                                .rounded(px(5.0))
                                                .bg(t.panel_bg)
                                                .border_1()
                                                .border_color(t.border)
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_2)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.red_soft).text_color(t.red))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    if let Some(ss) = this
                                                        .active_tab_mut()
                                                        .and_then(|t| t.sql_state.as_mut())
                                                    {
                                                        ss.messages.clear();
                                                    }
                                                    cx.notify();
                                                }))
                                                .child(tr("清空", "Clear")),
                                        )
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .overflow_y_scrollbar()
                            .p(px(12.0))
                            .child(
                                div()
                                    .p(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.0))
                                    .when(ss.messages.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child(tr("暂无执行日志", "No messages yet")),
                                        )
                                    })
                                    .children(ss.messages.iter().map(|line| {
                                        let lower = line.to_ascii_lowercase();
                                        let is_err = lower.contains("error")
                                            || lower.contains("failed")
                                            || lower.contains("timeout")
                                            || line.contains("错误")
                                            || line.contains("失败")
                                            || line.contains("超时");
                                        let is_ok = line.contains("✓")
                                            || lower.contains("success")
                                            || lower.contains("completed")
                                            || lower.contains("row")
                                            || line.contains("成功")
                                            || line.contains("完成")
                                            || line.contains("行");
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(if is_err {
                                                t.red
                                            } else if is_ok {
                                                t.green
                                            } else {
                                                t.text_2
                                            })
                                            .child(line.clone())
                                    })),
                            ),
                    )
                    .into_any_element()
            }
        }
    }
}
