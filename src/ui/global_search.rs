use crate::adapter::{ColumnDef, DbDriver, SchemaObjectType};
use crate::ui::app::VeloDbApp;
use crate::ui::icons::hgi;
use crate::ui::modals::dialog_button;
use crate::ui::state::{ActiveModal, GlobalSearchHit, GlobalSearchState};
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement, ParentElement, Styled,
    Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;

pub(super) fn build_table_search_sql(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[ColumnDef],
    keyword: &str,
    limit: usize,
) -> Option<String> {
    let kw = keyword.trim();
    if kw.is_empty() || columns.is_empty() {
        return None;
    }
    let escaped = kw
        .replace('\\', "\\\\")
        .replace('\'', "''")
        .replace('%', "\\%")
        .replace('_', "\\_");
    let pattern = format!("'%{escaped}%'");
    let q_tbl = if schema.is_empty() || driver == DbDriver::Sqlite {
        driver.quote_ident(table)
    } else {
        format!("{}.{}", driver.quote_ident(schema), driver.quote_ident(table))
    };

    let mut predicates = Vec::new();
    for col in columns.iter().take(24) {
        let q_col = driver.quote_ident(&col.name);
        let pred = if driver.is_postgres() {
            format!("CAST({q_col} AS TEXT) ILIKE {pattern} ESCAPE '\\'")
        } else if driver == DbDriver::Clickhouse {
            let safe_kw = kw.replace('\\', "\\\\").replace('\'', "''");
            format!("positionCaseInsensitive(toString({q_col}), '{safe_kw}') > 0")
        } else if driver.is_mysql_family() {
            format!("CAST({q_col} AS CHAR) LIKE {pattern}")
        } else {
            format!("CAST({q_col} AS TEXT) LIKE {pattern} ESCAPE '\\'")
        };
        predicates.push(pred);
    }
    if predicates.is_empty() {
        return None;
    }
    Some(format!(
        "SELECT * FROM {q_tbl} WHERE {} LIMIT {limit}",
        predicates.join(" OR ")
    ))
}

impl VeloDbApp {
    pub fn open_global_search_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_driver().uses_json() {
            self.show_toast("当前文档/键值数据库请直接使用左侧搜索框", cx);
            return;
        }
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("输入要跨表查找的值（如订单号、邮箱、ID）…"));
        cx.subscribe_in(&input, window, |this, _, ev: &InputEvent, _, cx| {
            if matches!(ev, InputEvent::PressEnter { .. })
                && matches!(this.data.active_modal, ActiveModal::GlobalSearch)
            {
                this.run_global_search(cx);
            }
        })
        .detach();
        self.global_search_state = Some(GlobalSearchState {
            query_input: input.clone(),
            hits: Vec::new(),
            searched_tables: 0,
            busy: false,
            error: None,
            req_id: 0,
        });
        self.data.active_modal = ActiveModal::GlobalSearch;
        input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn run_global_search(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let (keyword, req_id) = {
            let Some(st) = self.global_search_state.as_mut() else {
                return;
            };
            if st.busy {
                return;
            }
            let kw = st.query_input.read(cx).value().trim().to_string();
            if kw.is_empty() {
                st.error = Some("请输入要搜索的关键词".into());
                cx.notify();
                return;
            }
            st.req_id = st.req_id.wrapping_add(1);
            st.busy = true;
            st.error = None;
            st.hits.clear();
            st.searched_tables = 0;
            (kw, st.req_id)
        };
        let tables: Vec<(String, String)> = self
            .data
            .schema_objects
            .values()
            .flat_map(|v| v.iter())
            .filter(|o| o.object_type == SchemaObjectType::Table)
            .take(30)
            .map(|o| (o.schema.clone(), o.name.clone()))
            .collect();
        let driver = self.active_driver();
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res: (usize, Vec<GlobalSearchHit>) = rt
                .spawn(async move {
                    let kw_lower = keyword.to_ascii_lowercase();
                    let mut hits = Vec::new();
                    let mut scanned = 0usize;
                    for (sch, tbl) in tables {
                        let Ok(st) = adapter.get_table_structure(&sch, &tbl).await else {
                            continue;
                        };
                        scanned += 1;
                        let Some(sql) =
                            build_table_search_sql(driver, &sch, &tbl, &st.columns, &keyword, 5)
                        else {
                            continue;
                        };
                        let Ok(qres) = adapter.execute_sql(&sql, true).await else {
                            continue;
                        };
                        for row in qres.rows {
                            let mut matched_col = String::new();
                            let mut matched_val = String::new();
                            for (ci, cell) in row.iter().enumerate() {
                                if let Some(s) = cell {
                                    if s.to_ascii_lowercase().contains(&kw_lower) {
                                        matched_col = qres
                                            .columns
                                            .get(ci)
                                            .cloned()
                                            .unwrap_or_else(|| format!("col_{ci}"));
                                        matched_val = s.clone();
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
                                && matched_val.trim().parse::<f64>().is_ok_and(f64::is_finite)
                            {
                                matched_val.trim().to_string()
                            } else {
                                driver.sql_literal(&Some(matched_val.clone()))
                            };
                            let where_clause = format!(
                                "{} = {literal}",
                                driver.quote_ident(&matched_col),
                            );
                            hits.push(GlobalSearchHit {
                                schema: sch.clone(),
                                table: tbl.clone(),
                                column: matched_col,
                                value: matched_val,
                                where_clause,
                            });
                            if hits.len() >= 100 {
                                return (scanned, hits);
                            }
                        }
                    }
                    (scanned, hits)
                })
                .await
                .unwrap_or((0, Vec::new()));

            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                if let Some(st) = app.global_search_state.as_mut() {
                    if st.req_id != req_id {
                        return;
                    }
                    st.busy = false;
                    st.searched_tables = res.0;
                    st.hits = res.1;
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
                                        .px_0()
                                        .py_0()
                                        .h_full()
                                        .text_size(t.fs_md()),
                                ),
                            ),
                    )
                    .child(
                        dialog_button(
                            "gs-run-btn",
                            if busy { "搜索中…" } else { "全库搜索" },
                            true,
                            t,
                        )
                        .when(busy, |b| b.opacity(0.45).cursor_default())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if !busy {
                                this.run_global_search(cx);
                            }
                        })),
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
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(if st.busy {
                        "正在并发扫描数据表…".to_string()
                    } else if st.searched_tables > 0 {
                        format!(
                            "已扫描 {} 张表，命中 {} 条记录（点击结果直接跳转定位）",
                            st.searched_tables,
                            st.hits.len()
                        )
                    } else {
                        "最多扫描当前库前 30 张表，每张表返回前 5 条命中".to_string()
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
                                .child("未找到匹配的记录"),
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
                                this.data.active_modal = ActiveModal::None;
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
                            .child(div().text_size(t.fs_xs()).text_color(t.text_3).child("跳转 ↗"))
                    })),
            )
            .into_any_element();

        let footer = dialog_button("gs-close-btn", "关闭", false, t)
            .on_click(cx.listener(|this, _, _, cx| {
                this.data.active_modal = ActiveModal::None;
                this.global_search_state = None;
                cx.notify();
            }))
            .into_any_element();

        self.modal_shell(
            "global-search-modal",
            660.0,
            "全局跨表数据搜索 (Find in Database)".into(),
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
            fk_table: None,
            fk_column: None,
            nullable: false,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }];
        let pg = build_table_search_sql(DbDriver::Postgres, "public", "orders", &cols, "ORD-1", 5)
            .unwrap();
        assert!(pg.contains("CAST(\"order_no\" AS TEXT) ILIKE '%ORD-1%'"));
        let my = build_table_search_sql(DbDriver::Mysql, "shop", "orders", &cols, "ORD-1", 5)
            .unwrap();
        assert!(my.contains("CAST(`order_no` AS CHAR) LIKE '%ORD-1%'"));
    }
}
