use super::*;

impl VeloDbApp {
    pub(super) fn modal_execution_log(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let query = self.exec_log_search_input.read(cx).value();
        let q_lower = query.trim().to_ascii_lowercase();
        let conn_filter = self.data.exec_log_conn_filter.clone();
        let source_filter = self.data.exec_log_source_filter;
        let only_errors = self.data.exec_log_only_errors;
        let expanded_idx = self.data.exec_log_expanded_idx;
        let total_logs = self.data.execution_logs.len();

        // Build deduplicated connection choices: active connection first, then saved connections, then any historical connection seen in logs.
        let mut conn_choices: Vec<(Option<String>, String, bool)> = Vec::new();
        let mut push_conn = |id: Option<String>, name: String, is_active: bool| {
            let exists = conn_choices.iter().any(|(cid, cname, _)| match (&id, cid) {
                (Some(a), Some(b)) => a == b,
                (None, None) => cname == &name,
                _ => false,
            });
            if !exists && !name.is_empty() {
                conn_choices.push((id, name, is_active));
            }
        };
        if self.data.is_connected {
            if let Some(c) = &self.data.active_conn {
                push_conn(Some(c.id.clone()), c.name.clone(), true);
            }
        }
        for c in &self.data.connections {
            push_conn(Some(c.id.clone()), c.name.clone(), false);
        }
        for entry in &self.data.execution_logs {
            if let Some(cname) = &entry.conn_name {
                push_conn(entry.conn_id.clone(), cname.clone(), false);
            }
        }

        let current_conn_label = match &conn_filter {
            ExecutionLogConnFilter::All => tr("全部连接", "All Connections").to_string(),
            ExecutionLogConnFilter::Connection { id, name } => {
                let is_active = self.data.is_connected
                    && self
                        .data
                        .active_conn
                        .as_ref()
                        .is_some_and(|c| id.as_deref() == Some(c.id.as_str()));
                if is_active {
                    tf!("{name} (当前)", "{name} (Current)")
                } else {
                    name.clone()
                }
            }
        };

        let mut conn_options: Vec<SelectDropdownOption<String>> =
            Vec::with_capacity(conn_choices.len() + 1);
        conn_options.push((
            tr("全部连接", "All Connections").to_string(),
            matches!(conn_filter, ExecutionLogConnFilter::All),
            Box::new(cx.listener(|this, _, _, cx| {
                this.data.exec_log_conn_filter = ExecutionLogConnFilter::All;
                this.data.exec_log_source_filter = ExecutionLogSourceFilter::All;
                this.data.exec_log_expanded_idx = None;
                this.data.open_dropdown = None;
                cx.notify();
            })),
        ));
        for (cid, cname, is_active) in conn_choices {
            let selected = match &conn_filter {
                ExecutionLogConnFilter::Connection { id, name } => {
                    (cid.is_some() && id.as_deref() == cid.as_deref())
                        || (cid.is_none() && id.is_none() && name == &cname)
                }
                ExecutionLogConnFilter::All => false,
            };
            let label = if is_active {
                tf!("{cname} (当前)", "{cname} (Current)")
            } else {
                cname.clone()
            };
            conn_options.push((
                label,
                selected,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.exec_log_conn_filter = ExecutionLogConnFilter::Connection {
                        id: cid.clone(),
                        name: cname.clone(),
                    };
                    this.data.exec_log_source_filter = ExecutionLogSourceFilter::All;
                    this.data.exec_log_expanded_idx = None;
                    this.data.open_dropdown = None;
                    cx.notify();
                })),
            ));
        }

        let filtered: Vec<&crate::config::ExecutionLogEntry> = self
            .data
            .execution_logs
            .iter()
            .filter(|entry| {
                let conn_ok = conn_filter.matches(entry);
                let src_ok = source_filter.matches(entry.source);
                let err_ok = !only_errors || entry.is_error;
                let text_ok = q_lower.is_empty()
                    || entry.sql.to_ascii_lowercase().contains(&q_lower)
                    || entry.timestamp.to_ascii_lowercase().contains(&q_lower)
                    || entry.source.label().to_ascii_lowercase().contains(&q_lower)
                    || entry
                        .conn_name
                        .as_deref()
                        .is_some_and(|n| n.to_ascii_lowercase().contains(&q_lower))
                    || entry
                        .database
                        .as_deref()
                        .is_some_and(|d| d.to_ascii_lowercase().contains(&q_lower))
                    || entry
                        .error_message
                        .as_deref()
                        .is_some_and(|e| e.to_ascii_lowercase().contains(&q_lower));
                conn_ok && src_ok && err_ok && text_ok
            })
            .collect();

        let conn_dropdown = self.select_dropdown(
            "exec-log-conn-dd",
            current_conn_label,
            false,
            conn_options,
            t,
            cx,
        );

        let source_pill = |id: &'static str,
                           label: &'static str,
                           target: ExecutionLogSourceFilter| {
            let active = source_filter == target;
            div()
                .id(id)
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .text_size(t.fs_xs())
                .cursor_pointer()
                .bg(if active { t.accent_soft } else { t.surface_1 })
                .border_1()
                .border_color(if active { t.accent } else { t.border })
                .text_color(if active { t.accent } else { t.text_2 })
                .font_weight(if active {
                    gpui::FontWeight::SEMIBOLD
                } else {
                    gpui::FontWeight::NORMAL
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.data.exec_log_source_filter = target;
                    this.data.exec_log_expanded_idx = None;
                    cx.notify();
                }))
                .child(label)
        };

        let conn_has_logs = self
            .data
            .execution_logs
            .iter()
            .any(|entry| conn_filter.matches(entry));
        let source_candidates: [(&'static str, &'static str, ExecutionLogSourceFilter); 6] = [
            (
                "exec-src-sql",
                tr("SQL 工作台", "SQL Workbench"),
                ExecutionLogSourceFilter::SqlWorkbench,
            ),
            (
                "exec-src-grid",
                tr("网格提交", "Grid Commit"),
                ExecutionLogSourceFilter::GridCommit,
            ),
            (
                "exec-src-ddl",
                tr("结构 / 库表", "DDL / Admin"),
                ExecutionLogSourceFilter::DdlAndAdmin,
            ),
            (
                "exec-src-import",
                tr("导入 / 还原", "Import / Restore"),
                ExecutionLogSourceFilter::ImportAndRestore,
            ),
            ("exec-src-nosql", "Redis / Mongo", ExecutionLogSourceFilter::NoSql),
            ("exec-src-mcp", "MCP", ExecutionLogSourceFilter::Mcp),
        ];
        let visible_sources: Vec<(&'static str, &'static str, ExecutionLogSourceFilter)> =
            source_candidates
                .into_iter()
                .filter(|(_, _, target)| {
                    source_filter == *target
                        || self
                            .data
                            .execution_logs
                            .iter()
                            .any(|entry| conn_filter.matches(entry) && target.matches(entry.source))
                })
                .collect();

        let shown_count = filtered.len();
        let can_open_sql = self.data.is_connected;

        let body = div()
            .p(px(16.0))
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
                            .min_w(px(180.0))
                            .h(px(30.0))
                            .px(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(hgi("search", 13.0, t.text_3))
                            .child(
                                div().flex_1().min_w_0().child(
                                    Input::new(&self.exec_log_search_input)
                                        .appearance(false)
                                        .cleanable(true)
                                        .px_0()
                                        .py_0()
                                        .h(px(22.0))
                                        .text_size(t.fs_sm()),
                                ),
                            ),
                    )
                    .child(div().w(px(190.0)).flex_shrink_0().child(conn_dropdown))
                    .child(
                        div()
                            .id("exec-log-only-err")
                            .h(px(28.0))
                            .px(px(9.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .text_size(t.fs_xs())
                            .cursor_pointer()
                            .bg(if only_errors { t.red_soft } else { t.surface_1 })
                            .border_1()
                            .border_color(if only_errors { t.red } else { t.border })
                            .text_color(if only_errors { t.red } else { t.text_2 })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.exec_log_only_errors = !this.data.exec_log_only_errors;
                                this.data.exec_log_expanded_idx = None;
                                cx.notify();
                            }))
                            .child(tr("仅报错", "Errors only")),
                    )
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .flex_shrink_0()
                            .child(tf!("{shown_count} / {total_logs} 条", "{shown_count} / {total_logs}")),
                    ),
            )
            .when(conn_has_logs || !visible_sources.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(source_pill(
                            "exec-src-all",
                            tr("全部来源", "All Sources"),
                            ExecutionLogSourceFilter::All,
                        ))
                        .children(visible_sources.into_iter().map(|(id, label, target)| {
                            source_pill(id, label, target)
                        })),
                )
            })
            .child(
                div()
                    .id("exec-log-scroll")
                    .h(px(450.0))
                    .overflow_y_scrollbar()
                    .pr(px(4.0))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .when(filtered.is_empty(), |d| {
                        d.child(
                            div()
                                .py(px(48.0))
                                .text_center()
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .child(if total_logs == 0 {
                                    tr("暂无全局执行日志", "No execution logs yet")
                                } else {
                                    tr("当前筛选条件下没有匹配的执行日志", "No matching execution logs")
                                }),
                        )
                    })
                    .children(filtered.into_iter().enumerate().map(|(i, entry)| {
                        let is_expanded = expanded_idx == Some(i);
                        let sql_copy = entry.sql.clone();
                        let sql_new_tab = entry.sql.clone();
                        let conn_badge = match (&entry.conn_name, &entry.database) {
                            (Some(c), Some(db)) if !db.is_empty() => Some(format!("{c} / {db}")),
                            (Some(c), _) => Some(c.clone()),
                            _ => None,
                        };
                        let source_color = if entry.is_error {
                            t.red
                        } else if entry.source == ExecutionLogSource::GridCommit
                            || entry.source.is_ddl_or_admin()
                        {
                            t.amber
                        } else if entry.source == ExecutionLogSource::Mcp {
                            t.cyan
                        } else {
                            t.accent
                        };
                        div()
                            .id(("exec-log-item", i))
                            .p(px(10.0))
                            .rounded(px(9.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(if is_expanded {
                                t.accent
                            } else if entry.is_error {
                                with_alpha(t.red, 0.4)
                            } else {
                                t.border
                            })
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.accent))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.data.exec_log_expanded_idx =
                                    if this.data.exec_log_expanded_idx == Some(i) {
                                        None
                                    } else {
                                        Some(i)
                                    };
                                cx.notify();
                            }))
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .w(px(7.0))
                                                    .h(px(7.0))
                                                    .rounded_full()
                                                    .flex_shrink_0()
                                                    .bg(if entry.is_error { t.red } else { t.green }),
                                            )
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .truncate()
                                                    .font_family(self.data.settings.font_family.clone())
                                                    .text_size(t.fs_sm())
                                                    .text_color(t.text_1)
                                                    .child(sql_preview(&entry.sql)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(5.0))
                                            .flex_shrink_0()
                                            .child(badge_pill(
                                                entry.source.label(),
                                                with_alpha(source_color, 0.14),
                                                source_color,
                                                t,
                                            ))
                                            .child(muted_badge(entry.elapsed_ms.clone(), t)),
                                    ),
                            )
                            .when(!is_expanded, |d| {
                                d.when_some(entry.error_message.as_ref(), |d2, err| {
                                    d2.child(
                                        div()
                                            .text_size(t.fs_xs())
                                            .text_color(t.red)
                                            .truncate()
                                            .child(err.clone()),
                                    )
                                })
                            })
                            .when(is_expanded, |d| {
                                d.child(
                                    div()
                                        .id(("exec-log-sql-full", i))
                                        .max_h(px(200.0))
                                        .p(px(9.0))
                                        .rounded(px(6.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.border)
                                        .font_family(self.data.settings.font_family.clone())
                                        .text_size(t.fs_xs())
                                        .on_click(cx.listener(|_, _, _, cx| {
                                            cx.stop_propagation();
                                        }))
                                        .overflow_y_scrollbar()
                                        .child(highlight_sql_styled_text(
                                            entry.sql.to_string(),
                                            cx.theme().highlight_theme.as_ref(),
                                        )),
                                )
                                .when_some(entry.error_message.as_ref(), |d2, err| {
                                    d2.child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(6.0))
                                            .rounded(px(6.0))
                                            .bg(t.red_soft)
                                            .text_size(t.fs_xs())
                                            .text_color(t.red)
                                            .child(err.clone()),
                                    )
                                })
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .flex_wrap()
                                            .gap(px(6.0))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_3)
                                                    .child(entry.timestamp.clone()),
                                            )
                                            .when_some(conn_badge, |d, badge| {
                                                d.child(badge_pill(badge, t.surface_2, t.text_2, t))
                                            })
                                            .when_some(entry.driver.clone(), |d, drv| {
                                                d.child(muted_badge(drv, t))
                                            })
                                            .when_some(entry.row_count, |d, rc| {
                                                d.child(muted_badge(tf!("{rc} 行", "{rc} rows"), t))
                                            })
                                            .when_some(entry.affected_rows, |d, aff| {
                                                d.child(muted_badge(tf!("影响 {aff} 行", "{aff} affected"), t))
                                            })
                                            .when(entry.is_error, |d| {
                                                d.child(badge_pill("ERROR", t.red_soft, t.red, t))
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .flex_shrink_0()
                                            .child(
                                                small_action_btn(("exec-log-copy", i), tr("复制", "Copy"), t)
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        cx.stop_propagation();
                                                        cx.write_to_clipboard(
                                                            gpui::ClipboardItem::new_string(
                                                                sql_copy.to_string(),
                                                            ),
                                                        );
                                                        this.show_toast(
                                                            tr("已复制 SQL", "SQL copied"),
                                                            cx,
                                                        );
                                                    })),
                                            )
                                            .when(can_open_sql, |d| {
                                                d.child(
                                                    small_action_btn(
                                                        ("exec-log-open-sql", i),
                                                        tr("在 SQL 页签打开", "Open in SQL"),
                                                        t,
                                                    )
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            cx.stop_propagation();
                                                            this.data.active_modal =
                                                                ActiveModal::None;
                                                            this.add_sql_tab_with_sql(
                                                                sql_new_tab.to_string(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    )),
                                                )
                                            }),
                                    ),
                            )
                    })),
            )
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .child(
                div().when(total_logs > 0, |d| {
                    d.child(
                        div()
                            .id("exec-log-clear-btn")
                            .h(px(t.font_size + 21.0))
                            .px(px(12.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(with_alpha(t.red, 0.4))
                            .bg(t.red_soft)
                            .text_color(t.red)
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .hover(|s| s.opacity(0.88))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.clear_all_execution_logs(cx);
                            }))
                            .child(tr("清空全部日志", "Clear All Logs")),
                    )
                }),
            )
            .child(
                dialog_button("exec-log-close", tr("关闭", "Close"), false, t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.dismiss_active_modal(cx);
                    }),
                ),
            )
            .into_any_element();

        self.modal_shell(
            "exec-log-modal",
            860.0,
            tr("全局执行日志", "Global Execution Log").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }
}
