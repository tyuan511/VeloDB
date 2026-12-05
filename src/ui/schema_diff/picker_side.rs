use super::*;

impl VeloDbApp {
    pub(super) fn render_schema_diff_searchable_select(
        &self,
        st: &SchemaDiffState,
        id: &'static str,
        trigger_text: String,
        placeholder: &'static str,
        compact: bool,
        disabled: bool,
        options: Vec<DiffPickerOption>,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
                let is_open = self.data.open_dropdown == Some(id);
                let highlighted_idx = if options.is_empty() {
                    0
                } else {
                    st.picker_highlight.min(options.len() - 1)
                };
                let menu_id = gpui::SharedString::from(format!("{id}-menu"));
                let scroll_id = gpui::SharedString::from(format!("{id}-scroll"));
                let h = if compact { px(26.0) } else { t.control_h() };

                div()
                    .relative()
                    .w_full()
                    .child(
                        div()
                            .id(id)
                            .w_full()
                            .h(h)
                            .px(px(if compact { 8.0 } else { 10.0 }))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(if is_open { t.accent } else { t.border })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .text_size(if compact { t.fs_xs() } else { t.fs_sm() })
                            .font_weight(if compact {
                                gpui::FontWeight::NORMAL
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                            .text_color(if disabled { t.text_3 } else { t.text_1 })
                            .when(!disabled, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.border_color(t.border_strong))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            if this.data.open_dropdown == Some(id) {
                                                this.data.open_dropdown = None;
                                            } else {
                                                this.data.open_dropdown = Some(id);
                                                if let Some(st) = this.schema_diff_state.as_mut() {
                                                    st.picker_highlight = 0;
                                                    let search_inp = st.search_input.clone();
                                                    search_inp.update(cx, |s, cx| {
                                                        s.set_value("", window, cx)
                                                    });
                                                    search_inp.focus_handle(cx).focus(window, cx);
                                                }
                                            }
                                            cx.notify();
                                        }),
                                    )
                            })
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(div().flex_1().min_w_0().truncate().child(trigger_text))
                            .child(hgi("arrow-down", 11.0, t.text_3)),
                    )
                    .when(is_open, |d| {
                        d.child(
                            deferred(
                                div()
                                    .id(menu_id)
                                    .absolute()
                                    .top(h + px(4.0))
                                    .left_0()
                                    .right_0()
                                    .min_w(px(220.0))
                                    .occlude()
                                    .rounded(px(8.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border_strong)
                                    .shadow_lg()
                                    .flex()
                                    .flex_col()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(6.0))
                                            .border_b_1()
                                            .border_color(t.border)
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(hgi("search", 13.0, t.text_3))
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    Input::new(&st.search_input)
                                                        .appearance(false)
                                                        .cleanable(true)
                                                        .px_0()
                                                        .py_0()
                                                        .h(px(24.0))
                                                        .text_size(t.fs_sm()),
                                                ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(scroll_id)
                                            .max_h(px(230.0))
                                            .overflow_y_scrollbar()
                                            .p(px(4.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .when(options.is_empty(), |d| {
                                                d.child(
                                                    div()
                                                        .px(px(8.0))
                                                        .py(px(14.0))
                                                        .text_center()
                                                        .text_size(t.fs_sm())
                                                        .text_color(t.text_3)
                                                        .child(placeholder),
                                                )
                                            })
                                            .children(options.into_iter().enumerate().map(
                                                |(idx, (label, badge, active, on_pick))| {
                                                    let highlighted = idx == highlighted_idx;
                                                    div()
                                                        .id(gpui::SharedString::from(format!(
                                                            "{id}-opt-{idx}"
                                                        )))
                                                        .px(px(8.0))
                                                        .py(px(6.0))
                                                        .rounded(px(5.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap(px(8.0))
                                                        .text_size(t.fs_sm())
                                                        .cursor_pointer()
                                                        .bg(if active {
                                                            t.accent_soft
                                                        } else if highlighted {
                                                            t.surface_2
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .text_color(if active {
                                                            t.accent
                                                        } else {
                                                            t.text_1
                                                        })
                                                        .font_weight(if active {
                                                            gpui::FontWeight::SEMIBOLD
                                                        } else {
                                                            gpui::FontWeight::NORMAL
                                                        })
                                                        .hover(|s| s.bg(t.surface_2))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                on_pick(this, cx);
                                                            }),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(label),
                                                        )
                                                        .when_some(
                                                            badge.filter(|_| !active),
                                                            |d, tag| {
                                                                d.child(
                                                                    div()
                                                                        .flex_shrink_0()
                                                                        .px(px(5.0))
                                                                        .py(px(1.0))
                                                                        .rounded(px(4.0))
                                                                        .bg(t.surface_2)
                                                                        .text_color(t.text_3)
                                                                        .text_size(t.fs_xs())
                                                                        .child(tag),
                                                                )
                                                            },
                                                        )
                                                        .when(active, |d| {
                                                            d.child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .text_size(t.fs_xs())
                                                                    .child("✓"),
                                                            )
                                                        })
                                                },
                                            )),
                                    ),
                            )
                            .with_priority(20),
                        )
                    })
            .into_any_element()
    }

    pub(super) fn render_schema_diff_side_panel(
        &self,
        st: &SchemaDiffState,
        title: &'static str,
        side: &SchemaDiffSide,
        other: &SchemaDiffSide,
        is_source: bool,
        search_query: &str,
        same_scope: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
            let conn_id_dd = if is_source { SD_SRC_CONN } else { SD_DST_CONN };
            let db_id_dd = if is_source { SD_SRC_DB } else { SD_DST_DB };
            let tbl_id_dd = if is_source { SD_SRC_TABLE } else { SD_DST_TABLE };

            let conn_opts: Vec<_> = if self.data.open_dropdown == Some(conn_id_dd) {
                st.connections
                    .iter()
                    .filter(|c| {
                        matches_search_query("", &c.name, &search_query)
                            || matches_search_query("", c.driver.display_name(), &search_query)
                            || matches_search_query("", &c.database, &search_query)
                    })
                    .map(|c| {
                        let active = c.id == side.conn_id;
                        let badge = Some(c.driver.display_name().to_string());
                        let cfg = c.clone();
                        let cb: DiffPickerCallback = Box::new(move |app, cx| {
                            app.select_schema_diff_connection(is_source, cfg.clone(), cx);
                        });
                        (c.name.clone(), badge, active, cb)
                    })
                    .collect()
            } else {
                Vec::new()
            };

            let db_opts: Vec<_> = if self.data.open_dropdown == Some(db_id_dd) {
                side.databases
                    .iter()
                    .filter(|db| matches_search_query("", db, &search_query))
                    .map(|db| {
                        let active = db == &side.database;
                        let db_target = db.clone();
                        let cb: DiffPickerCallback = Box::new(move |app, cx| {
                            app.select_schema_diff_database(is_source, db_target.clone(), cx);
                        });
                        (db.clone(), None, active, cb)
                    })
                    .collect()
            } else {
                Vec::new()
            };

            let multi_schema = has_multiple_schemas(&side.tables);
            let other_tag = if is_source {
                tr("目标", "Target")
            } else {
                tr("基准", "Source")
            };
            let tbl_opts: Vec<_> = if self.data.open_dropdown == Some(tbl_id_dd) {
                filter_tables(&side.tables, &search_query)
                    .into_iter()
                    .map(|tbl| {
                        let active = side.selected_table.as_ref() == Some(&tbl);
                        let is_other =
                            same_scope && other.selected_table.as_ref() == Some(&tbl);
                        let label = format_table_label(&tbl, multi_schema);
                        let cb: DiffPickerCallback = Box::new(move |app, cx| {
                            app.select_schema_diff_table(is_source, tbl.clone(), cx);
                        });
                        (
                            label,
                            is_other.then(|| other_tag.to_string()),
                            active,
                            cb,
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            };

            let table_trigger = if side.loading_meta {
                tr("正在加载表列表…", "Loading tables…").to_string()
            } else if let Some(ref tbl) = side.selected_table {
                format_table_label(tbl, multi_schema)
            } else {
                tr("暂无可选数据表", "No tables available").to_string()
            };
            let db_trigger = if side.database.is_empty() {
                tr("默认库", "Default DB").to_string()
            } else {
                side.database.clone()
            };
            let db_disabled = side.loading_meta || side.databases.len() <= 1;

            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(div().text_size(t.fs_xs()).text_color(t.text_3).child(title))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().flex_1().min_w_0().child(self.render_schema_diff_searchable_select(
                            st,
                            conn_id_dd,
                            side.conn_name.clone(),
                            tr("没有匹配的连接", "No matching connections"),
                            true,
                            st.connections.len() <= 1,
                            conn_opts,
                            t,
                            cx,
                        )))
                        .child(div().flex_1().min_w_0().child(self.render_schema_diff_searchable_select(
                            st,
                            db_id_dd,
                            db_trigger,
                            tr("没有匹配的数据库", "No matching databases"),
                            true,
                            db_disabled,
                            db_opts,
                            t,
                            cx,
                        ))),
                )
                .child(self.render_schema_diff_searchable_select(
                    st,
                    tbl_id_dd,
                    table_trigger,
                    tr("没有匹配的数据表", "No matching tables"),
                    false,
                    side.loading_meta || side.tables.is_empty(),
                    tbl_opts,
                    t,
                    cx,
                ))
                .when_some(side.meta_error.as_ref(), |d, err| {
                    d.child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.red)
                            .truncate()
                            .child(err.clone()),
                    )
                })
            .into_any_element()
    }
}
