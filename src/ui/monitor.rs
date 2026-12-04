use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::icons::hgi;
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, InteractiveElement, ParentElement, Styled,
};
use gpui_component::scroll::ScrollableElement;

impl VeloDbApp {
    pub fn render_monitor_view(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let m = self.data.monitor_metrics.as_ref();
        let driver = self.active_driver();
        let mysql = driver.is_mysql_family();
        let ch = driver == crate::adapter::DbDriver::Clickhouse;
        let redis = matches!(
            driver,
            crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
        );

        let subtitle = if mysql {
            tr(
                "PROCESSLIST 与服务器状态采样",
                "PROCESSLIST & server status sampling",
            )
        } else if ch {
            tr(
                "system.processes 与 system.parts 实时采样",
                "Live sampling from system.processes & system.parts",
            )
        } else if redis {
            tr(
                "INFO 与 CLIENT LIST 实时采样",
                "Live sampling from INFO & CLIENT LIST",
            )
        } else {
            tr(
                "pg_stat_activity 与 pg_stat_database 实时采样",
                "Live sampling from pg_stat_activity & pg_stat_database",
            )
        };
        let cache_label = if mysql {
            tr("InnoDB 缓冲池", "InnoDB Buffer Pool")
        } else if ch {
            tr("MarkCache 命中", "MarkCache Hit")
        } else if redis {
            tr("Keyspace 命中", "Keyspace Hit")
        } else {
            tr("共享缓冲区健康", "Shared Buffers Health")
        };
        let size_title = if redis {
            tr("内存占用", "Memory Usage")
        } else {
            tr("数据库体积", "Database Size")
        };
        let size_sub = if mysql {
            tr("采样表的数据与索引", "Sampled tables data & indexes")
        } else if ch {
            tr("system.parts 活跃分区", "Active parts in system.parts")
        } else if redis {
            "used_memory_human"
        } else {
            "pg_database_size"
        };
        let throughput_title = if mysql {
            tr("平均查询数 / 秒", "Avg Queries / sec")
        } else if ch {
            tr("累计查询数", "Total Queries")
        } else if redis {
            tr("每秒操作数 (OPS)", "Ops / sec (OPS)")
        } else {
            tr("累计事务数", "Total Transactions")
        };

        let card = |label: &'static str, val: String, sub: String, color: gpui::Hsla| {
            div()
                .p(px(14.0))
                .rounded(px(9.0))
                .bg(t.panel_bg)
                .border_1()
                .border_color(t.border)
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(label),
                )
                .child(
                    div()
                        .text_size(t.fs_2xl())
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(color)
                        .child(val),
                )
                .child(div().text_size(t.fs_sm()).text_color(t.text_2).child(sub))
        };

        div()
            .flex_1()
            .overflow_y_scrollbar()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(16.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child({
                                let driver_name = driver.display_name();
                                div()
                                    .text_size(t.fs_xl())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(tf!(
                                        "{driver_name} 实时监控",
                                        "{driver_name} Live Monitor"
                                    ))
                            })
                            .child(
                                div()
                                    .text_size(t.fs_md())
                                    .text_color(t.text_3)
                                    .child(subtitle),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child({
                                let cur = self.data.monitor_refresh_secs;
                                let opts: &[(Option<u64>, &'static str)] = &[
                                    (None, tr("手动", "Manual")),
                                    (Some(2), "2s"),
                                    (Some(5), "5s"),
                                    (Some(10), "10s"),
                                    (Some(30), "30s"),
                                ];
                                div()
                                    .flex()
                                    .items_center()
                                    .p(px(2.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .children(opts.iter().enumerate().map(|(idx, &(secs, label))| {
                                        let active = cur == secs;
                                        div()
                                            .id(("mon-auto-opt", idx))
                                            .px(px(7.0))
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .text_size(t.fs_xs())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .bg(if active {
                                                t.panel_bg
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .text_color(if active {
                                                if secs.is_some() { t.green } else { t.text_1 }
                                            } else {
                                                t.text_2
                                            })
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.set_monitor_refresh_interval(secs, cx);
                                            }))
                                            .child(label)
                                    }))
                            })
                            .child(
                                div()
                                    .id("refresh-monitor-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_monitor(cx);
                                        this.show_toast(
                                            tr("已刷新实时指标", "Live metrics refreshed"),
                                            cx,
                                        );
                                    }))
                                    .child(hgi("refresh", 13.0, t.text_2))
                                    .child(tr("刷新", "Refresh")),
                            ),
                    ),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(4)
                    .gap(px(12.0))
                    .child(card(
                        tr("活跃连接数", "Active Connections"),
                        m.map(|x| format!("{} / {}", x.active_connections, x.max_connections))
                            .unwrap_or_else(|| "-".into()),
                        m.map(|x| {
                            let (a, i, w) = (x.active_count, x.idle_count, x.waiting_count);
                            tf!(
                                "{a} 活跃 · {i} 空闲 · {w} 等待",
                                "{a} active · {i} idle · {w} waiting"
                            )
                        })
                        .unwrap_or_default(),
                        t.accent,
                    ))
                    .child(card(
                        tr("缓存命中率", "Cache Hit Ratio"),
                        m.map(|x| format!("{:.2}%", x.cache_hit_ratio))
                            .unwrap_or_else(|| "-".into()),
                        cache_label.into(),
                        t.green,
                    ))
                    .child(card(
                        size_title,
                        m.map(|x| x.db_size.clone()).unwrap_or_else(|| "-".into()),
                        size_sub.into(),
                        t.text_1,
                    ))
                    .child(card(
                        throughput_title,
                        m.map(|x| format!("{}", x.tps)).unwrap_or_else(|| "-".into()),
                        m.map(|x| {
                            let lat = x.avg_latency_ms;
                            tf!("平均延迟 {lat:.1}ms", "Avg latency {lat:.1}ms")
                        })
                            .unwrap_or_default(),
                        t.purple,
                    )),
            )
            .child({
                let total_sessions = m.map(|x| x.sessions.len()).unwrap_or(0);
                let hide_idle = self.data.monitor_hide_idle;
                let shown_sessions = m
                    .map(|x| {
                        x.sessions
                            .iter()
                            .filter(|s| !hide_idle || !is_idle_session_state(&s.state))
                            .count()
                    })
                    .unwrap_or(0);
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(t.fs_lg())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(tr("活跃会话", "Active Sessions")),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tf!(
                                        "显示 {shown_sessions} / {total_sessions} · 点击语句可复制",
                                        "Showing {shown_sessions} / {total_sessions} · Click query to copy"
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("mon-hide-idle-btn")
                            .h(px(24.0))
                            .px(px(9.0))
                            .rounded(px(5.0))
                            .bg(if hide_idle { t.accent_soft } else { t.surface_2 })
                            .border_1()
                            .border_color(if hide_idle { t.accent } else { t.border })
                            .text_size(t.fs_xs())
                            .text_color(if hide_idle { t.accent } else { t.text_2 })
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.monitor_hide_idle = !this.data.monitor_hide_idle;
                                cx.notify();
                            }))
                            .child(tr("隐藏空闲会话", "Hide Idle")),
                    )
            })
            .child(
                div()
                    .border_1()
                    .border_color(t.border)
                    .rounded(px(9.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex()
                            .bg(t.titlebar_bg)
                            .border_b_1()
                            .border_color(t.border_strong)
                            .px(px(10.0))
                            .py(px(7.0))
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(div().w(px(76.0)).child("PID"))
                            .child(div().w(px(110.0)).child(tr("用户", "User")))
                            .child(div().w(px(110.0)).child(tr("状态", "State")))
                            .child(div().w(px(80.0)).child(tr("耗时", "Duration")))
                            .child(div().flex_1().child(tr("查询语句", "Query")))
                            .child(div().w(px(136.0)).child(tr("操作", "Actions"))),
                    )
                    .when_some(m, |d, metrics| {
                        let hide_idle = self.data.monitor_hide_idle;
                        let armed_pid = self.data.monitor_armed_terminate_pid;
                        let read_only = self
                            .data
                            .active_conn
                            .as_ref()
                            .is_some_and(|c| c.read_only);
                        d.children(
                            metrics
                                .sessions
                                .iter()
                                .filter(|s| !hide_idle || !is_idle_session_state(&s.state))
                                .enumerate()
                                .map(|(i, s)| {
                                    let pid = s.pid;
                                    let query_copy = s.query.clone();
                                    let is_armed = armed_pid == Some(pid);
                                    let state_color = if s.state.eq_ignore_ascii_case("active") {
                                        t.green
                                    } else if is_idle_session_state(&s.state) {
                                        t.amber
                                    } else {
                                        t.red
                                    };
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .px(px(10.0))
                                        .py(px(7.0))
                                        .border_b_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_md())
                                        .child(div().w(px(70.0)).child(format!("{pid}")))
                                        .child(div().w(px(104.0)).truncate().child(s.username.clone()))
                                        .child(
                                            div()
                                                .w(px(104.0))
                                                .truncate()
                                                .text_color(state_color)
                                                .child(format!("● {}", s.state)),
                                        )
                                        .child(div().w(px(74.0)).child(s.duration.clone()))
                                        .child(
                                            div()
                                                .id(("mon-copy-sql", i))
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_color(t.text_2)
                                                .cursor_pointer()
                                                .hover(|st| st.text_color(t.text_1))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.write_to_clipboard(
                                                        gpui::ClipboardItem::new_string(
                                                            query_copy.clone(),
                                                        ),
                                                    );
                                                    this.show_toast(
                                                        tr(
                                                            "已复制会话查询语句",
                                                            "Session query copied",
                                                        ),
                                                        cx,
                                                    );
                                                }))
                                                .child(s.query.clone()),
                                        )
                                        .child(if read_only {
                                            div()
                                                .w(px(136.0))
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(tr("只读连接", "Read-only"))
                                                .into_any_element()
                                        } else {
                                            div()
                                                .w(px(136.0))
                                                .flex()
                                                .items_center()
                                                .gap(px(5.0))
                                                .when(!redis, |d| {
                                                    d.child(
                                                        div()
                                                            .id(("cancel-pid", i))
                                                            .h(px(22.0))
                                                            .px(px(7.0))
                                                            .rounded(px(5.0))
                                                            .bg(t.amber_soft)
                                                            .text_color(t.amber)
                                                            .text_size(t.fs_xs())
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .cursor_pointer()
                                                            .hover(|s| s.opacity(0.85))
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    this.data.monitor_armed_terminate_pid =
                                                                        None;
                                                                    this.cancel_session(
                                                                        pid, false, cx,
                                                                    );
                                                                },
                                                            ))
                                                            .child(tr("取消", "Cancel")),
                                                    )
                                                })
                                                .when(!ch, |d| {
                                                    d.child(
                                                        div()
                                                            .id(("term-pid", i))
                                                            .h(px(22.0))
                                                            .px(px(7.0))
                                                            .rounded(px(5.0))
                                                            .bg(if is_armed {
                                                                t.red
                                                            } else {
                                                                t.red_soft
                                                            })
                                                            .text_color(if is_armed {
                                                                gpui::white()
                                                            } else {
                                                                t.red
                                                            })
                                                            .text_size(t.fs_xs())
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .cursor_pointer()
                                                            .hover(|s| s.opacity(0.9))
                                                            .on_mouse_down(
                                                                gpui::MouseButton::Left,
                                                                |_, _, cx| cx.stop_propagation(),
                                                            )
                                                            .on_click(cx.listener(
                                                                move |this, _, _, cx| {
                                                                    if this
                                                                        .data
                                                                        .monitor_armed_terminate_pid
                                                                        == Some(pid)
                                                                    {
                                                                        this.data.monitor_armed_terminate_pid =
                                                                            None;
                                                                        this.cancel_session(
                                                                            pid, true, cx,
                                                                        );
                                                                    } else {
                                                                        this.data.monitor_armed_terminate_pid =
                                                                            Some(pid);
                                                                        this.show_toast(
                                                                            tf!(
                                                                                "再次点击以强制断开会话 PID {pid}",
                                                                                "Click again to kill session PID {pid}"
                                                                            ),
                                                                            cx,
                                                                        );
                                                                        cx.notify();
                                                                    }
                                                                },
                                                            ))
                                                            .child(if is_armed {
                                                                tr("确认断开", "Confirm")
                                                            } else {
                                                                tr("断开", "Kill")
                                                            }),
                                                    )
                                                })
                                                .into_any_element()
                                        })
                                }),
                        )
                    }),
            )
            .when(
                m.is_some_and(|metrics| !metrics.top_tables.is_empty()),
                |d| {
                    let top_tables = m.map(|x| x.top_tables.as_slice()).unwrap_or(&[]);
                    d.child(
                        div()
                            .text_size(t.fs_lg())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(if redis {
                                tr("键空间分布", "Keyspace Distribution")
                            } else {
                                tr("存储占用排行", "Top Tables by Storage")
                            }),
                    )
                    .child(
                        div()
                            .border_1()
                            .border_color(t.border)
                            .rounded(px(9.0))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex()
                                    .bg(t.titlebar_bg)
                                    .border_b_1()
                                    .border_color(t.border_strong)
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(div().w(px(130.0)).child("Schema"))
                                    .child(div().flex_1().child(tr("对象", "Object")))
                                    .child(div().w(px(180.0)).child(if redis {
                                        tr("详情", "Details")
                                    } else {
                                        tr("总大小", "Total Size")
                                    }))
                                    .child(div().w(px(110.0)).child(tr("数据", "Data")))
                                    .child(div().w(px(110.0)).child(tr("索引", "Index"))),
                            )
                            .children(top_tables.iter().map(|tbl| {
                                div()
                                    .flex()
                                    .items_center()
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .border_b_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .child(div().w(px(130.0)).text_color(t.text_3).child(tbl.schema.clone()))
                                    .child(div().flex_1().truncate().child(tbl.name.clone()))
                                    .child(div().w(px(180.0)).truncate().text_color(t.text_2).child(tbl.total_size.clone()))
                                    .child(div().w(px(110.0)).text_color(t.text_2).child(tbl.data_size.clone()))
                                    .child(div().w(px(110.0)).text_color(t.text_2).child(tbl.index_size.clone()))
                            })),
                    )
                },
            )
            .into_any_element()
    }
}

fn is_idle_session_state(state: &str) -> bool {
    matches!(
        state.trim().to_ascii_lowercase().as_str(),
        "idle" | "sleep" | "sleeping"
    )
}
