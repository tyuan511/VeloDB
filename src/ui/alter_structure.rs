use crate::adapter::DbDriver;
use crate::ui::app::VeloDbApp;
use crate::ui::create_table::default_text_type_for_driver;
use crate::ui::modals::dialog_button;
use crate::ui::state::{ActiveModal, AlterStructureModalState, AlterStructureMode};
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement, ParentElement, Styled,
    Window,
};
use gpui_component::input::{Input, InputState};
use gpui_component::scroll::ScrollableElement;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AlterStructureSpec {
    AddColumn {
        name: String,
        data_type: String,
        nullable: bool,
        default_expr: String,
    },
    ModifyColumn {
        original_name: String,
        original_type: String,
        original_nullable: bool,
        original_default: String,
        name: String,
        data_type: String,
        nullable: bool,
        default_expr: String,
    },
    DropColumn {
        column_name: String,
    },
    CreateIndex {
        index_name: String,
        columns_csv: String,
        unique: bool,
    },
    DropIndex {
        index_name: String,
    },
}

fn clickhouse_nullable_type(ty: &str, nullable: bool) -> String {
    let trimmed = ty.trim();
    if nullable {
        if trimmed.starts_with("Nullable(") && trimmed.ends_with(')') {
            trimmed.to_string()
        } else {
            format!("Nullable({trimmed})")
        }
    } else if let Some(inner) = trimmed
        .strip_prefix("Nullable(")
        .and_then(|s| s.strip_suffix(')'))
    {
        inner.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

fn qualify_table(driver: DbDriver, schema: &str, table: &str) -> String {
    if schema.trim().is_empty()
        || (driver == DbDriver::Sqlite && schema.trim().eq_ignore_ascii_case("main"))
    {
        driver.quote_ident(table.trim())
    } else {
        format!(
            "{}.{}",
            driver.quote_ident(schema.trim()),
            driver.quote_ident(table.trim())
        )
    }
}

/// Generates individual executable DDL statements for the requested structure change.
pub fn build_alter_structure_statements(
    driver: DbDriver,
    schema: &str,
    table: &str,
    spec: &AlterStructureSpec,
) -> Result<Vec<String>, String> {
    if !driver.supports_ddl() {
        return Err(format!("{} 暂不支持表结构修改", driver.display_name()));
    }
    let fq = qualify_table(driver, schema, table);
    match spec {
        AlterStructureSpec::AddColumn {
            name,
            data_type,
            nullable,
            default_expr,
        } => {
            let col = name.trim();
            if col.is_empty() {
                return Err("请输入字段名".into());
            }
            let ty = data_type.trim();
            if ty.is_empty() {
                return Err("请输入数据类型".into());
            }
            let col_q = driver.quote_ident(col);
            let mut sql = if driver == DbDriver::Clickhouse {
                let effective_ty = clickhouse_nullable_type(ty, *nullable);
                format!("ALTER TABLE {fq} ADD COLUMN {col_q} {effective_ty}")
            } else {
                let null_sql = if *nullable { "" } else { " NOT NULL" };
                format!("ALTER TABLE {fq} ADD COLUMN {col_q} {ty}{null_sql}")
            };
            if !default_expr.trim().is_empty() {
                sql.push_str(&format!(" DEFAULT {}", default_expr.trim()));
            }
            sql.push(';');
            Ok(vec![sql])
        }
        AlterStructureSpec::ModifyColumn {
            original_name,
            original_type,
            original_nullable,
            original_default,
            name,
            data_type,
            nullable,
            default_expr,
        } => {
            if driver == DbDriver::Sqlite {
                return Err("SQLite 不支持直接 ALTER COLUMN 修改列定义，请在 SQL 页签重建表".into());
            }
            let new_col = name.trim();
            if new_col.is_empty() {
                return Err("请输入字段名".into());
            }
            let ty = data_type.trim();
            if ty.is_empty() {
                return Err("请输入数据类型".into());
            }
            let orig_q = driver.quote_ident(original_name.trim());
            let new_q = driver.quote_ident(new_col);

            if driver.is_postgres() {
                let mut stmts = Vec::new();
                if original_name.trim() != new_col {
                    stmts.push(format!(
                        "ALTER TABLE {fq} RENAME COLUMN {orig_q} TO {new_q};"
                    ));
                }
                let mut alter_clauses = Vec::new();
                if !ty.eq_ignore_ascii_case(original_type.trim()) {
                    alter_clauses.push(format!("ALTER COLUMN {new_q} TYPE {ty}"));
                }
                if *nullable != *original_nullable {
                    if *nullable {
                        alter_clauses.push(format!("ALTER COLUMN {new_q} DROP NOT NULL"));
                    } else {
                        alter_clauses.push(format!("ALTER COLUMN {new_q} SET NOT NULL"));
                    }
                }
                if default_expr.trim() != original_default.trim() {
                    if default_expr.trim().is_empty() {
                        alter_clauses.push(format!("ALTER COLUMN {new_q} DROP DEFAULT"));
                    } else {
                        alter_clauses.push(format!(
                            "ALTER COLUMN {new_q} SET DEFAULT {}",
                            default_expr.trim()
                        ));
                    }
                }
                if !alter_clauses.is_empty() {
                    stmts.push(format!(
                        "ALTER TABLE {fq} {};",
                        alter_clauses.join(", ")
                    ));
                }
                if stmts.is_empty() {
                    return Err("未检测到任何字段修改".into());
                }
                Ok(stmts)
            } else if driver.is_mysql_family() {
                let null_sql = if *nullable { "NULL" } else { "NOT NULL" };
                let def_sql = if default_expr.trim().is_empty() {
                    String::new()
                } else {
                    format!(" DEFAULT {}", default_expr.trim())
                };
                if original_name.trim() != new_col {
                    Ok(vec![format!(
                        "ALTER TABLE {fq} CHANGE COLUMN {orig_q} {new_q} {ty} {null_sql}{def_sql};"
                    )])
                } else {
                    Ok(vec![format!(
                        "ALTER TABLE {fq} MODIFY COLUMN {new_q} {ty} {null_sql}{def_sql};"
                    )])
                }
            } else if driver == DbDriver::Clickhouse {
                let mut stmts = Vec::new();
                if original_name.trim() != new_col {
                    stmts.push(format!(
                        "ALTER TABLE {fq} RENAME COLUMN {orig_q} TO {new_q};"
                    ));
                }
                let effective_ty = clickhouse_nullable_type(ty, *nullable);
                let def_sql = if default_expr.trim().is_empty() {
                    String::new()
                } else {
                    format!(" DEFAULT {}", default_expr.trim())
                };
                stmts.push(format!(
                    "ALTER TABLE {fq} MODIFY COLUMN {new_q} {effective_ty}{def_sql};"
                ));
                Ok(stmts)
            } else {
                // SQL Server
                let mut stmts = Vec::new();
                if original_name.trim() != new_col {
                    stmts.push(format!(
                        "EXEC sp_rename '{}.{}', '{}', 'COLUMN';",
                        qualify_table(driver, schema, table).replace(['[', ']'], ""),
                        original_name.trim().replace('\'', "''"),
                        new_col.replace('\'', "''"),
                    ));
                }
                let null_sql = if *nullable { "NULL" } else { "NOT NULL" };
                stmts.push(format!(
                    "ALTER TABLE {fq} ALTER COLUMN {new_q} {ty} {null_sql};"
                ));
                Ok(stmts)
            }
        }
        AlterStructureSpec::DropColumn { column_name } => {
            let col_q = driver.quote_ident(column_name.trim());
            Ok(vec![format!("ALTER TABLE {fq} DROP COLUMN {col_q};")])
        }
        AlterStructureSpec::CreateIndex {
            index_name,
            columns_csv,
            unique,
        } => {
            if driver == DbDriver::Clickhouse {
                return Err("ClickHouse 请通过 ORDER BY 或 skipping index 管理索引".into());
            }
            let cols: Vec<String> = columns_csv
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|c| driver.quote_ident(c))
                .collect();
            if cols.is_empty() {
                return Err("请输入至少一个索引字段（多个字段用逗号分隔）".into());
            }
            let idx = index_name.trim();
            if idx.is_empty() {
                return Err("请输入索引名".into());
            }
            let unique_kw = if *unique { "UNIQUE " } else { "" };
            Ok(vec![format!(
                "CREATE {unique_kw}INDEX {} ON {fq} ({});",
                driver.quote_ident(idx),
                cols.join(", ")
            )])
        }
        AlterStructureSpec::DropIndex { index_name } => {
            let idx = index_name.trim();
            if idx.is_empty() {
                return Err("索引名不能为空".into());
            }
            let idx_q = driver.quote_ident(idx);
            if driver.is_mysql_family() {
                Ok(vec![format!("ALTER TABLE {fq} DROP INDEX {idx_q};")])
            } else if driver == DbDriver::Sqlserver {
                Ok(vec![format!("DROP INDEX {idx_q} ON {fq};")])
            } else if driver == DbDriver::Sqlite || schema.trim().is_empty() {
                Ok(vec![format!("DROP INDEX {idx_q};")])
            } else {
                Ok(vec![format!(
                    "DROP INDEX {}.{};",
                    driver.quote_ident(schema.trim()),
                    idx_q
                )])
            }
        }
    }
}

impl VeloDbApp {
    pub fn open_alter_structure_modal(
        &mut self,
        mode: AlterStructureMode,
        col_defaults: Option<(String, String, bool, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.active_driver().supports_ddl() {
            self.show_toast("当前数据库不支持表结构修改", cx);
            return;
        }
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast("当前连接为只读模式，无法修改表结构", cx);
            return;
        }
        let Some(ts) = self.active_tab().and_then(|t| t.table_state.as_ref()) else {
            return;
        };
        let schema = ts.schema.clone();
        let table = ts.table.clone();
        let default_ty = default_text_type_for_driver(self.active_driver());
        let first_col = ts
            .columns
            .first()
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "id".into());

        let (c_name, c_type, c_nullable, c_def) = col_defaults.unwrap_or_else(|| {
            (
                "new_column".to_string(),
                default_ty.to_string(),
                true,
                String::new(),
            )
        });
        let orig_type = c_type.clone();
        let orig_default = c_def.clone();
        let col_name_input = cx.new(|cx| InputState::new(window, cx).default_value(c_name));
        let col_type_input = cx.new(|cx| InputState::new(window, cx).default_value(c_type));
        let col_default_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("可选，如 'pending' 或 0")
                .default_value(c_def)
        });
        let idx_name_input = cx.new(|cx| {
            InputState::new(window, cx).default_value(format!("idx_{}_{}", table, first_col))
        });
        let idx_cols_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("多个字段用逗号分隔")
                .default_value(first_col)
        });

        let focus_target = match &mode {
            AlterStructureMode::AddColumn | AlterStructureMode::ModifyColumn { .. } => {
                Some(col_name_input.clone())
            }
            AlterStructureMode::CreateIndex => Some(idx_name_input.clone()),
            _ => None,
        };

        self.alter_structure_state = Some(AlterStructureModalState {
            schema,
            table,
            mode,
            orig_type,
            orig_nullable: c_nullable,
            orig_default,
            col_name_input,
            col_type_input,
            col_default_input,
            nullable: c_nullable,
            idx_name_input,
            idx_cols_input,
            idx_unique: false,
            busy: false,
            error: None,
        });
        self.data.active_modal = ActiveModal::AlterStructure;
        if let Some(target) = focus_target {
            target.focus_handle(cx).focus(window, cx);
        }
        cx.notify();
    }

    fn current_alter_structure_statements(&self, cx: &gpui::App) -> Result<Vec<String>, String> {
        let Some(st) = self.alter_structure_state.as_ref() else {
            return Err("表结构修改状态未初始化".into());
        };
        let spec = match &st.mode {
            AlterStructureMode::AddColumn => AlterStructureSpec::AddColumn {
                name: st.col_name_input.read(cx).value().to_string(),
                data_type: st.col_type_input.read(cx).value().to_string(),
                nullable: st.nullable,
                default_expr: st.col_default_input.read(cx).value().to_string(),
            },
            AlterStructureMode::ModifyColumn { original_name } => {
                AlterStructureSpec::ModifyColumn {
                    original_name: original_name.clone(),
                    original_type: st.orig_type.clone(),
                    original_nullable: st.orig_nullable,
                    original_default: st.orig_default.clone(),
                    name: st.col_name_input.read(cx).value().to_string(),
                    data_type: st.col_type_input.read(cx).value().to_string(),
                    nullable: st.nullable,
                    default_expr: st.col_default_input.read(cx).value().to_string(),
                }
            }
            AlterStructureMode::DropColumn { column_name } => AlterStructureSpec::DropColumn {
                column_name: column_name.clone(),
            },
            AlterStructureMode::CreateIndex => AlterStructureSpec::CreateIndex {
                index_name: st.idx_name_input.read(cx).value().to_string(),
                columns_csv: st.idx_cols_input.read(cx).value().to_string(),
                unique: st.idx_unique,
            },
            AlterStructureMode::DropIndex { index_name } => AlterStructureSpec::DropIndex {
                index_name: index_name.clone(),
            },
        };
        build_alter_structure_statements(self.active_driver(), &st.schema, &st.table, &spec)
    }

    fn submit_alter_structure(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let stmts = match self.current_alter_structure_statements(cx) {
            Ok(s) => s,
            Err(err) => {
                if let Some(st) = self.alter_structure_state.as_mut() {
                    st.error = Some(err);
                }
                cx.notify();
                return;
            }
        };
        if let Some(st) = self.alter_structure_state.as_mut() {
            if st.busy {
                return;
            }
            st.busy = true;
            st.error = None;
        }
        cx.notify();

        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res: Result<(), String> = rt
                    .spawn(async move {
                        for sql in stmts {
                            adapter
                                .execute_sql(&sql, false)
                                .await
                                .map_err(|e| e.to_string())?;
                        }
                        Ok(())
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);
                let _ = this.update_in(cx, |app, _, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    if let Some(st) = app.alter_structure_state.as_mut() {
                        st.busy = false;
                    }
                    match res {
                        Ok(()) => {
                            app.data.active_modal = ActiveModal::None;
                            app.alter_structure_state = None;
                            app.reload_active_table(cx);
                            app.show_toast("表结构变更已执行并刷新", cx);
                        }
                        Err(e) => {
                            if let Some(st) = app.alter_structure_state.as_mut() {
                                st.error = Some(format!("执行失败：{e}"));
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub(super) fn modal_alter_structure(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(st) = self.alter_structure_state.as_ref() else {
            return div().into_any_element();
        };

        let title = match &st.mode {
            AlterStructureMode::AddColumn => format!("新增字段 · {}", st.table),
            AlterStructureMode::ModifyColumn { original_name } => {
                format!("修改字段 {original_name} · {}", st.table)
            }
            AlterStructureMode::DropColumn { column_name } => {
                format!("删除字段 {column_name} · {}", st.table)
            }
            AlterStructureMode::CreateIndex => format!("新建索引 · {}", st.table),
            AlterStructureMode::DropIndex { index_name } => {
                format!("删除索引 {index_name} · {}", st.table)
            }
        };

        let stmts_res = self.current_alter_structure_statements(cx);
        let ddl_preview = match &stmts_res {
            Ok(list) => list.join("\n"),
            Err(hint) => format!("-- {hint}"),
        };
        let can_exec = stmts_res.is_ok();

        let field = |label: &'static str, input: &gpui::Entity<InputState>| {
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(div().text_size(t.fs_xs()).text_color(t.text_3).child(label))
                .child(
                    div()
                        .h(t.control_h())
                        .px(px(10.0))
                        .rounded(px(6.0))
                        .bg(t.panel_bg)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .items_center()
                        .child(
                            Input::new(input)
                                .appearance(false)
                                .px_0()
                                .py_0()
                                .h(t.control_h())
                                .text_size(t.fs_md()),
                        ),
                )
        };

        let mut form = div().flex().flex_col().gap(px(10.0));
        match &st.mode {
            AlterStructureMode::AddColumn | AlterStructureMode::ModifyColumn { .. } => {
                form = form
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(10.0))
                            .child(field("字段名", &st.col_name_input))
                            .child(field("数据类型", &st.col_type_input)),
                    )
                    .child(field("默认值表达式（可选）", &st.col_default_input))
                    .child(
                        div()
                            .id("alter-col-nullable")
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .text_size(t.fs_sm())
                            .text_color(if st.nullable { t.text_2 } else { t.accent })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(s) = this.alter_structure_state.as_mut() {
                                    s.nullable = !s.nullable;
                                }
                                cx.notify();
                            }))
                            .child(if st.nullable {
                                "☐ NOT NULL（当前允许空值 NULL）"
                            } else {
                                "☑ NOT NULL（非空约束）"
                            }),
                    );
            }
            AlterStructureMode::CreateIndex => {
                form = form
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(10.0))
                            .child(field("索引名称", &st.idx_name_input))
                            .child(field("索引字段（逗号分隔）", &st.idx_cols_input)),
                    )
                    .child(
                        div()
                            .id("alter-idx-unique")
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .cursor_pointer()
                            .text_size(t.fs_sm())
                            .text_color(if st.idx_unique { t.accent } else { t.text_2 })
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(s) = this.alter_structure_state.as_mut() {
                                    s.idx_unique = !s.idx_unique;
                                }
                                cx.notify();
                            }))
                            .child(if st.idx_unique {
                                "☑ UNIQUE 唯一索引"
                            } else {
                                "☐ UNIQUE 唯一索引"
                            }),
                    );
            }
            AlterStructureMode::DropColumn { column_name } => {
                form = form.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(6.0))
                        .bg(t.red_soft)
                        .text_size(t.fs_sm())
                        .text_color(t.red)
                        .child(format!(
                            "确认要从表 {} 删除字段「{column_name}」吗？该字段数据将一并删除。",
                            st.table
                        )),
                );
            }
            AlterStructureMode::DropIndex { index_name } => {
                form = form.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(6.0))
                        .bg(t.amber_soft)
                        .text_size(t.fs_sm())
                        .text_color(t.amber)
                        .child(format!("确认要删除索引「{index_name}」吗？")),
                );
            }
        }

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(form)
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .max_h(px(130.0))
                    .overflow_y_scrollbar()
                    .text_size(t.fs_xs())
                    .text_color(t.text_2)
                    .child(ddl_preview.clone()),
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
            .into_any_element();

        let busy = st.busy;
        let is_danger = matches!(
            st.mode,
            AlterStructureMode::DropColumn { .. } | AlterStructureMode::DropIndex { .. }
        );
        let ddl_for_sql = ddl_preview;
        let footer = div()
            .flex()
            .gap(px(8.0))
            .child(
                dialog_button("alter-open-sql", "在 SQL 页签编辑", false, t).on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.alter_structure_state = None;
                        this.add_sql_tab_with_sql(ddl_for_sql.clone(), window, cx);
                    }),
                ),
            )
            .child(
                dialog_button("alter-cancel", "取消", false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.alter_structure_state = None;
                        cx.notify();
                    },
                )),
            )
            .when(can_exec, |d| {
                d.child(
                    dialog_button(
                        "alter-exec",
                        if busy {
                            "执行中…"
                        } else if is_danger {
                            "确认删除"
                        } else {
                            "立即执行"
                        },
                        true,
                        t,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !busy {
                            this.submit_alter_structure(cx);
                        }
                    })),
                )
            })
            .into_any_element();

        self.modal_shell(
            "alter-structure-modal",
            560.0,
            title.into(),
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
    fn builds_alter_column_and_index_sql_per_driver() {
        let pg_mod = build_alter_structure_statements(
            DbDriver::Postgres,
            "public",
            "orders",
            &AlterStructureSpec::ModifyColumn {
                original_name: "note".into(),
                original_type: "varchar(64)".into(),
                original_nullable: true,
                original_default: String::new(),
                name: "memo".into(),
                data_type: "text".into(),
                nullable: false,
                default_expr: "''".into(),
            },
        )
        .unwrap();
        assert_eq!(pg_mod.len(), 2);
        assert_eq!(
            pg_mod[0],
            "ALTER TABLE \"public\".\"orders\" RENAME COLUMN \"note\" TO \"memo\";"
        );
        assert_eq!(
            pg_mod[1],
            "ALTER TABLE \"public\".\"orders\" ALTER COLUMN \"memo\" TYPE text, ALTER COLUMN \"memo\" SET NOT NULL, ALTER COLUMN \"memo\" SET DEFAULT '';"
        );

        let ch_unwrap = build_alter_structure_statements(
            DbDriver::Clickhouse,
            "analytics",
            "events",
            &AlterStructureSpec::ModifyColumn {
                original_name: "tag".into(),
                original_type: "Nullable(String)".into(),
                original_nullable: true,
                original_default: String::new(),
                name: "tag".into(),
                data_type: "Nullable(String)".into(),
                nullable: false,
                default_expr: String::new(),
            },
        )
        .unwrap();
        assert_eq!(
            ch_unwrap[0],
            "ALTER TABLE `analytics`.`events` MODIFY COLUMN `tag` String;"
        );

        let my_idx = build_alter_structure_statements(
            DbDriver::Mysql,
            "shop",
            "orders",
            &AlterStructureSpec::CreateIndex {
                index_name: "idx_user_status".into(),
                columns_csv: "user_id, status".into(),
                unique: true,
            },
        )
        .unwrap();
        assert_eq!(
            my_idx[0],
            "CREATE UNIQUE INDEX `idx_user_status` ON `shop`.`orders` (`user_id`, `status`);"
        );

        let my_drop_idx = build_alter_structure_statements(
            DbDriver::Mysql,
            "shop",
            "orders",
            &AlterStructureSpec::DropIndex {
                index_name: "idx_user_status".into(),
            },
        )
        .unwrap();
        assert_eq!(
            my_drop_idx[0],
            "ALTER TABLE `shop`.`orders` DROP INDEX `idx_user_status`;"
        );
    }
}
