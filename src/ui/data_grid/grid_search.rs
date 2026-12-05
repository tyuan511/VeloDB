use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn open_grid_search(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let cur_q = if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.grid_search_open = true;
            ts.grid_search_query.clone()
        } else {
            return;
        };
        self.grid_search_input
            .update(cx, |s, cx| s.set_value(cur_q, window, cx));
        self.grid_search_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(in crate::ui) fn close_grid_search(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.grid_search_open = false;
            ts.grid_search_query.clear();
            ts.grid_search_filter_rows = false;
            ts.grid_search_match_idx = 0;
        }
        self.grid_search_input
            .update(cx, |s, cx| s.set_value("", window, cx));
        self.focus_handle.focus(window, cx);
        cx.notify();
    }

    pub(in crate::ui) fn jump_grid_search_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) else {
            return;
        };
        let visible_cols: Vec<usize> = ts
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
            .map(|(i, _)| i)
            .collect();
        let matches = collect_grid_search_matches(&ts.rows, &visible_cols, &ts.grid_search_query);
        if matches.is_empty() {
            return;
        }
        let len = matches.len();
        let next_idx = if forward {
            (ts.grid_search_match_idx + 1) % len
        } else {
            (ts.grid_search_match_idx + len - 1) % len
        };
        ts.grid_search_match_idx = next_idx;
        let (target_row, target_col) = matches[next_idx];
        ts.selected_row = target_row;
        ts.selected_col_idx = target_col;
        let vis_row = if ts.grid_search_filter_rows {
            let displayed = compute_displayed_table_rows(ts);
            displayed
                .iter()
                .position(|&r| r == target_row)
                .unwrap_or(0)
        } else {
            target_row
        };
        let col_pos = visible_cols.iter().position(|&c| c == target_col).unwrap_or(0);
        let left = visible_cols[..col_pos]
            .iter()
            .fold(ROW_NUMBER_WIDTH, |x, &i| x + column_width(ts, &ts.columns[i]));
        reveal_grid_cell(
            &ts.vertical_scroll,
            &ts.horizontal_scroll,
            vis_row,
            left,
            column_width(ts, &ts.columns[target_col]),
        );
        cx.notify();
    }

    pub(in crate::ui) fn commit_page_jump(
        &mut self,
        raw: &str,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let parsed = raw.trim().parse::<usize>().ok().filter(|&n| n >= 1);
        let mut toast_msg: Option<String> = None;
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.page_jump_open = false;
            match parsed {
                None => {
                    if !raw.trim().is_empty() {
                        toast_msg =
                            Some(tr("请输入有效页码（≥ 1）", "Enter a valid page number (≥ 1)").to_string());
                    }
                }
                Some(page_num) => {
                    let target_page = page_num - 1;
                    let valid_offset = target_page
                        .checked_mul(ts.limit)
                        .is_some_and(|off| off <= i64::MAX as usize);
                    if !valid_offset {
                        toast_msg = Some(
                            tr("页码超出有效范围", "Page number out of range").to_string(),
                        );
                    } else if !ts.has_next_page && target_page > ts.page {
                        let cur_page = ts.page + 1;
                        toast_msg = Some(tf!(
                            "当前已是末页（第 {cur_page} 页）",
                            "Already on the last page (Page {cur_page})"
                        ));
                    } else if target_page != ts.page {
                        ts.page = target_page;
                        ts.vertical_scroll
                            .scroll_to_item(0, gpui::ScrollStrategy::Top);
                        self.focus_handle.focus(window, cx);
                        self.query_active_table(cx);
                        return;
                    }
                }
            }
        }
        self.focus_handle.focus(window, cx);
        if let Some(msg) = toast_msg {
            self.show_toast(msg, cx);
        } else {
            cx.notify();
        }
    }

    pub(in crate::ui) fn render_grid_search_bar(
        &self,
        ts: &TableTabState,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let visible_cols: Vec<usize> = ts
            .columns
            .iter()
            .enumerate()
            .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
            .map(|(i, _)| i)
            .collect();
        let needle = ts.grid_search_query.trim();
        let (matches, _) = cached_grid_search_and_rows(ts, &visible_cols);
        let match_count = matches.len();
        let matched_row_count = {
            let mut rows_set: Vec<usize> = matches.iter().map(|(r, _)| *r).collect();
            rows_set.dedup();
            rows_set.len()
        };
        let status_label = if needle.is_empty() {
            tr("输入关键词高亮当前页", "Type to highlight matches on this page").to_string()
        } else if match_count == 0 {
            tr("无匹配单元格", "No matching cells").to_string()
        } else {
            let cur = (ts.grid_search_match_idx % match_count) + 1;
            tf!(
                "{cur}/{match_count} · {matched_row_count} 行",
                "{cur}/{match_count} · {matched_row_count} rows"
            )
        };
        let filter_on = ts.grid_search_filter_rows;

        div()
            .px(px(12.0))
            .py(px(6.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .w(px(260.0))
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(6.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(t.accent)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(hgi("search", 12.0, t.accent))
                    .child(
                        div().flex_1().min_w_0().h_full().flex().items_center().child(
                            Input::new(&self.grid_search_input)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h_full()
                                .text_size(t.fs_sm()),
                        ),
                    ),
            )
            .child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(if !needle.is_empty() && match_count == 0 {
                        t.red
                    } else {
                        t.text_2
                    })
                    .child(status_label),
            )
            .child(
                div()
                    .id("grid-search-prev")
                    .h(px(24.0))
                    .px(px(7.0))
                    .rounded(px(5.0))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_sm())
                    .text_color(t.text_1)
                    .flex()
                    .items_center()
                    .opacity(if match_count > 0 { 1.0 } else { 0.45 })
                    .when(match_count > 0, |d| {
                        d.cursor_pointer().hover(|s| s.bg(t.surface_3))
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.jump_grid_search_match(false, cx)))
                    .child("‹"),
            )
            .child(
                div()
                    .id("grid-search-next")
                    .h(px(24.0))
                    .px(px(7.0))
                    .rounded(px(5.0))
                    .bg(t.surface_2)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_sm())
                    .text_color(t.text_1)
                    .flex()
                    .items_center()
                    .opacity(if match_count > 0 { 1.0 } else { 0.45 })
                    .when(match_count > 0, |d| {
                        d.cursor_pointer().hover(|s| s.bg(t.surface_3))
                    })
                    .on_click(cx.listener(|this, _, _, cx| this.jump_grid_search_match(true, cx)))
                    .child("›"),
            )
            .child(
                div()
                    .id("grid-search-filter-toggle")
                    .h(px(24.0))
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .bg(if filter_on { t.accent_soft } else { t.surface_2 })
                    .border_1()
                    .border_color(if filter_on { t.accent } else { t.border })
                    .text_size(t.fs_xs())
                    .text_color(if filter_on { t.accent } else { t.text_2 })
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.border_strong))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                        {
                            ts.grid_search_filter_rows = !ts.grid_search_filter_rows;
                            ts.vertical_scroll
                                .scroll_to_item(0, gpui::ScrollStrategy::Top);
                        }
                        cx.notify();
                    }))
                    .child(tr("仅看匹配行", "Matched rows only")),
            )
            .child(div().flex_1())
            .child(
                div()
                    .id("grid-search-close")
                    .w(px(22.0))
                    .h(px(22.0))
                    .rounded(px(5.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(t.surface_2))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.close_grid_search(window, cx);
                    }))
                    .child(hgi("cancel", 11.0, t.text_2)),
            )
            .into_any_element()
    }

    pub(in crate::ui) fn add_filter_condition_for_column(
        &mut self,
        col_name: String,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let val_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入匹配值…", "Enter value…"))
        });
        cx.subscribe_in(&val_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.apply_filter_builder(window, cx);
            }
        })
        .detach();
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.filter_builder_open = true;
            ts.filter_dropdown = None;
            ts.filter_conditions.push(FilterCondition {
                column: col_name,
                op: FilterOp::Eq,
                value_input: val_input.clone(),
                enabled: true,
            });
        }
        val_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(in crate::ui) fn toggle_filter_builder(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let (empty_cols, should_add_first) = {
            let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) else {
                return;
            };
            if !ts.filter_builder_open && ts.columns.is_empty() {
                (true, false)
            } else {
                ts.filter_builder_open = !ts.filter_builder_open;
                ts.filter_dropdown = None;
                (false, ts.filter_builder_open && ts.filter_conditions.is_empty())
            }
        };
        if empty_cols {
            self.show_toast(
                tr(
                    "表结构尚未加载完成，请稍后再试",
                    "Table schema is still loading, please try again",
                ),
                cx,
            );
            return;
        }
        if should_add_first {
            self.add_filter_condition(window, cx);
        } else {
            cx.notify();
        }
    }

    pub(in crate::ui) fn add_filter_condition(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let default_col = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .and_then(|ts| ts.columns.first().map(|c| c.name.clone()))
            .unwrap_or_default();
        let value_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("输入匹配值…", "Enter value…"))
        });
        cx.subscribe_in(&value_input, window, |this, _, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::PressEnter { .. }) {
                this.apply_filter_builder(window, cx);
            }
        })
        .detach();
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.filter_conditions.push(FilterCondition {
                column: default_col,
                op: FilterOp::Eq,
                value_input: value_input.clone(),
                enabled: true,
            });
        }
        value_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(in crate::ui) fn apply_filter_builder(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let driver = self.active_driver();
        let sql_where = {
            let Some(ts) = self.active_tab().and_then(|t| t.table_state.as_ref()) else {
                return;
            };
            let specs: Vec<(String, FilterOp, String)> = ts
                .filter_conditions
                .iter()
                .filter(|c| c.enabled && !c.column.is_empty())
                .map(|c| (c.column.clone(), c.op, c.value_input.read(cx).value().to_string()))
                .collect();
            build_filter_builder_where(driver, &ts.columns, &specs, ts.filter_match_all)
        };
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.filter_dropdown = None;
        }
        self.where_input
            .update(cx, |s, cx| s.set_value(sql_where.clone(), window, cx));
        self.apply_table_filter(sql_where, cx);
    }

}
