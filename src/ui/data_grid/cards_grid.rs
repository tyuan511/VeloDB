use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn render_mongo_doc_cards(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div().into_any_element();
        };
        if ts.rows.is_empty() {
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_size(t.fs_md())
                .text_color(t.text_3)
                .child(if ts.is_loading() {
                    tr("正在加载文档…", "Loading documents…")
                } else {
                    tr("当前集合没有匹配的文档", "No matching documents in collection")
                })
                .into_any_element();
        }
        let is_ro = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
        let coll_name = ts.table.clone();
        let id_col_idx = ts.columns.iter().position(|c| c.name == "_id");
        let cards = ts.rows.iter().enumerate().map(|(ri, row)| {
            let is_sel = ts.selected_row == ri;
            let doc_id = id_col_idx
                .and_then(|i| row.cell(i))
                .unwrap_or("—")
                .to_string();
            let mut kv_rows: Vec<(String, String, String, bool)> =
                Vec::with_capacity(ts.columns.len());
            for (ci, col) in ts.columns.iter().enumerate() {
                if let Some(val) = row.cell(ci) {
                    kv_rows.push((col.name.clone(), col.data_type.clone(), val.to_string(), false));
                } else {
                    kv_rows.push((
                        col.name.clone(),
                        col.data_type.clone(),
                        self.data.settings.null_label.clone(),
                        true,
                    ));
                }
            }
            let edit_coll = coll_name.clone();
            let edit_id = doc_id.clone();
            let del_coll = coll_name.clone();
            let del_id = doc_id.clone();
            let can_edit_doc = !is_ro && doc_id != "—";
            let field_count = kv_rows.iter().filter(|(_, _, _, is_null)| !is_null).count();

            div()
                .id(("mongo-doc-card", ri))
                .rounded(px(9.0))
                .bg(t.panel_bg)
                .border_1()
                .border_color(if is_sel { t.accent } else { t.border })
                .overflow_hidden()
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.selected_row = ri;
                        ts.selected_col_idx = 0;
                    }
                    this.sync_inspector_for_active_cell(window, cx);
                    cx.notify();
                }))
                .child(
                    div()
                        .px(px(12.0))
                        .py(px(7.0))
                        .bg(t.surface_1)
                        .border_b_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(format!("#{}", ri + 1)),
                                )
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(t.green_soft)
                                        .text_color(t.green)
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(format!("_id: {doc_id}")),
                                )
                                .child(
                                    div()
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child(tf!("{field_count} 字段", "{field_count} fields")),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when(can_edit_doc, |d| {
                                    d.child(
                                        div()
                                            .id(("mongo-edit-doc", ri))
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(t.accent_soft)
                                            .text_size(t.fs_xs())
                                            .text_color(t.accent)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                cx.stop_propagation();
                                                let edit_json = this
                                                    .active_tab()
                                                    .and_then(|tab| tab.table_state.as_ref())
                                                    .map(|ts| build_mongo_doc_json(ts, ri, false))
                                                    .unwrap_or_else(|| "{}".into());
                                                this.open_mongo_edit_doc_modal(
                                                    edit_coll.clone(),
                                                    edit_id.clone(),
                                                    edit_json,
                                                    window,
                                                    cx,
                                                );
                                            }))
                                            .child(tr("编辑", "Edit")),
                                    )
                                    .child(
                                        div()
                                            .id(("mongo-del-doc", ri))
                                            .px(px(8.0))
                                            .py(px(2.0))
                                            .rounded(px(4.0))
                                            .bg(t.red_soft)
                                            .text_size(t.fs_xs())
                                            .text_color(t.red)
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                cx.stop_propagation();
                                                this.delete_mongo_doc(
                                                    del_coll.clone(),
                                                    del_id.clone(),
                                                    cx,
                                                );
                                            }))
                                            .child(tr("删除", "Delete")),
                                    )
                                })
                                .child(
                                    div()
                                        .id(("mongo-copy-doc", ri))
                                        .px(px(8.0))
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
                                            cx.stop_propagation();
                                            let copy_json = this
                                                .active_tab()
                                                .and_then(|tab| tab.table_state.as_ref())
                                                .map(|ts| build_mongo_doc_json(ts, ri, true))
                                                .unwrap_or_default();
                                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                                copy_json,
                                            ));
                                            this.show_toast(
                                                tr("已复制完整文档 JSON", "Document JSON copied"),
                                                cx,
                                            );
                                        }))
                                        .child(tr("复制 JSON", "Copy JSON")),
                                ),
                        ),
                )
                .child(
                    div()
                        .px(px(12.0))
                        .py(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .children(kv_rows.into_iter().filter(|(k, _, _, is_null)| k != "_id" && !*is_null).map(
                            |(k, ty, v, _)| {
                                let val_color = if is_bool_type(&ty) {
                                    t.green
                                } else if is_numeric_type(&ty) {
                                    t.amber
                                } else if is_json_type(&ty) {
                                    t.purple
                                } else if ty == "Date" {
                                    t.cyan
                                } else {
                                    t.text_1
                                };
                                div()
                                    .flex()
                                    .items_start()
                                    .gap(px(10.0))
                                    .text_size(t.fs_sm())
                                    .child(
                                        div()
                                            .w(px(140.0))
                                            .flex_shrink_0()
                                            .truncate()
                                            .text_color(t.accent)
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .child(k),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_color(val_color)
                                            .child(compact_cell_preview(&v, 220)),
                                    )
                            },
                        )),
                )
        });

        div()
            .flex_1()
            .min_h_0()
            .overflow_y_scrollbar()
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .children(cards)
            .into_any_element()
    }

    pub(in crate::ui) fn render_data_grid(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div().into_any_element();
        };

        let (frozen_col_indices, scroll_col_indices) = ordered_table_visible_cols(ts);
        let mut visible_col_indices = Vec::with_capacity(frozen_col_indices.len() + scroll_col_indices.len());
        visible_col_indices.extend_from_slice(&frozen_col_indices);
        visible_col_indices.extend_from_slice(&scroll_col_indices);
        let search_needle = if ts.grid_search_open {
            GridSearchNeedle::new(&ts.grid_search_query)
        } else {
            None
        };
        let (search_matches, displayed_rows) = cached_grid_search_and_rows(ts, &visible_col_indices);
        let active_search_cell = if !search_matches.is_empty() {
            Some(search_matches[ts.grid_search_match_idx % search_matches.len()])
        } else {
            None
        };

        let (selected_rows_range, selected_cols_range) =
            if let Some((r0, r1, c0, c1)) =
                table_selection_bounds(ts, &displayed_rows, &visible_col_indices)
            {
                if r1 > r0 || c1 > c0 {
                    let rows_set: HashSet<usize> =
                        (r0..=r1).map(|vr| displayed_rows[vr]).collect();
                    let cols_set: HashSet<usize> =
                        (c0..=c1).map(|vc| visible_col_indices[vc]).collect();
                    (Some(rows_set), Some(cols_set))
                } else {
                    (None, None)
                }
            } else {
                (None, None)
            };

        let mut layout = TableRowLayout {
            height: t.table_row_h(&self.data.settings.row_density),
            font_size: t.fs_md(),
            updated_columns: HashMap::new(),
            inserted_columns: HashMap::new(),
            search_needle,
            active_search_cell,
            selected_rows_range,
            selected_cols_range,
        };
        for change in &self.data.staged_changes {
            if change.tab_id == self.data.active_tab_id
                && change.schema == ts.schema
                && change.table == ts.table
            {
                match &change.kind {
                    StagedChangeKind::Update { col, .. } => {
                        layout
                            .updated_columns
                            .entry(change.row_idx)
                            .or_default()
                            .insert(col.clone());
                    }
                    StagedChangeKind::Insert { values } => {
                        let set = layout.inserted_columns.entry(change.row_idx).or_default();
                        for col_name in values.keys() {
                            set.insert(col_name.clone());
                        }
                    }
                    StagedChangeKind::Delete => {}
                }
            }
        }
        let columns = Rc::new(GridColumns::new_with_frozen(
            px(ROW_NUMBER_WIDTH),
            frozen_col_indices
                .iter()
                .map(|&i| (i, px(column_width(ts, &ts.columns[i])))),
            scroll_col_indices
                .iter()
                .map(|&i| (i, px(column_width(ts, &ts.columns[i])))),
        ));
        let total_width = columns.width;
        let theme = *t;
        let header_h = t.table_header_h();
        let header = self.grid_header(
            header_h,
            t,
            &columns,
            &ts.horizontal_scroll,
            cx,
            Self::table_header_cells,
        );
        let row_map = Rc::clone(&displayed_rows);
        let list = grid_rows(
            gpui::SharedString::from(format!("table-rows-{}", self.data.active_tab_id)),
            displayed_rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                let Some(ts) = this.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
                    return Vec::new();
                };
                let visible = columns.visible(&ts.horizontal_scroll, window);
                range
                    .filter_map(|vis_i| row_map.get(vis_i).copied())
                    .filter(|&ri| ri < ts.rows.len())
                    .map(|ri| this.render_table_row(ts, ri, &layout, visible, &theme, cx))
                    .collect()
            }),
        )
        .size_full()
        .track_scroll(&ts.vertical_scroll);

        let col_stats = cached_table_col_summary(ts);

        let loaded_row_count = ts
            .rows
            .len()
            .saturating_sub(ts.added_rows.len() + ts.cancelled_added_rows.len());
        let added_row_count = ts.added_rows.len();
        let row_summary = if ts.is_loading() {
            let page_num = ts.page + 1;
            tf!("正在加载第 {page_num} 页…", "Loading page {page_num}…")
        } else if ts.load_error().is_some() {
            if ts.rows.is_empty() {
                tr("查询失败", "Query failed")
            } else {
                tr("查询失败 · 保留上次结果", "Query failed · showing previous")
            }
            .to_string()
        } else if ts.checked_rows.is_empty() {
            let base = format_loaded_row_summary(
                loaded_row_count,
                ts.page,
                ts.limit,
                ts.has_next_page,
                !ts.applied_where_clause.trim().is_empty(),
                ts.total_estimate,
                ts.elapsed_ms,
            );
            let with_added = if added_row_count > 0 {
                tf!("{base} · +{added_row_count} 新增", "{base} · +{added_row_count} new")
            } else {
                base
            };
            if ts.grid_search_filter_rows && !ts.grid_search_query.trim().is_empty() {
                let matched = displayed_rows.len();
                let total = loaded_row_count + added_row_count;
                tf!(
                    "匹配 {matched}/{total} 行 · {with_added}",
                    "Matched {matched}/{total} rows · {with_added}"
                )
            } else {
                with_added
            }
        } else {
            let selected = ts.checked_rows.len();
            let total = loaded_row_count + added_row_count;
            tf!(
                "已选 {selected} 行 / 共 {total} 行",
                "{selected} / {total} rows selected"
            )
        };
        let ready = !ts.is_loading() && ts.load_error().is_none();
        let has_prev = ready && ts.page > 0;
        let has_next = ready && ts.has_next_page;
        let number = ts.page + 1;
        let page_label = if !ready {
            String::new()
        } else if !has_next {
            tf!("第 {number} 页 · 末页", "Page {number} · Last")
        } else if ts.applied_where_clause.trim().is_empty() && ts.total_estimate > 0 {
            let estimate = (ts.total_estimate as usize).div_ceil(ts.limit).max(number + 1);
            tf!("第 {number} 页 / 约 {estimate} 页", "Page {number} / ~{estimate}")
        } else {
            tf!("第 {number} 页", "Page {number}")
        };
        let body = div()
            .flex_1()
            .min_h_0()
            .relative()
            .child(list)
            .when(displayed_rows.is_empty(), |d| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .w_full()
                        .p(px(28.0))
                        .text_center()
                        .text_size(t.fs_md())
                        .text_color(t.text_3)
                        .child(if ts.is_loading() {
                            tr("正在加载数据...", "Loading data...")
                        } else if ts.load_error().is_some() {
                            tr("未能加载数据", "Failed to load data")
                        } else if !ts.rows.is_empty() && ts.grid_search_filter_rows {
                            tr(
                                "当前页没有匹配查找词的行",
                                "No matching rows on this page",
                            )
                        } else if !ts.applied_where_clause.trim().is_empty() {
                            tr("没有符合筛选条件的行", "No rows match the filter")
                        } else {
                            tr("暂无数据行", "No rows")
                        }),
                )
            });

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(grid_viewport(
                &self.data.active_tab_id,
                total_width,
                header_h + px(1.0),
                header,
                body,
                &ts.vertical_scroll,
                &ts.horizontal_scroll,
            ))
            // Pagination & column stats footer
            .child(
                div()
                    .h(px(34.0))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(t.border)
                    .bg(t.surface_1)
                    .px(px(12.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .text_size(t.fs_sm())
                    .text_color(t.text_2)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .min_w_0()
                            .flex_1()
                            .child(div().flex_shrink_0().child(row_summary))
                            .when_some(col_stats, |d, stats| {
                                d.child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .px(px(7.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(t.surface_2)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_2)
                                        .child(stats),
                                )
                            })
                            .when(ts.editing_cell.is_some(), |d| {
                                d.child(
                                    div()
                                        .flex_shrink_0()
                                        .px(px(7.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(t.accent_soft)
                                        .text_size(t.fs_xs())
                                        .text_color(t.accent)
                                        .child(tr(
                                            "Enter 暂存 · Tab 下一列 · Esc 取消",
                                            "Enter stage · Tab next · Esc cancel",
                                        )),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .id("cycle-limit-btn")
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(ts) = this
                                            .active_tab_mut()
                                            .and_then(|t| t.table_state.as_mut())
                                        {
                                            ts.limit = next_limit_step(ts.limit);
                                            ts.page = 0;
                                            ts.page_jump_open = false;
                                            ts.vertical_scroll
                                                .scroll_to_item(0, gpui::ScrollStrategy::Top);
                                        }
                                        this.query_active_table(cx);
                                    }))
                                    .child(format!("LIMIT {}", ts.limit)),
                            )
                            .child(
                                div()
                                    .id("first-page-btn")
                                    .h(px(22.0))
                                    .px(px(5.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .opacity(if has_prev { 1.0 } else { 0.4 })
                                    .when(has_prev, |d| {
                                        d.cursor_pointer().hover(|s| s.bg(t.surface_3))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(ts) = this
                                            .active_tab_mut()
                                            .and_then(|t| t.table_state.as_mut())
                                        {
                                            if ts.page > 0 && !ts.is_loading() {
                                                ts.page = 0;
                                                ts.page_jump_open = false;
                                                ts.vertical_scroll
                                                    .scroll_to_item(0, gpui::ScrollStrategy::Top);
                                                this.query_active_table(cx);
                                            }
                                        }
                                    }))
                                    .child("«"),
                            )
                            .child(
                                div()
                                    .id("prev-page-btn")
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .opacity(if has_prev { 1.0 } else { 0.4 })
                                    .when(has_prev, |d| {
                                        d.cursor_pointer().hover(|s| s.bg(t.surface_3))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| this.change_table_page(false, cx)))
                                    .child("‹"),
                            )
                            .child(if ts.page_jump_open {
                                div()
                                    .w(px(62.0))
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.accent)
                                    .flex()
                                    .items_center()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .child(
                                        Input::new(&self.page_jump_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h_full()
                                            .text_size(t.fs_xs()),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .id("page-jump-trigger")
                                    .px(px(5.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .when(ready, |d| {
                                        d.cursor_pointer().hover(|s| s.bg(t.surface_2))
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let cur_page = this
                                            .active_tab_mut()
                                            .and_then(|t| t.table_state.as_mut())
                                            .filter(|ts| !ts.is_loading())
                                            .map(|ts| {
                                                ts.page_jump_open = true;
                                                (ts.page + 1).to_string()
                                            });
                                        if let Some(p) = cur_page {
                                            this.page_jump_input
                                                .update(cx, |s, cx| s.set_value(p, window, cx));
                                            this.page_jump_input
                                                .focus_handle(cx)
                                                .focus(window, cx);
                                            cx.notify();
                                        }
                                    }))
                                    .child(page_label)
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .id("next-page-btn")
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .rounded(px(4.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .opacity(if has_next { 1.0 } else { 0.4 })
                                    .when(has_next, |d| {
                                        d.cursor_pointer().hover(|s| s.bg(t.surface_3))
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| this.change_table_page(true, cx)))
                                    .child("›"),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(in crate::ui) fn change_table_page(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(ts) = self.active_tab_mut().and_then(|tab| tab.table_state.as_mut()) else {
            return;
        };
        if ts.is_loading() || ts.load_error().is_some() {
            return;
        }
        match forward {
            true if ts.has_next_page => ts.page += 1,
            false if ts.page > 0 => ts.page -= 1,
            _ => return,
        }
        ts.page_jump_open = false;
        ts.vertical_scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
        self.query_active_table(cx);
    }

}
