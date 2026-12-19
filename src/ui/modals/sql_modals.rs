use super::*;

impl VeloDbApp {
    pub(super) fn modal_columns_picker(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ts) = self.active_tab().and_then(|tab| tab.table_state.as_ref()) else {
            return div().into_any_element();
        };
        let query = self.columns_search_input.read(cx).value();
        let mut filtered: Vec<&crate::adapter::ColumnDef> = ts
            .columns
            .iter()
            .filter(|c| {
                matches_search_query("", &c.name, &query)
                    || matches_search_query("", &c.data_type, &query)
            })
            .collect();
        if !query.trim().is_empty() {
            filtered.sort_by_key(|c| search_match_rank("", &c.name, &query));
        }
        let total_count = ts.columns.len();
        let visible_count = total_count.saturating_sub(ts.hidden_cols.len());
        let filtered_names_all: Vec<String> = filtered.iter().map(|c| c.name.clone()).collect();
        let filtered_names_none = filtered_names_all.clone();
        let filtered_names_invert = filtered_names_all.clone();

        let action_pill = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px(px(8.0))
                .py(px(3.0))
                .rounded(px(5.0))
                .bg(t.surface_1)
                .border_1()
                .border_color(t.border)
                .text_size(t.fs_xs())
                .text_color(t.text_2)
                .cursor_pointer()
                .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                .child(label)
        };

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .h(t.control_h())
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
                            Input::new(&self.columns_search_input)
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
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(tf!(
                                "显示 {visible_count} / {total_count} 列",
                                "Showing {visible_count} / {total_count} columns"
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(action_pill("col-vis-all", tr("全选", "Show All")).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(ts) = this
                                        .active_tab_mut()
                                        .and_then(|tab| tab.table_state.as_mut())
                                    {
                                        for name in &filtered_names_all {
                                            ts.hidden_cols.remove(name);
                                        }
                                    }
                                    cx.notify();
                                },
                            )))
                            .child(action_pill("col-vis-invert", tr("反选", "Invert")).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(ts) = this
                                        .active_tab_mut()
                                        .and_then(|tab| tab.table_state.as_mut())
                                    {
                                        for name in &filtered_names_invert {
                                            if ts.hidden_cols.contains(name) {
                                                ts.hidden_cols.remove(name);
                                            } else {
                                                ts.hidden_cols.insert(name.clone());
                                            }
                                        }
                                    }
                                    cx.notify();
                                },
                            )))
                            .child(action_pill("col-vis-none", tr("隐藏", "Hide All")).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(ts) = this
                                        .active_tab_mut()
                                        .and_then(|tab| tab.table_state.as_mut())
                                    {
                                        for name in &filtered_names_none {
                                            ts.hidden_cols.insert(name.clone());
                                        }
                                    }
                                    cx.notify();
                                },
                            ))),
                    ),
            )
            .child(
                div()
                    .id("col-vis-scroll")
                    .max_h(px(360.0))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .when(filtered.is_empty(), |d| {
                        d.child(
                            div()
                                .py(px(18.0))
                                .text_center()
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .child(tr("没有匹配的列", "No matching columns")),
                        )
                    })
                    .children(filtered.into_iter().enumerate().map(|(i, c)| {
                        let visible = !ts.hidden_cols.contains(&c.name);
                        let col_name = c.name.clone();
                        checkbox_row(
                            ("col-vis-row", i),
                            format!("{} ({})", c.name, c.data_type),
                            visible,
                            checkbox_size(t),
                            t,
                            cx.listener(move |this, &next_visible, _, cx| {
                                if let Some(ts) =
                                    this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                                {
                                    if next_visible {
                                        ts.hidden_cols.remove(&col_name);
                                    } else {
                                        ts.hidden_cols.insert(col_name.clone());
                                    }
                                }
                                cx.notify();
                            }),
                        )
                        .gap(px(8.0))
                        .p(px(6.0))
                        .rounded(px(6.0))
                        .hover(|s| s.bg(t.surface_1))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_color(if visible { t.text_1 } else { t.text_3 })
                                .child(c.name.clone()),
                        )
                        .child(
                            div()
                                .flex_shrink(1.0)
                                .min_w_0()
                                .max_w(px(130.0))
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(t.surface_2)
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .truncate()
                                .child(crate::ui::data_grid::compact_type_badge_label(&c.data_type)),
                        )
                    })),
            )
            .into_any_element();

        self.modal_shell(
            "cols-modal",
            400.0,
            tr("列显示配置", "Visible Columns").into(),
            body,
            None,
            t,
            cx,
        )
    }

    pub(super) fn modal_confirm_dangerous_sql(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(pending) = self.data.pending_dangerous_sql.as_ref() else {
            return div().into_any_element();
        };
        let title = if pending.is_prod {
            tr("生产环境高危 SQL 执行确认", "Confirm Dangerous SQL on Production")
        } else {
            tr("高危 SQL 执行确认", "Confirm Dangerous SQL")
        };
        let sql_preview = pending.statements.join(";\n");

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(8.0))
                    .bg(t.red_soft)
                    .border_1()
                    .border_color(with_alpha(t.red, 0.35))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.red)
                            .child(if pending.is_prod {
                                tf!(
                                    "当前连接「{}」为生产环境（库：{}），检测到破坏性语句：",
                                    "Connection \"{}\" is a production environment (db: {}). Destructive statement detected:",
                                    pending.conn_name,
                                    pending.database
                                )
                            } else {
                                tf!(
                                    "即将在「{}」（库：{}）执行可能造成数据丢失的语句：",
                                    "About to execute statements on \"{}\" (db: {}) that may cause data loss:",
                                    pending.conn_name,
                                    pending.database
                                )
                            }),
                    )
                    .children(pending.reasons.iter().map(|reason| {
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
                            .child(format!("• {reason}"))
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(tr("待执行语句预览", "SQL Preview")),
                    )
                    .child(
                        div()
                            .id("danger-sql-preview")
                            .max_h(px(180.0))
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
                                sql_preview,
                                cx.theme().highlight_theme.as_ref(),
                            )),
                    ),
            )
            .child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(tr(
                        "提示：该保护由「安全模式」控制，可在底部状态栏或偏好设置中切换。",
                        "Tip: This guard is controlled by Safe Mode and can be toggled in the status bar or Preferences.",
                    )),
            )
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("danger-sql-cancel", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.data.pending_dangerous_sql = None;
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    },
                )),
            )
            .child(
                danger_solid_btn("danger-sql-confirm", tr("仍要执行", "Execute Anyway"), t)
                    .min_w(px(96.0))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.confirm_dangerous_sql(cx);
                    })),
            )
            .into_any_element();

        self.modal_shell(
            "danger-sql-modal",
            560.0,
            title.into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub(super) fn modal_confirm_uncommitted_tx(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(action) = self.data.pending_tx_action.as_ref() else {
            return div().into_any_element();
        };
        let desc = match action {
            crate::ui::state::PendingTxAction::Disconnect => tr(
                "当前有 SQL 标签页存在未提交事务。断开连接前请选择提交或回滚：",
                "One or more SQL tabs have an uncommitted transaction. Choose whether to commit or roll back before disconnecting:",
            ),
            _ => tr(
                "即将关闭的 SQL 标签页存在未提交事务。请选择提交或回滚：",
                "One or more closing SQL tabs have an uncommitted transaction. Choose whether to commit or roll back:",
            ),
        };
        let body = div()
            .p(px(16.0))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(8.0))
                    .bg(t.amber_soft)
                    .border_1()
                    .border_color(with_alpha(t.amber, 0.4))
                    .text_size(t.fs_md())
                    .text_color(t.amber)
                    .child(desc),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("tx-confirm-cancel", tr("取消", "Cancel"), false, t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.data.pending_tx_action = None;
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    }),
                ),
            )
            .child(
                dialog_button(
                    "tx-confirm-rollback",
                    tr("回滚并继续", "Rollback & Continue"),
                    false,
                    t,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.resolve_uncommitted_tx_action(false, window, cx);
                })),
            )
            .child(
                dialog_button(
                    "tx-confirm-commit",
                    tr("提交并继续", "Commit & Continue"),
                    true,
                    t,
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.resolve_uncommitted_tx_action(true, window, cx);
                })),
            )
            .into_any_element();

        self.modal_shell(
            "uncommitted-tx-modal",
            520.0,
            tr("存在未提交事务", "Uncommitted Transaction").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub(super) fn modal_mcp_approval_preview(
        &self,
        id: u64,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let pending = crate::ui::mcp_approval::McpApprovalGlobal::monitor(cx)
            .and_then(|m| m.get_pending(id));
        let Some(req) = pending else {
            let body = div()
                .p(px(16.0))
                .text_size(t.fs_md())
                .text_color(t.text_2)
                .child(tr(
                    "该 MCP 写入审批请求已处理或已超时。",
                    "This MCP write approval request has already been resolved or timed out.",
                ))
                .into_any_element();
            let footer = div()
                .w_full()
                .flex()
                .justify_end()
                .child(
                    dialog_button("mcp-approval-closed-ok", tr("关闭", "Close"), true, t).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.data.active_modal = ActiveModal::None;
                            cx.notify();
                        }),
                    ),
                )
                .into_any_element();
            return self.modal_shell(
                "mcp-approval-modal",
                520.0,
                tr("MCP 写入 SQL 审批", "MCP Write SQL Approval").into(),
                body,
                Some(footer),
                t,
                cx,
            );
        };

        let target_desc = if req.database.is_empty() {
            format!("{} ({})", req.conn_name, req.driver)
        } else {
            format!("{} · {} ({})", req.conn_name, req.database, req.driver)
        };
        let sql_copy = req.sql.clone();

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(10.0))
                    .rounded(px(8.0))
                    .bg(t.amber_soft)
                    .border_1()
                    .border_color(with_alpha(t.amber, 0.4))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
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
                                    .child(hgi("alert", 14.0, t.amber))
                                    .child(
                                        div()
                                            .text_size(t.fs_md())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text_1)
                                            .child(tf!(
                                                "{} 请求执行写入 SQL",
                                                "{} requested a write SQL execution",
                                                req.client
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(req.time.clone()),
                            ),
                    )
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_2)
                            .child(tf!(
                                "目标连接：{target_desc} · 工具：{}",
                                "Target: {target_desc} · Tool: {}",
                                req.tool
                            )),
                    ),
            )
            .child(
                div()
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
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_3)
                                    .child(tr("待执行 SQL 预览", "SQL Statement Preview")),
                            )
                            .child(
                                small_action_btn(
                                    "mcp-approval-copy-sql",
                                    tr("复制 SQL", "Copy SQL"),
                                    t,
                                )
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        sql_copy.clone(),
                                    ));
                                    this.show_toast(tr("已复制 SQL", "SQL copied"), cx);
                                })),
                            ),
                    )
                    .child(
                        div()
                            .id("mcp-approval-sql-preview")
                            .max_h(px(260.0))
                            .overflow_y_scrollbar()
                            .p(px(12.0))
                            .rounded(px(8.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
                            .child(highlight_sql_styled_text(
                                req.sql.clone(),
                                cx.theme().highlight_theme.as_ref(),
                            )),
                    ),
            )
            .child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(tr(
                        "请仔细核对上方 SQL 语句。只有点击「确认执行」后，该语句才会发送至数据库执行。",
                        "Review the SQL carefully. It will only run against the database after you click \"Confirm & Execute\".",
                    )),
            )
            .into_any_element();

        let footer = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                dialog_button("mcp-approval-later", tr("稍后处理", "Decide Later"), false, t)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        danger_soft_btn("mcp-approval-deny", tr("拒绝", "Deny"), t).on_click(
                            cx.listener(move |this, _, _, cx| {
                                this.resolve_mcp_approval(id, false, cx);
                            }),
                        ),
                    )
                    .child(
                        dialog_button(
                            "mcp-approval-confirm",
                            tr("确认执行", "Confirm & Execute"),
                            true,
                            t,
                        )
                        .min_w(px(108.0))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.resolve_mcp_approval(id, true, cx);
                        })),
                    ),
            )
            .into_any_element();

        self.modal_shell(
            "mcp-approval-modal",
            600.0,
            tr("MCP 写入 SQL 审批预览", "MCP Write SQL Approval Preview").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub(super) fn modal_preview_sql(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let sql_text = if self.active_driver().is_mysql_family() {
            generate_mysql_staged_sql(&self.data.staged_changes)
        } else {
            generate_staged_sql(&self.data.staged_changes)
        };
        let is_prod = self
            .data
            .active_conn
            .as_ref()
            .map(|c| c.env == "prod")
            .unwrap_or(false);

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when(self.data.settings.safe_mode && is_prod, |d| {
                d.child(alert_banner(
                    true,
                    tr(
                        "安全模式：当前连接为生产环境，请仔细核对事务 SQL。",
                        "Safe Mode: Connected to production. Please review the transaction SQL carefully.",
                    ),
                    t,
                ))
            })
            .child(
                div()
                    .id("preview-sql-code")
                    .max_h(px(280.0))
                    .overflow_y_scrollbar()
                    .p(px(12.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(t.fs_sm())
                    .text_color(t.text_1)
                    .child(highlight_sql_styled_text(
                        sql_text,
                        cx.theme().highlight_theme.as_ref(),
                    )),
            )
            .into_any_element();

        let in_flight = self.staged_commit_in_flight;
        let footer = div()
            .flex()
            .gap(px(8.0))
            .items_center()
            .child(
                div()
                    .id("confirm-commit-btn")
                    .h(px(28.0))
                    .px(px(12.0))
                    .rounded(px(6.0))
                    .bg(t.green_solid())
                    .text_color(gpui::white())
                    .text_size(t.fs_md())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when(in_flight, |d| d.opacity(0.75).cursor_default())
                    .when(!in_flight, |d| {
                        d.cursor_pointer().hover(|s| s.opacity(0.9))
                    })
                    .when(in_flight, |d| d.children(self.staged_commit_spinner.clone()))
                    .when(!in_flight, |d| {
                        d.on_click(cx.listener(|this, _, _, cx| {
                            this.commit_staged_changes(cx);
                        }))
                    })
                    .child(if in_flight {
                        tr("提交中…", "Committing…")
                    } else {
                        tr("确认执行 COMMIT", "Commit Changes")
                    }),
            )
            .when(in_flight, |d| {
                d.child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.text_2)
                        .child(tr("事务执行中，关闭窗口不会取消它", "Transaction in progress; closing this dialog will not cancel it")),
                )
            })
            .into_any_element();

        self.modal_shell(
            "preview-sql-modal",
            580.0,
            tr("预览事务 SQL", "Preview Transaction SQL").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub(super) fn modal_create_mongo_collection(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.text_2)
                    .child(tf!(
                        "在数据库 {} 中新建集合：",
                        "Create collection in database {}:",
                        self.data.current_db
                    )),
            )
            .child(input_frame(&self.create_db_input, t))
            .into_any_element();

        let footer = div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("cancel-mongo-coll", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    },
                )),
            )
            .child(
                dialog_button("confirm-mongo-coll", tr("创建集合", "Create Collection"), true, t).on_click(cx.listener(
                    |this, _, window, cx| {
                        this.confirm_create_mongo_collection(window, cx);
                    },
                )),
            )
            .into_any_element();

        self.modal_shell(
            "create-mongo-coll-modal",
            440.0,
            tr("新建 MongoDB 集合", "New MongoDB Collection").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub(super) fn modal_confirm_drop_mongo_collection(
        &self,
        collection: &str,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_prod = self
            .data
            .active_conn
            .as_ref()
            .is_some_and(|c| c.env == "prod");
        let coll_owned = collection.to_string();
        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .when(is_prod, |d| {
                d.child(alert_banner(
                    true,
                    tr(
                        "当前为生产环境连接，删除集合操作不可恢复！",
                        "Production connection: dropping a collection cannot be undone!",
                    ),
                    t,
                ))
            })
            .child(
                div()
                    .text_size(t.fs_md())
                    .text_color(t.text_1)
                    .child(tf!(
                        "确定永久删除数据库「{0}」中的 MongoDB 集合「{1}」及其全部文档和索引吗？",
                        "Permanently drop MongoDB collection \"{1}\" in database \"{0}\" along with all its documents and indexes?",
                        self.data.current_db,
                        collection
                    )),
            )
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .text_size(t.fs_sm())
                    .text_color(t.red)
                    .child(format!("db.getCollection(\"{collection}\").drop()")),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("cancel-drop-mongo-coll", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    },
                )),
            )
            .child(
                danger_solid_btn(
                    "confirm-drop-mongo-coll",
                    tr("确认删除集合", "Drop Collection"),
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.data.active_modal = ActiveModal::None;
                    this.drop_mongo_collection(coll_owned.clone(), cx);
                })),
            )
            .into_any_element();

        self.modal_shell(
            "confirm-drop-mongo-coll-modal",
            460.0,
            tf!("删除集合 · {collection}", "Drop Collection · {collection}"),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    pub(super) fn modal_sql_parameters(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(state) = self.sql_param_state.as_ref() else {
            return div().into_any_element();
        };
        let driver = self.active_driver();
        let backslash_escapes = driver.uses_backslash_escapes();
        let bindings: Vec<(String, String, bool)> = state
            .fields
            .iter()
            .map(|f| (f.token.clone(), f.input.read(cx).value().to_string(), f.as_raw))
            .collect();
        let preview_sql = crate::ui::sql_workbench::substitute_sql_parameters(
            &state.statements,
            &bindings,
            driver,
            backslash_escapes,
        )
        .join(";\n");

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .text_size(t.fs_sm())
                    .text_color(t.text_2)
                    .child(tr(
                        "检测到查询参数占位符，请填写绑定值（数值和 NULL 默认自动识别，勾选「原样」可传入原始 SQL 片段如 IN 列表）",
                        "Query parameter placeholders detected. Enter bound values (numbers and NULL are auto-detected; toggle Raw SQL for fragments like IN lists).",
                    )),
            )
            .child(
                div()
                    .max_h(px(220.0))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .children(state.fields.iter().enumerate().map(|(idx, f)| {
                        let as_raw = f.as_raw;
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .w(px(110.0))
                                    .flex_shrink_0()
                                    .truncate()
                                    .px(px(7.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .bg(t.accent_soft)
                                    .text_size(t.fs_sm())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.accent)
                                    .child(f.token.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(t.border)
                                    .child(
                                        Input::new(&f.input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(t.control_h())
                                            .text_size(t.fs_md()),
                                    ),
                            )
                            .child(
                                div()
                                    .id(("sql-param-raw", idx))
                                    .flex_shrink_0()
                                    .h(t.control_h())
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(if as_raw { t.accent_soft } else { t.surface_2 })
                                    .border_1()
                                    .border_color(if as_raw { t.accent } else { t.border })
                                    .text_size(t.fs_xs())
                                    .text_color(if as_raw { t.accent } else { t.text_2 })
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(st) = this.sql_param_state.as_mut() {
                                            if let Some(field) = st.fields.get_mut(idx) {
                                                field.as_raw = !field.as_raw;
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr("原样 SQL", "Raw SQL")),
                            )
                    })),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_3)
                            .child(tr("最终执行预览", "Execution Preview")),
                    )
                    .child(
                        div()
                            .max_h(px(120.0))
                            .overflow_y_scrollbar()
                            .p(px(10.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .font_family(cx.theme().mono_font_family.clone())
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
                            .child(highlight_sql_styled_text(
                                preview_sql,
                                cx.theme().highlight_theme.as_ref(),
                            )),
                    ),
            )
            .into_any_element();

        let footer = div()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.0))
            .child(
                dialog_button("sql-param-cancel", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.sql_param_state = None;
                        this.data.active_modal = ActiveModal::None;
                        cx.notify();
                    },
                )),
            )
            .child(
                dialog_button(
                    "sql-param-run",
                    if state.is_explain {
                        tr("生成执行计划 (⏎)", "Run EXPLAIN (⏎)")
                    } else {
                        tr("执行查询 (⏎)", "Run Query (⏎)")
                    },
                    true,
                    t,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.confirm_sql_parameters(cx);
                })),
            )
            .into_any_element();

        self.modal_shell(
            "sql-params-modal",
            580.0,
            if state.is_explain {
                tr("填写 EXPLAIN 查询参数", "EXPLAIN Query Parameters").into()
            } else {
                tr("填写 SQL 查询参数", "SQL Query Parameters").into()
            },
            body,
            Some(footer),
            t,
            cx,
        )
    }

}
