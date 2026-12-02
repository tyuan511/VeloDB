use crate::adapter::{ColumnDef, DbDriver, IndexDef, TableStructure};
use crate::ui::app::VeloDbApp;
use crate::ui::modals::dialog_button;
use crate::ui::state::{ActiveModal, SchemaDiffItem, SchemaDiffKind, SchemaDiffState};
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, InteractiveElement, ParentElement, Styled,
};
use gpui_component::scroll::ScrollableElement;
use std::collections::BTreeMap;

pub(super) fn compute_schema_diff(
    source: &TableStructure,
    target: &TableStructure,
    driver: DbDriver,
) -> (Vec<SchemaDiffItem>, String) {
    let mut items = Vec::new();
    let mut sql_lines = Vec::new();
    let q_tbl = if target.schema.is_empty() || driver == DbDriver::Sqlite {
        driver.quote_ident(&target.table)
    } else {
        format!(
            "{}.{}",
            driver.quote_ident(&target.schema),
            driver.quote_ident(&target.table)
        )
    };

    let src_cols: BTreeMap<String, &ColumnDef> = source
        .columns
        .iter()
        .map(|c| (c.name.to_ascii_lowercase(), c))
        .collect();
    let dst_cols: BTreeMap<String, &ColumnDef> = target
        .columns
        .iter()
        .map(|c| (c.name.to_ascii_lowercase(), c))
        .collect();

    // 1. Added & modified columns
    for col in source.columns.iter() {
        let key = col.name.to_ascii_lowercase();
        let q_col = driver.quote_ident(&col.name);
        match dst_cols.get(&key) {
            None => {
                let null_sql = if col.nullable { "" } else { " NOT NULL" };
                let def_sql = col
                    .default_expr
                    .as_deref()
                    .filter(|s| !s.trim().is_empty())
                    .map(|d| format!(" DEFAULT {d}"))
                    .unwrap_or_default();
                let stmt = format!(
                    "ALTER TABLE {q_tbl} ADD COLUMN {q_col} {}{null_sql}{def_sql};",
                    col.data_type
                );
                items.push(SchemaDiffItem {
                    kind: SchemaDiffKind::Added,
                    category: "列",
                    name: col.name.clone(),
                    detail: format!("{}{null_sql}{def_sql}", col.data_type),
                });
                sql_lines.push(stmt);
            }
            Some(dst) => {
                let mut diffs = Vec::new();
                if !col.data_type.eq_ignore_ascii_case(&dst.data_type) {
                    diffs.push(format!("类型: {} → {}", dst.data_type, col.data_type));
                }
                if col.nullable != dst.nullable {
                    diffs.push(format!(
                        "可空: {} → {}",
                        if dst.nullable { "NULL" } else { "NOT NULL" },
                        if col.nullable { "NULL" } else { "NOT NULL" }
                    ));
                }
                if col.default_expr != dst.default_expr {
                    diffs.push(format!(
                        "默认值: {} → {}",
                        dst.default_expr.as_deref().unwrap_or("无"),
                        col.default_expr.as_deref().unwrap_or("无")
                    ));
                }
                if !diffs.is_empty() {
                    items.push(SchemaDiffItem {
                        kind: SchemaDiffKind::Changed,
                        category: "列",
                        name: col.name.clone(),
                        detail: diffs.join(" · "),
                    });
                    let null_sql = if col.nullable { "NULL" } else { "NOT NULL" };
                    let def_sql = col
                        .default_expr
                        .as_deref()
                        .filter(|s| !s.trim().is_empty())
                        .map(|d| format!(" DEFAULT {d}"))
                        .unwrap_or_default();
                    if driver.is_mysql_family() {
                        sql_lines.push(format!(
                            "ALTER TABLE {q_tbl} MODIFY COLUMN {q_col} {} {null_sql}{def_sql};",
                            col.data_type
                        ));
                    } else if driver.is_postgres() {
                        if !col.data_type.eq_ignore_ascii_case(&dst.data_type) {
                            sql_lines.push(format!(
                                "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} TYPE {};",
                                col.data_type
                            ));
                        }
                        if col.nullable != dst.nullable {
                            sql_lines.push(format!(
                                "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} {};",
                                if col.nullable {
                                    "DROP NOT NULL"
                                } else {
                                    "SET NOT NULL"
                                }
                            ));
                        }
                        if col.default_expr != dst.default_expr {
                            if let Some(d) = col
                                .default_expr
                                .as_deref()
                                .filter(|s| !s.trim().is_empty())
                            {
                                sql_lines.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} SET DEFAULT {d};"
                                ));
                            } else {
                                sql_lines.push(format!(
                                    "ALTER TABLE {q_tbl} ALTER COLUMN {q_col} DROP DEFAULT;"
                                ));
                            }
                        }
                    } else {
                        sql_lines.push(format!(
                            "-- 请手动修改列 {}: {}",
                            col.name,
                            diffs.join(", ")
                        ));
                    }
                }
            }
        }
    }

    // 2. Dropped columns
    for dst in target.columns.iter() {
        let key = dst.name.to_ascii_lowercase();
        if !src_cols.contains_key(&key) {
            let q_col = driver.quote_ident(&dst.name);
            items.push(SchemaDiffItem {
                kind: SchemaDiffKind::Removed,
                category: "列",
                name: dst.name.clone(),
                detail: format!("目标表多余列 ({})", dst.data_type),
            });
            sql_lines.push(format!("ALTER TABLE {q_tbl} DROP COLUMN {q_col};"));
        }
    }

    // 3. Indexes diff (skip primary key constraint indexes like PRIMARY or *_pkey)
    let is_pk_index = |name: &str| -> bool {
        name.eq_ignore_ascii_case("PRIMARY") || name.to_ascii_lowercase().ends_with("_pkey")
    };
    let src_idx: BTreeMap<String, &IndexDef> = source
        .indexes
        .iter()
        .filter(|i| !is_pk_index(&i.name))
        .map(|i| (i.name.to_ascii_lowercase(), i))
        .collect();
    let dst_idx: BTreeMap<String, &IndexDef> = target
        .indexes
        .iter()
        .filter(|i| !is_pk_index(&i.name))
        .map(|i| (i.name.to_ascii_lowercase(), i))
        .collect();

    for idx in source.indexes.iter().filter(|i| !is_pk_index(&i.name)) {
        let key = idx.name.to_ascii_lowercase();
        if !dst_idx.contains_key(&key) {
            let uniq = if idx.is_unique { "UNIQUE " } else { "" };
            let q_idx = driver.quote_ident(&idx.name);
            items.push(SchemaDiffItem {
                kind: SchemaDiffKind::Added,
                category: "索引",
                name: idx.name.clone(),
                detail: format!("{uniq}({})", idx.columns),
            });
            sql_lines.push(format!(
                "CREATE {uniq}INDEX {q_idx} ON {q_tbl} ({});",
                idx.columns
            ));
        }
    }
    for idx in target.indexes.iter().filter(|i| !is_pk_index(&i.name)) {
        let key = idx.name.to_ascii_lowercase();
        if !src_idx.contains_key(&key) {
            let q_idx = driver.quote_ident(&idx.name);
            items.push(SchemaDiffItem {
                kind: SchemaDiffKind::Removed,
                category: "索引",
                name: idx.name.clone(),
                detail: format!("目标表多余索引 ({})", idx.columns),
            });
            if driver.is_mysql_family() {
                sql_lines.push(format!("DROP INDEX {q_idx} ON {q_tbl};"));
            } else {
                sql_lines.push(format!("DROP INDEX {q_idx};"));
            }
        }
    }

    (items, sql_lines.join("\n"))
}

impl VeloDbApp {
    pub fn open_schema_diff_modal(
        &mut self,
        initial_source: Option<(String, String)>,
        cx: &mut Context<Self>,
    ) {
        let tables: Vec<(String, String)> = self
            .data
            .schema_objects
            .values()
            .flat_map(|v| v.iter())
            .filter(|o| o.object_type == crate::adapter::SchemaObjectType::Table)
            .map(|o| (o.schema.clone(), o.name.clone()))
            .collect();
        if tables.len() < 2 {
            self.show_toast("当前库中至少需要 2 张表才能进行结构对比", cx);
            return;
        }
        let source = initial_source.unwrap_or_else(|| tables[0].clone());
        let target = tables
            .iter()
            .find(|t| *t != &source)
            .cloned()
            .unwrap_or_else(|| tables[0].clone());
        self.schema_diff_state = Some(SchemaDiffState {
            tables,
            source,
            target,
            items: Vec::new(),
            migration_sql: String::new(),
            busy: false,
            compared: false,
            error: None,
            req_id: 0,
        });
        self.data.active_modal = ActiveModal::SchemaDiff;
        self.run_schema_diff(cx);
        cx.notify();
    }

    fn run_schema_diff(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let (src, dst, req_id) = {
            let Some(st) = self.schema_diff_state.as_mut() else {
                return;
            };
            st.req_id = st.req_id.wrapping_add(1);
            st.busy = true;
            st.error = None;
            (st.source.clone(), st.target.clone(), st.req_id)
        };
        let driver = self.active_driver();
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let s = adapter.get_table_structure(&src.0, &src.1).await?;
                    let t = adapter.get_table_structure(&dst.0, &dst.1).await?;
                    Ok::<_, crate::adapter::AdapterError>((s, t))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let Some(st) = app.schema_diff_state.as_mut() else {
                    return;
                };
                if st.req_id != req_id {
                    return;
                }
                st.busy = false;
                match res {
                    Ok(Ok((s, t))) => {
                        let (items, sql) = compute_schema_diff(&s, &t, driver);
                        st.items = items;
                        st.migration_sql = sql;
                        st.compared = true;
                    }
                    Ok(Err(e)) => st.error = Some(format!("加载表结构失败：{e}")),
                    Err(e) => st.error = Some(format!("加载表结构失败：{e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn modal_schema_diff(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.schema_diff_state.as_ref() else {
            return div().into_any_element();
        };
        let sql_copy = st.migration_sql.clone();
        let sql_open = st.migration_sql.clone();
        let tables_count = st.tables.len();

        let picker_row = |label: &'static str, current: &(String, String), is_source: bool| {
            let cur_idx = st
                .tables
                .iter()
                .position(|x| x == current)
                .unwrap_or(0);
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().text_size(t.fs_xs()).text_color(t.text_3).child(label))
                .child(
                    div()
                        .h(t.control_h())
                        .px(px(8.0))
                        .rounded(px(6.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .id(if is_source { "sd-src-prev" } else { "sd-dst-prev" })
                                .px(px(5.0))
                                .cursor_pointer()
                                .text_color(t.text_2)
                                .hover(|s| s.text_color(t.text_1))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(st) = this.schema_diff_state.as_mut() {
                                        let next = (cur_idx + tables_count - 1) % tables_count;
                                        if is_source {
                                            st.source = st.tables[next].clone();
                                        } else {
                                            st.target = st.tables[next].clone();
                                        }
                                    }
                                    this.run_schema_diff(cx);
                                }))
                                .child("‹"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(t.fs_sm())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.text_1)
                                .flex()
                                .justify_center()
                                .child(current.1.clone()),
                        )
                        .child(
                            div()
                                .id(if is_source { "sd-src-next" } else { "sd-dst-next" })
                                .px(px(5.0))
                                .cursor_pointer()
                                .text_color(t.text_2)
                                .hover(|s| s.text_color(t.text_1))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(st) = this.schema_diff_state.as_mut() {
                                        let next = (cur_idx + 1) % tables_count;
                                        if is_source {
                                            st.source = st.tables[next].clone();
                                        } else {
                                            st.target = st.tables[next].clone();
                                        }
                                    }
                                    this.run_schema_diff(cx);
                                }))
                                .child("›"),
                        ),
                )
        };

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(10.0))
                    .child(picker_row("基准表 (Source)", &st.source, true))
                    .child(div().pb(px(6.0)).text_color(t.text_3).child("→"))
                    .child(picker_row("目标表 (Target)", &st.target, false)),
            )
            .when_some(st.error.as_ref(), |d, err| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(t.red_soft)
                        .text_color(t.red)
                        .text_size(t.fs_sm())
                        .child(err.clone()),
                )
            })
            .child(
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
                        d.child(div().text_size(t.fs_sm()).text_color(t.text_3).child("正在对比表结构…"))
                    })
                    .when(!st.busy && st.compared && st.items.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(t.fs_sm())
                                .text_color(t.green)
                                .child("✓ 两张表的列与索引结构完全一致"),
                        )
                    })
                    .children(st.items.iter().enumerate().map(|(i, item)| {
                        let (badge, bg, fg) = match item.kind {
                            SchemaDiffKind::Added => ("+ 新增", t.green_soft, t.green),
                            SchemaDiffKind::Removed => ("- 删除", t.red_soft, t.red),
                            SchemaDiffKind::Changed => ("~ 变更", t.amber_soft, t.amber),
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
                    })),
            )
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
                                .child("生成的迁移 SQL（将目标表同步为基准表结构）"),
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
                                .text_size(t.fs_xs())
                                .text_color(t.text_1)
                                .child(st.migration_sql.clone()),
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
                    dialog_button("sd-copy-sql", "复制 SQL", false, t).on_click(cx.listener(
                        move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                sql_copy.clone(),
                            ));
                            this.show_toast("已复制迁移 SQL", cx);
                        },
                    )),
                )
            }))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        dialog_button("sd-close", "关闭", false, t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.data.active_modal = ActiveModal::None;
                                this.schema_diff_state = None;
                                cx.notify();
                            },
                        )),
                    )
                    .when(has_sql, |d| {
                        d.child(
                            dialog_button("sd-open-sql", "在 SQL 工作台打开", true, t).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.data.active_modal = ActiveModal::None;
                                    this.schema_diff_state = None;
                                    this.add_sql_tab_with_sql(
                                        sql_open.clone(),
                                        window,
                                        cx,
                                    );
                                }),
                            ),
                        )
                    }),
            )
            .into_any_element();

        self.modal_shell(
            "schema-diff-modal",
            680.0,
            "表结构差异对比 (Schema Diff)".into(),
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

    fn col(name: &str, data_type: &str, nullable: bool) -> ColumnDef {
        ColumnDef {
            name: name.into(),
            data_type: data_type.into(),
            is_pk: name == "id",
            fk_table: None,
            fk_column: None,
            nullable,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }
    }

    #[test]
    fn computes_column_and_index_diff_with_alter_sql() {
        let src = TableStructure {
            schema: "public".into(),
            table: "users_v2".into(),
            columns: vec![
                col("id", "int8", false),
                col("email", "varchar(255)", false),
                col("phone", "varchar(32)", true),
            ]
            .into(),
            indexes: vec![IndexDef {
                name: "idx_users_phone".into(),
                columns: "phone".into(),
                is_unique: false,
                method: "btree".into(),
                size: String::new(),
                scans: String::new(),
            }],
            constraints: Vec::new(),
            ddl: String::new(),
        };
        let dst = TableStructure {
            schema: "public".into(),
            table: "users".into(),
            columns: vec![
                col("id", "int8", false),
                col("email", "varchar(128)", true),
                col("legacy", "text", true),
            ]
            .into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: String::new(),
        };
        let (items, sql) = compute_schema_diff(&src, &dst, DbDriver::Postgres);
        assert!(items.iter().any(|i| i.kind == SchemaDiffKind::Added && i.name == "phone"));
        assert!(items.iter().any(|i| i.kind == SchemaDiffKind::Changed && i.name == "email"));
        assert!(items.iter().any(|i| i.kind == SchemaDiffKind::Removed && i.name == "legacy"));
        assert!(sql.contains("ADD COLUMN \"phone\""));
        assert!(sql.contains("ALTER COLUMN \"email\" TYPE varchar(255)"));
        assert!(sql.contains("DROP COLUMN \"legacy\""));
        assert!(sql.contains("CREATE INDEX \"idx_users_phone\""));
    }
}
