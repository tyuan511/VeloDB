use super::*;

impl VeloDbApp {
    pub fn render_statusbar(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        if !self.data.is_connected {
            return div().into_any_element();
        }
        let is_ssh = self
            .data
            .active_conn
            .as_ref()
            .and_then(|c| c.ssh.as_ref())
            .is_some_and(|s| s.enabled);
        let is_ro = self
            .data
            .active_conn
            .as_ref()
            .is_some_and(|c| c.read_only);
        let ssh_label = if is_ssh {
            "SSH"
        } else if self.active_driver().is_file_based() {
            tr("本地文件", "Local File")
        } else {
            "Direct"
        };

        let table_info = self
            .active_tab()
            .and_then(|tab| tab.table_state.as_ref())
            .map(|ts| format!("{}.{}", ts.schema, ts.table))
            .unwrap_or_else(|| {
                if self.data.current_db.is_empty() {
                    tr("未选择数据库", "No database selected").to_string()
                } else if self.active_driver().is_mysql_family()
                    || self.active_driver().is_file_based()
                    || self.active_driver().uses_json()
                {
                    format!("db: {}", self.data.current_db)
                } else {
                    format!(
                        "db: {} · schema: {}",
                        self.data.current_db, self.data.current_schema
                    )
                }
            });

        let selection_info = self.active_tab().and_then(|tab| {
            if let Some(ts) = tab.table_state.as_ref() {
                if !ts.rows.is_empty() {
                    let mut s = tf!(
                        "行 {} · 列 {}",
                        "Row {} · Col {}",
                        ts.selected_row + 1,
                        ts.selected_col_idx + 1
                    );
                    if !ts.checked_rows.is_empty() {
                        s.push_str(&tf!(
                            " · 已选 {} 行",
                            " · {} selected",
                            ts.checked_rows.len()
                        ));
                    }
                    return Some(s);
                }
            } else if let Some(ss) = tab.sql_state.as_ref() {
                if let Some(r) = ss.selected_row {
                    let c = ss.selected_col_idx.map(|i| i + 1).unwrap_or(1);
                    return Some(tf!("行 {} · 列 {}", "Row {} · Col {}", r + 1, c));
                }
            }
            None
        });

        let selection_summary = self.active_tab().and_then(|tab| {
            use crate::ui::data_grid::{
                all_ordered_table_visible_cols, compute_displayed_table_rows,
                compute_selection_summary, sql_selection_bounds, table_selection_bounds,
            };
            if let Some(ts) = tab.table_state.as_ref() {
                if ts.subview == TableSubview::Data
                    && !ts.rows.is_empty()
                    && (ts.selection_anchor.is_some() || ts.checked_rows.len() > 1)
                {
                    let displayed = compute_displayed_table_rows(ts);
                    let cols = all_ordered_table_visible_cols(ts);
                    if let Some((r0, r1, c0, c1)) = table_selection_bounds(ts, &displayed, &cols) {
                        if r1 > r0 || c1 > c0 {
                            let cols_slice = &cols[c0..=c1];
                            let iter = (r0..=r1).flat_map(|vr| {
                                let ri = displayed[vr];
                                cols_slice.iter().map(move |&ci| ts.rows.cell(ri, ci))
                            });
                            return compute_selection_summary(iter).map(|s| s.format_label());
                        }
                    }
                    if ts.checked_rows.len() > 1 {
                        let col_idx = ts.selected_col_idx;
                        let iter = displayed
                            .iter()
                            .filter(|r| ts.checked_rows.contains(r))
                            .map(|&ri| ts.rows.cell(ri, col_idx));
                        return compute_selection_summary(iter).map(|s| s.format_label());
                    }
                }
            } else if let Some(ss) = tab.sql_state.as_ref() {
                if ss.result_tab == SqlResultTab::Result && ss.selection_anchor.is_some() {
                    if let Some(res) = ss.active_result() {
                        let displayed = crate::ui::sql_workbench::compute_sql_result_row_order(
                            &res.rows,
                            ss.sort_col_idx,
                            ss.sort_asc,
                            &ss.result_search_query,
                        );
                        if let Some((r0, r1, c0, c1)) =
                            sql_selection_bounds(ss, &displayed, res.columns.len())
                        {
                            if r1 > r0 || c1 > c0 {
                                let iter = (r0..=r1).flat_map(|vr| {
                                    let ri = displayed[vr];
                                    (c0..=c1).map(move |ci| res.rows.cell(ri, ci))
                                });
                                return compute_selection_summary(iter).map(|s| s.format_label());
                            }
                        }
                    }
                }
            }
            None
        });

        div()
            .h(px(28.0))
            .flex_shrink_0()
            .bg(t.chrome_bg)
            .border_t_1()
            .border_color(t.hairline())
            .px(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .text_size(t.fs_sm())
            .text_color(t.text_3)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_color(t.text_2)
                            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(t.green))
                            .child(self.data.server_version.clone()),
                    )
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.hairline_strong()))
                    .child(
                        div()
                            .when(is_ssh, |d| {
                                d.px(px(6.5))
                                    .py(px(1.0))
                                    .rounded_full()
                                    .bg(t.cyan_soft)
                                    .text_color(t.cyan)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                            })
                            .child(ssh_label),
                    )
                    .when(is_ro, |d| {
                        d.child(
                            div()
                                .px(px(6.5))
                                .py(px(1.0))
                                .rounded_full()
                                .bg(t.amber_soft)
                                .text_color(t.amber)
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(tr("只读", "Read-only")),
                        )
                    })
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.hairline_strong()))
                    .child(table_info)
                    .when_some(selection_info, |d, info| {
                        d.child(div().w(px(1.0)).h(px(11.0)).bg(t.hairline_strong()))
                            .child(div().text_color(t.text_2).child(info))
                    })
                    .when_some(selection_summary, |d, summary| {
                        d.child(div().w(px(1.0)).h(px(11.0)).bg(t.hairline_strong()))
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(t.accent_soft)
                                    .text_color(t.accent)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(summary),
                            )
                    })
                    .when_some(
                        self.data
                            .tabs
                            .iter()
                            .find(|tab| tab.sql_state.as_ref().is_some_and(|s| s.in_tx))
                            .and_then(|tab| {
                                tab.sql_state
                                    .as_ref()
                                    .map(|s| (tab.id.clone(), s.tx_stmt_count))
                            }),
                        |d, (tx_tab_id, tx_cnt)| {
                            let c_id = tx_tab_id.clone();
                            let r_id = tx_tab_id;
                            d.child(div().w(px(1.0)).h(px(11.0)).bg(t.hairline_strong()))
                                .child(
                                    div()
                                        .px(px(6.5))
                                        .py(px(1.0))
                                        .rounded_full()
                                        .bg(t.amber_soft)
                                        .text_color(t.amber)
                                        .text_size(t.fs_xs())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(tf!(
                                            "未提交事务 ({tx_cnt})",
                                            "Uncommitted Tx ({tx_cnt})"
                                        )),
                                )
                                .child(
                                    div()
                                        .id("statusbar-tx-commit")
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_size(t.fs_xs())
                                        .text_color(t.green)
                                        .hover(|s| s.bg(t.green_soft))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.commit_tab_tx(c_id.clone(), cx);
                                        }))
                                        .child(tr("提交", "Commit")),
                                )
                                .child(
                                    div()
                                        .id("statusbar-tx-rollback")
                                        .px(px(5.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .cursor_pointer()
                                        .text_size(t.fs_xs())
                                        .text_color(t.red)
                                        .hover(|s| s.bg(t.red_soft))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.rollback_tab_tx(r_id.clone(), cx);
                                        }))
                                        .child(tr("回滚", "Rollback")),
                                )
                        },
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("statusbar-exec-log-btn")
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_color(t.text_2)
                            .hover(|s| s.bg(t.glass_hover_pill()).text_color(t.text_1))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_execution_log_modal(window, cx);
                            }))
                            .child(hgi("clock", 12.0, t.text_2))
                            .child(tr("执行日志", "Logs")),
                    )
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.hairline_strong()))
                    .child(
                        div()
                            .id("safe-mode-btn")
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_color(if self.data.settings.safe_mode {
                                t.green
                            } else {
                                t.amber
                            })
                            .hover(|s| s.bg(t.glass_hover_pill()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.settings.safe_mode = !this.data.settings.safe_mode;
                                save_settings(&this.data.settings);
                                let msg = if this.data.settings.safe_mode {
                                    tr("Safe Mode 已开启", "Safe Mode enabled")
                                } else {
                                    tr("已切换为直接执行模式", "Switched to Direct Mode")
                                };
                                this.show_toast(msg, cx);
                            }))
                            .child(hgi(
                                if self.data.settings.safe_mode {
                                    "shield-check"
                                } else {
                                    "alert"
                                },
                                12.0,
                                if self.data.settings.safe_mode {
                                    t.green
                                } else {
                                    t.amber
                                },
                            ))
                            .child(if self.data.settings.safe_mode {
                                tr("安全模式", "Safe Mode")
                            } else {
                                tr("直连模式", "Direct Mode")
                            }),
                    )
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.hairline_strong()))
                    .child(
                        div()
                            .id("mcp-status-btn")
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_color(if self.data.settings.mcp_enabled {
                                t.cyan
                            } else {
                                t.text_3
                            })
                            .hover(|s| s.bg(t.glass_hover_pill()))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.open_mcp_settings(cx);
                            }))
                            .child(hgi(
                                "plug",
                                12.0,
                                if self.data.settings.mcp_enabled {
                                    t.cyan
                                } else {
                                    t.text_3
                                },
                            ))
                            .child(self.mcp_status_label(cx)),
                    )
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.hairline_strong()))
                    .child("UTF-8"),
            )
            .into_any_element()
    }
    pub(in crate::ui) fn render_active_tab_body(
        &mut self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_kind = self.active_tab().map(|tab| tab.kind);
        match active_kind {
            Some(TabKind::Table) => self.render_table_view(t, cx),
            Some(TabKind::Sql) => self.render_sql_workbench(t, cx),
            Some(TabKind::Monitor) => self.render_monitor_view(t, cx),
            Some(TabKind::ErDiagram) => self.render_er_diagram_view(t, cx),
            None if matches!(self.active_driver(), DbDriver::Redis | DbDriver::Valkey) => {
                let is_ro = self.data.active_conn.as_ref().is_some_and(|c| c.read_only);
                self.render_redis_detail_pane(self.redis_browser.keys.len(), is_ro, t, cx)
            }
            None => div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(12.0))
                .text_color(t.text_3)
                .child(
                    div()
                        .w(px(48.0))
                        .h(px(48.0))
                        .rounded(px(12.0))
                        .bg(t.surface_2)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(hgi("database", 24.0, t.accent)),
                )
                .child(
                    div()
                        .text_size(t.fs_md())
                        .text_color(t.text_2)
                        .child(if self.data.current_db.is_empty() {
                            tr(
                                "请先在左侧选择数据库，或新建一条查询开始探索",
                                "Select a database on the left, or open a new query to start",
                            )
                        } else {
                            tr(
                                "从左侧对象树选择数据表，或使用下方快捷入口",
                                "Select a table from the sidebar, or use the quick actions below",
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("empty-new-sql-btn")
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(7.0))
                                .bg(t.accent_soft)
                                .border_1()
                                .border_color(with_alpha(t.accent, 0.35))
                                .text_size(t.fs_sm())
                                .text_color(t.accent)
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(with_alpha(t.accent, 0.24)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.add_sql_tab(window, cx);
                                }))
                                .child(hgi("terminal", 13.0, t.accent))
                                .child(tr("新建查询", "New Query"))
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .rounded(px(3.0))
                                        .bg(t.panel_bg)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child("⌘T"),
                                ),
                        )
                        .child(
                            div()
                                .id("empty-cmd-palette-btn")
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(7.0))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.border)
                                .text_size(t.fs_sm())
                                .text_color(t.text_1)
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_3).border_color(t.border_strong))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_command_palette(window, cx);
                                }))
                                .child(hgi("search", 13.0, t.text_2))
                                .child(tr("快速搜索", "Quick Search"))
                                .child(
                                    div()
                                        .px(px(4.0))
                                        .rounded(px(3.0))
                                        .bg(t.panel_bg)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_3)
                                        .child("⌘K"),
                                ),
                        ),
                )
                .into_any_element(),
        }
    }
}
