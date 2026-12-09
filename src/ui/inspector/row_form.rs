use super::*;

impl VeloDbApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_inspector_row_form_body(
        &self,
        active_tab: &crate::ui::state::TabItem,
        is_table: bool,
        column_count: usize,
        sel_r: usize,
        sel_c: usize,
        can_stage: bool,
        row_title: String,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
            let row_search = self.row_form_search_input.read(cx).value().trim().to_ascii_lowercase();
            let only_modified = self.data.row_form_only_modified;
            let hide_null = self.data.row_form_hide_null;
            let editing_col = self.data.row_form_editing_col;

            let table_tab_id = active_tab.id.clone();
            let row_staged_cols: HashSet<String> = self
                .data
                .staged_changes
                .iter()
                .filter(|ch| ch.tab_id == table_tab_id && ch.row_idx == sel_r)
                .filter_map(|ch| match &ch.kind {
                    crate::adapter::StagedChangeKind::Update { col, .. } => Some(col.clone()),
                    _ => None,
                })
                .collect();

            let fields: Vec<AnyElement> = (0..column_count)
                .filter_map(|ci| {
                    let (fname, ftype, staged_col_name, field_writable) = if let Some(ts) = &active_tab.table_state {
                        let col = ts.columns.get(ci)?;
                        (col.name.clone(), col.data_type.clone(), col.name.clone(), can_stage)
                    } else {
                        let ss = active_tab.sql_state.as_ref()?;
                        let res = ss.active_result()?;
                        let display_name = res.columns.get(ci)?.clone();
                        let col_def = ss.active_result_col_def(ci);
                        let real_name = col_def
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| display_name.clone());
                        let ftype = ss
                            .active_result_col_type(ci)
                            .unwrap_or("SQL")
                            .to_owned();
                        let writable = can_stage && ss.is_active_col_writable(ci);
                        (display_name, ftype, real_name, writable)
                    };
                    let raw = active_tab.cell_value(sel_r, ci);
                    let is_null = raw.is_none();
                    let is_field_modified = row_staged_cols.contains(&staged_col_name);

                    if only_modified && !is_field_modified {
                        return None;
                    }
                    if hide_null && is_null {
                        return None;
                    }
                    if !row_search.is_empty()
                        && !fname.to_ascii_lowercase().contains(&row_search)
                        && !raw.is_some_and(|v| v.to_ascii_lowercase().contains(&row_search))
                    {
                        return None;
                    }

                    let is_json = is_json_col_type(&ftype)
                        || raw.is_some_and(|s| {
                            let t = s.trim_start();
                            (t.starts_with('{') || t.starts_with('['))
                                && serde_json::from_str::<serde_json::Value>(s).is_ok()
                        });
                    let preview = raw
                        .map(|s| compact_cell_preview(s, 140))
                        .unwrap_or_else(|| self.data.settings.null_label.clone());
                    let is_cur_col = ci == sel_c;
                    let is_editing = field_writable && editing_col == Some(ci);
                    let raw_owned = raw.unwrap_or_default().to_owned();

                    Some(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_2)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(div().truncate().child(fname))
                                            .when(is_field_modified, |d| {
                                                d.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .px(px(4.0))
                                                        .py(px(0.5))
                                                        .rounded(px(3.0))
                                                        .bg(t.amber_soft)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.amber)
                                                        .child(tr("已改", "Mod")),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .when(is_json, |d| {
                                                d.child(
                                                    div()
                                                        .px(px(4.0))
                                                        .py(px(0.5))
                                                        .rounded(px(3.0))
                                                        .bg(t.accent_soft)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.accent)
                                                        .child("JSON"),
                                                )
                                            })
                                            .child(div().text_color(t.text_3).child(ftype))
                                            .child(
                                                div()
                                                    .id(("row-form-detail", ci))
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(3.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .cursor_pointer()
                                                    .hover(|s| {
                                                        s.bg(t.surface_3).text_color(t.text_1)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            if is_table {
                                                                if let Some(ts) = this
                                                                    .active_tab_mut()
                                                                    .and_then(|t| {
                                                                        t.table_state.as_mut()
                                                                    })
                                                                {
                                                                    ts.selected_col_idx = ci;
                                                                }
                                                            } else if let Some(ss) = this
                                                                .active_tab_mut()
                                                                .and_then(|t| t.sql_state.as_mut())
                                                            {
                                                                ss.selected_col_idx = Some(ci);
                                                            }
                                                            this.sync_inspector_for_active_cell(
                                                                window, cx,
                                                            );
                                                            this.data.drawer_tab = DrawerTab::Cell;
                                                            cx.notify();
                                                        },
                                                    ))
                                                    .child(tr("详情", "View")),
                                            )
                                            .child(
                                                div()
                                                    .id(("row-form-copy", ci))
                                                    .px(px(5.0))
                                                    .py(px(1.0))
                                                    .rounded(px(3.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .cursor_pointer()
                                                    .hover(|s| {
                                                        s.bg(t.surface_3).text_color(t.text_1)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, _, cx| {
                                                            cx.stop_propagation();
                                                            let value = this
                                                                .active_tab()
                                                                .and_then(|tab| {
                                                                    tab.cell_value(sel_r, ci)
                                                                })
                                                                .unwrap_or("NULL");
                                                            cx.write_to_clipboard(
                                                                gpui::ClipboardItem::new_string(
                                                                    value.to_owned(),
                                                                ),
                                                            );
                                                            this.show_toast(
                                                                tr("已复制字段值", "Field value copied"),
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(tr("复制", "Copy")),
                                            )
                                            .when(field_writable, |d| {
                                                d.child(
                                                    div()
                                                        .id(("row-form-null", ci))
                                                        .px(px(5.0))
                                                        .py(px(1.0))
                                                        .rounded(px(3.0))
                                                        .bg(t.surface_2)
                                                        .border_1()
                                                        .border_color(t.border)
                                                        .text_size(t.fs_xs())
                                                        .text_color(t.text_3)
                                                        .cursor_pointer()
                                                        .hover(|s| {
                                                            s.bg(t.red_soft).text_color(t.red)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                cx.stop_propagation();
                                                                this.stage_cell_update(
                                                                    sel_r, ci, None, cx,
                                                                );
                                                                this.sync_inspector_for_active_cell(
                                                                    window, cx,
                                                                );
                                                            },
                                                        ))
                                                        .child("NULL"),
                                                )
                                            }),
                                    ),
                            )
                            .child(if is_editing {
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(6.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.accent)
                                            .child(
                                                gpui_component::input::Input::new(
                                                    &self.row_form_edit_input,
                                                )
                                                .appearance(false)
                                                .px_0()
                                                .py_0()
                                                .h(px(22.0))
                                                .text_size(t.fs_md()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(("row-form-save", ci))
                                            .px(px(8.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .bg(t.accent)
                                            .text_size(t.fs_xs())
                                            .text_color(gpui::white())
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.commit_row_form_edit(window, cx);
                                            }))
                                            .child(tr("暂存", "Stage")),
                                    )
                                    .child(
                                        div()
                                            .id(("row-form-cancel", ci))
                                            .px(px(6.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .bg(t.surface_2)
                                            .border_1()
                                            .border_color(t.border)
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_2)
                                            .cursor_pointer()
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.data.row_form_editing_col = None;
                                                cx.notify();
                                            }))
                                            .child(tr("取消", "Cancel")),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .id(("row-form-val", ci))
                                    .w_full()
                                    .min_w_0()
                                    .px(px(9.0))
                                    .py(px(6.0))
                                    .rounded(px(6.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(if is_field_modified {
                                        t.amber
                                    } else if is_cur_col {
                                        t.accent
                                    } else {
                                        t.border
                                    })
                                    .text_size(t.fs_md())
                                    .text_color(if is_null { t.text_3 } else { t.text_1 })
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.accent))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if is_table {
                                            if let Some(ts) = this
                                                .active_tab_mut()
                                                .and_then(|t| t.table_state.as_mut())
                                            {
                                                ts.selected_col_idx = ci;
                                            }
                                        } else if let Some(ss) =
                                            this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                        {
                                            ss.selected_col_idx = Some(ci);
                                        }
                                        if field_writable && !is_json && !raw_owned.contains('\n') {
                                            this.data.row_form_editing_col = Some(ci);
                                            let initial = raw_owned.clone();
                                            this.row_form_edit_input.update(cx, |inp, cx| {
                                                inp.set_value(initial, window, cx);
                                                inp.focus(window, cx);
                                            });
                                            cx.notify();
                                        } else {
                                            this.sync_inspector_for_active_cell(window, cx);
                                            this.data.drawer_tab = DrawerTab::Cell;
                                            cx.notify();
                                        }
                                    }))
                                    .child(div().w_full().min_w_0().truncate().child(preview))
                                    .into_any_element()
                            })
                            .into_any_element(),
                    )
                })
                .collect();

            div()
                .flex_1()
                .w_full()
                .min_w_0()
                .flex()
                .flex_col()
                .min_h_0()
                .child(
                    div()
                        .flex_shrink_0()
                        .px(px(12.0))
                        .pt(px(10.0))
                        .pb(px(8.0))
                        .border_b_1()
                        .border_color(t.border)
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(t.fs_sm())
                                        .text_color(t.text_3)
                                        .child(row_title),
                                )
                                .child(
                                    div()
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child({
                                            let shown = fields.len();
                                            tf!("{shown} / {column_count} 列", "{shown} / {column_count} cols")
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .h(px(28.0))
                                .px(px(8.0))
                                .rounded(px(6.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(hgi("search", 12.0, t.text_3))
                                .child(
                                    div().flex_1().min_w_0().child(
                                        gpui_component::input::Input::new(
                                            &self.row_form_search_input,
                                        )
                                        .appearance(false)
                                        .cleanable(true)
                                        .px_0()
                                        .py_0()
                                        .h(px(22.0))
                                        .text_size(t.fs_sm()),
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .when(can_stage, |d| {
                                    d.child(
                                        div()
                                            .id("row-form-filter-mod")
                                            .px(px(7.0))
                                            .py(px(2.5))
                                            .rounded(px(5.0))
                                            .text_size(t.fs_xs())
                                            .cursor_pointer()
                                            .bg(if only_modified {
                                                t.amber_soft
                                            } else {
                                                t.surface_2
                                            })
                                            .border_1()
                                            .border_color(if only_modified {
                                                t.amber
                                            } else {
                                                t.border
                                            })
                                            .text_color(if only_modified {
                                                t.amber
                                            } else {
                                                t.text_2
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.data.row_form_only_modified =
                                                    !this.data.row_form_only_modified;
                                                cx.notify();
                                            }))
                                            .child(tr("仅看已修改", "Modified only")),
                                    )
                                })
                                .child(
                                    div()
                                        .id("row-form-filter-null")
                                        .px(px(7.0))
                                        .py(px(2.5))
                                        .rounded(px(5.0))
                                        .text_size(t.fs_xs())
                                        .cursor_pointer()
                                        .bg(if hide_null {
                                            t.accent_soft
                                        } else {
                                            t.surface_2
                                        })
                                        .border_1()
                                        .border_color(if hide_null { t.accent } else { t.border })
                                        .text_color(if hide_null { t.accent } else { t.text_2 })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.data.row_form_hide_null =
                                                !this.data.row_form_hide_null;
                                            cx.notify();
                                        }))
                                        .child(tr("隐藏 NULL", "Hide NULL")),
                                ),
                        ),
                )
                .child(
                    div()
                        .id("row-form-scroll")
                        .flex_1()
                        .w_full()
                        .min_w_0()
                        .overflow_y_scrollbar()
                        .p(px(12.0))
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .when(fields.is_empty(), |d| {
                            d.child(
                                div()
                                    .py(px(20.0))
                                    .text_center()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(tr("没有匹配的字段", "No matching fields")),
                            )
                        })
                        .children(fields)
                        .when_some(
                            active_tab
                                .table_state
                                .as_ref()
                                .map(|ts| ts.table.as_str())
                                .or_else(|| {
                                    active_tab
                                        .sql_state
                                        .as_ref()
                                        .and_then(|ss| ss.active_result_meta())
                                        .map(|m| m.table.as_str())
                                })
                                .map(|tbl| self.find_incoming_references(tbl))
                                .filter(|v| !v.is_empty()),
                            |d, fks| {
                                d.child(
                                    div()
                                        .mt(px(6.0))
                                        .pt(px(10.0))
                                        .border_t_1()
                                        .border_color(t.border)
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(t.fs_xs())
                                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                                .text_color(t.text_2)
                                                .child({
                                                    let count = fks.len();
                                                    tf!(
                                                        "关联子表记录 (Referenced By · {count})",
                                                        "Referenced By ({count})"
                                                    )
                                                }),
                                        )
                                        .children(fks.into_iter().take(10).enumerate().map(
                                            |(fi, fk)| {
                                                let lbl = format!(
                                                    "{}.{}  →  {}",
                                                    fk.child_table, fk.child_col, fk.parent_col
                                                );
                                                div()
                                                    .id(("row-form-rev-fk", fi))
                                                    .px(px(8.0))
                                                    .py(px(5.0))
                                                    .rounded(px(6.0))
                                                    .bg(t.panel_bg)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_sm())
                                                    .text_color(t.cyan)
                                                    .cursor_pointer()
                                                    .hover(|s| {
                                                        s.border_color(t.accent).bg(t.surface_2)
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.jump_to_incoming_fk(
                                                                sel_r, &fk, window, cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(format!("{lbl} ↗"))
                                            },
                                        )),
                                )
                            },
                        ),
                )
                .into_any_element()
    }
}
