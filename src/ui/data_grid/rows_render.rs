use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn table_header_cells(
        &self,
        visible: VisibleColumns<'_>,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> gpui::Div {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div();
        };
        let header_h = t.table_header_h();
        let displayed = compute_displayed_table_rows(ts);
        let checked_in_view = displayed
            .iter()
            .filter(|r| ts.checked_rows.contains(r))
            .count();
        let all_checked = !displayed.is_empty() && checked_in_view == displayed.len();
        let some_checked = checked_in_view > 0 && !all_checked;
        let box_size = (t.font_size + 2.0).clamp(14.0, 17.0);
        let row_num_header = div()
            .id("th-select-all")
            .w(px(ROW_NUMBER_WIDTH))
            .h(header_h)
            .flex_shrink_0()
            .px(px(6.0))
            .border_r_1()
            .border_color(t.border)
            .flex()
            .items_center()
            .justify_center()
            .text_size(t.fs_sm())
            .text_color(t.text_3)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_2))
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    let visible_rows = compute_displayed_table_rows(ts);
                    if visible_rows.is_empty() {
                        return;
                    }
                    let all_vis_checked = visible_rows.iter().all(|r| ts.checked_rows.contains(r));
                    if all_vis_checked {
                        for r in visible_rows {
                            ts.checked_rows.remove(&r);
                        }
                    } else {
                        for r in visible_rows {
                            ts.checked_rows.insert(r);
                        }
                    }
                }
                cx.notify();
            }))
            .child(if all_checked {
                div()
                    .size(px(box_size))
                    .rounded(px(4.0))
                    .bg(t.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(hgi("check", box_size, gpui::white()))
                    .into_any_element()
            } else if some_checked {
                div()
                    .size(px(box_size))
                    .rounded(px(4.0))
                    .bg(t.accent_soft)
                    .border_1()
                    .border_color(t.accent)
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(div().w(px(8.0)).h(px(2.0)).rounded(px(1.0)).bg(t.accent))
                    .into_any_element()
            } else {
                div().child("#").into_any_element()
            })
            .into_any_element();

        let build_header_cell = |column: &GridColumn, is_frozen: bool| -> AnyElement {
            let ci = column.index;
            let col = &ts.columns[ci];
            let col_name = col.name.clone();
            let col_name_ctx = col.name.clone();
            let resize_col_name = col.name.clone();
            let reset_col_name = col.name.clone();
            let arrow = if ts.sort_col.as_deref() == Some(&col.name) {
                if ts.sort_asc {
                    " ↑"
                } else {
                    " ↓"
                }
            } else {
                ""
            };
            let is_pk = col.is_pk;
            let is_fk = col.fk_table.is_some();
            let w = column.width;
            let col_w_val = f32::from(w);
            let is_resizing_col = matches!(
                &self.data.col_resizing,
                Some(ColResizeState {
                    target: ColResizeTarget::Table { col_name },
                    ..
                }) if col_name == &col.name
            );
            let mut tip_parts = vec![format!("{} ({})", col.name, col.data_type)];
            if is_frozen {
                tip_parts.push(tr("已固定", "Pinned").to_string());
            }
            if is_pk {
                tip_parts.push("PK".to_string());
            }
            if let Some(fk) = &col.fk_table {
                tip_parts.push(format!("FK → {fk}"));
            }
            if !col.nullable {
                tip_parts.push("NOT NULL".to_string());
            }
            let th_tip = tip_parts.join(" · ");
            let th_tip_theme = *t;
            let badge_label = compact_type_badge_label(&col.data_type);
            let badge_layout = if badge_label.is_empty() {
                None
            } else {
                header_badge_layout(
                    col_w_val,
                    &col.name,
                    is_pk || is_fk || is_frozen,
                    !arrow.is_empty(),
                    t.font_size,
                )
            };

            div()
                .id(("th", ci))
                .relative()
                .w(w)
                .h(header_h)
                .flex_shrink_0()
                .overflow_hidden()
                .px(px(10.0))
                .border_r_1()
                .border_color(t.border)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(6.0))
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_2))
                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                .tooltip(move |window, cx| {
                    build_sidebar_tooltip(th_tip.clone(), th_tip_theme, window, cx)
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.commit_inline_cell_edit(window, cx);
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.page = 0;
                        ts.vertical_scroll
                            .scroll_to_item(0, gpui::ScrollStrategy::Top);
                        let (next_col, next_asc) =
                            next_sort_state(ts.sort_col.as_deref(), ts.sort_asc, &col_name);
                        ts.sort_col = next_col;
                        ts.sort_asc = next_asc;
                    }
                    this.query_active_table(cx);
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.commit_inline_cell_edit(window, cx);
                        this.data.ctx_menu.open = false;
                        this.data.sidebar_ctx_menu.open = false;
                        this.data.tab_ctx_menu.open = false;
                        this.data.header_ctx_menu.open = true;
                        this.data.header_ctx_menu.x = ev.position.x.into();
                        this.data.header_ctx_menu.y = ev.position.y.into();
                        this.data.header_ctx_menu.col_idx = ci;
                        this.data.header_ctx_menu.col_name = col_name_ctx.clone();
                        cx.notify();
                    }),
                )
                .child(
                    div()
                        .flex_1()
                        .when_some(badge_layout, |d, (min_name_w, _)| {
                            d.min_w(px(min_name_w))
                        })
                        .when(badge_layout.is_none(), |d| d.min_w_0())
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .text_size(t.fs_md())
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(t.text_1)
                        .when(is_frozen, |d| {
                            d.child(div().flex_shrink_0().text_size(t.fs_xs()).text_color(t.accent).child("•"))
                        })
                        .when(is_pk, |d| {
                            d.child(div().flex_shrink_0().child(hgi("key", 12.0, t.amber)))
                        })
                        .when(!is_pk && is_fk, |d| {
                            d.child(div().flex_shrink_0().child(hgi("link-up", 12.0, t.accent)))
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(format!("{}{arrow}", col.name)),
                        ),
                )
                .when_some(badge_layout, |d, (_, max_badge_w)| {
                    d.child(
                        div()
                            .flex_shrink(1.0)
                            .min_w_0()
                            .max_w(px(max_badge_w))
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(t.surface_2)
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .truncate()
                            .child(badge_label),
                    )
                })
                .child(
                    div()
                        .id(("th-resize", ci))
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right(px(0.0))
                        .w(px(7.0))
                        .cursor_col_resize()
                        .flex()
                        .justify_end()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                if ev.click_count >= 2 {
                                    this.data.col_resizing = None;
                                    if let Some(ts) = this
                                        .active_tab_mut()
                                        .and_then(|t| t.table_state.as_mut())
                                    {
                                        ts.col_widths.remove(&reset_col_name);
                                    }
                                } else {
                                    this.data.col_resizing = Some(ColResizeState {
                                        target: ColResizeTarget::Table {
                                            col_name: resize_col_name.clone(),
                                        },
                                        start_x: f32::from(ev.position.x),
                                        start_width: col_w_val,
                                    });
                                }
                                this.notify_workspace(cx);
                            }),
                        )
                        .child(
                            div()
                                .w(px(2.0))
                                .h_full()
                                .bg(if is_resizing_col {
                                    t.accent
                                } else {
                                    gpui::transparent_black()
                                })
                                .hover(|s| s.bg(t.accent)),
                        ),
                )
                .into_any_element()
        };

        if visible.frozen_cells.is_empty() {
            let mut header_cells: Vec<AnyElement> = vec![row_num_header];
            if visible.leading_space > px(0.0) {
                header_cells.push(
                    div()
                        .w(visible.leading_space)
                        .flex_shrink_0()
                        .into_any_element(),
                );
            }
            for column in visible.cells {
                header_cells.push(build_header_cell(column, false));
            }
            div().flex().items_center().children(header_cells)
        } else {
            let mut scroll_cells: Vec<AnyElement> = vec![div()
                .w(px(ROW_NUMBER_WIDTH) + visible.frozen_width)
                .flex_shrink_0()
                .into_any_element()];
            if visible.leading_space > px(0.0) {
                scroll_cells.push(
                    div()
                        .w(visible.leading_space)
                        .flex_shrink_0()
                        .into_any_element(),
                );
            }
            for column in visible.cells {
                scroll_cells.push(build_header_cell(column, false));
            }
            let mut frozen_els: Vec<AnyElement> = vec![row_num_header];
            for column in visible.frozen_cells {
                frozen_els.push(build_header_cell(column, true));
            }
            div()
                .relative()
                .flex()
                .items_center()
                .children(scroll_cells)
                .child(
                    div()
                        .absolute()
                        .left(visible.scrolled_x)
                        .top_0()
                        .bottom_0()
                        .flex()
                        .items_center()
                        .bg(with_alpha(t.titlebar_bg, 1.0))
                        .border_r_2()
                        .border_color(with_alpha(t.accent, 0.55))
                        .children(frozen_els),
                )
        }
    }

    pub(in crate::ui) fn render_table_row(
        &self,
        ts: &TableTabState,
        ri: usize,
        layout: &TableRowLayout,
        visible: VisibleColumns<'_>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(row) = ts.rows.get(ri) else {
            return div().into_any_element();
        };
        let updated_columns = layout.updated_columns.get(&ri);
        let inserted_columns = layout.inserted_columns.get(&ri);
        let is_sel_row = ts.selected_row == ri;
        let is_checked = ts.checked_rows.contains(&ri);
        let is_added = ts.added_rows.contains(&ri);
        let is_deleted = ts.deleted_rows.contains(&ri);

        let row_bg = if is_deleted {
            t.red_soft
        } else if is_added {
            t.green_soft
        } else if is_checked {
            t.accent_soft
        } else if is_sel_row {
            t.row_selected
        } else if ri % 2 == 1 {
            t.zebra_row
        } else {
            gpui::transparent_black()
        };

        let box_size = (t.font_size + 2.0).clamp(14.0, 17.0);
        let checkbox = div()
            .size(px(box_size))
            .rounded(px(4.0))
            .flex()
            .items_center()
            .justify_center()
            .when(is_checked, |d| {
                d.bg(t.accent).child(hgi("check", box_size, gpui::white()))
            })
            .when(!is_checked, |d| {
                d.border_1()
                    .border_color(t.text_3)
                    .opacity(0.0)
                    .group_hover("table-data-row", |s| s.opacity(1.0))
            });
        let row_num_cell = div()
            .id(("rn", ri))
            .role(gpui::Role::CheckBox)
            .aria_label(if is_added {
                tr("选择新增行", "Select new row").to_string()
            } else {
                let row_num = ri + 1;
                tf!("选择第 {row_num} 行", "Select row {row_num}")
            })
            .aria_toggled(is_checked.into())
            .relative()
            .w(px(ROW_NUMBER_WIDTH))
            .h(layout.height)
            .flex_shrink_0()
            .px(px(6.0))
            .border_r_1()
            .border_color(t.border)
            .when(is_added, |d| {
                d.border_l_2()
                    .border_color(t.green)
                    .bg(with_alpha(t.green, 0.14))
            })
            .when(!is_added, |d| d.bg(t.surface_1))
            .flex()
            .items_center()
            .justify_center()
            .text_size(t.fs_sm())
            .text_color(t.text_3)
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                    if ts.checked_rows.contains(&ri) {
                        ts.checked_rows.remove(&ri);
                    } else {
                        ts.checked_rows.insert(ri);
                    }
                }
                cx.notify();
            }))
            .child(checkbox)
            .when(!is_checked, |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .group_hover("table-data-row", |s| s.opacity(0.0))
                        .child(if is_added {
                            div()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(with_alpha(t.green, 0.2))
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.green)
                                .child("+")
                                .into_any_element()
                        } else {
                            div().child((ri + 1).to_string()).into_any_element()
                        }),
                )
            })
            .into_any_element();

        let row_in_range = layout
            .selected_rows_range
            .as_ref()
            .is_some_and(|rows| rows.contains(&ri));

        let build_data_cell = |column: &GridColumn| -> AnyElement {
            let col_idx = column.index;
            let w = column.width;
            let col = &ts.columns[col_idx];
            let val = row.cell(col_idx);
            let is_sel_cell = ts.selected_row == ri && ts.selected_col_idx == col_idx;
            let is_in_range = row_in_range
                && layout
                    .selected_cols_range
                    .as_ref()
                    .is_some_and(|cols| cols.contains(&col_idx));
            let is_editing = ts.editing_cell == Some((ri, col_idx));
            let is_dirty = updated_columns.is_some_and(|cols| cols.contains(&col.name));
            let is_insert_edited =
                is_added && inserted_columns.is_some_and(|cols| cols.contains(&col.name));
            let is_search_hit = layout
                .search_needle
                .as_ref()
                .is_some_and(|needle| needle.matches(val));
            let is_active_search_hit = layout.active_search_cell == Some((ri, col_idx));

            let cell_content: AnyElement = if is_editing {
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .h_full()
                    .min_w_0()
                    .px(px(9.0))
                    .bg(t.panel_bg)
                    .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                        if ev.keystroke.key == "tab"
                            && !ev.keystroke.modifiers.control
                            && !ev.keystroke.modifiers.platform
                            && !ev.keystroke.modifiers.alt
                        {
                            let step = if ev.keystroke.modifiers.shift { -1 } else { 1 };
                            this.commit_inline_cell_edit_and_step(step, window, cx);
                            window.prevent_default();
                            cx.stop_propagation();
                        }
                    }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .child(
                                Input::new(&self.inline_cell_input)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h_full()
                                    .text_size(layout.font_size),
                            ),
                    )
                    .into_any_element()
            } else if self.is_grid_writable() && is_boolean_col_type(&col.data_type) {
                let nullable = col.nullable;
                let cur_opt = val.map(str::to_owned);
                let (badge_bg, badge_fg, badge_text) = match cur_opt
                    .as_deref()
                    .map(|s| s.trim().to_ascii_lowercase())
                    .as_deref()
                {
                    Some("true" | "t" | "1" | "yes") => (t.green_soft, t.green, "✓ true"),
                    Some("false" | "f" | "0" | "no") => (t.surface_2, t.text_2, "✕ false"),
                    _ => (t.surface_2, t.text_3, self.data.settings.null_label.as_str()),
                };
                div()
                    .id(("bool-toggle-pill", ri * 10_000 + col_idx))
                    .px(px(7.0))
                    .py(px(1.5))
                    .rounded(px(99.0))
                    .bg(badge_bg)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_xs())
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(badge_fg)
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.accent))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.commit_inline_cell_edit(window, cx);
                        let next = next_boolean_value(cur_opt.as_deref(), nullable);
                        this.stage_cell_update(ri, col_idx, next, cx);
                        this.sync_inspector_for_active_cell(window, cx);
                    }))
                    .child(badge_text.to_string())
                    .into_any_element()
            } else if is_added && !is_insert_edited {
                if let Some(def) = col.default_expr.as_deref() {
                    div()
                        .max_w_full()
                        .min_w_0()
                        .truncate()
                        .italic()
                        .text_color(t.text_3)
                        .child(compact_cell_preview(def, 80))
                        .into_any_element()
                } else if !col.nullable && !is_auto_generated_pk(col) {
                    div()
                        .max_w_full()
                        .min_w_0()
                        .truncate()
                        .italic()
                        .text_color(with_alpha(t.amber, 0.85))
                        .child(tr("必填", "Required"))
                        .into_any_element()
                } else if is_auto_generated_pk(col) {
                    div()
                        .max_w_full()
                        .min_w_0()
                        .truncate()
                        .italic()
                        .text_color(t.text_3)
                        .child("AUTO")
                        .into_any_element()
                } else {
                    div()
                        .max_w_full()
                        .min_w_0()
                        .truncate()
                        .italic()
                        .text_color(t.text_3)
                        .child(self.data.settings.null_label.clone())
                        .into_any_element()
                }
            } else if let Some(s) = val.filter(|_| col.fk_table.is_some() && self.data.settings.show_fk_jump) {
                let target = col.fk_table.clone().unwrap_or_default();
                let fk_col = col.fk_column.clone().unwrap_or_else(|| "id".into());
                div()
                    .id(("fk-jump", ri * 100 + col_idx))
                    .max_w_full()
                    .min_w_0()
                    .truncate()
                    .text_color(t.cyan)
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                        cx.stop_propagation();
                        let Some(value) = this
                            .active_tab()
                            .and_then(|tab| tab.table_state.as_ref())
                            .and_then(|ts| ts.rows.cell(ri, col_idx))
                            .map(str::to_owned)
                        else {
                            return;
                        };
                        let sch = this
                            .active_tab()
                            .and_then(|tab| tab.table_state.as_ref())
                            .map(|ts| ts.schema.clone())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| this.data.current_schema.clone());
                        if ev.modifiers().alt {
                            let pos = ev.position();
                            this.trigger_fk_peek(
                                sch,
                                target.clone(),
                                fk_col.clone(),
                                value,
                                f32::from(pos.x),
                                f32::from(pos.y),
                                cx,
                            );
                            return;
                        }
                        let driver = this.active_driver();
                        let where_expr = format!("{} = {}", driver.quote_ident(&fk_col), driver.sql_literal(&Some(value.clone())));
                        this.open_table_tab(&sch, &target, Some(where_expr), window, cx);
                        this.show_toast(
                            tf!(
                                "外键跳转 → {target} ({fk_col} = {value})",
                                "FK jump → {target} ({fk_col} = {value})"
                            ),
                            cx,
                        );
                    }))
                    .child(format!("{} ↗", compact_cell_preview(s, 80)))
                    .into_any_element()
            } else {
                render_typed_cell_content(
                    &col.name,
                    &col.data_type,
                    val,
                    &self.data.settings.null_label,
                    self.data.settings.thousand_sep,
                    t,
                )
            };

            div()
                .id(("cell", ri * 10_000 + col_idx))
                .relative()
                .w(w)
                .h(layout.height)
                .flex_shrink_0()
                .flex()
                .items_center()
                .px(if is_editing { px(0.0) } else { px(10.0) })
                .border_r_1()
                .border_color(if is_dirty {
                    t.amber
                } else if is_insert_edited {
                    with_alpha(t.green, 0.5)
                } else {
                    t.border
                })
                .bg(if is_dirty {
                    t.amber_soft
                } else if is_active_search_hit {
                    with_alpha(t.amber, 0.30)
                } else if is_search_hit {
                    with_alpha(t.amber, 0.14)
                } else if is_in_range {
                    with_alpha(t.accent, 0.16)
                } else if is_insert_edited {
                    with_alpha(t.green, 0.12)
                } else {
                    gpui::transparent_black()
                })
                .text_size(layout.font_size)
                .overflow_hidden()
                .cursor_pointer()
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, window, cx| {
                    if is_editing {
                        return;
                    }
                    this.commit_inline_cell_edit(window, cx);
                    this.focus_handle.focus(window, cx);
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        if ev.modifiers().shift {
                            if ts.selection_anchor.is_none() {
                                ts.selection_anchor = Some((ts.selected_row, ts.selected_col_idx));
                            }
                        } else {
                            ts.selection_anchor = None;
                        }
                        ts.selected_row = ri;
                        ts.selected_col_idx = col_idx;
                    }
                    if ev.click_count() >= 2 && !ev.modifiers().shift {
                        let is_writable_redis = matches!(
                            this.active_driver(),
                            crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
                        ) && !this.data.active_conn.as_ref().is_some_and(|c| c.read_only);
                        if is_writable_redis {
                            if let Some((k, ty, ttl)) = this
                                .active_tab()
                                .and_then(|t| t.table_state.as_ref())
                                .and_then(|ts| extract_redis_row_info(ts, ri))
                            {
                                this.open_redis_edit_key_modal(k, ty, ttl, window, cx);
                                return;
                            }
                        }
                        if this.is_grid_writable() {
                            this.start_inline_cell_edit(ri, col_idx, window, cx);
                            return;
                        }
                        this.data.drawer_open = true;
                        this.data.drawer_tab = DrawerTab::Cell;
                    }
                    this.sync_inspector_for_active_cell(window, cx);
                    cx.notify();
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.commit_inline_cell_edit(window, cx);
                        if let Some(ts) =
                            this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                        {
                            ts.selected_row = ri;
                            ts.selected_col_idx = col_idx;
                            ts.selection_anchor = None;
                        }
                        this.data.sidebar_ctx_menu.open = false;
                        this.data.tab_ctx_menu.open = false;
                        this.data.header_ctx_menu.open = false;
                        this.data.ctx_menu.open = true;
                        this.data.ctx_menu.is_sql = false;
                        this.data.ctx_menu.x = ev.position.x.into();
                        this.data.ctx_menu.y = ev.position.y.into();
                        this.data.ctx_menu.row_idx = ri;
                        this.data.ctx_menu.col_idx = col_idx;
                        cx.notify();
                    }),
                )
                .child(cell_content)
                .when(is_sel_cell || is_editing, |d| {
                    d.child(
                        div()
                            .absolute()
                            .inset_0()
                            .when(is_editing, |b| b.border_2().border_color(t.accent))
                            .when(!is_editing, |b| b.border_1().border_color(t.accent)),
                    )
                })
                .into_any_element()
        };

        let row_div = div()
            .group("table-data-row")
            .h(layout.height)
            .flex_shrink_0()
            .flex()
            .items_center()
            .bg(row_bg)
            .border_b_1()
            .border_color(if is_added {
                with_alpha(t.green, 0.35)
            } else {
                t.border
            })
            .when(!is_checked && !is_sel_row && !is_added && !is_deleted, |d| {
                d.hover(|s| s.bg(t.row_hover))
            });

        if visible.frozen_cells.is_empty() {
            let mut cells: Vec<AnyElement> = vec![row_num_cell];
            if visible.leading_space > px(0.0) {
                cells.push(div().w(visible.leading_space).flex_shrink_0().into_any_element());
            }
            for column in visible.cells {
                cells.push(build_data_cell(column));
            }
            row_div.children(cells).into_any_element()
        } else {
            let mut scroll_cells: Vec<AnyElement> = vec![div()
                .w(px(ROW_NUMBER_WIDTH) + visible.frozen_width)
                .flex_shrink_0()
                .into_any_element()];
            if visible.leading_space > px(0.0) {
                scroll_cells.push(div().w(visible.leading_space).flex_shrink_0().into_any_element());
            }
            for column in visible.cells {
                scroll_cells.push(build_data_cell(column));
            }
            let mut frozen_els: Vec<AnyElement> = vec![row_num_cell];
            for column in visible.frozen_cells {
                frozen_els.push(build_data_cell(column));
            }
            let sticky_base = with_alpha(t.panel_bg, 1.0);
            row_div
                .relative()
                .children(scroll_cells)
                .child(
                    div()
                        .absolute()
                        .left(visible.scrolled_x)
                        .top_0()
                        .bottom_0()
                        .bg(sticky_base)
                        .border_r_2()
                        .border_color(with_alpha(t.accent, 0.55))
                        .child(
                            div()
                                .h_full()
                                .flex()
                                .items_center()
                                .bg(row_bg)
                                .children(frozen_els),
                        ),
                )
                .into_any_element()
        }
    }

}
