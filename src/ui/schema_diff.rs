use crate::adapter::{
    create_adapter_async, ColumnDef, ConnectionConfig, DatabaseAdapter, DbDriver, IndexDef,
    SchemaObjectType, TableStructure,
};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::icons::hgi;
use crate::ui::modals::dialog_button;
use crate::ui::sidebar::{build_sidebar_tooltip, matches_search_query, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{
    ActiveModal, DatabaseDiffTableEntry, DbTableDiffStatus, SchemaDiffItem, SchemaDiffKind,
    SchemaDiffSide, SchemaDiffState,
};
use crate::ui::syntax_highlighter::highlight_sql_styled_text;
use crate::ui::theme::VeloTheme;
use gpui::{
    deferred, div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement,
    MouseButton, ParentElement, Styled,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::ActiveTheme as _;
use std::collections::BTreeMap;
use std::sync::Arc;

const SD_SRC_CONN: &str = "sd-src-conn";
const SD_DST_CONN: &str = "sd-dst-conn";
const SD_SRC_DB: &str = "sd-src-db";
const SD_DST_DB: &str = "sd-dst-db";
const SD_SRC_TABLE: &str = "sd-source";
const SD_DST_TABLE: &str = "sd-target";

type DiffPickerCallback = Box<dyn Fn(&mut VeloDbApp, &mut Context<VeloDbApp>)>;
type DiffPickerOption = (String, Option<String>, bool, DiffPickerCallback);

#[derive(Clone, Copy, PartialEq, Eq)]
enum SchemaDiffPickerKind {
    Connection { is_source: bool },
    Database { is_source: bool },
    Table { is_source: bool },
}

fn has_multiple_schemas(tables: &[(String, String)]) -> bool {
    let Some(first) = tables.first() else {
        return false;
    };
    tables.iter().any(|(schema, _)| schema != &first.0)
}

fn format_table_label(table: &(String, String), multi_schema: bool) -> String {
    if multi_schema && !table.0.is_empty() {
        format!("{}.{}", table.0, table.1)
    } else {
        table.1.clone()
    }
}

fn filter_tables(tables: &[(String, String)], query: &str) -> Vec<(String, String)> {
    tables
        .iter()
        .filter(|(schema, table)| matches_search_query(schema, table, query))
        .cloned()
        .collect()
}

fn pick_matching_table(
    tables: &[(String, String)],
    other: Option<&(String, String)>,
    same_scope: bool,
) -> Option<(String, String)> {
    if tables.is_empty() {
        return None;
    }
    if same_scope {
        if let Some(other_tbl) = other {
            if let Some(diff) = tables.iter().find(|t| *t != other_tbl) {
                return Some(diff.clone());
            }
        }
        return tables.first().cloned();
    }
    if let Some(other_tbl) = other {
        if let Some(exact) = tables.iter().find(|t| *t == other_tbl) {
            return Some(exact.clone());
        }
        if let Some(by_name) = tables
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(&other_tbl.1))
        {
            return Some(by_name.clone());
        }
    }
    tables.first().cloned()
}

fn extract_tables(groups: &BTreeMap<String, Vec<crate::adapter::SchemaObject>>) -> Vec<(String, String)> {
    groups
        .values()
        .flat_map(|v| v.iter())
        .filter(|o| o.object_type == SchemaObjectType::Table)
        .map(|o| (o.schema.clone(), o.name.clone()))
        .collect()
}

async fn load_adapter_db_tables(
    adapter: Arc<dyn DatabaseAdapter>,
    target_db: Option<String>,
) -> crate::adapter::AdapterResult<(Arc<dyn DatabaseAdapter>, String, Vec<String>, Vec<(String, String)>)> {
    let mut adapter = if let Some(db) = target_db.filter(|d| !d.trim().is_empty()) {
        adapter.switch_database(&db).await?
    } else {
        adapter
    };

    let mut cur_db = adapter.config().database.clone();
    let mut databases = if !adapter.driver().is_mysql_family() || cur_db.trim().is_empty() {
        adapter.list_databases().await.unwrap_or_default()
    } else {
        Vec::new()
    };

    if cur_db.trim().is_empty() {
        if let Some(first_db) = databases.first().cloned() {
            adapter = adapter.switch_database(&first_db).await?;
            cur_db = first_db;
        }
    }

    let objects = if !cur_db.trim().is_empty() || adapter.driver() == DbDriver::Sqlite {
        let schema = if adapter.driver().is_mysql_family() {
            cur_db.as_str()
        } else {
            ""
        };
        adapter.list_schema_objects(schema).await?
    } else {
        crate::adapter::SchemaObjects {
            schemas: Vec::new(),
            groups: BTreeMap::new(),
        }
    };

    if adapter.driver().is_mysql_family() && !objects.schemas.is_empty() {
        databases = objects.schemas.clone();
    } else if databases.is_empty() && !cur_db.trim().is_empty() {
        databases.push(cur_db.clone());
    }

    let tables = extract_tables(&objects.groups);
    Ok((adapter, cur_db, databases, tables))
}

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
                    category: tr("列", "Column"),
                    name: col.name.clone(),
                    detail: format!("{}{null_sql}{def_sql}", col.data_type),
                });
                sql_lines.push(stmt);
            }
            Some(dst) => {
                let mut diffs = Vec::new();
                if !col.data_type.eq_ignore_ascii_case(&dst.data_type) {
                    let from = &dst.data_type;
                    let to = &col.data_type;
                    diffs.push(tf!("类型: {from} → {to}", "Type: {from} → {to}"));
                }
                if col.nullable != dst.nullable {
                    let from = if dst.nullable { "NULL" } else { "NOT NULL" };
                    let to = if col.nullable { "NULL" } else { "NOT NULL" };
                    diffs.push(tf!("可空: {from} → {to}", "Nullability: {from} → {to}"));
                }
                if col.default_expr != dst.default_expr {
                    let none_lbl = tr("无", "None");
                    let from = dst.default_expr.as_deref().unwrap_or(none_lbl);
                    let to = col.default_expr.as_deref().unwrap_or(none_lbl);
                    diffs.push(tf!("默认值: {from} → {to}", "Default: {from} → {to}"));
                }
                if !diffs.is_empty() {
                    items.push(SchemaDiffItem {
                        kind: SchemaDiffKind::Changed,
                        category: tr("列", "Column"),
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
                        let col_name = &col.name;
                        let summary = diffs.join(", ");
                        sql_lines.push(tf!(
                            "-- 请手动修改列 {col_name}: {summary}",
                            "-- Manually alter column {col_name}: {summary}"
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
            let dst_ty = &dst.data_type;
            items.push(SchemaDiffItem {
                kind: SchemaDiffKind::Removed,
                category: tr("列", "Column"),
                name: dst.name.clone(),
                detail: tf!(
                    "目标表多余列 ({dst_ty})",
                    "Extra column in target ({dst_ty})"
                ),
            });
            sql_lines.push(format!("ALTER TABLE {q_tbl} DROP COLUMN {q_col};"));
        }
    }

    // 3. Indexes diff (skip primary key and SQLite autoindex constraint indexes)
    let is_pk_index = |name: &str| -> bool {
        let lower = name.to_ascii_lowercase();
        lower == "primary"
            || lower.ends_with("_pkey")
            || lower.starts_with("sqlite_autoindex_")
    };
    let quote_index_cols = |cols_raw: &str| -> Option<String> {
        let trimmed = cols_raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("(expression)") {
            return None;
        }
        let quoted: Vec<String> = trimmed
            .split(',')
            .filter_map(|part| {
                let p = part.trim();
                if p.is_empty() {
                    return None;
                }
                // Preserve optional ASC/DESC modifier while quoting the column identifier.
                let mut tokens = p.rsplitn(2, char::is_whitespace);
                let last = tokens.next().unwrap_or("");
                let (col_part, dir_suffix) = if (last.eq_ignore_ascii_case("ASC")
                    || last.eq_ignore_ascii_case("DESC"))
                    && tokens.clone().next().is_some()
                {
                    (tokens.next().unwrap_or(p).trim(), Some(last.to_ascii_uppercase()))
                } else {
                    (p, None)
                };
                if col_part.contains('(') || col_part.contains(')') {
                    return None;
                }
                let unquoted = col_part
                    .trim_matches(|ch| matches!(ch, '"' | '`' | '[' | ']'))
                    .replace("\"\"", "\"")
                    .replace("``", "`")
                    .replace("]]", "]");
                let mut q = driver.quote_ident(&unquoted);
                if let Some(dir) = dir_suffix {
                    q.push(' ');
                    q.push_str(&dir);
                }
                Some(q)
            })
            .collect();
        if quoted.is_empty() {
            None
        } else {
            Some(quoted.join(", "))
        }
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

    let drop_index_sql = |idx_name: &str| -> String {
        let q_idx = driver.quote_ident(idx_name);
        if driver.is_mysql_family() || driver == DbDriver::Sqlserver {
            format!("DROP INDEX {q_idx} ON {q_tbl};")
        } else if driver.is_postgres() && !target.schema.is_empty() {
            format!("DROP INDEX {}.{};", driver.quote_ident(&target.schema), q_idx)
        } else {
            format!("DROP INDEX {q_idx};")
        }
    };

    for idx in source.indexes.iter().filter(|i| !is_pk_index(&i.name)) {
        let key = idx.name.to_ascii_lowercase();
        let uniq = if idx.is_unique { "UNIQUE " } else { "" };
        let q_idx = driver.quote_ident(&idx.name);
        match dst_idx.get(&key) {
            None => {
                items.push(SchemaDiffItem {
                    kind: SchemaDiffKind::Added,
                    category: tr("索引", "Index"),
                    name: idx.name.clone(),
                    detail: format!("{uniq}({})", idx.columns),
                });
                if let Some(q_cols) = quote_index_cols(&idx.columns) {
                    sql_lines.push(format!("CREATE {uniq}INDEX {q_idx} ON {q_tbl} ({q_cols});"));
                } else {
                    let idx_cols = &idx.columns;
                    sql_lines.push(tf!(
                        "-- 手动处理表达式索引：{q_idx} ON {q_tbl} ({idx_cols})",
                        "-- Handle expression index manually: {q_idx} ON {q_tbl} ({idx_cols})"
                    ));
                }
            }
            Some(dst) => {
                let norm_cols = |s: &str| {
                    s.split(',')
                        .map(|c| {
                            c.trim()
                                .trim_matches(|ch| matches!(ch, '"' | '`' | '[' | ']'))
                                .to_ascii_lowercase()
                        })
                        .collect::<Vec<_>>()
                        .join(",")
                };
                if idx.is_unique != dst.is_unique || norm_cols(&idx.columns) != norm_cols(&dst.columns)
                {
                    let dst_uniq = if dst.is_unique { "UNIQUE " } else { "" };
                    items.push(SchemaDiffItem {
                        kind: SchemaDiffKind::Changed,
                        category: tr("索引", "Index"),
                        name: idx.name.clone(),
                        detail: format!(
                            "{dst_uniq}({}) → {uniq}({})",
                            dst.columns, idx.columns
                        ),
                    });
                    sql_lines.push(drop_index_sql(&dst.name));
                    if let Some(q_cols) = quote_index_cols(&idx.columns) {
                        sql_lines.push(format!(
                            "CREATE {uniq}INDEX {q_idx} ON {q_tbl} ({q_cols});"
                        ));
                    } else {
                        let idx_cols = &idx.columns;
                        sql_lines.push(tf!(
                            "-- 手动处理表达式索引：{q_idx} ON {q_tbl} ({idx_cols})",
                            "-- Handle expression index manually: {q_idx} ON {q_tbl} ({idx_cols})"
                        ));
                    }
                }
            }
        }
    }
    for idx in target.indexes.iter().filter(|i| !is_pk_index(&i.name)) {
        let key = idx.name.to_ascii_lowercase();
        if !src_idx.contains_key(&key) {
            let idx_cols = &idx.columns;
            items.push(SchemaDiffItem {
                kind: SchemaDiffKind::Removed,
                category: tr("索引", "Index"),
                name: idx.name.clone(),
                detail: tf!(
                    "目标表多余索引 ({idx_cols})",
                    "Extra index in target ({idx_cols})"
                ),
            });
            sql_lines.push(drop_index_sql(&idx.name));
        }
    }

    // 4. Column comments diff
    for col in source.columns.iter() {
        let key = col.name.to_ascii_lowercase();
        let Some(dst) = dst_cols.get(&key) else {
            continue;
        };
        let src_cmt = col.comment.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let dst_cmt = dst.comment.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if src_cmt != dst_cmt {
            let none_lbl = tr("无", "None");
            items.push(SchemaDiffItem {
                kind: SchemaDiffKind::Changed,
                category: tr("注释", "Comment"),
                name: col.name.clone(),
                detail: format!(
                    "{} → {}",
                    dst_cmt.unwrap_or(none_lbl),
                    src_cmt.unwrap_or(none_lbl)
                ),
            });
            let q_col = driver.quote_ident(&col.name);
            if driver.is_postgres() {
                match src_cmt {
                    Some(c) => sql_lines.push(format!(
                        "COMMENT ON COLUMN {q_tbl}.{q_col} IS '{}';",
                        c.replace('\'', "''")
                    )),
                    None => sql_lines.push(format!("COMMENT ON COLUMN {q_tbl}.{q_col} IS NULL;")),
                }
            } else {
                let tbl_n = &target.table;
                let col_n = &col.name;
                let cmt = src_cmt.unwrap_or_else(|| tr("(清空)", "(cleared)"));
                sql_lines.push(tf!(
                    "-- 同步列注释 {tbl_n}.{col_n}: {cmt}",
                    "-- Sync column comment {tbl_n}.{col_n}: {cmt}"
                ));
            }
        }
    }

    // 5. Foreign key constraints diff (via column fk_table / fk_column metadata)
    let quote_fk_table = |raw_tbl: &str| -> String {
        if let Some((sch, tbl)) = raw_tbl.split_once('.') {
            format!("{}.{}", driver.quote_ident(sch.trim()), driver.quote_ident(tbl.trim()))
        } else {
            driver.quote_ident(raw_tbl.trim())
        }
    };
    for col in source.columns.iter() {
        let key = col.name.to_ascii_lowercase();
        let dst_fk = dst_cols
            .get(&key)
            .and_then(|d| d.fk_table.as_deref().map(|ft| (ft, d.fk_column.as_deref().unwrap_or("id"))));
        let src_fk = col
            .fk_table
            .as_deref()
            .map(|ft| (ft, col.fk_column.as_deref().unwrap_or("id")));
        let same_fk = match (src_fk, dst_fk) {
            (Some((st, sc)), Some((dt, dc))) => {
                st.eq_ignore_ascii_case(dt) && sc.eq_ignore_ascii_case(dc)
            }
            (None, None) => true,
            _ => false,
        };
        if !same_fk {
            let q_col = driver.quote_ident(&col.name);
            let fk_name = format!("fk_{}_{}", target.table, col.name);
            let q_fk = driver.quote_ident(&fk_name);
            match (src_fk, dst_fk) {
                (Some((st, sc)), None) => {
                    items.push(SchemaDiffItem {
                        kind: SchemaDiffKind::Added,
                        category: tr("外键", "Foreign Key"),
                        name: col.name.clone(),
                        detail: format!("REFERENCES {st}({sc})"),
                    });
                    sql_lines.push(format!(
                        "ALTER TABLE {q_tbl} ADD CONSTRAINT {q_fk} FOREIGN KEY ({q_col}) REFERENCES {} ({});",
                        quote_fk_table(st),
                        driver.quote_ident(sc)
                    ));
                }
                (None, Some((dt, dc))) => {
                    items.push(SchemaDiffItem {
                        kind: SchemaDiffKind::Removed,
                        category: tr("外键", "Foreign Key"),
                        name: col.name.clone(),
                        detail: tf!(
                            "目标表多余外键 → {dt}({dc})",
                            "Extra FK in target → {dt}({dc})"
                        ),
                    });
                    if driver.is_mysql_family() {
                        sql_lines.push(tf!(
                            "-- 请核对约束名后执行: ALTER TABLE {q_tbl} DROP FOREIGN KEY {q_fk};",
                            "-- Verify constraint name before running: ALTER TABLE {q_tbl} DROP FOREIGN KEY {q_fk};"
                        ));
                    } else {
                        sql_lines.push(tf!(
                            "-- 请核对约束名后执行: ALTER TABLE {q_tbl} DROP CONSTRAINT IF EXISTS {q_fk};",
                            "-- Verify constraint name before running: ALTER TABLE {q_tbl} DROP CONSTRAINT IF EXISTS {q_fk};"
                        ));
                    }
                }
                (Some((st, sc)), Some((dt, dc))) => {
                    items.push(SchemaDiffItem {
                        kind: SchemaDiffKind::Changed,
                        category: tr("外键", "Foreign Key"),
                        name: col.name.clone(),
                        detail: format!("{dt}({dc}) → {st}({sc})"),
                    });
                    let q_ref_tbl = quote_fk_table(st);
                    let q_ref_col = driver.quote_ident(sc);
                    sql_lines.push(tf!(
                        "-- 外键目标变更 ({dt}.{dc} -> {st}.{sc}): 请先删除旧约束再执行\nALTER TABLE {q_tbl} ADD CONSTRAINT {q_fk} FOREIGN KEY ({q_col}) REFERENCES {q_ref_tbl} ({q_ref_col});",
                        "-- FK target changed ({dt}.{dc} -> {st}.{sc}): drop existing constraint first\nALTER TABLE {q_tbl} ADD CONSTRAINT {q_fk} FOREIGN KEY ({q_col}) REFERENCES {q_ref_tbl} ({q_ref_col});"
                    ));
                }
                (None, None) => {}
            }
        }
    }

    (items, sql_lines.join("\n"))
}

pub(super) fn compute_database_diff(
    sources: &[TableStructure],
    targets: &[TableStructure],
    driver: DbDriver,
) -> Vec<DatabaseDiffTableEntry> {
    let multi_schema = {
        let mut schemas = std::collections::HashSet::new();
        for s in sources.iter().chain(targets.iter()) {
            if !s.schema.trim().is_empty() {
                schemas.insert(s.schema.to_ascii_lowercase());
            }
        }
        schemas.len() > 1
    };
    let make_key = |st: &TableStructure| -> (String, String) {
        if multi_schema {
            (st.schema.to_ascii_lowercase(), st.table.to_ascii_lowercase())
        } else {
            (String::new(), st.table.to_ascii_lowercase())
        }
    };
    let display_name = |st: &TableStructure| -> String {
        if multi_schema && !st.schema.trim().is_empty() {
            format!("{}.{}", st.schema, st.table)
        } else {
            st.table.clone()
        }
    };

    let mut src_map: BTreeMap<(String, String), &TableStructure> = BTreeMap::new();
    for s in sources {
        src_map.insert(make_key(s), s);
    }
    let mut dst_map: BTreeMap<(String, String), &TableStructure> = BTreeMap::new();
    for t in targets {
        dst_map.insert(make_key(t), t);
    }

    let mut entries = Vec::new();
    // 1. Tables in source
    for (key, src) in &src_map {
        match dst_map.get(key) {
            None => {
                let dname = display_name(src);
                let col_cnt = src.columns.len();
                let ddl = if !src.ddl.trim().is_empty() {
                    src.ddl.trim().to_string()
                } else {
                    tf!(
                        "-- 源表 {dname} 缺少 DDL，请手动建表",
                        "-- Source table {dname} has no DDL; create table manually"
                    )
                };
                entries.push(DatabaseDiffTableEntry {
                    schema: src.schema.clone(),
                    table: dname.clone(),
                    status: DbTableDiffStatus::Added,
                    items: vec![SchemaDiffItem {
                        kind: SchemaDiffKind::Added,
                        category: tr("数据表", "Table"),
                        name: dname,
                        detail: tf!(
                            "目标库缺失，含 {col_cnt} 列",
                            "Missing in target ({col_cnt} cols)"
                        ),
                    }],
                    migration_sql: ddl,
                    checked: true,
                });
            }
            Some(dst) => {
                let (items, sql) = compute_schema_diff(src, dst, driver);
                let status = if items.is_empty() {
                    DbTableDiffStatus::Unchanged
                } else {
                    DbTableDiffStatus::Changed
                };
                entries.push(DatabaseDiffTableEntry {
                    schema: dst.schema.clone(),
                    table: display_name(dst),
                    status,
                    items,
                    migration_sql: sql,
                    checked: status == DbTableDiffStatus::Changed,
                });
            }
        }
    }
    // 2. Tables only in target
    for (key, dst) in &dst_map {
        if !src_map.contains_key(key) {
            let q_tbl = if dst.schema.is_empty() || driver == DbDriver::Sqlite {
                driver.quote_ident(&dst.table)
            } else {
                format!(
                    "{}.{}",
                    driver.quote_ident(&dst.schema),
                    driver.quote_ident(&dst.table)
                )
            };
            let dname = display_name(dst);
            let col_cnt = dst.columns.len();
            entries.push(DatabaseDiffTableEntry {
                schema: dst.schema.clone(),
                table: dname.clone(),
                status: DbTableDiffStatus::Removed,
                items: vec![SchemaDiffItem {
                    kind: SchemaDiffKind::Removed,
                    category: tr("数据表", "Table"),
                    name: dname,
                    detail: tf!(
                        "基准库不存在此表（目标库含 {col_cnt} 列）",
                        "Not in source (target has {col_cnt} cols)"
                    ),
                }],
                migration_sql: format!("-- DROP TABLE {q_tbl};"),
                checked: false,
            });
        }
    }

    let rank = |s: DbTableDiffStatus| match s {
        DbTableDiffStatus::Added => 0,
        DbTableDiffStatus::Changed => 1,
        DbTableDiffStatus::Removed => 2,
        DbTableDiffStatus::Unchanged => 3,
    };
    entries.sort_by(|a, b| rank(a.status).cmp(&rank(b.status)).then_with(|| a.table.cmp(&b.table)));
    entries
}

pub(super) fn build_database_migration_sql(
    entries: &[DatabaseDiffTableEntry],
    driver: DbDriver,
) -> String {
    let mut blocks = Vec::new();
    for e in entries {
        if !e.checked || e.migration_sql.trim().is_empty() {
            continue;
        }
        blocks.push(format!("-- === {} ===\n{}", e.table, e.migration_sql.trim()));
    }
    if blocks.is_empty() {
        return String::new();
    }
    let body = blocks.join("\n\n");
    if driver.is_postgres() || driver == DbDriver::Sqlite {
        format!("BEGIN;\n\n{body}\n\nCOMMIT;")
    } else if driver.is_mysql_family() {
        format!("START TRANSACTION;\n\n{body}\n\nCOMMIT;")
    } else {
        body
    }
}

impl VeloDbApp {
    pub fn open_schema_diff_modal(
        &mut self,
        initial_source: Option<(String, String)>,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let Some(active_adapter) = self.data.adapter.clone() else {
            self.show_toast(tr("请先连接数据库", "Connect to a database first"), cx);
            return;
        };
        let tables = extract_tables(&self.data.schema_objects);

        let mut connections: Vec<ConnectionConfig> = Vec::new();
        let active_cfg = self
            .data
            .active_conn
            .clone()
            .unwrap_or_else(|| active_adapter.config().clone());
        connections.push(active_cfg.clone());
        for c in &self.data.connections {
            if !c.driver.uses_json() && !connections.iter().any(|x| x.id == c.id) {
                connections.push(c.clone());
            }
        }

        if tables.len() < 2 && self.data.databases.len() < 2 && connections.len() < 2 {
            self.show_toast(
                tr(
                    "当前库中至少需要 2 张表（或存在其他库/连接）才能进行结构对比",
                    "Need at least 2 tables (or another database/connection) to compare schemas",
                ),
                cx,
            );
            return;
        }

        let source_table = initial_source.or_else(|| tables.first().cloned());
        let target_table = pick_matching_table(&tables, source_table.as_ref(), true);

        let make_side = |selected_table: Option<(String, String)>| SchemaDiffSide {
            conn_id: active_cfg.id.clone(),
            conn_name: active_cfg.name.clone(),
            driver: active_cfg.driver,
            database: self.data.current_db.clone(),
            databases: self.data.databases.clone(),
            tables: tables.clone(),
            selected_table,
            adapter: Some(active_adapter.clone()),
            loading_meta: false,
            meta_error: None,
            meta_req_id: 0,
        };

        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("搜索…", "Search…")));
        cx.subscribe_in(&search_input, window, |this, _, ev: &InputEvent, _, cx| {
            match ev {
                InputEvent::Change => {
                    if let Some(st) = this.schema_diff_state.as_mut() {
                        st.picker_highlight = 0;
                    }
                    this.notify_modal(cx);
                }
                InputEvent::PressEnter { .. } => {
                    this.confirm_highlighted_schema_diff_item(cx);
                }
                _ => {}
            }
        })
        .detach();

        self.data.open_dropdown = None;
        self.schema_diff_state = Some(SchemaDiffState {
            connections,
            source: make_side(source_table),
            target: make_side(target_table),
            search_input,
            picker_highlight: 0,
            full_db_mode: false,
            db_tables: Vec::new(),
            selected_db_table: None,
            show_unchanged_tables: false,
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

    fn schema_diff_active_picker(&self) -> Option<SchemaDiffPickerKind> {
        if self.data.active_modal != ActiveModal::SchemaDiff {
            return None;
        }
        match self.data.open_dropdown {
            Some(SD_SRC_CONN) => Some(SchemaDiffPickerKind::Connection { is_source: true }),
            Some(SD_DST_CONN) => Some(SchemaDiffPickerKind::Connection { is_source: false }),
            Some(SD_SRC_DB) => Some(SchemaDiffPickerKind::Database { is_source: true }),
            Some(SD_DST_DB) => Some(SchemaDiffPickerKind::Database { is_source: false }),
            Some(SD_SRC_TABLE) => Some(SchemaDiffPickerKind::Table { is_source: true }),
            Some(SD_DST_TABLE) => Some(SchemaDiffPickerKind::Table { is_source: false }),
            _ => None,
        }
    }

    fn schema_diff_picker_len(&self, kind: SchemaDiffPickerKind, cx: &gpui::App) -> usize {
        let Some(st) = self.schema_diff_state.as_ref() else {
            return 0;
        };
        let query = st.search_input.read(cx).value();
        match kind {
            SchemaDiffPickerKind::Connection { .. } => st
                .connections
                .iter()
                .filter(|c| {
                    matches_search_query("", &c.name, &query)
                        || matches_search_query("", c.driver.display_name(), &query)
                        || matches_search_query("", &c.database, &query)
                })
                .count(),
            SchemaDiffPickerKind::Database { is_source } => {
                let side = if is_source { &st.source } else { &st.target };
                side.databases
                    .iter()
                    .filter(|db| matches_search_query("", db, &query))
                    .count()
            }
            SchemaDiffPickerKind::Table { is_source } => {
                let side = if is_source { &st.source } else { &st.target };
                filter_tables(&side.tables, &query).len()
            }
        }
    }

    fn select_schema_diff_connection(
        &mut self,
        is_source: bool,
        conn: ConnectionConfig,
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        let is_active_conn = self
            .data
            .active_conn
            .as_ref()
            .is_some_and(|ac| ac.id == conn.id);
        if is_active_conn {
            if let Some(active_adapter) = self.data.adapter.clone() {
                let tables = extract_tables(&self.data.schema_objects);
                let active_db = self.data.current_db.clone();
                let active_dbs = self.data.databases.clone();
                if let Some(st) = self.schema_diff_state.as_mut() {
                    let (other_conn, other_db, other_tbl) = if is_source {
                        (
                            st.target.conn_id.clone(),
                            st.target.database.clone(),
                            st.target.selected_table.clone(),
                        )
                    } else {
                        (
                            st.source.conn_id.clone(),
                            st.source.database.clone(),
                            st.source.selected_table.clone(),
                        )
                    };
                    let same_scope = other_conn == conn.id && other_db == active_db;
                    let selected_table =
                        pick_matching_table(&tables, other_tbl.as_ref(), same_scope);
                    let side = if is_source {
                        &mut st.source
                    } else {
                        &mut st.target
                    };
                    side.meta_req_id = side.meta_req_id.wrapping_add(1);
                    side.conn_id = conn.id;
                    side.conn_name = conn.name;
                    side.driver = conn.driver;
                    side.database = active_db;
                    side.databases = active_dbs;
                    side.tables = tables;
                    side.selected_table = selected_table;
                    side.adapter = Some(active_adapter);
                    side.loading_meta = false;
                    side.meta_error = None;
                }
                self.run_schema_diff(cx);
                return;
            }
        }

        let meta_req_id = {
            let Some(st) = self.schema_diff_state.as_mut() else {
                return;
            };
            st.items.clear();
            st.migration_sql.clear();
            st.compared = false;
            st.error = None;
            let side = if is_source {
                &mut st.source
            } else {
                &mut st.target
            };
            side.meta_req_id = side.meta_req_id.wrapping_add(1);
            side.conn_id = conn.id.clone();
            side.conn_name = conn.name.clone();
            side.driver = conn.driver;
            side.database = conn.database.clone();
            side.databases.clear();
            side.tables.clear();
            side.selected_table = None;
            side.adapter = None;
            side.loading_meta = true;
            side.meta_error = None;
            side.meta_req_id
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let adapter = create_adapter_async(conn).await?;
                    load_adapter_db_tables(adapter, None).await
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let mut should_diff = false;
                if let Some(st) = app.schema_diff_state.as_mut() {
                    let (other_conn, other_db, other_tbl) = if is_source {
                        (
                            st.target.conn_id.clone(),
                            st.target.database.clone(),
                            st.target.selected_table.clone(),
                        )
                    } else {
                        (
                            st.source.conn_id.clone(),
                            st.source.database.clone(),
                            st.source.selected_table.clone(),
                        )
                    };
                    let side = if is_source {
                        &mut st.source
                    } else {
                        &mut st.target
                    };
                    if side.meta_req_id != meta_req_id {
                        return;
                    }
                    side.loading_meta = false;
                    match res {
                        Ok(Ok((adapter, cur_db, databases, tables))) => {
                            let same_scope =
                                other_conn == side.conn_id && other_db == cur_db;
                            side.database = cur_db;
                            side.databases = databases;
                            side.selected_table =
                                pick_matching_table(&tables, other_tbl.as_ref(), same_scope);
                            side.tables = tables;
                            side.adapter = Some(adapter);
                            side.meta_error = None;
                            should_diff = true;
                        }
                        Ok(Err(e)) => {
                            side.meta_error = Some(tf!("连接失败：{e}", "Connection failed: {e}"))
                        }
                        Err(e) => {
                            side.meta_error = Some(tf!("连接失败：{e}", "Connection failed: {e}"))
                        }
                    }
                }
                if should_diff {
                    app.run_schema_diff(cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn select_schema_diff_database(
        &mut self,
        is_source: bool,
        db: String,
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        let (base_adapter, meta_req_id) = {
            let Some(st) = self.schema_diff_state.as_mut() else {
                return;
            };
            st.items.clear();
            st.migration_sql.clear();
            st.compared = false;
            st.error = None;
            let side = if is_source {
                &mut st.source
            } else {
                &mut st.target
            };
            let Some(adapter) = side.adapter.clone() else {
                return;
            };
            side.meta_req_id = side.meta_req_id.wrapping_add(1);
            side.database = db.clone();
            side.tables.clear();
            side.selected_table = None;
            side.loading_meta = true;
            side.meta_error = None;
            (adapter, side.meta_req_id)
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { load_adapter_db_tables(base_adapter, Some(db)).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                let mut should_diff = false;
                if let Some(st) = app.schema_diff_state.as_mut() {
                    let (other_conn, other_db, other_tbl) = if is_source {
                        (
                            st.target.conn_id.clone(),
                            st.target.database.clone(),
                            st.target.selected_table.clone(),
                        )
                    } else {
                        (
                            st.source.conn_id.clone(),
                            st.source.database.clone(),
                            st.source.selected_table.clone(),
                        )
                    };
                    let side = if is_source {
                        &mut st.source
                    } else {
                        &mut st.target
                    };
                    if side.meta_req_id != meta_req_id {
                        return;
                    }
                    side.loading_meta = false;
                    match res {
                        Ok(Ok((adapter, cur_db, databases, tables))) => {
                            let same_scope =
                                other_conn == side.conn_id && other_db == cur_db;
                            side.database = cur_db;
                            if !databases.is_empty() {
                                side.databases = databases;
                            }
                            side.selected_table =
                                pick_matching_table(&tables, other_tbl.as_ref(), same_scope);
                            side.tables = tables;
                            side.adapter = Some(adapter);
                            side.meta_error = None;
                            should_diff = true;
                        }
                        Ok(Err(e)) => {
                            side.meta_error =
                                Some(tf!("切换库失败：{e}", "Failed to switch database: {e}"))
                        }
                        Err(e) => {
                            side.meta_error =
                                Some(tf!("切换库失败：{e}", "Failed to switch database: {e}"))
                        }
                    }
                }
                if should_diff {
                    app.run_schema_diff(cx);
                } else {
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn select_schema_diff_table(
        &mut self,
        is_source: bool,
        table: (String, String),
        cx: &mut Context<Self>,
    ) {
        self.data.open_dropdown = None;
        if let Some(st) = self.schema_diff_state.as_mut() {
            if is_source {
                st.source.selected_table = Some(table);
            } else {
                st.target.selected_table = Some(table);
            }
        }
        self.run_schema_diff(cx);
    }

    fn confirm_highlighted_schema_diff_item(&mut self, cx: &mut Context<Self>) {
        let Some(kind) = self.schema_diff_active_picker() else {
            return;
        };
        let Some(st) = self.schema_diff_state.as_ref() else {
            return;
        };
        let query = st.search_input.read(cx).value();
        let highlight = st.picker_highlight;

        match kind {
            SchemaDiffPickerKind::Connection { is_source } => {
                let filtered: Vec<ConnectionConfig> = st
                    .connections
                    .iter()
                    .filter(|c| {
                        matches_search_query("", &c.name, &query)
                            || matches_search_query("", c.driver.display_name(), &query)
                            || matches_search_query("", &c.database, &query)
                    })
                    .cloned()
                    .collect();
                if let Some(conn) = filtered.get(highlight.min(filtered.len().saturating_sub(1))) {
                    self.select_schema_diff_connection(is_source, conn.clone(), cx);
                }
            }
            SchemaDiffPickerKind::Database { is_source } => {
                let side = if is_source { &st.source } else { &st.target };
                let filtered: Vec<String> = side
                    .databases
                    .iter()
                    .filter(|db| matches_search_query("", db, &query))
                    .cloned()
                    .collect();
                if let Some(db) = filtered.get(highlight.min(filtered.len().saturating_sub(1))) {
                    self.select_schema_diff_database(is_source, db.clone(), cx);
                }
            }
            SchemaDiffPickerKind::Table { is_source } => {
                let side = if is_source { &st.source } else { &st.target };
                let filtered = filter_tables(&side.tables, &query);
                if let Some(tbl) = filtered.get(highlight.min(filtered.len().saturating_sub(1))) {
                    self.select_schema_diff_table(is_source, tbl.clone(), cx);
                }
            }
        }
    }

    pub(super) fn handle_schema_diff_picker_key(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(kind) = self.schema_diff_active_picker() else {
            return false;
        };
        match key {
            "down" => {
                let len = self.schema_diff_picker_len(kind, cx);
                if len > 0 {
                    if let Some(st) = self.schema_diff_state.as_mut() {
                        st.picker_highlight = (st.picker_highlight + 1) % len;
                    }
                    cx.notify();
                }
                true
            }
            "up" => {
                let len = self.schema_diff_picker_len(kind, cx);
                if len > 0 {
                    if let Some(st) = self.schema_diff_state.as_mut() {
                        st.picker_highlight = (st.picker_highlight + len - 1) % len;
                    }
                    cx.notify();
                }
                true
            }
            "enter" => {
                self.confirm_highlighted_schema_diff_item(cx);
                true
            }
            "escape" => {
                self.data.open_dropdown = None;
                cx.notify();
                true
            }
            _ => false,
        }
    }

    fn run_schema_diff(&mut self, cx: &mut Context<Self>) {
        if self
            .schema_diff_state
            .as_ref()
            .is_some_and(|st| st.full_db_mode)
        {
            self.run_database_schema_diff(cx);
            return;
        }
        let (src_adapter, dst_adapter, src_tbl, dst_tbl, target_driver, req_id) = {
            let Some(st) = self.schema_diff_state.as_mut() else {
                return;
            };
            st.req_id = st.req_id.wrapping_add(1);
            st.error = None;
            let (Some(sa), Some(da), Some(stbl), Some(dtbl)) = (
                st.source.adapter.clone(),
                st.target.adapter.clone(),
                st.source.selected_table.clone(),
                st.target.selected_table.clone(),
            ) else {
                st.busy = false;
                st.compared = false;
                st.items.clear();
                st.migration_sql.clear();
                cx.notify();
                return;
            };
            st.busy = true;
            (sa, da, stbl, dtbl, st.target.driver, st.req_id)
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let (s, t) = tokio::try_join!(
                        src_adapter.get_table_structure(&src_tbl.0, &src_tbl.1),
                        dst_adapter.get_table_structure(&dst_tbl.0, &dst_tbl.1)
                    )?;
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
                        let (items, sql) = compute_schema_diff(&s, &t, target_driver);
                        st.items = items;
                        st.migration_sql = sql;
                        st.compared = true;
                    }
                    Ok(Err(e)) => {
                        st.error = Some(tf!(
                            "加载表结构失败：{e}",
                            "Failed to load table structure: {e}"
                        ))
                    }
                    Err(e) => {
                        st.error = Some(tf!(
                            "加载表结构失败：{e}",
                            "Failed to load table structure: {e}"
                        ))
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn run_database_schema_diff(&mut self, cx: &mut Context<Self>) {
        let (src_adapter, dst_adapter, src_tables, dst_tables, target_driver, req_id) = {
            let Some(st) = self.schema_diff_state.as_mut() else {
                return;
            };
            st.req_id = st.req_id.wrapping_add(1);
            st.error = None;
            let (Some(sa), Some(da)) = (st.source.adapter.clone(), st.target.adapter.clone()) else {
                st.busy = false;
                st.compared = false;
                st.db_tables.clear();
                st.migration_sql.clear();
                cx.notify();
                return;
            };
            st.busy = true;
            (
                sa,
                da,
                st.source.tables.iter().take(100).cloned().collect::<Vec<_>>(),
                st.target.tables.iter().take(100).cloned().collect::<Vec<_>>(),
                st.target.driver,
                st.req_id,
            )
        };
        let session = self.session_generation;
        let rt = self.rt.clone();
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move {
                    let fetch_all = |adapter: Arc<dyn DatabaseAdapter>,
                                     tables: Vec<(String, String)>| async move {
                        let sem = Arc::new(tokio::sync::Semaphore::new(8));
                        let mut js = tokio::task::JoinSet::new();
                        for (sch, tbl) in tables {
                            let Ok(permit) = Arc::clone(&sem).acquire_owned().await else {
                                break;
                            };
                            let adp = Arc::clone(&adapter);
                            js.spawn(async move {
                                let _p = permit;
                                adp.get_table_structure(&sch, &tbl).await.ok()
                            });
                        }
                        let mut out = Vec::new();
                        while let Some(joined) = js.join_next().await {
                            if let Ok(Some(st)) = joined {
                                out.push(st);
                            }
                        }
                        out
                    };
                    let (src_structs, dst_structs) = tokio::join!(
                        fetch_all(src_adapter, src_tables),
                        fetch_all(dst_adapter, dst_tables)
                    );
                    (src_structs, dst_structs)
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
                    Ok((src_structs, dst_structs)) => {
                        let entries = compute_database_diff(&src_structs, &dst_structs, target_driver);
                        let sql = build_database_migration_sql(&entries, target_driver);
                        let first_sel = entries
                            .iter()
                            .position(|e| e.status != DbTableDiffStatus::Unchanged)
                            .or_else(|| (!entries.is_empty()).then_some(0));
                        st.db_tables = entries;
                        st.selected_db_table = first_sel;
                        st.migration_sql = sql;
                        st.compared = true;
                    }
                    Err(e) => {
                        st.error = Some(tf!(
                            "整库结构对比失败：{e}",
                            "Database schema diff failed: {e}"
                        ))
                    }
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
        let active_conn_id = self
            .data
            .active_conn
            .as_ref()
            .map(|c| c.id.as_str())
            .unwrap_or("");
        let target_is_other_conn = st.target.conn_id != active_conn_id;
        let target_is_other_db = target_is_other_conn || st.target.database != self.data.current_db;
        let decorated_sql = if st.migration_sql.is_empty() {
            String::new()
        } else if target_is_other_db {
            let conn_n = &st.target.conn_name;
            let db_n = &st.target.database;
            let mig = &st.migration_sql;
            tf!(
                "-- 目标连接: {conn_n} | 目标库: {db_n} | 请确认在目标库中执行\n{mig}",
                "-- Target connection: {conn_n} | Target DB: {db_n} | Ensure you run this on the target database\n{mig}"
            )
        } else {
            st.migration_sql.clone()
        };
        let sql_copy = decorated_sql.clone();
        let sql_open = decorated_sql;
        let search_query = st.search_input.read(cx).value();
        let swap_tip_theme = *t;
        let cross_driver = st.source.driver != st.target.driver;
        let same_scope =
            st.source.conn_id == st.target.conn_id && st.source.database == st.target.database;
        let sides_loading = st.source.loading_meta || st.target.loading_meta;

        let searchable_select = |id: &'static str,
                                 trigger_text: String,
                                 placeholder: &'static str,
                                 compact: bool,
                                 disabled: bool,
                                 options: Vec<DiffPickerOption>| {
                let is_open = self.data.open_dropdown == Some(id);
                let highlighted_idx = if options.is_empty() {
                    0
                } else {
                    st.picker_highlight.min(options.len() - 1)
                };
                let menu_id = gpui::SharedString::from(format!("{id}-menu"));
                let scroll_id = gpui::SharedString::from(format!("{id}-scroll"));
                let h = if compact { px(26.0) } else { t.control_h() };

                div()
                    .relative()
                    .w_full()
                    .child(
                        div()
                            .id(id)
                            .w_full()
                            .h(h)
                            .px(px(if compact { 8.0 } else { 10.0 }))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(if is_open { t.accent } else { t.border })
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .text_size(if compact { t.fs_xs() } else { t.fs_sm() })
                            .font_weight(if compact {
                                gpui::FontWeight::NORMAL
                            } else {
                                gpui::FontWeight::MEDIUM
                            })
                            .text_color(if disabled { t.text_3 } else { t.text_1 })
                            .when(!disabled, |d| {
                                d.cursor_pointer()
                                    .hover(|s| s.border_color(t.border_strong))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            if this.data.open_dropdown == Some(id) {
                                                this.data.open_dropdown = None;
                                            } else {
                                                this.data.open_dropdown = Some(id);
                                                if let Some(st) = this.schema_diff_state.as_mut() {
                                                    st.picker_highlight = 0;
                                                    let search_inp = st.search_input.clone();
                                                    search_inp.update(cx, |s, cx| {
                                                        s.set_value("", window, cx)
                                                    });
                                                    search_inp.focus_handle(cx).focus(window, cx);
                                                }
                                            }
                                            cx.notify();
                                        }),
                                    )
                            })
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(div().flex_1().min_w_0().truncate().child(trigger_text))
                            .child(hgi("arrow-down", 11.0, t.text_3)),
                    )
                    .when(is_open, |d| {
                        d.child(
                            deferred(
                                div()
                                    .id(menu_id)
                                    .absolute()
                                    .top(h + px(4.0))
                                    .left_0()
                                    .right_0()
                                    .min_w(px(220.0))
                                    .occlude()
                                    .rounded(px(8.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border_strong)
                                    .shadow_lg()
                                    .flex()
                                    .flex_col()
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(|_, _, cx| cx.stop_propagation())
                                    .child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(6.0))
                                            .border_b_1()
                                            .border_color(t.border)
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(hgi("search", 13.0, t.text_3))
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    Input::new(&st.search_input)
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
                                            .id(scroll_id)
                                            .max_h(px(230.0))
                                            .overflow_y_scrollbar()
                                            .p(px(4.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .when(options.is_empty(), |d| {
                                                d.child(
                                                    div()
                                                        .px(px(8.0))
                                                        .py(px(14.0))
                                                        .text_center()
                                                        .text_size(t.fs_sm())
                                                        .text_color(t.text_3)
                                                        .child(placeholder),
                                                )
                                            })
                                            .children(options.into_iter().enumerate().map(
                                                |(idx, (label, badge, active, on_pick))| {
                                                    let highlighted = idx == highlighted_idx;
                                                    div()
                                                        .id(gpui::SharedString::from(format!(
                                                            "{id}-opt-{idx}"
                                                        )))
                                                        .px(px(8.0))
                                                        .py(px(6.0))
                                                        .rounded(px(5.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap(px(8.0))
                                                        .text_size(t.fs_sm())
                                                        .cursor_pointer()
                                                        .bg(if active {
                                                            t.accent_soft
                                                        } else if highlighted {
                                                            t.surface_2
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .text_color(if active {
                                                            t.accent
                                                        } else {
                                                            t.text_1
                                                        })
                                                        .font_weight(if active {
                                                            gpui::FontWeight::SEMIBOLD
                                                        } else {
                                                            gpui::FontWeight::NORMAL
                                                        })
                                                        .hover(|s| s.bg(t.surface_2))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                on_pick(this, cx);
                                                            }),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .child(label),
                                                        )
                                                        .when_some(
                                                            badge.filter(|_| !active),
                                                            |d, tag| {
                                                                d.child(
                                                                    div()
                                                                        .flex_shrink_0()
                                                                        .px(px(5.0))
                                                                        .py(px(1.0))
                                                                        .rounded(px(4.0))
                                                                        .bg(t.surface_2)
                                                                        .text_color(t.text_3)
                                                                        .text_size(t.fs_xs())
                                                                        .child(tag),
                                                                )
                                                            },
                                                        )
                                                        .when(active, |d| {
                                                            d.child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .text_size(t.fs_xs())
                                                                    .child("✓"),
                                                            )
                                                        })
                                                },
                                            )),
                                    ),
                            )
                            .with_priority(20),
                        )
                    })
            };

        let side_panel = |title: &'static str,
                          side: &SchemaDiffSide,
                          other: &SchemaDiffSide,
                          is_source: bool| {
            let conn_id_dd = if is_source { SD_SRC_CONN } else { SD_DST_CONN };
            let db_id_dd = if is_source { SD_SRC_DB } else { SD_DST_DB };
            let tbl_id_dd = if is_source { SD_SRC_TABLE } else { SD_DST_TABLE };

            let conn_opts: Vec<_> = if self.data.open_dropdown == Some(conn_id_dd) {
                st.connections
                    .iter()
                    .filter(|c| {
                        matches_search_query("", &c.name, &search_query)
                            || matches_search_query("", c.driver.display_name(), &search_query)
                            || matches_search_query("", &c.database, &search_query)
                    })
                    .map(|c| {
                        let active = c.id == side.conn_id;
                        let badge = Some(c.driver.display_name().to_string());
                        let cfg = c.clone();
                        let cb: DiffPickerCallback = Box::new(move |app, cx| {
                            app.select_schema_diff_connection(is_source, cfg.clone(), cx);
                        });
                        (c.name.clone(), badge, active, cb)
                    })
                    .collect()
            } else {
                Vec::new()
            };

            let db_opts: Vec<_> = if self.data.open_dropdown == Some(db_id_dd) {
                side.databases
                    .iter()
                    .filter(|db| matches_search_query("", db, &search_query))
                    .map(|db| {
                        let active = db == &side.database;
                        let db_target = db.clone();
                        let cb: DiffPickerCallback = Box::new(move |app, cx| {
                            app.select_schema_diff_database(is_source, db_target.clone(), cx);
                        });
                        (db.clone(), None, active, cb)
                    })
                    .collect()
            } else {
                Vec::new()
            };

            let multi_schema = has_multiple_schemas(&side.tables);
            let other_tag = if is_source {
                tr("目标", "Target")
            } else {
                tr("基准", "Source")
            };
            let tbl_opts: Vec<_> = if self.data.open_dropdown == Some(tbl_id_dd) {
                filter_tables(&side.tables, &search_query)
                    .into_iter()
                    .map(|tbl| {
                        let active = side.selected_table.as_ref() == Some(&tbl);
                        let is_other =
                            same_scope && other.selected_table.as_ref() == Some(&tbl);
                        let label = format_table_label(&tbl, multi_schema);
                        let cb: DiffPickerCallback = Box::new(move |app, cx| {
                            app.select_schema_diff_table(is_source, tbl.clone(), cx);
                        });
                        (
                            label,
                            is_other.then(|| other_tag.to_string()),
                            active,
                            cb,
                        )
                    })
                    .collect()
            } else {
                Vec::new()
            };

            let table_trigger = if side.loading_meta {
                tr("正在加载表列表…", "Loading tables…").to_string()
            } else if let Some(ref tbl) = side.selected_table {
                format_table_label(tbl, multi_schema)
            } else {
                tr("暂无可选数据表", "No tables available").to_string()
            };
            let db_trigger = if side.database.is_empty() {
                tr("默认库", "Default DB").to_string()
            } else {
                side.database.clone()
            };
            let db_disabled = side.loading_meta || side.databases.len() <= 1;

            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(div().text_size(t.fs_xs()).text_color(t.text_3).child(title))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(div().flex_1().min_w_0().child(searchable_select(
                            conn_id_dd,
                            side.conn_name.clone(),
                            tr("没有匹配的连接", "No matching connections"),
                            true,
                            st.connections.len() <= 1,
                            conn_opts,
                        )))
                        .child(div().flex_1().min_w_0().child(searchable_select(
                            db_id_dd,
                            db_trigger,
                            tr("没有匹配的数据库", "No matching databases"),
                            true,
                            db_disabled,
                            db_opts,
                        ))),
                )
                .child(searchable_select(
                    tbl_id_dd,
                    table_trigger,
                    tr("没有匹配的数据表", "No matching tables"),
                    false,
                    side.loading_meta || side.tables.is_empty(),
                    tbl_opts,
                ))
                .when_some(side.meta_error.as_ref(), |d, err| {
                    d.child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.red)
                            .truncate()
                            .child(err.clone()),
                    )
                })
        };

        let full_db_mode = st.full_db_mode;
        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .p(px(2.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .child(
                                div()
                                    .id("sd-mode-single")
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_xs())
                                    .cursor_pointer()
                                    .bg(if !full_db_mode {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if !full_db_mode { t.text_1 } else { t.text_3 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(st) = this.schema_diff_state.as_mut() {
                                            if st.full_db_mode {
                                                st.full_db_mode = false;
                                                this.run_schema_diff(cx);
                                            }
                                        }
                                    }))
                                    .child(tr("单表对比", "Single Table")),
                            )
                            .child(
                                div()
                                    .id("sd-mode-full-db")
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_xs())
                                    .cursor_pointer()
                                    .bg(if full_db_mode {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if full_db_mode { t.text_1 } else { t.text_3 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(st) = this.schema_diff_state.as_mut() {
                                            if !st.full_db_mode {
                                                st.full_db_mode = true;
                                                this.run_schema_diff(cx);
                                            }
                                        }
                                    }))
                                    .child(tr("整库对比 (All Tables)", "Full Database")),
                            ),
                    )
                    .when(full_db_mode, |d| {
                        let added = st
                            .db_tables
                            .iter()
                            .filter(|e| e.status == DbTableDiffStatus::Added)
                            .count();
                        let changed = st
                            .db_tables
                            .iter()
                            .filter(|e| e.status == DbTableDiffStatus::Changed)
                            .count();
                        let removed = st
                            .db_tables
                            .iter()
                            .filter(|e| e.status == DbTableDiffStatus::Removed)
                            .count();
                        let unchanged = st
                            .db_tables
                            .iter()
                            .filter(|e| e.status == DbTableDiffStatus::Unchanged)
                            .count();
                        d.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(t.fs_xs())
                                .child(
                                    div()
                                        .text_color(t.green)
                                        .child(tf!("+ 新增 {added}", "+ Added {added}")),
                                )
                                .child(
                                    div()
                                        .text_color(t.amber)
                                        .child(tf!("~ 变更 {changed}", "~ Changed {changed}")),
                                )
                                .child(
                                    div()
                                        .text_color(t.red)
                                        .child(tf!("- 缺失 {removed}", "- Removed {removed}")),
                                )
                                .child(
                                    div()
                                        .id("sd-toggle-unchanged")
                                        .text_color(t.text_3)
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(t.text_1))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(st) = this.schema_diff_state.as_mut() {
                                                st.show_unchanged_tables =
                                                    !st.show_unchanged_tables;
                                            }
                                            cx.notify();
                                        }))
                                        .child({
                                            let toggle = if st.show_unchanged_tables {
                                                tr("隐藏", "Hide")
                                            } else {
                                                tr("展开", "Show")
                                            };
                                            tf!(
                                                "= 一致 {unchanged} ({toggle})",
                                                "= Same {unchanged} ({toggle})"
                                            )
                                        }),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(8.0))
                    .child(side_panel(
                        if full_db_mode {
                            tr("基准库 (Source)", "Source Database")
                        } else {
                            tr("基准表 (Source)", "Source Table")
                        },
                        &st.source,
                        &st.target,
                        true,
                    ))
                    .child(
                        div()
                            .id("sd-swap")
                            .h(t.control_h())
                            .px(px(6.0))
                            .rounded(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(t.text_3)
                            .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                            .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
                            .tooltip(move |window, cx| {
                                build_sidebar_tooltip(
                                    tr("交换基准表与目标表", "Swap source and target").to_string(),
                                    swap_tip_theme,
                                    window,
                                    cx,
                                )
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if sides_loading {
                                    return;
                                }
                                this.data.open_dropdown = None;
                                if let Some(st) = this.schema_diff_state.as_mut() {
                                    if st.source.loading_meta || st.target.loading_meta {
                                        return;
                                    }
                                    std::mem::swap(&mut st.source, &mut st.target);
                                }
                                this.run_schema_diff(cx);
                            }))
                            .child("→"),
                    )
                    .child(side_panel(
                        if full_db_mode {
                            tr("目标库 (Target)", "Target Database")
                        } else {
                            tr("目标表 (Target)", "Target Table")
                        },
                        &st.target,
                        &st.source,
                        false,
                    )),
            )
            .when(target_is_other_conn, |d| {
                let conn_n = &st.target.conn_name;
                let db_n = &st.target.database;
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(t.amber_soft)
                        .text_color(t.amber)
                        .text_size(t.fs_xs())
                        .child(tf!(
                            "目标表位于另一连接「{conn_n}」（库：{db_n}），请复制迁移 SQL 后在目标连接窗口中执行，避免误改当前连接。",
                            "Target belongs to another connection \"{conn_n}\" (DB: {db_n}). Copy the migration SQL and run it in the target connection."
                        )),
                )
            })
            .when(cross_driver, |d| {
                let src_drv = st.source.driver.display_name();
                let dst_drv = st.target.driver.display_name();
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(t.amber_soft)
                        .text_color(t.amber)
                        .text_size(t.fs_xs())
                        .child(tf!(
                            "跨数据库类型对比（{src_drv} → {dst_drv}），迁移 SQL 按目标方言生成，请核对数据类型兼容性。",
                            "Cross-engine diff ({src_drv} → {dst_drv}). Migration SQL uses target dialect; review data type compatibility."
                        )),
                )
            })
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
            .child(if full_db_mode {
                let selected_idx = st.selected_db_table;
                let selected_entry = selected_idx.and_then(|idx| st.db_tables.get(idx));
                let show_unchanged = st.show_unchanged_tables;
                div()
                    .h(px(210.0))
                    .flex()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("sd-full-db-tree")
                            .w(px(240.0))
                            .flex_shrink_0()
                            .h_full()
                            .rounded(px(7.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .overflow_y_scrollbar()
                            .p(px(6.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .when(st.busy, |d| {
                                d.child(
                                    div()
                                        .text_size(t.fs_sm())
                                        .text_color(t.text_3)
                                        .child(tr(
                                            "正在并发拉取整库表结构…",
                                            "Loading database schemas…",
                                        )),
                                )
                            })
                            .children(st.db_tables.iter().enumerate().filter_map(|(i, e)| {
                                if !show_unchanged && e.status == DbTableDiffStatus::Unchanged {
                                    return None;
                                }
                                let (sym, col) = match e.status {
                                    DbTableDiffStatus::Added => ("+", t.green),
                                    DbTableDiffStatus::Changed => ("~", t.amber),
                                    DbTableDiffStatus::Removed => ("-", t.red),
                                    DbTableDiffStatus::Unchanged => ("=", t.text_3),
                                };
                                let is_sel = selected_idx == Some(i);
                                let can_check = e.status != DbTableDiffStatus::Unchanged;
                                Some(
                                    div()
                                        .id(("sd-db-tbl", i))
                                        .px(px(6.0))
                                        .py(px(4.0))
                                        .rounded(px(5.0))
                                        .bg(if is_sel { t.accent_soft } else { t.panel_bg })
                                        .border_1()
                                        .border_color(if is_sel { t.accent } else { t.border })
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(st) = this.schema_diff_state.as_mut() {
                                                st.selected_db_table = Some(i);
                                            }
                                            cx.notify();
                                        }))
                                        .when(can_check, |row| {
                                            row.child(checkbox_control(
                                                ("sd-db-chk", i),
                                                "",
                                                e.checked,
                                                t,
                                                cx.listener(move |this, checked: &bool, _, cx| {
                                                    if let Some(st) =
                                                        this.schema_diff_state.as_mut()
                                                    {
                                                        if let Some(ent) = st.db_tables.get_mut(i) {
                                                            ent.checked = *checked;
                                                        }
                                                        st.migration_sql =
                                                            build_database_migration_sql(
                                                                &st.db_tables,
                                                                st.target.driver,
                                                            );
                                                    }
                                                    cx.notify();
                                                }),
                                            ))
                                        })
                                        .child(
                                            div()
                                                .text_size(t.fs_xs())
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(col)
                                                .child(sym),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_1)
                                                .child(e.table.clone()),
                                        ),
                                )
                            })),
                    )
                    .child(
                        div()
                            .id("sd-full-db-detail")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .rounded(px(7.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(t.border)
                            .overflow_y_scrollbar()
                            .p(px(8.0))
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .when_some(selected_entry, |d, entry| {
                                if entry.items.is_empty() {
                                    let tbl_n = &entry.table;
                                    d.child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.green)
                                            .child(tf!(
                                                "✓ 表 {tbl_n} 在两侧库中结构完全一致",
                                                "✓ Table {tbl_n} is identical in both databases"
                                            )),
                                    )
                                } else {
                                    d.children(entry.items.iter().enumerate().map(|(i, item)| {
                                        let (badge, bg, fg) = match item.kind {
                                            SchemaDiffKind::Added => {
                                                (tr("+ 新增", "+ Add"), t.green_soft, t.green)
                                            }
                                            SchemaDiffKind::Removed => {
                                                (tr("- 删除", "- Drop"), t.red_soft, t.red)
                                            }
                                            SchemaDiffKind::Changed => {
                                                (tr("~ 变更", "~ Alter"), t.amber_soft, t.amber)
                                            }
                                        };
                                        div()
                                            .id(("sd-db-item", i))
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
                                    }))
                                }
                            }),
                    )
                    .into_any_element()
            } else {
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
                        d.child(
                            div()
                                .text_size(t.fs_sm())
                                .text_color(t.text_3)
                                .child(tr("正在对比表结构…", "Comparing schemas…")),
                        )
                    })
                    .when(!st.busy && st.compared && st.items.is_empty(), |d| {
                        d.child(
                            div()
                                .text_size(t.fs_sm())
                                .text_color(t.green)
                                .child(tr(
                                    "✓ 两张表的列、索引、外键与注释完全一致",
                                    "✓ Columns, indexes, foreign keys, and comments are identical",
                                )),
                        )
                    })
                    .children(st.items.iter().enumerate().map(|(i, item)| {
                        let (badge, bg, fg) = match item.kind {
                            SchemaDiffKind::Added => (tr("+ 新增", "+ Add"), t.green_soft, t.green),
                            SchemaDiffKind::Removed => (tr("- 删除", "- Drop"), t.red_soft, t.red),
                            SchemaDiffKind::Changed => {
                                (tr("~ 变更", "~ Alter"), t.amber_soft, t.amber)
                            }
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
                    }))
                    .into_any_element()
            })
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
                                .child(tr(
                                    "生成的迁移 SQL（将目标表同步为基准表结构）",
                                    "Generated Migration SQL (syncs target to match source)",
                                )),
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
                                .font_family(cx.theme().mono_font_family.clone())
                                .text_size(t.fs_xs())
                                .text_color(t.text_1)
                                .child(highlight_sql_styled_text(
                                    st.migration_sql.clone(),
                                    cx.theme().highlight_theme.as_ref(),
                                )),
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
                    dialog_button("sd-copy-sql", tr("复制 SQL", "Copy SQL"), false, t).on_click(
                        cx.listener(move |this, _, _, cx| {
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                sql_copy.clone(),
                            ));
                            this.show_toast(
                                tr("已复制迁移 SQL", "Migration SQL copied"),
                                cx,
                            );
                        }),
                    ),
                )
            }))
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        dialog_button("sd-close", tr("关闭", "Close"), false, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.data.open_dropdown = None;
                                this.data.active_modal = ActiveModal::None;
                                this.schema_diff_state = None;
                                cx.notify();
                            }),
                        ),
                    )
                    .when(has_sql && !target_is_other_conn, |d| {
                        d.child(
                            dialog_button(
                                "sd-open-sql",
                                tr("在 SQL 工作台打开", "Open in SQL Tab"),
                                true,
                                t,
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.data.open_dropdown = None;
                                this.data.active_modal = ActiveModal::None;
                                this.schema_diff_state = None;
                                this.add_sql_tab_with_sql(sql_open.clone(), window, cx);
                            })),
                        )
                    }),
            )
            .into_any_element();

        self.modal_shell(
            "schema-diff-modal",
            760.0,
            tr("表结构差异对比 (Schema Diff)", "Schema Diff").into(),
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
            is_auto_increment: false,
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

    #[test]
    fn filters_and_formats_schema_diff_tables() {
        let single_schema = vec![
            ("mtp".into(), "activity".into()),
            ("mtp".into(), "agent".into()),
            ("mtp".into(), "user_orders".into()),
        ];
        assert!(!has_multiple_schemas(&single_schema));
        assert_eq!(format_table_label(&single_schema[0], false), "activity");
        assert_eq!(
            filter_tables(&single_schema, "ag"),
            vec![("mtp".into(), "agent".into())]
        );
        assert_eq!(
            filter_tables(&single_schema, "uo"),
            vec![("mtp".into(), "user_orders".into())]
        );

        let multi_schema = vec![
            ("public".into(), "users".into()),
            ("analytics".into(), "users".into()),
        ];
        assert!(has_multiple_schemas(&multi_schema));
        assert_eq!(format_table_label(&multi_schema[1], true), "analytics.users");
        assert_eq!(
            filter_tables(&multi_schema, "ana users"),
            vec![("analytics".into(), "users".into())]
        );

        // Cross-database auto-matching prefers same table name (case-insensitive)
        let dev_tbl = ("dev_db".into(), "users".into());
        let prod_tables = vec![
            ("prod_db".into(), "accounts".into()),
            ("prod_db".into(), "Users".into()),
        ];
        assert_eq!(
            pick_matching_table(&prod_tables, Some(&dev_tbl), false),
            Some(("prod_db".into(), "Users".into()))
        );
        // Same-database avoids picking identical table when another exists
        assert_eq!(
            pick_matching_table(&single_schema, Some(&single_schema[0]), true),
            Some(("mtp".into(), "agent".into()))
        );
    }

    #[tokio::test]
    async fn cross_database_sqlite_schema_diff_generates_alter_sql() {
        let dir = tempfile::tempdir().unwrap();
        let dev_path = dir.path().join("dev.sqlite");
        let prod_path = dir.path().join("prod.sqlite");
        rusqlite::Connection::open(&dev_path).unwrap();
        rusqlite::Connection::open(&prod_path).unwrap();

        let dev = crate::adapter::create_adapter(
            ConnectionConfig::from_uri(&format!("sqlite://{}", dev_path.display())).unwrap(),
        )
        .unwrap();
        let prod = crate::adapter::create_adapter(
            ConnectionConfig::from_uri(&format!("sqlite://{}", prod_path.display())).unwrap(),
        )
        .unwrap();

        dev.execute_sql(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL, nickname TEXT)",
            false,
        )
        .await
        .unwrap();
        dev.execute_sql("CREATE INDEX idx_users_email ON users (email)", false)
            .await
            .unwrap();
        prod.execute_sql(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL)",
            false,
        )
        .await
        .unwrap();

        let src_st = dev.get_table_structure("main", "users").await.unwrap();
        let dst_st = prod.get_table_structure("main", "users").await.unwrap();
        let (items, sql) = compute_schema_diff(&src_st, &dst_st, DbDriver::Sqlite);
        assert!(items
            .iter()
            .any(|i| i.kind == SchemaDiffKind::Added && i.name == "nickname"));
        assert!(items
            .iter()
            .any(|i| i.kind == SchemaDiffKind::Added && i.name == "idx_users_email"));
        assert!(sql.contains("ADD COLUMN \"nickname\""));
        assert!(sql.contains("CREATE INDEX \"idx_users_email\""));

        // Same-name index whose uniqueness/columns changed should emit DROP + CREATE
        prod.execute_sql("CREATE UNIQUE INDEX idx_users_email ON users (email)", false)
            .await
            .unwrap();
        let dst_st2 = prod.get_table_structure("main", "users").await.unwrap();
        let (items2, sql2) = compute_schema_diff(&src_st, &dst_st2, DbDriver::Sqlite);
        assert!(items2
            .iter()
            .any(|i| i.kind == SchemaDiffKind::Changed && i.name == "idx_users_email"));
        assert!(sql2.contains("DROP INDEX \"idx_users_email\";"));
        assert!(sql2.contains("CREATE INDEX \"idx_users_email\""));
    }

    #[test]
    fn generates_dialect_accurate_drop_index_sql_for_mssql_mysql_and_postgres() {
        let base_col = crate::adapter::ColumnDef {
            name: "id".into(),
            data_type: "int".into(),
            is_pk: true,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: false,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        };
        let src = TableStructure {
            schema: "dbo".into(),
            table: "orders".into(),
            columns: std::sync::Arc::from(vec![base_col.clone()]),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: String::new(),
        };
        let dst = TableStructure {
            schema: "dbo".into(),
            table: "orders".into(),
            columns: std::sync::Arc::from(vec![base_col]),
            indexes: vec![crate::adapter::IndexDef {
                name: "idx_orders_code".into(),
                columns: "[code]".into(),
                method: "NONCLUSTERED".into(),
                is_unique: false,
                size: String::new(),
                scans: String::new(),
            }],
            constraints: Vec::new(),
            ddl: String::new(),
        };

        let (_, mssql_sql) = compute_schema_diff(&src, &dst, DbDriver::Sqlserver);
        assert!(
            mssql_sql.contains("DROP INDEX [idx_orders_code] ON [dbo].[orders];"),
            "unexpected mssql drop index sql: {mssql_sql}"
        );

        let mut pg_dst = dst.clone();
        pg_dst.schema = "analytics".into();
        let (_, pg_sql) = compute_schema_diff(&src, &pg_dst, DbDriver::Postgres);
        assert!(
            pg_sql.contains("DROP INDEX \"analytics\".\"idx_orders_code\";"),
            "unexpected pg drop index sql: {pg_sql}"
        );

        // Changed index with differing case must drop target name (`dst.name`) and quote columns.
        let mut pg_src_changed = src.clone();
        pg_src_changed.schema = "analytics".into();
        pg_src_changed.indexes = vec![crate::adapter::IndexDef {
            name: "Idx_Orders_Code".into(),
            columns: "userId, createdAt".into(),
            method: "btree".into(),
            is_unique: true,
            size: String::new(),
            scans: String::new(),
        }];
        let (_, changed_sql) = compute_schema_diff(&pg_src_changed, &pg_dst, DbDriver::Postgres);
        assert!(
            changed_sql.contains("DROP INDEX \"analytics\".\"idx_orders_code\";"),
            "must drop target index name: {changed_sql}"
        );
        assert!(
            changed_sql.contains("CREATE UNIQUE INDEX \"Idx_Orders_Code\" ON \"analytics\".\"orders\" (\"userId\", \"createdAt\");"),
            "must quote index columns: {changed_sql}"
        );
    }

    #[test]
    fn database_wide_schema_diff_includes_fks_comments_and_transaction_wrapper() {
        let mut user_id = col("user_id", "bigint", false);
        user_id.fk_table = Some("auth.users".into());
        user_id.fk_column = Some("id".into());
        user_id.comment = Some("Owner ID".into());

        let src_orders = TableStructure {
            schema: "public".into(),
            table: "orders".into(),
            columns: vec![col("id", "bigint", false), user_id].into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: "CREATE TABLE orders (id bigint);".into(),
        };
        let dst_orders = TableStructure {
            schema: "public".into(),
            table: "orders".into(),
            columns: vec![col("id", "bigint", false), col("user_id", "bigint", false)].into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: String::new(),
        };
        let src_new = TableStructure {
            schema: "public".into(),
            table: "invoices".into(),
            columns: vec![col("id", "bigint", false)].into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: "CREATE TABLE invoices (id bigint PRIMARY KEY);".into(),
        };
        let dst_extra = TableStructure {
            schema: "public".into(),
            table: "legacy_tmp".into(),
            columns: vec![col("id", "bigint", false)].into(),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: String::new(),
        };

        let entries = compute_database_diff(
            &[src_orders, src_new],
            &[dst_orders, dst_extra],
            DbDriver::Postgres,
        );
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].table, "invoices");
        assert_eq!(entries[0].status, DbTableDiffStatus::Added);
        assert_eq!(entries[1].table, "orders");
        assert_eq!(entries[1].status, DbTableDiffStatus::Changed);
        assert!(entries[1].items.iter().any(|i| i.category == "注释"));
        assert!(entries[1].items.iter().any(|i| i.category == "外键"));
        assert_eq!(entries[2].table, "legacy_tmp");
        assert_eq!(entries[2].status, DbTableDiffStatus::Removed);

        let full_sql = build_database_migration_sql(&entries, DbDriver::Postgres);
        assert!(full_sql.starts_with("BEGIN;"));
        assert!(full_sql.ends_with("COMMIT;"));
        assert!(full_sql.contains("CREATE TABLE invoices"));
        assert!(full_sql.contains("COMMENT ON COLUMN"));
        assert!(full_sql.contains("REFERENCES \"auth\".\"users\" (\"id\")"));
    }
}
