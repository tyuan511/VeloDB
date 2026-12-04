use crate::adapter::DbDriver;
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::icons::hgi;
use crate::ui::modals::dialog_button;
use crate::ui::state::{ActiveModal, CreateTableColRow, CreateTableModalState, TableSubview};
use crate::ui::syntax_highlighter::highlight_sql_styled_text;
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement, ParentElement, Styled,
    Window,
};
use gpui_component::input::{Input, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::ActiveTheme as _;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateTableColSpec {
    pub name: String,
    pub data_type: String,
    pub default_expr: String,
    pub is_pk: bool,
    pub nullable: bool,
    pub auto_increment: bool,
}

pub fn default_pk_type_for_driver(driver: DbDriver) -> &'static str {
    match driver {
        DbDriver::Sqlite => "INTEGER",
        DbDriver::Clickhouse => "UInt64",
        DbDriver::Sqlserver => "BIGINT",
        _ => "bigint",
    }
}

pub fn default_text_type_for_driver(driver: DbDriver) -> &'static str {
    match driver {
        DbDriver::Sqlite => "TEXT",
        DbDriver::Clickhouse => "String",
        DbDriver::Sqlserver => "NVARCHAR(255)",
        DbDriver::Postgres | DbDriver::Supabase | DbDriver::Cockroachdb => "text",
        _ => "varchar(255)",
    }
}

pub fn build_create_table_sql(
    driver: DbDriver,
    schema: &str,
    table: &str,
    cols: &[CreateTableColSpec],
) -> Result<String, String> {
    let table_name = table.trim();
    if table_name.is_empty() {
        return Err(tr("请输入表名", "Enter a table name").into());
    }
    let valid_cols: Vec<&CreateTableColSpec> =
        cols.iter().filter(|c| !c.name.trim().is_empty()).collect();
    if valid_cols.is_empty() {
        return Err(tr("请至少添加一个有效字段", "Add at least one valid column").into());
    }

    let fq = if schema.trim().is_empty()
        || (driver == DbDriver::Sqlite && schema.trim().eq_ignore_ascii_case("main"))
    {
        driver.quote_ident(table_name)
    } else {
        format!(
            "{}.{}",
            driver.quote_ident(schema.trim()),
            driver.quote_ident(table_name)
        )
    };

    let pks: Vec<&str> = valid_cols
        .iter()
        .filter(|c| c.is_pk)
        .map(|c| c.name.trim())
        .collect();
    let single_sqlite_auto_pk =
        driver == DbDriver::Sqlite && pks.len() == 1 && valid_cols.iter().any(|c| c.is_pk && c.auto_increment);

    let mut defs = Vec::new();
    for col in &valid_cols {
        let name_q = driver.quote_ident(col.name.trim());
        let raw_type = if col.data_type.trim().is_empty() {
            default_text_type_for_driver(driver)
        } else {
            col.data_type.trim()
        };

        let mut line = if single_sqlite_auto_pk && col.is_pk {
            // SQLite strictly requires exact `INTEGER PRIMARY KEY AUTOINCREMENT`.
            format!("  {name_q} INTEGER")
        } else if driver.is_postgres() && col.auto_increment {
            let serial_ty = if raw_type.eq_ignore_ascii_case("smallint")
                || raw_type.eq_ignore_ascii_case("int2")
            {
                "smallserial"
            } else if raw_type.eq_ignore_ascii_case("int")
                || raw_type.eq_ignore_ascii_case("integer")
                || raw_type.eq_ignore_ascii_case("int4")
            {
                "serial"
            } else if raw_type.eq_ignore_ascii_case("bigint")
                || raw_type.eq_ignore_ascii_case("int8")
            {
                "bigserial"
            } else {
                raw_type
            };
            format!("  {name_q} {serial_ty}")
        } else if driver == DbDriver::Sqlserver && col.auto_increment {
            format!("  {name_q} {raw_type} IDENTITY(1,1)")
        } else {
            format!("  {name_q} {raw_type}")
        };

        if driver == DbDriver::Clickhouse {
            if col.nullable && !col.is_pk && !raw_type.starts_with("Nullable(") {
                line = format!("  {name_q} Nullable({raw_type})");
            }
            if !col.default_expr.trim().is_empty() {
                line.push_str(&format!(" DEFAULT {}", col.default_expr.trim()));
            }
            defs.push(line);
            continue;
        }

        if single_sqlite_auto_pk && col.is_pk {
            line.push_str(" PRIMARY KEY AUTOINCREMENT");
        }

        if !col.nullable || col.is_pk {
            line.push_str(" NOT NULL");
        }

        if driver.is_mysql_family() && col.auto_increment {
            line.push_str(" AUTO_INCREMENT");
        }

        if !col.default_expr.trim().is_empty() && !col.auto_increment {
            line.push_str(&format!(" DEFAULT {}", col.default_expr.trim()));
        }

        defs.push(line);
    }

    if !pks.is_empty() && !single_sqlite_auto_pk && driver != DbDriver::Clickhouse {
        let pk_list = pks
            .iter()
            .map(|c| driver.quote_ident(c))
            .collect::<Vec<_>>()
            .join(", ");
        defs.push(format!("  PRIMARY KEY ({pk_list})"));
    }

    let mut sql = format!("CREATE TABLE {fq} (\n{}\n)", defs.join(",\n"));
    if driver.is_mysql_family() {
        sql.push_str(" ENGINE=InnoDB DEFAULT CHARSET=utf8mb4");
    } else if driver == DbDriver::Clickhouse {
        let order_by = if pks.is_empty() {
            "tuple()".to_string()
        } else {
            let cols = pks
                .iter()
                .map(|c| driver.quote_ident(c))
                .collect::<Vec<_>>()
                .join(", ");
            format!("({cols})")
        };
        sql.push_str(&format!(" ENGINE = MergeTree() ORDER BY {order_by}"));
    }
    sql.push(';');
    Ok(sql)
}

impl VeloDbApp {
    pub fn open_create_table_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let driver = self.active_driver();
        if !driver.supports_ddl() {
            self.show_toast(
                tr(
                    "当前数据库不支持建表操作",
                    "This database does not support creating tables",
                ),
                cx,
            );
            return;
        }
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr(
                    "当前连接为只读模式，无法新建表",
                    "Cannot create table in read-only mode",
                ),
                cx,
            );
            return;
        }
        let schema = if self.data.current_schema.is_empty() {
            if driver == DbDriver::Sqlite {
                "main".to_string()
            } else if driver.is_postgres() {
                "public".to_string()
            } else if driver == DbDriver::Sqlserver {
                "dbo".to_string()
            } else {
                self.data.current_db.clone()
            }
        } else {
            self.data.current_schema.clone()
        };

        let table_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(tr("例如 orders", "e.g. orders"))
        });
        let id_col = CreateTableColRow {
            name_input: cx.new(|cx| InputState::new(window, cx).default_value("id")),
            type_input: cx.new(|cx| {
                InputState::new(window, cx).default_value(default_pk_type_for_driver(driver))
            }),
            default_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr("可选", "Optional"))
            }),
            is_pk: true,
            nullable: false,
            auto_increment: driver != DbDriver::Clickhouse,
        };
        let name_col = CreateTableColRow {
            name_input: cx.new(|cx| InputState::new(window, cx).default_value("name")),
            type_input: cx.new(|cx| {
                InputState::new(window, cx).default_value(default_text_type_for_driver(driver))
            }),
            default_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr("可选", "Optional"))
            }),
            is_pk: false,
            nullable: false,
            auto_increment: false,
        };

        self.create_table_state = Some(CreateTableModalState {
            schema,
            table_input: table_input.clone(),
            columns: vec![id_col, name_col],
            busy: false,
            error: None,
        });
        self.data.active_modal = ActiveModal::CreateTable;
        table_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn add_create_table_column(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let driver = self.active_driver();
        let Some(st) = self.create_table_state.as_mut() else {
            return;
        };
        let next_idx = st.columns.len() + 1;
        let col = CreateTableColRow {
            name_input: cx.new(|cx| {
                InputState::new(window, cx).default_value(format!("col_{next_idx}"))
            }),
            type_input: cx.new(|cx| {
                InputState::new(window, cx).default_value(default_text_type_for_driver(driver))
            }),
            default_input: cx.new(|cx| {
                InputState::new(window, cx).placeholder(tr("可选", "Optional"))
            }),
            is_pk: false,
            nullable: true,
            auto_increment: false,
        };
        st.columns.push(col);
        cx.notify();
    }

    fn current_create_table_ddl(&self, cx: &gpui::App) -> Result<(String, String, String), String> {
        let Some(st) = self.create_table_state.as_ref() else {
            return Err(tr("建表状态未初始化", "Create table state not initialized").into());
        };
        let table = st.table_input.read(cx).value().trim().to_string();
        let cols: Vec<CreateTableColSpec> = st
            .columns
            .iter()
            .map(|c| CreateTableColSpec {
                name: c.name_input.read(cx).value().to_string(),
                data_type: c.type_input.read(cx).value().to_string(),
                default_expr: c.default_input.read(cx).value().to_string(),
                is_pk: c.is_pk,
                nullable: c.nullable,
                auto_increment: c.auto_increment,
            })
            .collect();
        let sql = build_create_table_sql(self.active_driver(), &st.schema, &table, &cols)?;
        Ok((st.schema.clone(), table, sql))
    }

    fn submit_create_table(&mut self, cx: &mut Context<Self>) {
        let Some(adapter) = self.data.adapter.clone() else {
            return;
        };
        let (schema, table, sql) = match self.current_create_table_ddl(cx) {
            Ok(v) => v,
            Err(err) => {
                if let Some(st) = self.create_table_state.as_mut() {
                    st.error = Some(err);
                }
                cx.notify();
                return;
            }
        };
        if let Some(st) = self.create_table_state.as_mut() {
            if st.busy {
                return;
            }
            st.busy = true;
            st.error = None;
        }
        cx.notify();

        let log_ctx = self.execution_log_context();
        let sql_log = sql.clone();
        let started = std::time::Instant::now();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res = rt
                    .spawn(async move { adapter.execute_sql(&sql, false).await })
                    .await;
                let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    if let Some(st) = app.create_table_state.as_mut() {
                        st.busy = false;
                    }
                    match res {
                        Ok(Ok(qres)) => {
                            let entry = log_ctx.build_entry(
                                crate::config::ExecutionLogSource::CreateTable,
                                sql_log,
                                elapsed_ms,
                                None,
                                Some(qres.affected_rows),
                                None,
                            );
                            app.data.execution_logs = crate::config::append_execution_log(entry);
                            app.data.active_modal = ActiveModal::None;
                            app.create_table_state = None;
                            let cur_schema = app.data.current_schema.clone();
                            app.refresh_schema(cur_schema, cx);
                            app.open_table_tab_with_subview(
                                &schema,
                                &table,
                                None,
                                TableSubview::Structure,
                                window,
                                cx,
                            );
                            app.show_toast(
                                tf!("已创建表 {table}", "Created table {table}"),
                                cx,
                            );
                        }
                        Ok(Err(e)) => {
                            let msg = e.to_string();
                            let entry = log_ctx.build_entry(
                                crate::config::ExecutionLogSource::CreateTable,
                                sql_log,
                                elapsed_ms,
                                None,
                                None,
                                Some(msg.clone()),
                            );
                            app.data.execution_logs = crate::config::append_execution_log(entry);
                            if let Some(st) = app.create_table_state.as_mut() {
                                st.error =
                                    Some(tf!("建表失败：{msg}", "Failed to create table: {msg}"));
                            }
                        }
                        Err(e) => {
                            let msg = e.to_string();
                            let entry = log_ctx.build_entry(
                                crate::config::ExecutionLogSource::CreateTable,
                                sql_log,
                                elapsed_ms,
                                None,
                                None,
                                Some(msg.clone()),
                            );
                            app.data.execution_logs = crate::config::append_execution_log(entry);
                            if let Some(st) = app.create_table_state.as_mut() {
                                st.error =
                                    Some(tf!("建表失败：{msg}", "Failed to create table: {msg}"));
                            }
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
    }

    pub(super) fn modal_create_table(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(st) = self.create_table_state.as_ref() else {
            return div().into_any_element();
        };
        let ddl_preview = match self.current_create_table_ddl(cx) {
            Ok((_, _, sql)) => sql,
            Err(hint) => format!("-- {hint}"),
        };
        let ddl_for_sql = ddl_preview.clone();
        let can_open_sql = !ddl_for_sql.starts_with("-- ");

        let pill = |id: (&'static str, usize), label: &'static str, active: bool| {
            div()
                .id(id)
                .px(px(7.0))
                .py(px(3.0))
                .rounded(px(4.0))
                .text_size(t.fs_xs())
                .cursor_pointer()
                .bg(if active { t.accent_soft } else { t.surface_2 })
                .border_1()
                .border_color(if active { t.accent } else { t.border })
                .text_color(if active { t.accent } else { t.text_3 })
                .child(label)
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
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(150.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tr("目标 Schema", "Target Schema")),
                            )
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
                                    .text_size(t.fs_md())
                                    .text_color(t.text_2)
                                    .child(if st.schema.is_empty() {
                                        tr("默认", "Default").to_string()
                                    } else {
                                        st.schema.clone()
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child(tr("表名", "Table Name")),
                            )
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
                                        Input::new(&st.table_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(t.control_h())
                                            .text_size(t.fs_md()),
                                    ),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_2)
                            .child({
                                let col_count = st.columns.len();
                                tf!("字段列表 ({col_count})", "Columns ({col_count})")
                            }),
                    )
                    .child(
                        div()
                            .id("ct-add-col")
                            .h(px(26.0))
                            .px(px(10.0))
                            .rounded(px(5.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .text_size(t.fs_sm())
                            .text_color(t.text_1)
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(t.surface_3))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.add_create_table_column(window, cx);
                            }))
                            .child(hgi("plus", 12.0, t.accent))
                            .child(tr("添加字段", "Add Column")),
                    ),
            )
            .child(
                div()
                    .max_h(px(220.0))
                    .overflow_y_scrollbar()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .children(st.columns.iter().enumerate().map(|(idx, col)| {
                        div()
                            .p(px(6.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .w(px(140.0))
                                    .px(px(8.0))
                                    .rounded(px(4.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .child(
                                        Input::new(&col.name_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(px(26.0))
                                            .text_size(t.fs_sm()),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(130.0))
                                    .px(px(8.0))
                                    .rounded(px(4.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .child(
                                        Input::new(&col.type_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(px(26.0))
                                            .text_size(t.fs_sm()),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(80.0))
                                    .px(px(8.0))
                                    .rounded(px(4.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .child(
                                        Input::new(&col.default_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(px(26.0))
                                            .text_size(t.fs_sm()),
                                    ),
                            )
                            .child(pill(("ct-pk", idx), "PK", col.is_pk).on_click(cx.listener(
                                move |this, _, _, cx| {
                                    if let Some(c) = this
                                        .create_table_state
                                        .as_mut()
                                        .and_then(|s| s.columns.get_mut(idx))
                                    {
                                        c.is_pk = !c.is_pk;
                                        if c.is_pk {
                                            c.nullable = false;
                                        }
                                    }
                                    cx.notify();
                                },
                            )))
                            .child(
                                pill(("ct-nn", idx), tr("非空", "NN"), !col.nullable).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if let Some(c) = this
                                            .create_table_state
                                            .as_mut()
                                            .and_then(|s| s.columns.get_mut(idx))
                                        {
                                            c.nullable = !c.nullable;
                                        }
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                pill(("ct-ai", idx), tr("自增", "AI"), col.auto_increment).on_click(
                                    cx.listener(move |this, _, _, cx| {
                                        if let Some(c) = this
                                            .create_table_state
                                            .as_mut()
                                            .and_then(|s| s.columns.get_mut(idx))
                                        {
                                            c.auto_increment = !c.auto_increment;
                                        }
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                div()
                                    .id(("ct-del", idx))
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded(px(4.0))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.red_soft))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        if let Some(s) = this.create_table_state.as_mut() {
                                            if s.columns.len() > 1 && idx < s.columns.len() {
                                                s.columns.remove(idx);
                                            }
                                        }
                                        cx.notify();
                                    }))
                                    .child(hgi("trash", 12.0, t.text_3)),
                            )
                    })),
            )
            .child(
                div()
                    .p(px(10.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .max_h(px(140.0))
                    .overflow_y_scrollbar()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(t.fs_xs())
                    .text_color(t.text_1)
                    .child(highlight_sql_styled_text(
                        ddl_preview,
                        cx.theme().highlight_theme.as_ref(),
                    )),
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
        let footer = div()
            .flex()
            .gap(px(8.0))
            .when(can_open_sql, |d| {
                d.child(
                    dialog_button(
                        "ct-open-sql",
                        tr("在 SQL 页签编辑", "Edit in SQL Tab"),
                        false,
                        t,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.create_table_state = None;
                        this.add_sql_tab_with_sql(ddl_for_sql.clone(), window, cx);
                    })),
                )
            })
            .child(
                dialog_button("ct-cancel", tr("取消", "Cancel"), false, t).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.create_table_state = None;
                        cx.notify();
                    },
                )),
            )
            .child(
                dialog_button(
                    "ct-submit",
                    if busy {
                        tr("创建中…", "Creating…")
                    } else {
                        tr("立即创建", "Create")
                    },
                    true,
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !busy {
                        this.submit_create_table(cx);
                    }
                })),
            )
            .into_any_element();

        self.modal_shell(
            "create-table-modal",
            740.0,
            tr("可视化新建表", "Create Table").into(),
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
    fn generates_create_table_sql_for_postgres_mysql_sqlite_and_clickhouse() {
        let cols = vec![
            CreateTableColSpec {
                name: "id".into(),
                data_type: "bigint".into(),
                default_expr: String::new(),
                is_pk: true,
                nullable: false,
                auto_increment: true,
            },
            CreateTableColSpec {
                name: "title".into(),
                data_type: "varchar(120)".into(),
                default_expr: "'untitled'".into(),
                is_pk: false,
                nullable: false,
                auto_increment: false,
            },
        ];

        let pg = build_create_table_sql(DbDriver::Postgres, "public", "posts", &cols).unwrap();
        assert!(pg.contains("CREATE TABLE \"public\".\"posts\""));
        assert!(pg.contains("\"id\" bigserial NOT NULL"));
        assert!(pg.contains("PRIMARY KEY (\"id\")"));

        let my = build_create_table_sql(DbDriver::Mysql, "blog", "posts", &cols).unwrap();
        assert!(my.contains("CREATE TABLE `blog`.`posts`"));
        assert!(my.contains("`id` bigint NOT NULL AUTO_INCREMENT"));
        assert!(my.contains("ENGINE=InnoDB DEFAULT CHARSET=utf8mb4;"));

        let sq = build_create_table_sql(DbDriver::Sqlite, "main", "posts", &cols).unwrap();
        assert!(sq.contains("CREATE TABLE \"posts\""));
        assert!(sq.contains("\"id\" INTEGER PRIMARY KEY AUTOINCREMENT NOT NULL"));

        let mssql = build_create_table_sql(DbDriver::Sqlserver, "dbo", "posts", &cols).unwrap();
        assert!(mssql.contains("CREATE TABLE [dbo].[posts]"));
        assert!(mssql.contains("[id] bigint IDENTITY(1,1) NOT NULL"));

        let ch = build_create_table_sql(DbDriver::Clickhouse, "analytics", "events", &cols).unwrap();
        assert!(ch.contains("CREATE TABLE `analytics`.`events`"));
        assert!(ch.contains("ENGINE = MergeTree() ORDER BY (`id`);"));
    }
}
