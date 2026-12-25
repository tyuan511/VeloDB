use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn apply_cell_quick_filter(
        &mut self,
        row_idx: usize,
        col_idx: usize,
        negate: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let driver = self.active_driver();
        let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) else {
            return;
        };
        let Some(col) = ts.columns.get(col_idx) else {
            return;
        };
        let Some(cell) = ts.rows.cell_opt(row_idx, col_idx) else {
            return;
        };
        let col_q = driver.quote_ident(&col.name);
        let cond = match cell {
            None => {
                if negate {
                    format!("{col_q} IS NOT NULL")
                } else {
                    format!("{col_q} IS NULL")
                }
            }
            Some(raw) => {
                let op = if negate { "!=" } else { "=" };
                let literal = if driver == crate::adapter::DbDriver::Clickhouse
                    && is_clickhouse_numeric_type(&col.data_type)
                    && raw.trim().parse::<f64>().is_ok_and(f64::is_finite)
                {
                    raw.trim().to_string()
                } else {
                    driver.sql_literal(&Some(raw.to_string()))
                };
                format!("{col_q} {op} {literal}")
            }
        };
        let prev = ts.where_clause.trim();
        let next_where = if prev.is_empty() {
            cond
        } else {
            format!("({prev}) AND {cond}")
        };
        ts.where_clause = next_where.clone();
        ts.applied_where_clause = next_where.clone();
        ts.page = 0;
        self.where_input
            .update(cx, |s, cx| s.set_value(next_where, window, cx));
        self.query_active_table(cx);
    }
    pub(in crate::ui) fn grid_header(
        &self,
        height: Pixels,
        theme: &VeloTheme,
        columns: &Rc<GridColumns>,
        horizontal: &ScrollHandle,
        cx: &Context<Self>,
        render: fn(&Self, VisibleColumns<'_>, &VeloTheme, &Context<Self>) -> gpui::Div,
    ) -> gpui::Div {
        let header = div()
            .h(height + px(1.0))
            .flex_shrink_0()
            .bg(theme.titlebar_bg)
            .border_b_1()
            .border_color(theme.border_strong);
        if columns.width <= horizontal.bounds().size.width {
            return header.child(render(self, columns.all(), theme, cx).size_full());
        }
        // A wide header needs this frame's clamped offset and paint region. Both
        // are available after the horizontal viewport enters prepaint.
        let columns = Rc::clone(columns);
        let horizontal = horizontal.clone();
        let theme = *theme;
        let row = cx.processor(move |this, (), window, cx| {
            render(this, columns.visible(&horizontal, window), &theme, cx)
        });
        header.child(
            gpui::canvas(
                move |bounds, window, cx| {
                    let mut row = row((), window, cx).size_full().into_any_element();
                    row.prepaint_as_root(bounds.origin, bounds.size.into(), window, cx);
                    row
                },
                |_, mut row, window, cx| row.paint(window, cx),
            )
            .size_full(),
        )
    }

    pub fn render_table_view(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div().into_any_element();
        };
        let driver = self.active_driver();
        let is_redis = matches!(
            driver,
            crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
        );
        if is_redis {
            return self.render_redis_workspace(ts, t, cx);
        }
        let is_mongo = driver == crate::adapter::DbDriver::Mongodb;
        let is_data = ts.subview == TableSubview::Data;

        let subtoolbar = div()
            .px(px(12.0))
            .py(px(7.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .flex()
            .items_center()
            .gap(px(8.0))
            .when(!is_redis, |d| {
                d.child(
                    div()
                        .flex()
                        .p(px(2.5))
                        .rounded_full()
                        .bg(t.glass_capsule_bg())
                        .border_1()
                        .border_color(t.glass_rim())
                        .gap(px(2.0))
                        .child(
                            div()
                                .id("subview-data")
                                .px(px(11.0))
                                .py(px(3.5))
                                .rounded_full()
                                .border_1()
                                .border_color(if is_data {
                                    t.glass_rim()
                                } else {
                                    gpui::transparent_black()
                                })
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .cursor_pointer()
                                .bg(if is_data {
                                    t.glass_active_pill()
                                } else {
                                    gpui::transparent_black()
                                })
                                .text_color(if is_data { t.text_1 } else { t.text_2 })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.select_table_subview(TableSubview::Data, window, cx);
                                }))
                                .child(if is_mongo {
                                    tr("表格", "Table")
                                } else {
                                    tr("数据", "Data")
                                }),
                        )
                        .child(
                            div()
                                .id("subview-structure")
                                .px(px(11.0))
                                .py(px(3.5))
                                .rounded_full()
                                .border_1()
                                .border_color(if !is_data {
                                    t.glass_rim()
                                } else {
                                    gpui::transparent_black()
                                })
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .cursor_pointer()
                                .bg(if !is_data {
                                    t.glass_active_pill()
                                } else {
                                    gpui::transparent_black()
                                })
                                .text_color(if !is_data { t.text_1 } else { t.text_2 })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.select_table_subview(TableSubview::Structure, window, cx);
                                }))
                                .child(if is_mongo {
                                    tr("文档", "Docs")
                                } else {
                                    tr("表结构", "Structure")
                                }),
                        ),
                )
            })
            .when(is_data || is_mongo, |d| {
                let has_where = !ts.where_clause.is_empty() || !ts.applied_where_clause.is_empty();
                let filter_changed = ts.where_clause != ts.applied_where_clause;
                let refresh_tip_theme = *t;
                d.child(
                    div()
                        .flex_1()
                        .h(t.control_h())
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .bg(t.panel_bg)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(if is_redis { t.red } else { t.purple })
                                .child(if is_redis {
                                    "MATCH"
                                } else if driver.uses_json() {
                                    "FILTER"
                                } else {
                                    "WHERE"
                                }),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .flex()
                                .items_center()
                                .capture_key_down(cx.listener(
                                    |this, ev: &KeyDownEvent, window, cx| {
                                        if ev.keystroke.modifiers.control
                                            && !ev.keystroke.modifiers.platform
                                            && !ev.keystroke.modifiers.alt
                                            && ev.keystroke.key == "space"
                                        {
                                            this.refresh_where_autocomplete(true, cx);
                                            window.prevent_default();
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                                .capture_action(cx.listener(|this, _: &MoveDown, _, cx| {
                                    if this.where_autocomplete.open {
                                        this.where_autocomplete.move_selection(1);
                                        cx.notify();
                                        cx.stop_propagation();
                                    } else {
                                        this.refresh_where_autocomplete(true, cx);
                                        if this.where_autocomplete.open {
                                            cx.stop_propagation();
                                        }
                                    }
                                }))
                                .capture_action(cx.listener(|this, _: &MoveUp, _, cx| {
                                    if this.where_autocomplete.open {
                                        this.where_autocomplete.move_selection(-1);
                                        cx.notify();
                                        cx.stop_propagation();
                                    }
                                }))
                                .capture_action(cx.listener(
                                    |this, _: &IndentInline, window, cx| {
                                        if this.where_autocomplete.open {
                                            let idx = this.where_autocomplete.selected_idx;
                                            this.accept_where_completion(idx, window, cx);
                                            window.prevent_default();
                                            cx.stop_propagation();
                                        }
                                    },
                                ))
                                .capture_action(cx.listener(
                                    |this, action: &Enter, window, cx| {
                                        if this.where_autocomplete.open && !action.secondary {
                                            let idx = this.where_autocomplete.selected_idx;
                                            this.accept_where_completion(idx, window, cx);
                                            cx.stop_propagation();
                                        } else if this.where_autocomplete.open {
                                            this.close_where_autocomplete(cx);
                                        }
                                    },
                                ))
                                .capture_action(cx.listener(|this, _: &Escape, _, cx| {
                                    if this.where_autocomplete.open {
                                        this.close_where_autocomplete(cx);
                                        cx.stop_propagation();
                                    }
                                }))
                                .capture_action(cx.listener(|this, _: &MoveLeft, _, cx| {
                                    this.close_where_autocomplete(cx);
                                }))
                                .capture_action(cx.listener(|this, _: &MoveRight, _, cx| {
                                    this.close_where_autocomplete(cx);
                                }))
                                .capture_action(cx.listener(|this, _: &MoveHome, _, cx| {
                                    this.close_where_autocomplete(cx);
                                }))
                                .capture_action(cx.listener(|this, _: &MoveEnd, _, cx| {
                                    this.close_where_autocomplete(cx);
                                }))
                                .child(
                                    Input::new(&self.where_input)
                                        .appearance(false)
                                        .px_0()
                                        .py_0()
                                        .h_full()
                                        .text_size(t.fs_md()),
                                )
                                .children(self.render_where_autocomplete_popup(t, cx)),
                        )
                        .when(has_where, |bar| {
                            bar.child(
                                div()
                                    .id("clear-where-btn")
                                    .w(px(18.0))
                                    .h(px(18.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.where_input
                                            .update(cx, |s, cx| s.set_value("", window, cx));
                                        this.apply_table_filter(String::new(), cx);
                                    }))
                                    .child(hgi("cancel", 10.0, t.text_3)),
                            )
                        })
                        .child(
                            div()
                                .id("apply-where-btn")
                                .h(px(22.0))
                                .px(px(8.0))
                                .rounded(px(5.0))
                                .bg(if filter_changed { t.accent_soft } else { t.surface_2 })
                                .border_1()
                                .border_color(if filter_changed { t.accent } else { t.border })
                                .text_size(t.fs_sm())
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_3))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let val = this.where_input.read(cx).value().to_string();
                                    this.apply_table_filter(val, cx);
                                }))
                                .child(if filter_changed {
                                    tr("应用筛选", "Apply")
                                } else {
                                    tr("筛选", "Filter")
                                }),
                        ),
                )
                .when(!driver.uses_json(), |d| {
                    let fb_open = ts.filter_builder_open;
                    let active_conds = ts.filter_conditions.iter().filter(|c| c.enabled).count();
                    d.child(
                        div()
                            .id("filter-builder-toggle-btn")
                            .h(t.control_h())
                            .px(px(9.0))
                            .rounded(px(6.0))
                            .bg(if fb_open || active_conds > 0 {
                                t.accent_soft
                            } else {
                                t.surface_2
                            })
                            .border_1()
                            .border_color(if fb_open || active_conds > 0 {
                                t.accent
                            } else {
                                t.border
                            })
                            .text_color(if fb_open || active_conds > 0 {
                                t.accent
                            } else {
                                t.text_1
                            })
                            .text_size(t.fs_sm())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.border_strong))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.toggle_filter_builder(window, cx);
                            }))
                            .child(hgi(
                                "sliders",
                                12.0,
                                if fb_open || active_conds > 0 {
                                    t.accent
                                } else {
                                    t.text_2
                                },
                            ))
                            .child(if active_conds > 0 {
                                tf!("条件 ({active_conds})", "Rules ({active_conds})")
                            } else {
                                tr("条件", "Rules").to_string()
                            }),
                    )
                })
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .id("refresh-table-btn")
                                .h(t.control_h())
                                .w(t.control_h())
                                .rounded(px(6.0))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_3).border_color(t.border_strong))
                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                .tooltip(move |window, cx| {
                                    build_sidebar_tooltip(
                                        tr("刷新当前表 (⌘R)", "Refresh Table (⌘R)").to_string(),
                                        refresh_tip_theme,
                                        window,
                                        cx,
                                    )
                                })
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.commit_inline_cell_edit(window, cx);
                                    this.reload_active_table(cx);
                                }))
                                .child(hgi("refresh", 13.0, t.text_2)),
                        )
                        .when(is_data, |d| {
                            let search_active = ts.grid_search_open || !ts.grid_search_query.is_empty();
                            let tip_theme = *t;
                            d.child(
                                div()
                                    .id("grid-search-toggle-btn")
                                    .h(t.control_h())
                                    .w(t.control_h())
                                    .rounded(px(6.0))
                                    .bg(if search_active { t.accent_soft } else { t.surface_2 })
                                    .border_1()
                                    .border_color(if search_active { t.accent } else { t.border })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.border_strong))
                                    .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        build_sidebar_tooltip(
                                            tr(
                                                "在当前结果中查找 (⌘F)",
                                                "Find in Current Page (⌘F)",
                                            )
                                            .to_string(),
                                            tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let is_open = this
                                            .active_tab()
                                            .and_then(|t| t.table_state.as_ref())
                                            .is_some_and(|ts| ts.grid_search_open);
                                        if is_open {
                                            this.close_grid_search(window, cx);
                                        } else {
                                            this.open_grid_search(window, cx);
                                        }
                                    }))
                                    .child(hgi(
                                        "search",
                                        13.0,
                                        if search_active { t.accent } else { t.text_2 },
                                    )),
                            )
                        })
                        .child(self.toolbar_btn(
                            "cols-picker-btn",
                            tr("列显示", "Columns"),
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.columns_search_input
                                    .update(cx, |s, cx| s.set_value("", window, cx));
                                this.columns_search_input
                                    .focus_handle(cx)
                                    .focus(window, cx);
                                this.data.active_modal = ActiveModal::ColumnsPicker;
                                cx.notify();
                            }),
                        ))
                        .when(self.is_grid_writable(), |d| d
                            .child(div().w(px(1.0)).h(px(14.0)).bg(t.border_strong).mx(px(2.0)))
                            .child(self.toolbar_btn(
                            "add-row-btn",
                            tr("+ 新增行", "+ Row"),
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.add_new_table_row(window, cx);
                            }),
                        ))
                        .child(
                            div()
                                .id("del-row-btn")
                                .h(t.control_h())
                                .px(px(10.0))
                                .rounded(px(6.0))
                                .bg(t.red_soft)
                                .border_1()
                                .border_color(with_alpha(t.red, 0.3))
                                .text_color(t.red)
                                .text_size(t.fs_md())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if this.staged_commit_busy(cx) {
                                        return;
                                    }
                                    let staged_snapshot = this.data.staged_changes.clone();
                                    let tab_id = this.data.active_tab_id.clone();
                                    let Some(tab) = this.active_tab_mut() else {
                                        return;
                                    };
                                    let Some(ts) = tab.table_state.as_mut() else {
                                        return;
                                    };
                                    let targets: Vec<usize> = if !ts.checked_rows.is_empty() {
                                        ts.checked_rows.iter().copied().collect()
                                    } else {
                                        vec![ts.selected_row]
                                    };
                                    let schema = ts.schema.clone();
                                    let table = ts.table.clone();
                                    let has_non_added =
                                        targets.iter().any(|i| !ts.added_rows.contains(i));
                                    if has_non_added && !ts.columns.iter().any(|c| c.is_pk) {
                                        this.show_toast(
                                            tr(
                                                "当前表没有主键，暂不支持网格删除（请使用 SQL 删除）",
                                                "Table has no primary key; grid delete is unavailable (use SQL)",
                                            ),
                                            cx,
                                        );
                                        return;
                                    }
                                    let mut new_changes = Vec::new();
                                    let mut cancelled_inserts = std::collections::HashSet::new();
                                    let mut deleted_count = 0usize;
                                    let mut missing_pk = false;
                                    for i in targets {
                                        if i < ts.rows.len()
                                            && !ts.deleted_rows.contains(&i)
                                            && !ts.cancelled_added_rows.contains(&i)
                                        {
                                            if ts.added_rows.remove(&i) {
                                                cancelled_inserts.insert(i);
                                                ts.cancelled_added_rows.insert(i);
                                                ts.data_revision = ts.data_revision.wrapping_add(1);
                                                if ts.editing_cell.is_some_and(|(r, _)| r == i) {
                                                    ts.editing_cell = None;
                                                }
                                                continue;
                                            }
                                            let row_vec = ts
                                                .rows
                                                .get(i)
                                                .map(|r| r.to_owned_vec())
                                                .unwrap_or_default();
                                            if let Some((pk_col, pk_val, extra_pk)) =
                                                StagedChange::extract_row_pks(
                                                    &ts.columns,
                                                    &row_vec,
                                                    &tab_id,
                                                    &schema,
                                                    &table,
                                                    i,
                                                    &staged_snapshot,
                                                )
                                            {
                                                ts.deleted_rows.insert(i);
                                                new_changes.push(StagedChange {
                                                    tab_id: tab_id.clone(),
                                                    schema: schema.clone(),
                                                    table: table.clone(),
                                                    row_idx: i,
                                                    pk_col,
                                                    pk_val,
                                                    extra_pk,
                                                    kind: StagedChangeKind::Delete,
                                                });
                                                deleted_count += 1;
                                            } else {
                                                missing_pk = true;
                                            }
                                        }
                                    }
                                    ts.checked_rows.clear();
                                    if !cancelled_inserts.is_empty() {
                                        if cancelled_inserts.contains(&ts.selected_row) {
                                            if let Some(&first_vis) =
                                                compute_displayed_table_rows(ts).first()
                                            {
                                                ts.selected_row = first_vis;
                                            }
                                        }
                                        this.data.staged_changes.retain(|c| {
                                            !(c.tab_id == tab_id
                                                && c.schema == schema
                                                && c.table == table
                                                && cancelled_inserts.contains(&c.row_idx)
                                                && matches!(c.kind, StagedChangeKind::Insert { .. }))
                                        });
                                    }
                                    this.staged_redo_stack.clear();
                                    this.data.staged_changes.extend(new_changes);
                                    if deleted_count > 0 && !cancelled_inserts.is_empty() {
                                        let cancelled = cancelled_inserts.len();
                                        this.show_toast(
                                            tf!(
                                                "已取消 {cancelled} 条新增行，并标记删除 {deleted_count} 行",
                                                "Cancelled {cancelled} new rows and marked {deleted_count} for deletion"
                                            ),
                                            cx,
                                        );
                                    } else if !cancelled_inserts.is_empty() {
                                        let cancelled = cancelled_inserts.len();
                                        this.show_toast(
                                            tf!(
                                                "已取消 {cancelled} 条新增行",
                                                "Cancelled {cancelled} new rows"
                                            ),
                                            cx,
                                        );
                                    } else if deleted_count > 0 {
                                        this.show_toast(
                                            tf!(
                                                "已标记删除 {deleted_count} 行",
                                                "Marked {deleted_count} rows for deletion"
                                            ),
                                            cx,
                                        );
                                    } else if missing_pk {
                                        this.show_toast(
                                            tr(
                                                "当前表没有主键，暂不支持网格删除（请使用 SQL 删除）",
                                                "Table has no primary key; grid delete is unavailable (use SQL)",
                                            ),
                                            cx,
                                        );
                                    }
                                }))
                                .child(tr("删除", "Delete")),
                        ))
                        .when(
                            matches!(
                                self.active_driver(),
                                crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
                            ) && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only),
                            |d| {
                                d.child(div().w(px(1.0)).h(px(14.0)).bg(t.border_strong).mx(px(2.0)))
                                .child(self.toolbar_btn(
                                    "redis-new-key-btn",
                                    tr("+ 新增键", "+ Key"),
                                    t,
                                    cx.listener(|this, _, window, cx| {
                                        this.open_redis_new_key_modal(window, cx);
                                    }),
                                ))
                                .child(self.toolbar_btn(
                                    "redis-edit-key-btn",
                                    tr("编辑键", "Edit Key"),
                                    t,
                                    cx.listener(|this, _, window, cx| {
                                        let info = this
                                            .active_tab()
                                            .and_then(|t| t.table_state.as_ref())
                                            .and_then(|ts| extract_redis_row_info(ts, ts.selected_row));
                                        if let Some((key, ty, ttl)) = info {
                                            this.open_redis_edit_key_modal(key, ty, ttl, window, cx);
                                        } else {
                                            this.show_toast(
                                                tr("请先选中一个键", "Select a key first"),
                                                cx,
                                            );
                                        }
                                    }),
                                ))
                                .child(self.toolbar_btn(
                                    "redis-del-key-btn",
                                    tr("删除键", "Delete Key"),
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        let key = this
                                            .active_tab()
                                            .and_then(|t| t.table_state.as_ref())
                                            .and_then(|ts| extract_redis_row_info(ts, ts.selected_row))
                                            .map(|(k, _, _)| k);
                                        if let Some(k) = key {
                                            this.delete_redis_key(k, cx);
                                        } else {
                                            this.show_toast(
                                                tr("请先选中一个键", "Select a key first"),
                                                cx,
                                            );
                                        }
                                    }),
                                ))
                            },
                        )
                        .when(
                            is_mongo
                                && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only),
                            |d| {
                                let coll = ts.table.clone();
                                d.child(div().w(px(1.0)).h(px(14.0)).bg(t.border_strong).mx(px(2.0)))
                                    .child(self.toolbar_btn(
                                        "mongo-new-doc-btn",
                                        tr("+ 新增文档", "+ Doc"),
                                        t,
                                        cx.listener(move |this, _, window, cx| {
                                            this.open_mongo_new_doc_modal(coll.clone(), window, cx);
                                        }),
                                    ))
                            },
                        )
                        .when(!is_redis && !is_mongo, |d| {
                            d.child(div().w(px(1.0)).h(px(14.0)).bg(t.border_strong).mx(px(2.0)))
                                .child(self.toolbar_btn(
                                    "import-btn",
                                    tr("导入", "Import"),
                                    t,
                                    cx.listener(|this, _, _, cx| {
                                        this.open_import_modal(cx);
                                    }),
                                ))
                        })
                        .child(self.toolbar_btn(
                            "export-btn",
                            tr("导出", "Export"),
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.open_export_modal(
                                    crate::ui::state::ExportTarget::Table,
                                    cx,
                                );
                            }),
                        )),
                )
            });

        let body = if !is_data {
            if is_mongo {
                self.render_mongo_doc_cards(t, cx)
            } else {
                self.render_structure_view(t, cx)
            }
        } else {
            self.render_data_grid(t, cx)
        };

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .child(subtoolbar)
            .when(is_data && !driver.uses_json() && ts.filter_builder_open, |d| {
                d.child(self.render_filter_builder(ts, t, cx))
            })
            .when(is_data && ts.grid_search_open, |d| {
                d.child(self.render_grid_search_bar(ts, t, cx))
            })
            .when(ts.is_loading(), |d| {
                d.child(div().w_full().h(px(2.0)).bg(t.accent_soft).child(div().w(px(140.0)).h_full().bg(t.accent)))
            })
            .when(
                is_data
                    && !driver.uses_json()
                    && ts.total_estimate >= 50_000
                    && crate::ui::sql_workbench::is_bare_term_filter(&ts.applied_where_clause),
                |d| {
                    let est = ts.total_estimate;
                    d.child(
                        div()
                            .w_full()
                            .px(px(12.0))
                            .py(px(5.0))
                            .bg(t.amber_soft)
                            .border_b_1()
                            .border_color(with_alpha(t.amber, 0.35))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(t.fs_xs())
                            .text_color(t.amber)
                            .child(hgi("alert", 12.0, t.amber))
                            .child(tf!(
                                "性能提示：当前表约 {est} 行，裸词搜索会对所有文本列做模糊全表扫描，建议指定索引列条件（如 id = 123）",
                                "Performance tip: table has ~{est} rows; bare-term search scans all text columns. Prefer an indexed predicate (e.g. id = 123)"
                            )),
                    )
                },
            )
            .when_some(ts.load_error(), |d, error| {
                d.child(
                    div()
                        .w_full()
                        .min_w_0()
                        .px(px(12.0))
                        .py(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .bg(t.red_soft)
                        .text_size(t.fs_md())
                        .text_color(t.red)
                        .child(div().flex_1().min_w_0().child(error.clone()))
                        .child(self.toolbar_btn(
                            "retry-table-page",
                            tr("重试", "Retry"),
                            t,
                            cx.listener(|this, _, _, cx| this.reload_active_table(cx)),
                        )),
                )
            })
            .child(body)
            .into_any_element()
    }

}
