use crate::types::{DatabaseDiffTableEntry, DbTableDiffStatus, SchemaDiffItem, SchemaDiffKind};
use std::collections::BTreeMap;
use std::sync::Arc;
use velodeck_core::i18n::tr;
use velodeck_core::{matches_search_query, search_match_rank};
use velodeck_core::{tf, ColumnDef, DatabaseAdapter, DbDriver, IndexDef, SchemaObjectType, TableStructure};

pub fn has_multiple_schemas(tables: &[(String, String)]) -> bool {
    let Some(first) = tables.first() else {
        return false;
    };
    tables.iter().any(|(schema, _)| schema != &first.0)
}

pub fn format_table_label(table: &(String, String), multi_schema: bool) -> String {
    if multi_schema && !table.0.is_empty() {
        format!("{}.{}", table.0, table.1)
    } else {
        table.1.clone()
    }
}

pub fn filter_tables(tables: &[(String, String)], query: &str) -> Vec<(String, String)> {
    let q = query.trim();
    let mut hits: Vec<(u8, &(String, String))> = tables
        .iter()
        .filter(|(schema, table)| matches_search_query(schema, table, query))
        .map(|t| (search_match_rank(&t.0, &t.1, q), t))
        .collect();
    // Exact table matches first; stable sort keeps the natural order otherwise.
    if !q.is_empty() {
        hits.sort_by_key(|(rank, _)| *rank);
    }
    hits.into_iter().map(|(_, t)| t.clone()).collect()
}

pub fn pick_matching_table(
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

pub fn extract_tables(groups: &BTreeMap<String, Vec<velodeck_core::SchemaObject>>) -> Vec<(String, String)> {
    groups
        .values()
        .flat_map(|v| v.iter())
        .filter(|o| o.object_type == SchemaObjectType::Table)
        .map(|o| (o.schema.clone(), o.name.clone()))
        .collect()
}

pub async fn load_adapter_db_tables(
    adapter: Arc<dyn DatabaseAdapter>,
    target_db: Option<String>,
) -> velodeck_core::AdapterResult<(Arc<dyn DatabaseAdapter>, String, Vec<String>, Vec<(String, String)>)> {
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
        velodeck_core::SchemaObjects {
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

pub fn compute_schema_diff(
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

pub fn compute_database_diff(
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

pub fn build_database_migration_sql(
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



#[cfg(test)]
mod tests;
