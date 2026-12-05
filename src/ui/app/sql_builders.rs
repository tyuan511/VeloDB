use super::*;

pub(crate) fn build_qualified_table_sql(driver: DbDriver, schema: &str, name: &str) -> String {
    let q_name = driver.quote_ident(name);
    if schema.is_empty() {
        q_name
    } else {
        format!("{}.{q_name}", driver.quote_ident(schema))
    }
}

pub(crate) fn build_rename_table_sql(
    driver: DbDriver,
    schema: &str,
    old_name: &str,
    new_name: &str,
) -> String {
    let old_q = build_qualified_table_sql(driver, schema, old_name);
    match driver {
        DbDriver::Mysql | DbDriver::Mariadb => {
            let new_q = build_qualified_table_sql(driver, schema, new_name);
            format!("RENAME TABLE {old_q} TO {new_q};")
        }
        _ => {
            let new_ident = driver.quote_ident(new_name);
            format!("ALTER TABLE {old_q} RENAME TO {new_ident};")
        }
    }
}

pub(in crate::ui) fn alloc_unique_sql_param(
    used: &mut std::collections::HashSet<String>,
    prefix: &str,
    col_name: &str,
) -> String {
    let mut base: String = col_name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    if base.is_empty() || base.bytes().all(|b| b == b'_') {
        base = "col".to_string();
    } else if base.as_bytes()[0].is_ascii_digit() {
        base = format!("p_{base}");
    }
    let stem = if prefix.is_empty() {
        base
    } else {
        format!("{prefix}{base}")
    };
    let mut candidate = stem.clone();
    let mut suffix = 2usize;
    while !used.insert(candidate.clone()) {
        candidate = format!("{stem}_{suffix}");
        suffix += 1;
    }
    format!(":{candidate}")
}

pub(crate) fn build_dml_template_sql(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[crate::adapter::ColumnDef],
    kind: crate::ui::state::DmlTemplateKind,
) -> String {
    let qualified = build_qualified_table_sql(driver, schema, table);
    let mut used_params = std::collections::HashSet::new();
    match kind {
        crate::ui::state::DmlTemplateKind::Insert => {
            if columns.is_empty() {
                return format!("INSERT INTO {qualified} (col1, col2)\nVALUES (:col1, :col2);");
            }
            let col_names: Vec<String> = columns
                .iter()
                .map(|c| driver.quote_ident(&c.name))
                .collect();
            let placeholders: Vec<String> = columns
                .iter()
                .map(|c| alloc_unique_sql_param(&mut used_params, "", &c.name))
                .collect();
            format!(
                "INSERT INTO {qualified} ({})\nVALUES ({});",
                col_names.join(", "),
                placeholders.join(", ")
            )
        }
        crate::ui::state::DmlTemplateKind::Update => {
            if columns.is_empty() {
                if driver == DbDriver::Clickhouse {
                    return format!("ALTER TABLE {qualified}\nUPDATE col1 = :col1\nWHERE id = :id;");
                }
                return format!("UPDATE {qualified}\nSET col1 = :col1\nWHERE id = :id;");
            }
            let pk_cols: Vec<&crate::adapter::ColumnDef> =
                columns.iter().filter(|c| c.is_pk).collect();
            let set_cols: Vec<&crate::adapter::ColumnDef> = if !pk_cols.is_empty() {
                let non_pk: Vec<_> = columns.iter().filter(|c| !c.is_pk).collect();
                if non_pk.is_empty() {
                    columns.iter().collect()
                } else {
                    non_pk
                }
            } else {
                columns.iter().collect()
            };
            let set_names: std::collections::HashSet<&str> =
                set_cols.iter().map(|c| c.name.as_str()).collect();
            let set_clause = set_cols
                .iter()
                .map(|c| {
                    let param = alloc_unique_sql_param(&mut used_params, "", &c.name);
                    format!("  {} = {param}", driver.quote_ident(&c.name))
                })
                .collect::<Vec<_>>()
                .join(",\n");
            let where_cols: Vec<&crate::adapter::ColumnDef> = if !pk_cols.is_empty() {
                pk_cols
            } else {
                columns.iter().take(1).collect()
            };
            let where_clause = where_cols
                .iter()
                .map(|c| {
                    let prefix = if set_names.contains(c.name.as_str()) {
                        "where_"
                    } else {
                        ""
                    };
                    let param = alloc_unique_sql_param(&mut used_params, prefix, &c.name);
                    format!("{} = {param}", driver.quote_ident(&c.name))
                })
                .collect::<Vec<_>>()
                .join(" AND ");
            if driver == DbDriver::Clickhouse {
                format!("ALTER TABLE {qualified}\nUPDATE\n{set_clause}\nWHERE {where_clause};")
            } else {
                format!("UPDATE {qualified}\nSET\n{set_clause}\nWHERE {where_clause};")
            }
        }
    }
}

pub(crate) fn build_clone_table_sql(driver: DbDriver, schema: &str, table: &str) -> String {
    let copy_name = format!("{table}_copy");
    let src = build_qualified_table_sql(driver, schema, table);
    let dst = build_qualified_table_sql(driver, schema, &copy_name);
    match driver {
        DbDriver::Mysql | DbDriver::Mariadb => tf!(
            "-- 方式一：仅复制表结构（含索引/自增）\nCREATE TABLE {dst} LIKE {src};\n-- 方式二：复制结构与全部数据\n-- INSERT INTO {dst} SELECT * FROM {src};",
            "-- Option 1: Copy structure only (including indexes & auto-increment)\nCREATE TABLE {dst} LIKE {src};\n-- Option 2: Copy structure and all data\n-- INSERT INTO {dst} SELECT * FROM {src};"
        ),
        DbDriver::Clickhouse => tf!(
            "-- 方式一：仅复制表结构（沿用原表引擎）\nCREATE TABLE {dst} AS {src};\n-- 方式二：复制结构与全部数据\n-- INSERT INTO {dst} SELECT * FROM {src};",
            "-- Option 1: Copy structure only (preserving table engine)\nCREATE TABLE {dst} AS {src};\n-- Option 2: Copy structure and all data\n-- INSERT INTO {dst} SELECT * FROM {src};"
        ),
        DbDriver::Sqlserver => tf!(
            "-- 复制表结构与全部数据（仅复制结构请追加 WHERE 1 = 0）\nSELECT * INTO {dst}\nFROM {src};",
            "-- Copy structure and all data (append WHERE 1 = 0 for structure only)\nSELECT * INTO {dst}\nFROM {src};"
        ),
        _ => tf!(
            "-- 复制表结构与全部数据（仅复制结构请使用 WITH NO DATA 或 WHERE 1 = 0）\nCREATE TABLE {dst} AS\nSELECT * FROM {src};",
            "-- Copy structure and all data (use WITH NO DATA or WHERE 1 = 0 for structure only)\nCREATE TABLE {dst} AS\nSELECT * FROM {src};"
        ),
    }
}

pub(crate) fn build_danger_table_sql(
    driver: DbDriver,
    action: TableDangerAction,
    schema: &str,
    table: &str,
) -> String {
    let qualified = build_qualified_table_sql(driver, schema, table);
    match action {
        TableDangerAction::Truncate if driver == DbDriver::Sqlite => format!("DELETE FROM {qualified};"),
        TableDangerAction::Truncate => format!("TRUNCATE TABLE {qualified};"),
        TableDangerAction::Drop => format!("DROP TABLE {qualified};"),
    }
}

