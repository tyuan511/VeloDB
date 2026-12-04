use crate::adapter::{ColumnDef, DbDriver, SchemaObjectType};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::icons::hgi;
use crate::ui::modals::dialog_button;
use crate::ui::sidebar::matches_search_query;
use crate::ui::state::{ActiveModal, GlobalSearchHit, GlobalSearchState};
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement, ParentElement, Styled,
    Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const GLOBAL_SEARCH_CONCURRENCY: usize = 6;
const GLOBAL_SEARCH_MAX_HITS: usize = 200;
const GLOBAL_SEARCH_PER_TABLE_LIMIT: usize = 5;

pub(super) fn build_table_search_sql(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[ColumnDef],
    keyword: &str,
    limit: usize,
    exact: bool,
) -> Option<String> {
    let kw = keyword.trim();
    if kw.is_empty() || columns.is_empty() {
        return None;
    }
    let q_tbl = if schema.is_empty() || driver == DbDriver::Sqlite {
        driver.quote_ident(table)
    } else {
        format!(
            "{}.{}",
            driver.quote_ident(schema),
            driver.quote_ident(table)
        )
    };

    let sql_lit = driver.sql_literal(&Some(kw.to_string()));
    let mut escaped = kw
        .replace('\\', "\\\\")
        .replace('\'', "''")
        .replace('%', "\\%")
        .replace('_', "\\_");
    if driver == DbDriver::Sqlserver {
        // In T-SQL LIKE, `[` begins a character class wildcard and must be escaped.
        escaped = escaped.replace('[', "\\[");
    }
    let pattern = format!("'%{escaped}%'");

    let is_mssql_non_castable = |data_type: &str| -> bool {
        let base = data_type
            .trim()
            .split('(')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        matches!(
            base.as_str(),
            "image"
                | "timestamp"
                | "rowversion"
                | "geometry"
                | "geography"
                | "hierarchyid"
                | "binary"
                | "varbinary"
        )
    };

    let mut predicates = Vec::new();
    for col in columns.iter().take(24) {
        if driver == DbDriver::Sqlserver && is_mssql_non_castable(&col.data_type) {
            continue;
        }
        let q_col = driver.quote_ident(&col.name);
        let pred = if exact {
            if driver.is_postgres() {
                format!("CAST({q_col} AS TEXT) = {sql_lit}")
            } else if driver == DbDriver::Clickhouse {
                format!("toString({q_col}) = {sql_lit}")
            } else if driver.is_mysql_family() {
                format!("CAST({q_col} AS CHAR) = {sql_lit}")
            } else if driver == DbDriver::Sqlserver {
                format!("CAST({q_col} AS NVARCHAR(MAX)) = N{sql_lit}")
            } else {
                format!("CAST({q_col} AS TEXT) = {sql_lit}")
            }
        } else if driver.is_postgres() {
            format!("CAST({q_col} AS TEXT) ILIKE {pattern} ESCAPE '\\'")
        } else if driver == DbDriver::Clickhouse {
            let safe_kw = kw.replace('\\', "\\\\").replace('\'', "''");
            format!("positionCaseInsensitive(toString({q_col}), '{safe_kw}') > 0")
        } else if driver.is_mysql_family() {
            format!("CAST({q_col} AS CHAR) LIKE {pattern}")
        } else if driver == DbDriver::Sqlserver {
            format!("CAST({q_col} AS NVARCHAR(MAX)) LIKE N{pattern} ESCAPE '\\'")
        } else {
            format!("CAST({q_col} AS TEXT) LIKE {pattern} ESCAPE '\\'")
        };
        predicates.push(pred);
    }
    if predicates.is_empty() {
        return None;
    }
    if driver == DbDriver::Sqlserver {
        Some(format!(
            "SELECT TOP ({limit}) * FROM {q_tbl} WHERE {}",
            predicates.join(" OR ")
        ))
    } else {
        Some(format!(
            "SELECT * FROM {q_tbl} WHERE {} LIMIT {limit}",
            predicates.join(" OR ")
        ))
    }
}

fn cell_matches_keyword(val: &str, _kw: &str, kw_lower: &str, exact: bool) -> bool {
    if exact {
        val.to_lowercase() == kw_lower
    } else {
        val.to_ascii_lowercase().contains(kw_lower)
    }
}

impl VeloDbApp {
    pub fn open_global_search_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_driver().uses_json() {
            self.show_toast(
                tr(
                    "当前文档/键值数据库请直接使用左侧搜索框",
                    "Use the sidebar search box for this document/key-value database",
                ),
                cx,
            );
            return;
        }
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "输入要跨表查找的值（如订单号、邮箱、ID）…",
                "Value to search across tables (order ID, email, ID)…",
            ))
        });
        let table_filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr(
                "表名范围过滤（留空扫描当前库全部表）…",
                "Filter table names (leave empty to scan all tables)…",
            ))
        });
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. })
                && matches!(this.data.active_modal, ActiveModal::GlobalSearch)
            {
                this.run_global_search(cx);
            }
        })
        .detach();
        cx.subscribe_in(
            &table_filter_input,
            window,
            |this, _, ev: &InputEvent, _, cx| {
                if matches!(ev, InputEvent::PressEnter { .. })
                    && matches!(this.data.active_modal, ActiveModal::GlobalSearch)
                {
                    this.run_global_search(cx);
                }
            },
        )
        .detach();
        self.global_search_state = Some(GlobalSearchState {
            query_input: input.clone(),
            table_filter_input,
            exact_match: false,
            hits: Vec::new(),
            searched_tables: 0,
            total_tables: 0,
            cancelled: false,
            busy: false,
            error: None,
            req_id: 0,
            cancel_flag: None,
            task_abort: None,
        });
        self.data.active_modal = ActiveModal::GlobalSearch;
        input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub(super) fn cancel_global_search(&mut self, cx: &mut Context<Self>) {
        let mut had_running = false;
        if let Some(st) = self.global_search_state.as_mut() {
            if let Some(flag) = st.cancel_flag.take() {
                flag.store(true, Ordering::SeqCst);
            }
            if let Some(abort) = st.task_abort.take() {
                abort.abort();
                had_running = true;
            }
            if st.busy {
                st.busy = false;
                st.cancelled = true;
                had_running = true;
            }
        }
        if had_running {
            if let Some(adapter) = self.data.adapter.clone() {
                let rt = self.rt.clone();
                rt.spawn(async move {
                    let _ = adapter.cancel_active_queries().await;
                });
            }
            cx.notify();
        }
    }

    fn run_global_search(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let (keyword, table_filter, exact_match, req_id, tables) = {
            let Some(st) = self.global_search_state.as_mut() else {
                return;
            };
            if st.busy {
                return;
            }
            let kw = st.query_input.read(cx).value().trim().to_string();
            if kw.is_empty() {
                st.error = Some(tr("请输入要搜索的关键词", "Enter a keyword to search").into());
                cx.notify();
                return;
            }
            let tbl_filter = st.table_filter_input.read(cx).value().trim().to_string();
            let tables: Vec<(String, String)> = self
                .data
                .schema_objects
                .values()
                .flat_map(|v| v.iter())
                .filter(|o| o.object_type == SchemaObjectType::Table)
                .filter(|o| matches_search_query(&o.schema, &o.name, &tbl_filter))
                .map(|o| (o.schema.clone(), o.name.clone()))
                .collect();
            if tables.is_empty() {
                st.error = Some(
                    tr(
                        "当前筛选条件下没有可扫描的数据表",
                        "No tables match the current filter",
                    )
                    .into(),
                );
                cx.notify();
                return;
            }
            st.req_id = st.req_id.wrapping_add(1);
            st.busy = true;
            st.cancelled = false;
            st.error = None;
            st.hits.clear();
            st.searched_tables = 0;
            st.total_tables = tables.len();
            (kw, tbl_filter, st.exact_match, st.req_id, tables)
        };
        let _ = table_filter;

        let cancel_flag = Arc::new(AtomicBool::new(false));
        let driver = self.active_driver();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<Vec<GlobalSearchHit>>();

        let bg_cancel = Arc::clone(&cancel_flag);
        let bg_rt = rt.clone();
        let handle = rt.spawn(async move {
            let sem = Arc::new(tokio::sync::Semaphore::new(GLOBAL_SEARCH_CONCURRENCY));
            let kw_arc = Arc::new(keyword);
            let kw_lower_arc = Arc::new(kw_arc.to_ascii_lowercase());
            let mut join_set = tokio::task::JoinSet::new();

            for (sch, tbl) in tables {
                if bg_cancel.load(Ordering::Relaxed) {
                    break;
                }
                let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                    break;
                };
                if bg_cancel.load(Ordering::Relaxed) {
                    drop(permit);
                    break;
                }
                let adapter = Arc::clone(&adapter);
                let kw = Arc::clone(&kw_arc);
                let kw_lower = Arc::clone(&kw_lower_arc);
                let cancel = Arc::clone(&bg_cancel);
                let tx = tx.clone();

                join_set.spawn_on(
                    async move {
                        let _permit = permit;
                        if cancel.load(Ordering::Relaxed) {
                            return;
                        }
                        let mut table_hits = Vec::new();
                        if let Ok(st) = adapter.get_table_structure(&sch, &tbl).await {
                            if !cancel.load(Ordering::Relaxed) {
                                if let Some(sql) = build_table_search_sql(
                                    driver,
                                    &sch,
                                    &tbl,
                                    &st.columns,
                                    &kw,
                                    GLOBAL_SEARCH_PER_TABLE_LIMIT,
                                    exact_match,
                                ) {
                                    if let Ok(qres) = adapter.execute_sql(&sql, true).await {
                                        for row in qres.rows.iter() {
                                            let mut matched_col = String::new();
                                            let mut matched_val = String::new();
                                            for (ci, cell) in row.iter().enumerate() {
                                                if let Some(s) = cell {
                                                    if cell_matches_keyword(
                                                        s,
                                                        &kw,
                                                        &kw_lower,
                                                        exact_match,
                                                    ) {
                                                        matched_col = qres
                                                            .columns
                                                            .get(ci)
                                                            .cloned()
                                                            .unwrap_or_else(|| {
                                                                format!("col_{ci}")
                                                            });
                                                        matched_val = s.to_string();
                                                        break;
                                                    }
                                                }
                                            }
                                            if matched_col.is_empty() {
                                                continue;
                                            }
                                            let matched_type = st
                                                .columns
                                                .iter()
                                                .find(|c| c.name == matched_col)
                                                .map(|c| c.data_type.as_str())
                                                .unwrap_or("");
                                            let literal = if driver == DbDriver::Clickhouse
                                                && (matched_type.contains("Int")
                                                    || matched_type.contains("Float")
                                                    || matched_type.contains("Decimal"))
                                                && matched_val
                                                    .trim()
                                                    .parse::<f64>()
                                                    .is_ok_and(f64::is_finite)
                                            {
                                                matched_val.trim().to_string()
                                            } else {
                                                driver.sql_literal(&Some(matched_val.clone()))
                                            };
                                            let where_clause = format!(
                                                "{} = {literal}",
                                                driver.quote_ident(&matched_col),
                                            );
                                            table_hits.push(GlobalSearchHit {
                                                schema: sch.clone(),
                                                table: tbl.clone(),
                                                column: matched_col,
                                                value: matched_val,
                                                where_clause,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                        let _ = tx.send(table_hits);
                    },
                    &bg_rt,
                );
            }

            while join_set.join_next().await.is_some() {
                if bg_cancel.load(Ordering::Relaxed) {
                    join_set.abort_all();
                    break;
                }
            }
        });

        if let Some(st) = self.global_search_state.as_mut() {
            st.cancel_flag = Some(Arc::clone(&cancel_flag));
            st.task_abort = Some(handle.abort_handle());
        }
        cx.notify();

        cx.spawn(async move |this, cx| {
            let mut last_notify = std::time::Instant::now()
                .checked_sub(std::time::Duration::from_millis(100))
                .unwrap_or_else(std::time::Instant::now);
            while let Some(batch) = rx.recv().await {
                let has_hits = !batch.is_empty();
                let mut should_stop = false;
                let should_notify =
                    has_hits || last_notify.elapsed() >= std::time::Duration::from_millis(50);
                if should_notify {
                    last_notify = std::time::Instant::now();
                }
                let updated = this.update(cx, |app, cx| {
                    if app.session_generation != session {
                        should_stop = true;
                        return;
                    }
                    let Some(st) = app.global_search_state.as_mut() else {
                        should_stop = true;
                        return;
                    };
                    if st.req_id != req_id {
                        should_stop = true;
                        return;
                    }
                    st.searched_tables += 1;
                    for hit in batch {
                        if st.hits.len() >= GLOBAL_SEARCH_MAX_HITS {
                            cancel_flag.store(true, Ordering::SeqCst);
                            if let Some(abort) = st.task_abort.take() {
                                abort.abort();
                            }
                            should_stop = true;
                            break;
                        }
                        st.hits.push(hit);
                    }
                    if should_notify || should_stop {
                        cx.notify();
                    }
                });
                if updated.is_err() || should_stop {
                    cancel_flag.store(true, Ordering::SeqCst);
                    break;
                }
            }

            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                if let Some(st) = app.global_search_state.as_mut() {
                    if st.req_id != req_id {
                        return;
                    }
                    st.busy = false;
                    st.cancel_flag = None;
                    st.task_abort = None;
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn modal_global_search(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.global_search_state.as_ref() else {
            return div().into_any_element();
        };
        let busy = st.busy;
        let exact = st.exact_match;
        let total_db_tables = self
            .data
            .schema_objects
            .values()
            .flat_map(|v| v.iter())
            .filter(|o| o.object_type == SchemaObjectType::Table)
            .count();
        let progress_ratio = if st.total_tables > 0 {
            (st.searched_tables as f32 / st.total_tables as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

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
                                div().flex_1().min_w_0().h_full().flex().items_center().child(
                                    Input::new(&st.query_input)
                                        .appearance(false)
                                        .cleanable(true)
                                        .px_0()
                                        .py_0()
                                        .h_full()
                                        .text_size(t.fs_md()),
                                ),
                            ),
                    )
                    .when(!busy, |d| {
                        d.child(
                            dialog_button("gs-run-btn", tr("全库搜索", "Search"), true, t)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.run_global_search(cx);
                                })),
                        )
                    })
                    .when(busy, |d| {
                        d.child(
                            div()
                                .id("gs-stop-btn")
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
                                    this.cancel_global_search(cx);
                                }))
                                .child(tr("停止", "Stop")),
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
                            .child(hgi("table", 12.0, t.text_3))
                            .child(
                                div().flex_1().min_w_0().h_full().flex().items_center().child(
                                    Input::new(&st.table_filter_input)
                                        .appearance(false)
                                        .cleanable(true)
                                        .px_0()
                                        .py_0()
                                        .h_full()
                                        .text_size(t.fs_sm()),
                                ),
                            ),
                    )
                    .child(
                        checkbox_control(
                            "gs-exact-toggle",
                            tr("精确匹配", "Exact Match"),
                            exact,
                            t,
                            cx.listener(|this, &checked, _, cx| {
                                if let Some(st) = this.global_search_state.as_mut() {
                                    st.exact_match = checked;
                                }
                                cx.notify();
                            }),
                        )
                        .h(px(28.0))
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .text_size(t.fs_xs())
                        .hover(|s| s.bg(t.surface_2)),
                    ),
            )
            .when_some(st.error.as_ref(), |d, err| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(t.red_soft)
                        .text_color(t.red)
                        .text_size(t.fs_sm())
                        .child(err.clone()),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.0))
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child({
                                let searched = st.searched_tables;
                                let total = st.total_tables;
                                let hits_len = st.hits.len();
                                if st.busy {
                                    tf!(
                                        "正在并发扫描：{searched} / {total} 张表 · 已命中 {hits_len} 条",
                                        "Scanning: {searched} / {total} tables · {hits_len} hits"
                                    )
                                } else if st.cancelled {
                                    tf!(
                                        "已停止（已扫描 {searched} / {total} 张表，命中 {hits_len} 条记录）",
                                        "Stopped ({searched} / {total} tables scanned, {hits_len} hits)"
                                    )
                                } else if st.searched_tables > 0 {
                                    tf!(
                                        "已扫描 {searched} / {total} 张表，命中 {hits_len} 条记录（点击结果直接跳转定位）",
                                        "Scanned {searched} / {total} tables, {hits_len} hits (click a result to jump)"
                                    )
                                } else {
                                    tf!(
                                        "当前库共 {total_db_tables} 张表，支持 {GLOBAL_SEARCH_CONCURRENCY} 并发流式扫描（每表返回前 {GLOBAL_SEARCH_PER_TABLE_LIMIT} 条，总计上限 {GLOBAL_SEARCH_MAX_HITS} 条）",
                                        "{total_db_tables} tables available, {GLOBAL_SEARCH_CONCURRENCY}x concurrent streaming scan (up to {GLOBAL_SEARCH_PER_TABLE_LIMIT}/table, {GLOBAL_SEARCH_MAX_HITS} max)"
                                    )
                                }
                            }),
                    )
                    .when(st.busy || (st.total_tables > 0 && st.searched_tables > 0), |d| {
                        d.child(
                            div()
                                .w_full()
                                .h(px(3.0))
                                .rounded(px(2.0))
                                .bg(t.surface_2)
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(progress_ratio))
                                        .bg(if st.cancelled { t.amber } else { t.accent }),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .h(px(300.0))
                    .rounded(px(7.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .overflow_y_scrollbar()
                    .p(px(6.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .when(!st.busy && st.searched_tables > 0 && st.hits.is_empty(), |d| {
                        d.child(
                            div()
                                .p(px(16.0))
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .child(tr("未找到匹配的记录", "No matching records found")),
                        )
                    })
                    .children(st.hits.iter().enumerate().map(|(i, hit)| {
                        let sch = hit.schema.clone();
                        let tbl = hit.table.clone();
                        let wh = hit.where_clause.clone();
                        div()
                            .id(("gs-hit", i))
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(6.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border)
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.accent))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.cancel_global_search(cx);
                                this.data.active_modal = ActiveModal::None;
                                this.global_search_state = None;
                                this.open_table_tab(&sch, &tbl, Some(wh.clone()), window, cx);
                            }))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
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
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(t.accent_soft)
                                            .text_color(t.accent)
                                            .text_size(t.fs_xs())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .child(format!("{}.{}", hit.table, hit.column)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(t.fs_sm())
                                            .text_color(t.text_1)
                                            .child(hit.value.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tr("跳转 ↗", "Open ↗")),
                            )
                    })),
            )
            .into_any_element();

        let footer = dialog_button("gs-close-btn", tr("关闭", "Close"), false, t)
            .on_click(cx.listener(|this, _, _, cx| {
                this.cancel_global_search(cx);
                this.data.active_modal = ActiveModal::None;
                this.global_search_state = None;
                cx.notify();
            }))
            .into_any_element();

        self.modal_shell(
            "global-search-modal",
            680.0,
            tr("全局跨表数据搜索 (Find in Database)", "Find in Database").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_cross_table_search_sql_per_driver() {
        let cols = vec![ColumnDef {
            name: "order_no".into(),
            data_type: "varchar".into(),
            is_pk: false,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: false,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }];
        let pg = build_table_search_sql(
            DbDriver::Postgres,
            "public",
            "orders",
            &cols,
            "ORD-1",
            5,
            false,
        )
        .unwrap();
        assert!(pg.contains("CAST(\"order_no\" AS TEXT) ILIKE '%ORD-1%'"));
        let my = build_table_search_sql(
            DbDriver::Mysql,
            "shop",
            "orders",
            &cols,
            "ORD-1",
            5,
            false,
        )
        .unwrap();
        assert!(my.contains("CAST(`order_no` AS CHAR) LIKE '%ORD-1%'"));

        // Exact match mode
        let pg_exact = build_table_search_sql(
            DbDriver::Postgres,
            "public",
            "orders",
            &cols,
            "ORD-1",
            5,
            true,
        )
        .unwrap();
        assert!(pg_exact.contains("CAST(\"order_no\" AS TEXT) = 'ORD-1'"));
        let mssql = build_table_search_sql(
            DbDriver::Sqlserver,
            "dbo",
            "orders",
            &cols,
            "ORD-1",
            5,
            false,
        )
        .unwrap();
        assert!(mssql.starts_with("SELECT TOP (5) * FROM [dbo].[orders] WHERE "));
        assert!(mssql.contains("CAST([order_no] AS NVARCHAR(MAX)) LIKE N'%ORD-1%'"));
        assert!(!mssql.contains("LIMIT"));
        assert!(cell_matches_keyword("ORD-1", "ORD-1", "ord-1", true));
        assert!(cell_matches_keyword("ord-1", "ORD-1", "ord-1", true));
        assert!(!cell_matches_keyword("ORD-10", "ORD-1", "ord-1", true));
        assert!(cell_matches_keyword("ORD-10", "ORD-1", "ord-1", false));

        // MSSQL escapes `[` wildcard in LIKE and skips non-NVARCHAR-castable column types
        let mssql_cols = vec![
            ColumnDef {
                name: "payload".into(),
                data_type: "image".into(),
                is_pk: false,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: true,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
            ColumnDef {
                name: "rv".into(),
                data_type: "rowversion".into(),
                is_pk: false,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
            ColumnDef {
                name: "msg".into(),
                data_type: "nvarchar(200)".into(),
                is_pk: false,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: true,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
        ];
        let mssql_bracket = build_table_search_sql(
            DbDriver::Sqlserver,
            "dbo",
            "logs",
            &mssql_cols,
            "[ERROR]",
            5,
            false,
        )
        .unwrap();
        assert!(!mssql_bracket.contains("[payload]"));
        assert!(!mssql_bracket.contains("[rv]"));
        assert!(mssql_bracket.contains(r"LIKE N'%\[ERROR]%' ESCAPE '\'"));
    }
}
