use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn modal_schema_diff(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.schema_diff_state.as_ref() else {
            return div().into_any_element();
        };
        let active_conn_id = self
            .data
            .active_conn
            .as_ref()
            .map(|c| c.id.as_str())
            .unwrap_or("");
        let target_is_other_conn = st.target.conn_id != active_conn_id;
        let target_is_other_db = target_is_other_conn || st.target.database != self.data.current_db;
        let decorated_sql = if st.migration_sql.is_empty() {
            String::new()
        } else if target_is_other_db {
            let conn_n = &st.target.conn_name;
            let db_n = &st.target.database;
            let mig = &st.migration_sql;
            tf!(
                "-- 目标连接: {conn_n} | 目标库: {db_n} | 请确认在目标库中执行\n{mig}",
                "-- Target connection: {conn_n} | Target DB: {db_n} | Ensure you run this on the target database\n{mig}"
            )
        } else {
            st.migration_sql.clone()
        };
        let sql_copy = decorated_sql.clone();
        let sql_open = decorated_sql;
        let search_query = st.search_input.read(cx).value();
        let swap_tip_theme = *t;
        let cross_driver = st.source.driver != st.target.driver;
        let same_scope =
            st.source.conn_id == st.target.conn_id && st.source.database == st.target.database;
        let sides_loading = st.source.loading_meta || st.target.loading_meta;


        let full_db_mode = st.full_db_mode;
        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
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
                                    .id("sd-mode-single")
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_xs())
                                    .cursor_pointer()
                                    .bg(if !full_db_mode {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if !full_db_mode { t.text_1 } else { t.text_3 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(st) = this.schema_diff_state.as_mut() {
                                            if st.full_db_mode {
                                                st.full_db_mode = false;
                                                this.run_schema_diff(cx);
                                            }
                                        }
                                    }))
                                    .child(tr("单表对比", "Single Table")),
                            )
                            .child(
                                div()
                                    .id("sd-mode-full-db")
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_xs())
                                    .cursor_pointer()
                                    .bg(if full_db_mode {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if full_db_mode { t.text_1 } else { t.text_3 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(st) = this.schema_diff_state.as_mut() {
                                            if !st.full_db_mode {
                                                st.full_db_mode = true;
                                                this.run_schema_diff(cx);
                                            }
                                        }
                                    }))
                                    .child(tr("整库对比 (All Tables)", "Full Database")),
                            ),
                    )
                    .when(full_db_mode, |d| {
                        let added = st
                            .db_tables
                            .iter()
                            .filter(|e| e.status == DbTableDiffStatus::Added)
                            .count();
                        let changed = st
                            .db_tables
                            .iter()
                            .filter(|e| e.status == DbTableDiffStatus::Changed)
                            .count();
                        let removed = st
                            .db_tables
                            .iter()
                            .filter(|e| e.status == DbTableDiffStatus::Removed)
                            .count();
                        let unchanged = st
                            .db_tables
                            .iter()
                            .filter(|e| e.status == DbTableDiffStatus::Unchanged)
                            .count();
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(t.fs_xs())
                                .child(
                                    div()
                                        .text_color(t.green)
                                        .child(tf!("+ 新增 {added}", "+ Added {added}")),
                                )
                                .child(
                                    div()
                                        .text_color(t.amber)
                                        .child(tf!("~ 变更 {changed}", "~ Changed {changed}")),
                                )
                                .child(
                                    div()
                                        .text_color(t.red)
                                        .child(tf!("- 缺失 {removed}", "- Removed {removed}")),
                                )
                                .child(
                                    div()
                                        .id("sd-toggle-unchanged")
                                        .text_color(t.text_3)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(t.text_1))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(st) = this.schema_diff_state.as_mut() {
                                                st.show_unchanged_tables =
                                                    !st.show_unchanged_tables;
                                            }
                                            cx.notify();
                                        }))
                                        .child({
                                            let toggle = if st.show_unchanged_tables {
                                                tr("隐藏", "Hide")
                                            } else {
                                                tr("展开", "Show")
                                            };
                                            tf!(
                                                "= 一致 {unchanged} ({toggle})",
                                                "= Same {unchanged} ({toggle})"
                                            )
                                        }),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(8.0))
                    .child(self.render_schema_diff_side_panel(
                        st,
                        if full_db_mode {
                            tr("基准库 (Source)", "Source Database")
                        } else {
                            tr("基准表 (Source)", "Source Table")
                        },
                        &st.source,
                        &st.target,
                        true,
                        &search_query,
                        same_scope,
                        t,
                        cx,
                    ))
                    .child(
                        div()
                            .id("sd-swap")
                            .h(t.control_h())
                            .px(px(6.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(t.text_3)
                            .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                            .tooltip(move |window, cx| {
                                build_sidebar_tooltip(
                                    tr("交换基准表与目标表", "Swap source and target").to_string(),
                                    swap_tip_theme,
                                    window,
                                    cx,
                                )
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if sides_loading {
                                    return;
                                }
                                this.data.open_dropdown = None;
                                if let Some(st) = this.schema_diff_state.as_mut() {
                                    if st.source.loading_meta || st.target.loading_meta {
                                        return;
                                    }
                                    std::mem::swap(&mut st.source, &mut st.target);
                                }
                                this.run_schema_diff(cx);
                            }))
                            .child("→"),
                    )
                    .child(self.render_schema_diff_side_panel(
                        st,
                        if full_db_mode {
                            tr("目标库 (Target)", "Target Database")
                        } else {
                            tr("目标表 (Target)", "Target Table")
                        },
                        &st.target,
                        &st.source,
                        false,
                        &search_query,
                        same_scope,
                        t,
                        cx,
                    )),
            )
            .when(target_is_other_conn, |d| {
                let conn_n = &st.target.conn_name;
                let db_n = &st.target.database;
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(t.amber_soft)
                        .text_color(t.amber)
                        .text_size(t.fs_xs())
                        .child(tf!(
                            "目标表位于另一连接「{conn_n}」（库：{db_n}），请复制迁移 SQL 后在目标连接窗口中执行，避免误改当前连接。",
                            "Target belongs to another connection \"{conn_n}\" (DB: {db_n}). Copy the migration SQL and run it in the target connection."
                        )),
                )
            })
            .when(cross_driver, |d| {
                let src_drv = st.source.driver.display_name();
                let dst_drv = st.target.driver.display_name();
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(t.amber_soft)
                        .text_color(t.amber)
                        .text_size(t.fs_xs())
                        .child(tf!(
                            "跨数据库类型对比（{src_drv} → {dst_drv}），迁移 SQL 按目标方言生成，请核对数据类型兼容性。",
                            "Cross-engine diff ({src_drv} → {dst_drv}). Migration SQL uses target dialect; review data type compatibility."
                        )),
                )
            })
            .when_some(st.error.as_ref(), |d, err| {
                d.child(alert_banner(true, err.clone(), t))
            })
            .child(if full_db_mode {
                let selected_idx = st.selected_db_table;
                let selected_entry = selected_idx.and_then(|idx| st.db_tables.get(idx));
                let show_unchanged = st.show_unchanged_tables;
                div()
                    .h(px(210.0))
                    .flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("sd-full-db-tree")
                            .w(px(240.0))
                            .flex_shrink_0()
                            .h_full()
                            .rounded(px(7.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .overflow_y_scrollbar()
                            .p(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .when(st.busy, |d| {
                                d.child(
                                    div()
                                        .text_size(t.fs_sm())
                                        .text_color(t.text_3)
                                        .child(tr(
                                            "正在并发拉取整库表结构…",
                                            "Loading database schemas…",
                                        )),
                                )
                            })
                            .children(st.db_tables.iter().enumerate().filter_map(|(i, e)| {
                                if !show_unchanged && e.status == DbTableDiffStatus::Unchanged {
                                    return None;
                                }
                                let (sym, col) = match e.status {
                                    DbTableDiffStatus::Added => ("+", t.green),
                                    DbTableDiffStatus::Changed => ("~", t.amber),
                                    DbTableDiffStatus::Removed => ("-", t.red),
                                    DbTableDiffStatus::Unchanged => ("=", t.text_3),
                                };
                                let is_sel = selected_idx == Some(i);
                                let can_check = e.status != DbTableDiffStatus::Unchanged;
                                Some(
                                    div()
                                        .id(("sd-db-tbl", i))
                                        .px(px(6.0))
                                        .py(px(4.0))
                                        .rounded(px(5.0))
                                        .bg(if is_sel { t.accent_soft } else { t.panel_bg })
                                        .border_1()
                                        .border_color(if is_sel { t.accent } else { t.border })
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(st) = this.schema_diff_state.as_mut() {
                                                st.selected_db_table = Some(i);
                                            }
                                            cx.notify();
                                        }))
                                        .when(can_check, |row| {
                                            row.child(checkbox_control(
                                                ("sd-db-chk", i),
                                                "",
                                                e.checked,
                                                t,
                                                cx.listener(move |this, checked: &bool, _, cx| {
                                                    if let Some(st) =
                                                        this.schema_diff_state.as_mut()
                                                    {
                                                        if let Some(ent) = st.db_tables.get_mut(i) {
                                                            ent.checked = *checked;
                                                        }
                                                        st.migration_sql =
                                                            build_database_migration_sql(
                                                                &st.db_tables,
                                                                st.target.driver,
                                                            );
                                                    }
                                                    cx.notify();
                                                }),
                                            ))
                                        })
                                        .child(
                                            div()
                                                .text_size(t.fs_xs())
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(col)
                                                .child(sym),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_1)
                                                .child(e.table.clone()),
                                        ),
                                )
                            })),
                    )
                    .child(
                        div()
                            .id("sd-full-db-detail")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded(px(7.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .overflow_y_scrollbar()
                            .p(px(8.0))
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .when_some(selected_entry, |d, entry| {
                                if entry.items.is_empty() {
                                    let tbl_n = &entry.table;
                                    d.child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.green)
                                            .child(tf!(
                                                "✓ 表 {tbl_n} 在两侧库中结构完全一致",
                                                "✓ Table {tbl_n} is identical in both databases"
                                            )),
                                    )
                                } else {
                                    d.children(entry.items.iter().enumerate().map(|(i, item)| {
                                        let (badge, bg, fg) = match item.kind {
                                            SchemaDiffKind::Added => {
                                                (tr("+ 新增", "+ Add"), t.green_soft, t.green)
                                            }
                                            SchemaDiffKind::Removed => {
                                                (tr("- 删除", "- Drop"), t.red_soft, t.red)
                                            }
                                            SchemaDiffKind::Changed => {
                                                (tr("~ 变更", "~ Alter"), t.amber_soft, t.amber)
                                            }
                                        };
                                        div()
                                            .id(("sd-db-item", i))
                                            .px(px(8.0))
                                            .py(px(5.0))
                                            .rounded(px(5.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border)
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .text_size(t.fs_sm())
                                            .child(
                                                div()
                                                    .px(px(6.0))
                                                    .py(px(1.0))
                                                    .rounded(px(4.0))
                                                    .bg(bg)
                                                    .text_color(fg)
                                                    .text_size(t.fs_xs())
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .child(badge),
                                            )
                                            .child(
                                                div()
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .child(item.category),
                                            )
                                            .child(
                                                div()
                                                    .font_weight(gpui::FontWeight::MEDIUM)
                                                    .text_color(t.text_1)
                                                    .child(item.name.clone()),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .child(item.detail.clone()),
                                            )
                                    }))
                                }
                            }),
                    )
                    .into_any_element()
            } else {
                div()
                    .h(px(180.0))
                    .rounded(px(7.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .overflow_y_scrollbar()
                    .p(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .when(st.busy, |d| {
                        d.child(
                            div()
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .child(tr("正在对比表结构…", "Comparing schemas…")),
                        )
                    })
                    .when(!st.busy && st.compared && st.items.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(t.fs_sm())
                                .text_color(t.green)
                                .child(tr(
                                    "✓ 两张表的列、索引、外键与注释完全一致",
                                    "✓ Columns, indexes, foreign keys, and comments are identical",
                                )),
                        )
                    })
                    .children(st.items.iter().enumerate().map(|(i, item)| {
                        let (badge, bg, fg) = match item.kind {
                            SchemaDiffKind::Added => (tr("+ 新增", "+ Add"), t.green_soft, t.green),
                            SchemaDiffKind::Removed => (tr("- 删除", "- Drop"), t.red_soft, t.red),
                            SchemaDiffKind::Changed => {
                                (tr("~ 变更", "~ Alter"), t.amber_soft, t.amber)
                            }
                        };
                        div()
                            .id(("sd-item", i))
                            .px(px(8.0))
                            .py(px(5.0))
                            .rounded(px(5.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(t.fs_sm())
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(bg)
                                    .text_color(fg)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(badge),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(item.category),
                            )
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(t.text_1)
                                    .child(item.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .child(item.detail.clone()),
                            )
                    }))
                    .into_any_element()
            })
            .when(!st.migration_sql.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(tr(
                                    "生成的迁移 SQL（将目标表同步为基准表结构）",
                                    "Generated Migration SQL (syncs target to match source)",
                                )),
                        )
                        .child(
                            div()
                                .max_h(px(130.0))
                                .overflow_y_scrollbar()
                                .p(px(10.0))
                                .rounded(px(6.0))
                                .bg(t.surface_1)
                                .border_1()
                                .border_color(t.border)
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_size(t.fs_xs())
                                .text_color(t.text_1)
                                .child(highlight_sql_styled_text(
                                    st.migration_sql.clone(),
                                    cx.theme().highlight_theme.as_ref(),
                                )),
                        ),
                )
            })
            .into_any_element();

        let has_sql = !st.migration_sql.is_empty();
        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(div().when(has_sql, |d| {
                d.child(
                    dialog_button("sd-copy-sql", tr("复制 SQL", "Copy SQL"), false, t).on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                sql_copy.clone(),
                            ));
                            this.show_toast(
                                tr("已复制迁移 SQL", "Migration SQL copied"),
                                cx,
                            );
                        }),
                    ),
                )
            }))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        dialog_button("sd-close", tr("关闭", "Close"), false, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.data.open_dropdown = None;
                                this.data.active_modal = ActiveModal::None;
                                this.schema_diff_state = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .when(has_sql && !target_is_other_conn, |d| {
                        d.child(
                            dialog_button(
                                "sd-open-sql",
                                tr("在 SQL 工作台打开", "Open in SQL Tab"),
                                true,
                                t,
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.data.open_dropdown = None;
                                this.data.active_modal = ActiveModal::None;
                                this.schema_diff_state = None;
                                this.add_sql_tab_with_sql(sql_open.clone(), window, cx);
                            })),
                        )
                    }),
            )
            .into_any_element();

        self.modal_shell(
            "schema-diff-modal",
            760.0,
            tr("表结构差异对比 (Schema Diff)", "Schema Diff").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }
}

