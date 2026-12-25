use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn modal_database_dump(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.db_dump_state.as_ref() else {
            return div().into_any_element();
        };
        let mode = st.mode;
        let busy = st.busy;
        let read_only = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
        let progress_ratio = if st.progress_total > 0 {
            (st.progress_done as f32 / st.progress_total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let tab_btn = |id: &'static str, label: &'static str, tab_mode: DbDumpMode| {
            let active = mode == tab_mode;
            div()
                .id(id)
                .px(px(12.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .cursor_pointer()
                .bg(if active { t.accent_soft } else { t.surface_1 })
                .border_1()
                .border_color(if active { t.accent } else { t.border })
                .text_size(t.fs_sm())
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .text_color(if active { t.accent } else { t.text_2 })
                .hover(|s| s.border_color(t.border_strong))
                .when(!busy, |d| {
                    d.on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(st) = this.db_dump_state.as_mut() {
                            st.mode = tab_mode;
                            st.error = None;
                            st.status_message = None;
                        }
                        cx.notify();
                    }))
                })
                .child(label)
        };

        let content = match mode {
            DbDumpMode::Export => {
                let query = st.table_search_input.read(cx).value();
                let mut filtered: Vec<(String, String)> = st
                    .tables
                    .iter()
                    .filter(|(sch, tbl)| matches_search_query(sch, tbl, &query))
                    .cloned()
                    .collect();
                // Exact table matches surface first when filtering.
                if !query.trim().is_empty() {
                    filtered.sort_by_key(|(sch, tbl)| search_match_rank(sch, tbl, &query));
                }
                let total_tables = st.tables.len();
                let selected_count = st.selected_tables.len();
                let filtered_all = filtered.clone();
                let filtered_none = filtered.clone();
                let multi_schema = st
                    .tables
                    .first()
                    .is_some_and(|first| st.tables.iter().any(|(s, _)| s != &first.0));

                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .flex_1()
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(hgi("search", 12.0, t.text_3))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            Input::new(&st.table_search_input)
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
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tf!(
                                        "已选 {selected_count} / {total_tables} 张表",
                                        "Selected {selected_count} / {total_tables}"
                                    )),
                            )
                            .child(
                                div()
                                    .id("dump-sel-all")
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            for tbl in &filtered_all {
                                                st.selected_tables.insert(tbl.clone());
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr("全选", "All")),
                            )
                            .child(
                                div()
                                    .id("dump-sel-none")
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            for tbl in &filtered_none {
                                                st.selected_tables.remove(tbl);
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr("清空", "None")),
                            ),
                    )
                    .child(
                        div()
                            .id("dump-tables-scroll")
                            .h(px(210.0))
                            .rounded(px(7.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .overflow_y_scrollbar()
                            .p(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .when(filtered.is_empty(), |d| {
                                d.child(
                                    div()
                                        .py(px(20.0))
                                        .text_center()
                                        .text_size(t.fs_sm())
                                        .text_color(t.text_3)
                                        .child(tr("没有匹配的数据表", "No matching tables")),
                                )
                            })
                            .children(filtered.into_iter().enumerate().map(|(i, tbl)| {
                                let checked = st.selected_tables.contains(&tbl);
                                let label = if multi_schema && !tbl.0.is_empty() {
                                    format!("{}.{}", tbl.0, tbl.1)
                                } else {
                                    tbl.1.clone()
                                };
                                checkbox_row(
                                    ("dump-tbl", i),
                                    label.clone(),
                                    checked,
                                    checkbox_size(t),
                                    t,
                                    cx.listener(move |this, &next_checked, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            if next_checked {
                                                st.selected_tables.insert(tbl.clone());
                                            } else {
                                                st.selected_tables.remove(&tbl);
                                            }
                                        }
                                        cx.notify();
                                    }),
                                )
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(5.0))
                                .gap(px(8.0))
                                .text_size(t.fs_sm())
                                .text_color(if checked { t.text_1 } else { t.text_2 })
                                .when(checked, |d| d.bg(t.row_selected))
                                .hover(|s| s.bg(t.surface_2))
                                .child(div().flex_1().min_w_0().truncate().child(label))
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_wrap()
                            .gap(px(10.0))
                            .child(
                                checkbox_control(
                                    "dump-opt-schema",
                                    tr("包含表结构 (DDL)", "Include Schema (DDL)"),
                                    st.include_schema,
                                    t,
                                    cx.listener(|this, &checked, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            st.include_schema = checked;
                                        }
                                        cx.notify();
                                    }),
                                )
                                .text_size(t.fs_xs()),
                            )
                            .child(
                                checkbox_control(
                                    "dump-opt-data",
                                    tr("包含表数据 (INSERT)", "Include Data (INSERT)"),
                                    st.include_data,
                                    t,
                                    cx.listener(|this, &checked, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            st.include_data = checked;
                                        }
                                        cx.notify();
                                    }),
                                )
                                .text_size(t.fs_xs()),
                            )
                            .child(
                                checkbox_control(
                                    "dump-opt-drop",
                                    tr("添加 DROP TABLE IF EXISTS", "Add DROP TABLE IF EXISTS"),
                                    st.include_drop,
                                    t,
                                    cx.listener(|this, &checked, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            st.include_drop = checked;
                                        }
                                        cx.notify();
                                    }),
                                )
                                .text_size(t.fs_xs()),
                            )
                            .child(
                                checkbox_control(
                                    "dump-opt-vbak",
                                    tr(
                                        "压缩归档为 .vbak（Gzip + SHA-256 校验）",
                                        "Archive as .vbak (Gzip + SHA-256)",
                                    ),
                                    st.export_vbak,
                                    t,
                                    cx.listener(|this, &checked, _, cx| {
                                        if let Some(st) = this.db_dump_state.as_mut() {
                                            st.export_vbak = checked;
                                        }
                                        cx.notify();
                                    }),
                                )
                                .text_size(t.fs_xs()),
                            ),
                    )
                    .into_any_element()
            }
            DbDumpMode::ImportScript => {
                let file_label = st
                    .script_path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or_else(|| {
                        tr("尚未选择 .sql / .vbak 备份文件", "No .sql / .vbak file selected")
                    });
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .when(read_only, |d| {
                        d.child(
                            div()
                                .px(px(10.0))
                                .py(px(7.0))
                                .rounded(px(6.0))
                                .bg(t.amber_soft)
                                .text_color(t.amber)
                                .text_size(t.fs_sm())
                                .child(tr(
                                    "当前连接为只读模式，无法导入执行 SQL 脚本。",
                                    "This connection is read-only; SQL scripts cannot be imported.",
                                )),
                        )
                    })
                    .child(
                        div()
                            .p(px(12.0))
                            .rounded(px(8.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(3.0))
                                    .child(
                                        div()
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .truncate()
                                            .child(file_label.to_string()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.fs_xs())
                                            .text_color(t.text_3)
                                            .child(if st.script_statements.is_empty() {
                                                tr(
                                                    "支持标准 .sql 文件与带 SHA-256 校验的 .vbak 压缩备份容器",
                                                    "Supports standard .sql scripts and SHA-256 verified .vbak backup archives",
                                                )
                                                .to_string()
                                            } else {
                                                let count = st.script_statements.len();
                                                tf!(
                                                    "已解析出 {count} 条可执行 SQL 语句",
                                                    "Parsed {count} executable SQL statements"
                                                )
                                            }),
                                    ),
                            )
                            .child(
                                dialog_button(
                                    "dump-pick-sql",
                                    tr("选择 .sql / .vbak", "Choose .sql / .vbak"),
                                    false,
                                    t,
                                )
                                    .when(busy, |b| b.opacity(0.45))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if !this
                                            .db_dump_state
                                            .as_ref()
                                            .is_some_and(|s| s.busy)
                                        {
                                            this.pick_sql_script_for_import(cx);
                                        }
                                    })),
                            ),
                    )
                    .when(!st.script_preview.is_empty(), |d| {
                        d.child(
                            div()
                                .max_h(px(150.0))
                                .overflow_y_scrollbar()
                                .p(px(10.0))
                                .rounded(px(6.0))
                                .bg(t.surface_1)
                                .border_1()
                                .border_color(t.border)
                                .text_size(t.fs_xs())
                                .text_color(t.text_2)
                                .child(st.script_preview.clone()),
                        )
                    })
                    .child(
                        div().flex().items_center().gap(px(8.0)).child(
                            checkbox_control(
                                "dump-opt-continue",
                                tr("遇错继续执行后续语句", "Continue on error"),
                                st.continue_on_error,
                                t,
                                cx.listener(|this, &checked, _, cx| {
                                    if let Some(st) = this.db_dump_state.as_mut() {
                                        st.continue_on_error = checked;
                                    }
                                    cx.notify();
                                }),
                            )
                            .text_size(t.fs_xs()),
                        ),
                    )
                    .into_any_element()
            }
        };

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(tab_btn(
                        "dump-tab-export",
                        tr("导出 SQL Dump", "Export SQL Dump"),
                        DbDumpMode::Export,
                    ))
                    .child(tab_btn(
                        "dump-tab-import",
                        tr("导入执行 .sql 脚本", "Import .sql Script"),
                        DbDumpMode::ImportScript,
                    )),
            )
            .child(content)
            .when(st.busy || st.progress_done > 0, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_2)
                                .child(st.progress_label.clone()),
                        )
                        .child(
                            div()
                                .w_full()
                                .h(px(4.0))
                                .rounded(px(2.0))
                                .bg(t.surface_2)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(progress_ratio))
                                        .bg(t.accent),
                                ),
                        ),
                )
            })
            .when_some(st.status_message.as_ref(), |d, msg| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(t.green_soft)
                        .border_1()
                        .border_color(with_alpha(t.green, 0.3))
                        .text_color(t.green)
                        .text_size(t.fs_sm())
                        .child(msg.clone()),
                )
            })
            .when_some(st.error.as_ref(), |d, err| {
                d.child(alert_banner(true, err.clone(), t))
            })
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("dump-close", tr("关闭", "Close"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.cancel_db_dump(cx);
                        this.data.active_modal = ActiveModal::None;
                        this.db_dump_state = None;
                        cx.notify();
                    },
                )),
            )
            .when(busy, |d| {
                d.child(
                    div()
                        .id("dump-stop")
                        .min_w(px(76.0))
                        .h(px(t.font_size + 23.0))
                        .px(px(16.0))
                        .rounded(px(8.0))
                        .bg(t.red)
                        .text_color(gpui::white())
                        .text_size(t.fs_lg())
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(|s| s.opacity(0.88))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_db_dump(cx);
                        }))
                        .child(tr("停止", "Stop")),
                )
            })
            .when(!busy && mode == DbDumpMode::Export, |d| {
                let btn_lbl = if st.export_vbak {
                    tr("导出为 .vbak", "Export .vbak")
                } else {
                    tr("导出为 .sql", "Export .sql")
                };
                d.child(
                    dialog_button("dump-start-export", btn_lbl, true, t)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.start_sql_dump_export(cx);
                        })),
                )
            })
            .when(!busy && mode == DbDumpMode::ImportScript && !read_only, |d| {
                d.child(
                    dialog_button(
                        "dump-start-import",
                        tr("开始导入执行", "Run Import"),
                        true,
                        t,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.start_sql_script_import(cx);
                    })),
                )
            })
            .into_any_element();

        let cur_db = &self.data.current_db;
        self.modal_shell(
            "db-dump-modal",
            660.0,
            tf!(
                "数据库 SQL 备份与导入（{cur_db}）",
                "SQL Backup & Restore ({cur_db})"
            ),
            body,
            Some(footer),
            t,
            cx,
        )
    }
}
