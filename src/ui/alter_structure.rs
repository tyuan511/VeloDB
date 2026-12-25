use crate::adapter::DbDriver;
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::create_table::default_text_type_for_driver;
use crate::ui::kit::{alert_banner, labeled_input};
use crate::ui::modals::dialog_button;
use crate::ui::state::{ActiveModal, AlterStructureModalState, AlterStructureMode};
use crate::ui::syntax_highlighter::highlight_sql_styled_text;
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, Focusable, ParentElement, Styled, Window,
};
use gpui_component::input::InputState;
use gpui_component::scroll::ScrollableElement;
use gpui_component::ActiveTheme as _;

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
    AlterTableComment {
        comment: String,
    },
    AlterColumnComment {
        column_name: String,
        data_type: String,
        nullable: bool,
        default_expr: String,
        is_auto_increment: bool,
        comment: String,
    },
    AddCheckConstraint {
        constraint_name: String,
        expression: String,
    },
    CreateTrigger {
        trigger_name: String,
        timing: String,
        event: String,
        body: String,
    },
    AddPartition {
        partition_name: String,
        bound_expr: String,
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
        let driver_name = driver.display_name();
        return Err(tf!(
            "{driver_name} 暂不支持表结构修改",
            "{driver_name} does not support altering table structure"
        ));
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
                return Err(tr("请输入字段名", "Enter a column name").into());
            }
            let ty = data_type.trim();
            if ty.is_empty() {
                return Err(tr("请输入数据类型", "Enter a data type").into());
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
                return Err(tr(
                    "SQLite 不支持直接 ALTER COLUMN 修改列定义，请在 SQL 页签重建表",
                    "SQLite does not support ALTER COLUMN; recreate the table in a SQL tab",
                )
                .into());
            }
            let new_col = name.trim();
            if new_col.is_empty() {
                return Err(tr("请输入字段名", "Enter a column name").into());
            }
            let ty = data_type.trim();
            if ty.is_empty() {
                return Err(tr("请输入数据类型", "Enter a data type").into());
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
                    return Err(tr("未检测到任何字段修改", "No column changes detected").into());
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
                return Err(tr(
                    "ClickHouse 请通过 ORDER BY 或 skipping index 管理索引",
                    "Manage ClickHouse indexes via ORDER BY or skipping indexes",
                )
                .into());
            }
            let cols: Vec<String> = columns_csv
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(|c| driver.quote_ident(c))
                .collect();
            if cols.is_empty() {
                return Err(tr(
                    "请输入至少一个索引字段（多个字段用逗号分隔）",
                    "Enter at least one index column (comma-separated)",
                )
                .into());
            }
            let idx = index_name.trim();
            if idx.is_empty() {
                return Err(tr("请输入索引名", "Enter an index name").into());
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
                return Err(tr("索引名不能为空", "Index name cannot be empty").into());
            }
            let idx_q = driver.quote_ident(idx);
            if driver.is_mysql_family() || driver == DbDriver::Clickhouse {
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
        AlterStructureSpec::AlterTableComment { comment } => {
            let escaped = comment.replace('\'', "''");
            if driver == DbDriver::Clickhouse {
                Ok(vec![format!("ALTER TABLE {fq} MODIFY COMMENT '{escaped}';")])
            } else if driver.is_mysql_family() {
                Ok(vec![format!("ALTER TABLE {fq} COMMENT = '{escaped}';")])
            } else if driver.is_postgres() {
                Ok(vec![format!("COMMENT ON TABLE {fq} IS '{escaped}';")])
            } else if driver == DbDriver::Sqlserver {
                let sch = if schema.trim().is_empty() { "dbo" } else { schema.trim() };
                Ok(vec![format!(
                    "EXEC sp_addextendedproperty @name = N'MS_Description', @value = N'{escaped}', @level0type = N'SCHEMA', @level0name = N'{}', @level1type = N'TABLE', @level1name = N'{}';",
                    sch.replace('\'', "''"),
                    table.trim().replace('\'', "''"),
                )])
            } else {
                Err(tr("当前数据库不支持表注释 DDL", "Table comment DDL is not supported for this driver").into())
            }
        }
        AlterStructureSpec::AlterColumnComment {
            column_name,
            data_type,
            nullable,
            default_expr,
            is_auto_increment,
            comment,
        } => {
            let col = column_name.trim();
            if col.is_empty() {
                return Err(tr("请输入字段名", "Enter a column name").into());
            }
            let col_q = driver.quote_ident(col);
            let escaped = if driver.is_mysql_family() {
                comment.replace('\\', "\\\\").replace('\'', "''")
            } else {
                comment.replace('\'', "''")
            };
            if driver == DbDriver::Clickhouse {
                Ok(vec![format!("ALTER TABLE {fq} COMMENT COLUMN {col_q} '{escaped}';")])
            } else if driver.is_postgres() {
                Ok(vec![format!("COMMENT ON COLUMN {fq}.{col_q} IS '{escaped}';")])
            } else if driver.is_mysql_family() {
                let ty = data_type.trim();
                let null_sql = if *nullable { "NULL" } else { "NOT NULL" };
                let def_trim = default_expr.trim();
                let def_sql = if def_trim.is_empty() {
                    String::new()
                } else {
                    format!(" DEFAULT {def_trim}")
                };
                let auto_sql = if *is_auto_increment {
                    " AUTO_INCREMENT"
                } else {
                    ""
                };
                Ok(vec![format!(
                    "ALTER TABLE {fq} MODIFY COLUMN {col_q} {ty} {null_sql}{def_sql}{auto_sql} COMMENT '{escaped}';"
                )])
            } else {
                Err(tr("当前数据库不支持列注释 DDL", "Column comment DDL is not supported for this driver").into())
            }
        }
        AlterStructureSpec::AddCheckConstraint {
            constraint_name,
            expression,
        } => {
            let cname = constraint_name.trim();
            let expr = expression.trim();
            if cname.is_empty() || expr.is_empty() {
                return Err(tr("请输入约束名与检查表达式", "Enter constraint name and check expression").into());
            }
            let cq = driver.quote_ident(cname);
            if driver == DbDriver::Sqlite {
                Err(tr("SQLite 需重建表以添加 CHECK 约束", "SQLite requires recreating the table to add a CHECK constraint").into())
            } else {
                Ok(vec![format!("ALTER TABLE {fq} ADD CONSTRAINT {cq} CHECK ({expr});")])
            }
        }
        AlterStructureSpec::CreateTrigger {
            trigger_name,
            timing,
            event,
            body,
        } => {
            let tname = trigger_name.trim();
            let tbody = body.trim();
            if tname.is_empty() || tbody.is_empty() {
                return Err(tr("请输入触发器名称与触发逻辑", "Enter trigger name and body").into());
            }
            let tq = driver.quote_ident(tname);
            let tm = if timing.trim().is_empty() { "AFTER" } else { timing.trim() };
            let ev = if event.trim().is_empty() { "INSERT" } else { event.trim() };
            if driver.is_postgres() {
                Ok(vec![format!(
                    "CREATE TRIGGER {tq} {tm} {ev} ON {fq} FOR EACH ROW EXECUTE FUNCTION {tbody};"
                )])
            } else if driver.is_mysql_family() || driver == DbDriver::Sqlite {
                Ok(vec![format!(
                    "CREATE TRIGGER {tq} {tm} {ev} ON {fq} FOR EACH ROW BEGIN {tbody}; END;"
                )])
            } else if driver == DbDriver::Sqlserver {
                Ok(vec![format!(
                    "CREATE TRIGGER {tq} ON {fq} {tm} {ev} AS BEGIN {tbody}; END;"
                )])
            } else {
                Err(tr("当前数据库不支持触发器", "Triggers are not supported for this driver").into())
            }
        }
        AlterStructureSpec::AddPartition {
            partition_name,
            bound_expr,
        } => {
            let pname = partition_name.trim();
            let bound = bound_expr.trim();
            if pname.is_empty() || bound.is_empty() {
                return Err(tr("请输入分区名与边界表达式", "Enter partition name and bound expression").into());
            }
            let pq = driver.quote_ident(pname);
            if driver.is_postgres() {
                Ok(vec![format!("CREATE TABLE {pq} PARTITION OF {fq} {bound};")])
            } else if driver.is_mysql_family() {
                Ok(vec![format!(
                    "ALTER TABLE {fq} ADD PARTITION (PARTITION {pq} {bound});"
                )])
            } else {
                Err(tr("当前数据库不支持在线添加分区", "Online ADD PARTITION is not supported for this driver").into())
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
            self.show_toast(
                tr(
                    "当前数据库不支持表结构修改",
                    "This database does not support altering table structure",
                ),
                cx,
            );
            return;
        }
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr(
                    "当前连接为只读模式，无法修改表结构",
                    "Cannot alter table structure in read-only mode",
                ),
                cx,
            );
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
        let (def_ph, idx_name_init, idx_cols_init, idx_cols_ph) = match &mode {
            AlterStructureMode::AlterTableComment | AlterStructureMode::AlterColumnComment { .. } => (
                tr("输入注释内容…", "Enter comment…"),
                String::new(),
                String::new(),
                "",
            ),
            AlterStructureMode::AddCheckConstraint => (
                "",
                format!("chk_{table}_rule"),
                String::new(),
                tr("检查表达式，如 amount > 0", "Check expression, e.g. amount > 0"),
            ),
            AlterStructureMode::CreateTrigger => (
                "",
                format!("trg_{table}_after_insert"),
                String::new(),
                tr(
                    "触发逻辑，如 audit_fn() 或 INSERT INTO ...",
                    "Trigger body, e.g. audit_fn() or INSERT INTO ...",
                ),
            ),
            AlterStructureMode::AddPartition => (
                "",
                format!("{table}_p1"),
                String::new(),
                tr(
                    "边界表达式，如 FOR VALUES FROM (...) TO (...) 或 VALUES LESS THAN (...)",
                    "Partition bound, e.g. FOR VALUES FROM (...) TO (...) or VALUES LESS THAN (...)",
                ),
            ),
            _ => (
                tr("可选，如 'pending' 或 0", "Optional, e.g. 'pending' or 0"),
                format!("idx_{}_{}", table, first_col),
                first_col,
                tr("多个字段用逗号分隔", "Comma-separated column names"),
            ),
        };
        let col_default_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(def_ph)
                .default_value(c_def)
        });
        let idx_name_input = cx.new(|cx| InputState::new(window, cx).default_value(idx_name_init));
        let idx_cols_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(idx_cols_ph)
                .default_value(idx_cols_init)
        });

        let focus_target = match &mode {
            AlterStructureMode::AddColumn | AlterStructureMode::ModifyColumn { .. } => {
                Some(col_name_input.clone())
            }
            AlterStructureMode::CreateIndex
            | AlterStructureMode::AddCheckConstraint
            | AlterStructureMode::CreateTrigger
            | AlterStructureMode::AddPartition => Some(idx_name_input.clone()),
            AlterStructureMode::AlterTableComment | AlterStructureMode::AlterColumnComment { .. } => {
                Some(col_default_input.clone())
            }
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
            return Err(tr(
                "表结构修改状态未初始化",
                "Alter structure state not initialized",
            )
            .into());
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
            AlterStructureMode::AlterTableComment => AlterStructureSpec::AlterTableComment {
                comment: st.col_default_input.read(cx).value().to_string(),
            },
            AlterStructureMode::AlterColumnComment { column_name } => {
                let col_def = self
                    .active_tab()
                    .and_then(|t| t.table_state.as_ref())
                    .and_then(|ts| ts.columns.iter().find(|c| &c.name == column_name));
                AlterStructureSpec::AlterColumnComment {
                    column_name: column_name.clone(),
                    data_type: st.orig_type.clone(),
                    nullable: st.orig_nullable,
                    default_expr: col_def
                        .and_then(|c| c.default_expr.clone())
                        .unwrap_or_default(),
                    is_auto_increment: col_def.is_some_and(|c| c.is_auto_increment),
                    comment: st.col_default_input.read(cx).value().to_string(),
                }
            }
            AlterStructureMode::AddCheckConstraint => AlterStructureSpec::AddCheckConstraint {
                constraint_name: st.idx_name_input.read(cx).value().to_string(),
                expression: st.idx_cols_input.read(cx).value().to_string(),
            },
            AlterStructureMode::CreateTrigger => AlterStructureSpec::CreateTrigger {
                trigger_name: st.idx_name_input.read(cx).value().to_string(),
                timing: st.col_type_input.read(cx).value().to_string(),
                event: st.col_name_input.read(cx).value().to_string(),
                body: st.idx_cols_input.read(cx).value().to_string(),
            },
            AlterStructureMode::AddPartition => AlterStructureSpec::AddPartition {
                partition_name: st.idx_name_input.read(cx).value().to_string(),
                bound_expr: st.idx_cols_input.read(cx).value().to_string(),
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

        let log_ctx = self.execution_log_context();
        let session = self.session_generation;
        let rt = self.rt.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let (res, log_entries) = rt
                    .spawn(async move {
                        let mut logs = Vec::with_capacity(stmts.len());
                        for sql in stmts {
                            let started = std::time::Instant::now();
                            match adapter.execute_sql(&sql, false).await {
                                Ok(qres) => {
                                    logs.push(log_ctx.build_entry(
                                        crate::config::ExecutionLogSource::AlterStructure,
                                        sql,
                                        started.elapsed().as_secs_f64() * 1000.0,
                                        None,
                                        Some(qres.affected_rows),
                                        None,
                                    ));
                                }
                                Err(e) => {
                                    let msg = e.to_string();
                                    logs.push(log_ctx.build_entry(
                                        crate::config::ExecutionLogSource::AlterStructure,
                                        sql,
                                        started.elapsed().as_secs_f64() * 1000.0,
                                        None,
                                        None,
                                        Some(msg.clone()),
                                    ));
                                    return (Err(msg), logs);
                                }
                            }
                        }
                        (Ok(()), logs)
                    })
                    .await
                    .unwrap_or_else(|e| (Err(e.to_string()), Vec::new()));
                let _ = this.update_in(cx, |app, _, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    app.record_execution_log_batch(log_entries);
                    if let Some(st) = app.alter_structure_state.as_mut() {
                        st.busy = false;
                    }
                    match res {
                        Ok(()) => {
                            app.data.active_modal = ActiveModal::None;
                            app.alter_structure_state = None;
                            app.reload_active_table(cx);
                            app.show_toast(
                                tr("表结构变更已执行并刷新", "Structure updated and refreshed"),
                                cx,
                            );
                        }
                        Err(e) => {
                            if let Some(st) = app.alter_structure_state.as_mut() {
                                st.error = Some(tf!("执行失败：{e}", "Execution failed: {e}"));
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

        let tbl = &st.table;
        let title = match &st.mode {
            AlterStructureMode::AddColumn => tf!("新增字段 · {tbl}", "Add Column · {tbl}"),
            AlterStructureMode::ModifyColumn { original_name } => {
                tf!(
                    "修改字段 {original_name} · {tbl}",
                    "Modify Column {original_name} · {tbl}"
                )
            }
            AlterStructureMode::DropColumn { column_name } => {
                tf!(
                    "删除字段 {column_name} · {tbl}",
                    "Drop Column {column_name} · {tbl}"
                )
            }
            AlterStructureMode::CreateIndex => tf!("新建索引 · {tbl}", "Create Index · {tbl}"),
            AlterStructureMode::DropIndex { index_name } => {
                tf!(
                    "删除索引 {index_name} · {tbl}",
                    "Drop Index {index_name} · {tbl}"
                )
            }
            AlterStructureMode::AlterTableComment => {
                tf!("编辑表注释 · {tbl}", "Edit Table Comment · {tbl}")
            }
            AlterStructureMode::AlterColumnComment { column_name } => {
                tf!(
                    "编辑列注释 {column_name} · {tbl}",
                    "Edit Column Comment {column_name} · {tbl}"
                )
            }
            AlterStructureMode::AddCheckConstraint => {
                tf!("添加 CHECK 约束 · {tbl}", "Add CHECK Constraint · {tbl}")
            }
            AlterStructureMode::CreateTrigger => {
                tf!("新建触发器 · {tbl}", "Create Trigger · {tbl}")
            }
            AlterStructureMode::AddPartition => {
                tf!("添加分区 · {tbl}", "Add Partition · {tbl}")
            }
        };

        let stmts_res = self.current_alter_structure_statements(cx);
        let ddl_preview = match &stmts_res {
            Ok(list) => list.join("\n"),
            Err(hint) => format!("-- {hint}"),
        };
        let can_exec = stmts_res.is_ok();

        let mut form = div().flex().flex_col().gap(px(10.0));
        match &st.mode {
            AlterStructureMode::AddColumn | AlterStructureMode::ModifyColumn { .. } => {
                form = form
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(10.0))
                            .child(labeled_input(tr("字段名", "Column Name"), &st.col_name_input, t))
                            .child(labeled_input(tr("数据类型", "Data Type"), &st.col_type_input, t)),
                    )
                    .child(labeled_input(
                        tr("默认值表达式（可选）", "Default Expression (Optional)"),
                        &st.col_default_input,
                        t,
                    ))
                    .child(
                        div().flex().items_center().child(checkbox_control(
                            "alter-col-nullable",
                            if st.nullable {
                                tr(
                                    "NOT NULL（当前允许空值 NULL）",
                                    "NOT NULL (currently nullable)",
                                )
                            } else {
                                tr("NOT NULL（非空约束）", "NOT NULL")
                            },
                            !st.nullable,
                            t,
                            cx.listener(|this, &not_null: &bool, _, cx| {
                                if let Some(s) = this.alter_structure_state.as_mut() {
                                    s.nullable = !not_null;
                                }
                                cx.notify();
                            }),
                        )),
                    );
            }
            AlterStructureMode::CreateIndex => {
                form = form
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(10.0))
                            .child(labeled_input(tr("索引名称", "Index Name"), &st.idx_name_input, t))
                            .child(labeled_input(
                                tr("索引字段（逗号分隔）", "Columns (comma-separated)"),
                                &st.idx_cols_input,
                                t,
                            )),
                    )
                    .child(
                        div().flex().items_center().child(checkbox_control(
                            "alter-idx-unique",
                            tr("UNIQUE 唯一索引", "UNIQUE Index"),
                            st.idx_unique,
                            t,
                            cx.listener(|this, &unique, _, cx| {
                                if let Some(s) = this.alter_structure_state.as_mut() {
                                    s.idx_unique = unique;
                                }
                                cx.notify();
                            }),
                        )),
                    );
            }
            AlterStructureMode::DropColumn { column_name } => {
                form = form.child(alert_banner(
                    true,
                    tf!(
                        "确认要从表 {tbl} 删除字段「{column_name}」吗？该字段数据将一并删除。",
                        "Drop column \"{column_name}\" from table {tbl}? All data in this column will be lost."
                    ),
                    t,
                ));
            }
            AlterStructureMode::DropIndex { index_name } => {
                form = form.child(alert_banner(
                    false,
                    tf!("确认要删除索引「{index_name}」吗？", "Drop index \"{index_name}\"?"),
                    t,
                ));
            }
            AlterStructureMode::AlterTableComment | AlterStructureMode::AlterColumnComment { .. } => {
                form = form.child(labeled_input(
                    tr("注释内容", "Comment"),
                    &st.col_default_input,
                    t,
                ));
            }
            AlterStructureMode::AddCheckConstraint => {
                form = form
                    .child(labeled_input(tr("约束名", "Constraint Name"), &st.idx_name_input, t))
                    .child(labeled_input(
                        tr("CHECK 表达式（如 amount > 0）", "CHECK Expression (e.g. amount > 0)"),
                        &st.idx_cols_input,
                        t,
                    ));
            }
            AlterStructureMode::CreateTrigger => {
                form = form
                    .child(labeled_input(tr("触发器名", "Trigger Name"), &st.idx_name_input, t))
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(10.0))
                            .child(labeled_input(tr("时机（BEFORE / AFTER）", "Timing (BEFORE / AFTER)"), &st.col_type_input, t))
                            .child(labeled_input(tr("事件（INSERT / UPDATE / DELETE）", "Event (INSERT / UPDATE / DELETE)"), &st.col_name_input, t)),
                    )
                    .child(labeled_input(
                        tr("触发函数或 SQL 逻辑", "Function / SQL Body"),
                        &st.idx_cols_input,
                        t,
                    ));
            }
            AlterStructureMode::AddPartition => {
                form = form
                    .child(labeled_input(tr("分区名", "Partition Name"), &st.idx_name_input, t))
                    .child(labeled_input(
                        tr("分区边界表达式（如 FOR VALUES FROM (...) TO (...)）", "Partition Bound Expression"),
                        &st.idx_cols_input,
                        t,
                    ));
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
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(t.fs_xs())
                    .text_color(t.text_1)
                    .child(highlight_sql_styled_text(
                        ddl_preview.clone(),
                        cx.theme().highlight_theme.as_ref(),
                    )),
            )
            .when_some(st.error.as_ref(), |d, err| {
                d.child(alert_banner(true, err.clone(), t))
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
                dialog_button(
                    "alter-open-sql",
                    tr("在 SQL 页签编辑", "Edit in SQL Tab"),
                    false,
                    t,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.data.active_modal = ActiveModal::None;
                    this.alter_structure_state = None;
                    this.add_sql_tab_with_sql(ddl_for_sql.clone(), window, cx);
                })),
            )
            .child(
                dialog_button("alter-cancel", tr("取消", "Cancel"), false, t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.data.active_modal = ActiveModal::None;
                        this.alter_structure_state = None;
                        cx.notify();
                    }),
                ),
            )
            .when(can_exec, |d| {
                d.child(
                    dialog_button(
                        "alter-exec",
                        if busy {
                            tr("执行中…", "Running…")
                        } else if is_danger {
                            tr("确认删除", "Drop")
                        } else {
                            tr("立即执行", "Execute")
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
            title,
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

        let ch_comment = build_alter_structure_statements(
            DbDriver::Clickhouse,
            "analytics",
            "events",
            &AlterStructureSpec::AlterTableComment {
                comment: "event stream".into(),
            },
        )
        .unwrap();
        assert_eq!(
            ch_comment[0],
            "ALTER TABLE `analytics`.`events` MODIFY COMMENT 'event stream';"
        );

        let ch_col_comment = build_alter_structure_statements(
            DbDriver::Clickhouse,
            "analytics",
            "events",
            &AlterStructureSpec::AlterColumnComment {
                column_name: "tag".into(),
                data_type: "String".into(),
                nullable: false,
                default_expr: String::new(),
                is_auto_increment: false,
                comment: "event tag".into(),
            },
        )
        .unwrap();
        assert_eq!(
            ch_col_comment[0],
            "ALTER TABLE `analytics`.`events` COMMENT COLUMN `tag` 'event tag';"
        );

        let my_col_comment = build_alter_structure_statements(
            DbDriver::Mysql,
            "shop",
            "users",
            &AlterStructureSpec::AlterColumnComment {
                column_name: "id".into(),
                data_type: "BIGINT".into(),
                nullable: false,
                default_expr: String::new(),
                is_auto_increment: true,
                comment: "primary id".into(),
            },
        )
        .unwrap();
        assert_eq!(
            my_col_comment[0],
            "ALTER TABLE `shop`.`users` MODIFY COLUMN `id` BIGINT NOT NULL AUTO_INCREMENT COMMENT 'primary id';"
        );

        let pg_check = build_alter_structure_statements(
            DbDriver::Postgres,
            "public",
            "orders",
            &AlterStructureSpec::AddCheckConstraint {
                constraint_name: "chk_amount_pos".into(),
                expression: "amount > 0".into(),
            },
        )
        .unwrap();
        assert_eq!(
            pg_check[0],
            "ALTER TABLE \"public\".\"orders\" ADD CONSTRAINT \"chk_amount_pos\" CHECK (amount > 0);"
        );

        let pg_part = build_alter_structure_statements(
            DbDriver::Postgres,
            "public",
            "events",
            &AlterStructureSpec::AddPartition {
                partition_name: "events_2026".into(),
                bound_expr: "FOR VALUES FROM ('2026-01-01') TO ('2027-01-01')".into(),
            },
        )
        .unwrap();
        assert!(pg_part[0].contains("PARTITION OF \"public\".\"events\""));

        let pg_trig = build_alter_structure_statements(
            DbDriver::Postgres,
            "public",
            "orders",
            &AlterStructureSpec::CreateTrigger {
                trigger_name: "trg_orders_audit".into(),
                timing: "AFTER".into(),
                event: "INSERT".into(),
                body: "log_order_insert()".into(),
            },
        )
        .unwrap();
        assert!(pg_trig[0].contains("CREATE TRIGGER \"trg_orders_audit\" AFTER INSERT ON \"public\".\"orders\""));
    }
}
