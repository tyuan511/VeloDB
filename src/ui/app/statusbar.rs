use super::*;

impl VeloDbApp {
    pub fn render_statusbar(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let is_home_view = self.is_home_view();
        let active_tab = (!is_home_view).then(|| self.active_tab()).flatten();

        let (left_content, trailing_badge): (AnyElement, String) = if let Some(tab) = active_tab {
            if tab.kind.is_file_manager() {
                if let Some(fm) = self.file_manager_tabs.get(&tab.id) {
                    let fm_ref = fm.read(cx);
                    let proto = fm_ref.protocol();
                    let cur_path = fm_ref.current_path().to_owned();
                    let count = fm_ref.entry_count();
                    let subtitle = fm_ref.target().subtitle();
                    let shared_ssh = fm_ref.shared_ssh();
                    let read_only = fm_ref.read_only();
                    let proto_color = match proto {
                        velodeck_core::storage::FileProtocol::Local => t.green,
                        velodeck_core::storage::FileProtocol::Sftp => t.cyan,
                        velodeck_core::storage::FileProtocol::S3 => t.amber,
                    };
                    let left = div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_color(t.text_2)
                                .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(proto_color))
                                .child(proto.display_name()),
                        )
                        .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong).flex_shrink_0())
                        .child(div().text_color(t.text_2).truncate().child(subtitle))
                        .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong).flex_shrink_0())
                        .child(div().min_w_0().truncate().child(cur_path))
                        .when(shared_ssh, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(t.green_soft)
                                    .text_color(t.green)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(tr("复用 SSH", "Shared SSH")),
                            )
                        })
                        .when(read_only, |row| {
                            row.child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(t.amber_soft)
                                    .text_color(t.amber)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .child(tr("只读", "Read-only")),
                            )
                        })
                        .into_any_element();
                    (left, format!("{count} {}", tr("项", "items")))
                } else {
                    (
                        div()
                            .text_color(t.text_2)
                            .child(tr("文件管理", "File Manager"))
                            .into_any_element(),
                        "FILES".to_string(),
                    )
                }
            } else if tab.kind.is_terminal() {
                if let Some(tv) = self.terminal_tabs.get(&tab.id) {
                    let tv_ref = tv.read(cx);
                    let is_ssh = tv_ref.target.is_ssh();
                    let dot_color = match tv_ref.active_status(cx) {
                        Some(crate::ui::terminal::session::TerminalStatus::Connected) => t.green,
                        Some(crate::ui::terminal::session::TerminalStatus::Connecting(_)) => {
                            t.amber
                        }
                        Some(crate::ui::terminal::session::TerminalStatus::Error(_)) => t.red,
                        _ => t.text_3,
                    };
                    let tele = tv_ref.active_telemetry(cx);
                    let cwd = tv_ref.active_cwd(cx);
                    let endpoint = tv_ref
                        .target
                        .ssh_host()
                        .map(|h| h.endpoint())
                        .unwrap_or_else(|| tr("本地终端", "Local PTY").to_owned());
                    let tunnels = self.data.active_tunnel_ids.len();
                    let metric_text = if let Some(tele) = tele {
                        format!(
                            "CPU {}% · RAM {}/{}M · Disk {}% · {}ms",
                            tele.cpu_pct,
                            tele.mem_used_mb,
                            tele.mem_total_mb,
                            tele.disk_pct,
                            tele.latency_ms
                        )
                    } else {
                        cwd.unwrap_or_else(|| tr("就绪", "Ready").to_owned())
                    };
                    let left = div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(5.0))
                                .text_color(t.text_2)
                                .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(dot_color))
                                .child(if is_ssh {
                                    tr("SSH 终端", "SSH Terminal")
                                } else {
                                    tr("本地终端", "Local Terminal")
                                }),
                        )
                        .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong).flex_shrink_0())
                        .child(div().text_color(t.text_2).truncate().child(endpoint))
                        .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong).flex_shrink_0())
                        .child(div().min_w_0().truncate().child(metric_text))
                        .when(tunnels > 0, |row| {
                            row.child(div().flex_shrink_0().text_color(t.green).child(format!(
                                "{tunnels} {}",
                                tr("条隧道", "tunnels")
                            )))
                        })
                        .into_any_element();
                    (
                        left,
                        if is_ssh {
                            "SSH".to_string()
                        } else {
                            "PTY".to_string()
                        },
                    )
                } else {
                    (
                        div()
                            .text_color(t.text_2)
                            .child(tr("终端", "Terminal"))
                            .into_any_element(),
                        "PTY".to_string(),
                    )
                }
            } else {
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

                let table_info = tab
                    .table_state
                    .as_ref()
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

                let selection_info = if let Some(ts) = tab.table_state.as_ref() {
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
                        Some(s)
                    } else {
                        None
                    }
                } else if let Some(ss) = tab.sql_state.as_ref() {
                    ss.selected_row.map(|r| {
                        let c = ss.selected_col_idx.map(|i| i + 1).unwrap_or(1);
                        tf!("行 {} · 列 {}", "Row {} · Col {}", r + 1, c)
                    })
                } else {
                    None
                };

                let left = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_color(t.text_2)
                            .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(t.green))
                            .child(self.data.server_version.clone()),
                    )
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong).flex_shrink_0())
                    .child(
                        div()
                            .flex_shrink_0()
                            .when(is_ssh, |d| {
                                d.px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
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
                                .flex_shrink_0()
                                .px(px(5.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(t.amber_soft)
                                .text_color(t.amber)
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(tr("只读", "Read-only")),
                        )
                    })
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong).flex_shrink_0())
                    .child(div().min_w_0().truncate().child(table_info))
                    .when_some(selection_info, |d, info| {
                        d.child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong).flex_shrink_0())
                            .child(div().flex_shrink_0().text_color(t.text_2).child(info))
                    })
                    .into_any_element();
                (left, "UTF-8".to_string())
            }
        } else {
            // Home view (or connected DB with 0 open workspace tabs)
            let db_n = self.data.connections.len();
            let ssh_n = self.data.ssh_resources.len();
            let s3_n = self.data.object_storage_resources.len();
            let dot_color = if self.data.is_connected {
                t.green
            } else {
                t.accent
            };
            let left = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .text_color(t.text_2)
                        .child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(dot_color))
                        .child("VeloDeck"),
                )
                .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong).flex_shrink_0())
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(format!("{db_n} DB · {ssh_n} SSH · {s3_n} S3")),
                )
                .when_some(
                    self.data
                        .active_conn
                        .as_ref()
                        .filter(|_| self.data.is_connected),
                    |row, conn| {
                        row.child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong).flex_shrink_0())
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(t.green)
                                    .child(tf!("已连接: {}", "Connected: {}", conn.name)),
                            )
                    },
                )
                .into_any_element();
            (left, "⌘K".to_string())
        };

        div()
            .h(px(26.0))
            .w_full()
            .flex_shrink_0()
            .bg(t.titlebar_bg)
            .border_t_1()
            .border_color(t.border)
            .px(px(12.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .text_size(t.fs_xs())
            .text_color(t.text_3)
            .child(left_content)
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("statusbar-exec-log-btn")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_color(t.text_2)
                            .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_execution_log_modal(window, cx);
                            }))
                            .child(hgi("clock", 12.0, t.text_2))
                            .child(tr("执行日志", "Logs")),
                    )
                    .when(self.data.is_connected, |row| {
                        row.child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong))
                            .child(
                                div()
                                    .id("safe-mode-btn")
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .cursor_pointer()
                                    .text_color(if self.data.settings.safe_mode {
                                        t.green
                                    } else {
                                        t.amber
                                    })
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.settings.safe_mode =
                                            !this.data.settings.safe_mode;
                                        save_settings(&this.data.settings);
                                        let msg = if this.data.settings.safe_mode {
                                            tr("Safe Mode 已开启", "Safe Mode enabled")
                                        } else {
                                            tr(
                                                "已切换为直接执行模式",
                                                "Switched to Direct Mode",
                                            )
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
                    })
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong))
                    .child(
                        div()
                            .id("mcp-status-btn")
                            .px(px(6.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .text_color(if self.data.settings.mcp_enabled {
                                t.cyan
                            } else {
                                t.text_3
                            })
                            .hover(|s| s.bg(t.surface_2))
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
                    .child(div().w(px(1.0)).h(px(11.0)).bg(t.border_strong))
                    .child(trailing_badge),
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
            Some(TabKind::SshTerminal | TabKind::LocalTerminal) => {
                let active_id = self.data.active_tab_id.clone();
                if let Some(term_view) = self.terminal_tabs.get(&active_id) {
                    self.render_terminal_workspace(&active_id, term_view, t, cx)
                } else {
                    div().into_any_element()
                }
            }
            Some(TabKind::FileManager) => {
                let active_id = self.data.active_tab_id.clone();
                if let Some(fm_view) = self.file_manager_tabs.get(&active_id) {
                    fm_view.clone().into_any_element()
                } else {
                    div().into_any_element()
                }
            }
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
