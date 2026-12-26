use super::*;

impl VeloDbApp {
    pub(super) fn render_db_dropdown_popover(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
                let db_query = self.db_search_input.read(cx).value();
                let mut filtered_dbs: Vec<&String> = self
                    .data
                    .databases
                    .iter()
                    .filter(|db| matches_search_query("", db, &db_query))
                    .collect();
                if !db_query.trim().is_empty() {
                    filtered_dbs.sort_by_key(|db| search_match_rank("", db, &db_query));
                }
                let total_dbs = self.data.databases.len();
                    deferred(
                        div()
                            .id("db-dropdown-overlay")
                            .absolute()
                            .top(t.control_h() + px(panel::SIDEBAR_HEADER_H + 15.0))
                            .left(px(14.0))
                            .right(px(6.0))
                            .flex()
                            .flex_col()
                            .occlude()
                            .rounded(px(14.0))
                            .bg(t.popover_bg())
                            .border_1()
                            .border_color(t.glass_rim_strong())
                            .shadow(t.glass_shadow())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .when(total_dbs > 0, |pop| {
                                pop.child(
                                    div()
                                        .px(px(8.0))
                                        .py(px(6.0))
                                        .border_b_1()
                                        .border_color(t.border)
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(hgi("search", 12.0, t.text_3))
                                        .child(
                                            div().flex_1().min_w_0().child(
                                                Input::new(&self.db_search_input)
                                                    .appearance(false)
                                                    .cleanable(true)
                                                    .px_0()
                                                    .py_0()
                                                    .h(px(22.0))
                                                    .text_size(t.fs_sm()),
                                            ),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .id("db-dropdown-scroll")
                                    .w_full()
                                    .h_auto()
                                    .min_w_0()
                                    .max_h(px(260.0))
                                    .overflow_y_scrollbar()
                                    .p(px(4.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .when(total_dbs == 0, |d| {
                                        d.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(10.0))
                                                .text_center()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child(tr("暂无可选数据库", "No databases available")),
                                        )
                                    })
                                    .when(total_dbs > 0 && filtered_dbs.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(10.0))
                                                .text_center()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child(tr("没有匹配的数据库", "No matching databases")),
                                        )
                                    })
                                    .children(filtered_dbs.into_iter().enumerate().map(
                                        |(i, db_name)| {
                                            let is_cur = db_name == &self.data.current_db;
                                            let target_db = db_name.clone();
                                            div()
                                                .id(("db-opt", i))
                                                .w_full()
                                                .min_w_0()
                                                .px(px(9.0))
                                                .py(px(6.0))
                                                .rounded(px(8.0))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(6.0))
                                                .text_size(t.fs_md())
                                                .cursor_pointer()
                                                .bg(if is_cur {
                                                    t.accent_soft
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .text_color(if is_cur {
                                                    t.accent
                                                } else {
                                                    t.text_1
                                                })
                                                .font_weight(if is_cur {
                                                    gpui::FontWeight::SEMIBOLD
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.switch_database(
                                                            target_db.clone(),
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                .tooltip({
                                                    let db_tip = db_name.clone();
                                                    let tip_theme = *t;
                                                    move |window, cx| {
                                                        build_sidebar_tooltip(
                                                            db_tip.clone(),
                                                            tip_theme,
                                                            window,
                                                            cx,
                                                        )
                                                    }
                                                })
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .child(hgi(
                                                                    "database",
                                                                    12.0,
                                                                    if is_cur {
                                                                        t.accent
                                                                    } else {
                                                                        t.text_3
                                                                    },
                                                                )),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(db_name.clone()),
                                                        ),
                                                )
                                                .when(is_cur, |d| {
                                                    d.child(
                                                        div()
                                                            .text_size(t.fs_xs())
                                                            .flex_shrink_0()
                                                            .child(tr("当前", "Current")),
                                                    )
                                                })
                                        },
                                    )),
                            )
                            .when(!self.active_driver().uses_json(), |d| {
                                let can_create_db = self.active_driver().supports_ddl()
                                    && self.active_driver().can_switch_database()
                                    && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
                                d.child(div().h(px(1.0)).bg(t.border).mx(px(4.0))).child(
                                    div()
                                        .p(px(4.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .when(can_create_db, |col| {
                                            col.child(
                                                div()
                                                    .id("sb-create-database")
                                                    .px(px(8.0))
                                                    .py(px(6.0))
                                                    .rounded(px(5.0))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .text_size(t.fs_md())
                                                    .text_color(t.accent)
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.surface_2))
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.open_create_database_modal(
                                                                window, cx,
                                                            );
                                                        }),
                                                    )
                                                    .child(hgi("plus", 12.0, t.accent))
                                                    .child(tr("新建数据库…", "New Database…")),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id("sb-dump-export")
                                                .px(px(9.0))
                                                .py(px(6.0))
                                                .rounded(px(8.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_1)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.open_db_dump_modal(
                                                            crate::ui::state::DbDumpMode::Export,
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .child(hgi("download", 12.0, t.text_2))
                                                .child(tr("备份导出 (.sql)…", "Export Dump (.sql)…")),
                                        )
                                        .child(
                                            div()
                                                .id("sb-dump-import")
                                                .px(px(9.0))
                                                .py(px(6.0))
                                                .rounded(px(8.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_1)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.open_db_dump_modal(
                                                            crate::ui::state::DbDumpMode::ImportScript,
                                                            window,
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .child(hgi("upload", 12.0, t.text_2))
                                                .child(tr("导入 SQL 脚本…", "Import SQL Script…")),
                                        ),
                                )
                            }),
                    )
                    .with_priority(10)
                    .into_any_element()
    }

    pub(super) fn render_schema_dropdown_popover(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
                let sch_query = self.schema_search_input.read(cx).value();
                let mut filtered_schemas: Vec<&String> = self
                    .data
                    .schemas
                    .iter()
                    .filter(|sch| matches_search_query("", sch, &sch_query))
                    .collect();
                if !sch_query.trim().is_empty() {
                    filtered_schemas.sort_by_key(|sch| search_match_rank("", sch, &sch_query));
                }
                    deferred(
                        div()
                            .id("schema-dropdown-overlay")
                            .absolute()
                            .top(t.control_h() + t.control_h() + px(panel::SIDEBAR_HEADER_H + 23.0))
                            .left(px(14.0))
                            .right(px(6.0))
                            .flex()
                            .flex_col()
                            .occlude()
                            .rounded(px(14.0))
                            .bg(t.popover_bg())
                            .border_1()
                            .border_color(t.glass_rim_strong())
                            .shadow(t.glass_shadow())
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .border_b_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(hgi("search", 12.0, t.text_3))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            Input::new(&self.schema_search_input)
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
                                    .id("schema-dropdown-scroll")
                                    .w_full()
                                    .h_auto()
                                    .min_w_0()
                                    .max_h(px(240.0))
                                    .overflow_y_scrollbar()
                                    .p(px(4.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .when(filtered_schemas.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(10.0))
                                                .text_center()
                                                .text_size(t.fs_sm())
                                                .text_color(t.text_3)
                                                .child(tr("没有匹配的 Schema", "No matching schemas")),
                                        )
                                    })
                                    .children(filtered_schemas.into_iter().enumerate().map(
                                        |(i, sch_name)| {
                                            let is_cur = sch_name == &self.data.current_schema;
                                            let target_sch = sch_name.clone();
                                            div()
                                                .id(("sch-opt", i))
                                                .w_full()
                                                .min_w_0()
                                                .px(px(9.0))
                                                .py(px(6.0))
                                                .rounded(px(8.0))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(6.0))
                                                .text_size(t.fs_md())
                                                .cursor_pointer()
                                                .bg(if is_cur {
                                                    t.accent_soft
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .text_color(if is_cur {
                                                    t.accent
                                                } else {
                                                    t.text_1
                                                })
                                                .font_weight(if is_cur {
                                                    gpui::FontWeight::SEMIBOLD
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        this.refresh_schema(
                                                            target_sch.clone(),
                                                            cx,
                                                        );
                                                    }),
                                                )
                                                .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                                                .tooltip({
                                                    let sch_tip = sch_name.clone();
                                                    let tip_theme = *t;
                                                    move |window, cx| {
                                                        build_sidebar_tooltip(
                                                            sch_tip.clone(),
                                                            tip_theme,
                                                            window,
                                                            cx,
                                                        )
                                                    }
                                                })
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .child(sch_name.clone()),
                                                )
                                                .when(is_cur, |d| {
                                                    d.child(
                                                        div()
                                                            .text_size(t.fs_xs())
                                                            .flex_shrink_0()
                                                            .child(tr("当前", "Current")),
                                                    )
                                                })
                                        },
                                    )),
                            )
                    )
                    .with_priority(10)
                    .into_any_element()
    }
}
