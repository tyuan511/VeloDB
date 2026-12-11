use super::decode::{format_bytes, parse_mysql_enum_values, row_i64, row_str};
use super::MySqlAdapter;
use crate::*;
use mysql_async::prelude::*;
use mysql_async::Row;
use std::collections::{BTreeMap, HashMap};
use velodeck_core::sql_dialect::mysql_quote_ident as quote_ident;

async fn fetch_cols_and_fks(
    conn: &mut mysql_async::Conn,
    schema: &str,
    table: &str,
) -> AdapterResult<(Vec<Row>, Option<Vec<Row>>)> {
    let cols = conn
        .exec::<Row, _, _>(
            "SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_DEFAULT, COLUMN_KEY, COLUMN_COMMENT, EXTRA \
             FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
             ORDER BY ORDINAL_POSITION",
            (schema, table),
        )
        .await
        .map_err(|e| AdapterError::Query(e.to_string()))?;
    let fks = conn
        .exec::<Row, _, _>(
            "SELECT COLUMN_NAME, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME \
             FROM information_schema.KEY_COLUMN_USAGE \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND REFERENCED_TABLE_NAME IS NOT NULL",
            (schema, table),
        )
        .await
        .ok();
    Ok((cols, fks))
}

async fn fetch_idxs_cons_and_ddl(
    conn: &mut mysql_async::Conn,
    schema: &str,
    table: &str,
    fq: &str,
) -> (Option<Vec<Row>>, Option<Vec<Row>>, Option<String>) {
    let idxs = conn
        .exec::<Row, _, _>(
            "SELECT INDEX_NAME, NON_UNIQUE, INDEX_TYPE, \
                    GROUP_CONCAT(COLUMN_NAME ORDER BY SEQ_IN_INDEX SEPARATOR ', ') \
             FROM information_schema.STATISTICS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
             GROUP BY INDEX_NAME, NON_UNIQUE, INDEX_TYPE \
             ORDER BY INDEX_NAME",
            (schema, table),
        )
        .await
        .ok();
    let cons = conn
        .exec::<Row, _, _>(
            "SELECT CONSTRAINT_NAME, CONSTRAINT_TYPE \
             FROM information_schema.TABLE_CONSTRAINTS \
             WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
             ORDER BY CONSTRAINT_NAME",
            (schema, table),
        )
        .await
        .ok();
    let ddl = conn
        .query_first::<Row, _>(format!("SHOW CREATE TABLE {fq}"))
        .await
        .ok()
        .flatten()
        .and_then(|r| row_str(&r, 1));
    (idxs, cons, ddl)
}

impl MySqlAdapter {
    pub(super) async fn list_schema_objects_impl(&self, schema: &str) -> AdapterResult<SchemaObjects> {
        let mut conn = self.get_conn().await?;
        let schemas = self.read_schemas(&mut conn).await?;
        let target_schema = if schema.is_empty() {
            String::new()
        } else if schema == "public" && !schemas.iter().any(|s| s == "public") {
            schemas.first().cloned().unwrap_or_default()
        } else {
            schema.to_string()
        };
        if target_schema.is_empty() {
            return Ok(SchemaObjects {
                schemas,
                groups: BTreeMap::new(),
            });
        }

        let mut groups: BTreeMap<String, Vec<SchemaObject>> = BTreeMap::new();

        // Tables & Views
        let table_rows: Vec<Row> = conn
            .exec(
                "SELECT TABLE_NAME, TABLE_TYPE, COALESCE(TABLE_ROWS, 0), \
                        COALESCE(DATA_LENGTH, 0) + COALESCE(INDEX_LENGTH, 0) \
                 FROM information_schema.TABLES \
                 WHERE TABLE_SCHEMA = ? \
                 ORDER BY TABLE_NAME",
                (&target_schema,),
            )
            .await
            .map_err(|e| AdapterError::Query(e.to_string()))?;

        let mut tables = Vec::new();
        let mut views = Vec::new();
        for r in &table_rows {
            let name = row_str(r, 0).unwrap_or_default();
            let ttype = row_str(r, 1).unwrap_or_default();
            let est_rows = row_i64(r, 2);
            let total_bytes = row_i64(r, 3);
            if ttype.eq_ignore_ascii_case("VIEW") {
                views.push(SchemaObject {
                    object_type: SchemaObjectType::View,
                    name,
                    meta: "VIEW".to_string(),
                    schema: target_schema.clone(),
                });
            } else {
                tables.push(SchemaObject {
                    object_type: SchemaObjectType::Table,
                    name,
                    meta: format!("~{} 行 · {}", est_rows, format_bytes(total_bytes)),
                    schema: target_schema.clone(),
                });
            }
        }
        if !tables.is_empty() {
            groups.insert("数据表".to_string(), tables);
        }
        if !views.is_empty() {
            groups.insert("视图".to_string(), views);
        }

        // Functions & Procedures
        let routine_rows: Vec<Row> = conn
            .exec(
                "SELECT ROUTINE_NAME, ROUTINE_TYPE \
                 FROM information_schema.ROUTINES \
                 WHERE ROUTINE_SCHEMA = ? \
                 ORDER BY ROUTINE_NAME",
                (&target_schema,),
            )
            .await
            .unwrap_or_default();
        if !routine_rows.is_empty() {
            let funcs = routine_rows
                .iter()
                .map(|r| SchemaObject {
                    object_type: SchemaObjectType::Function,
                    name: row_str(r, 0).unwrap_or_default(),
                    meta: row_str(r, 1).unwrap_or_else(|| "ROUTINE".to_string()),
                    schema: target_schema.clone(),
                })
                .collect();
            groups.insert("函数与过程".to_string(), funcs);
        }

        Ok(SchemaObjects { schemas, groups })
    }


    pub(super) async fn get_table_structure_impl(
        &self,
        schema: &str,
        table: &str,
    ) -> AdapterResult<TableStructure> {
        let fq = format!("{}.{}", quote_ident(schema), quote_ident(table));
        let mut conn1 = self.get_conn().await?;
        let conn2_opt = self.get_conn().await.ok();

        let (col_rows, fk_rows, idx_rows, con_rows, ddl_opt) = if let Some(mut conn2) = conn2_opt {
            let (res1, (idxs, cons, ddl)) = tokio::join!(
                fetch_cols_and_fks(&mut conn1, schema, table),
                fetch_idxs_cons_and_ddl(&mut conn2, schema, table, &fq)
            );
            let (cols, fks) = res1?;
            (cols, fks, idxs, cons, ddl)
        } else {
            let (cols, fks) = fetch_cols_and_fks(&mut conn1, schema, table).await?;
            let (idxs, cons, ddl) = fetch_idxs_cons_and_ddl(&mut conn1, schema, table, &fq).await;
            (cols, fks, idxs, cons, ddl)
        };
        let mut fk_map: HashMap<String, (String, String)> = HashMap::new();
        for r in fk_rows.unwrap_or_default() {
            if let (Some(col), Some(rt), Some(rc)) = (row_str(&r, 0), row_str(&r, 1), row_str(&r, 2)) {
                fk_map.insert(col, (rt, rc));
            }
        }

        let columns: Vec<ColumnDef> = col_rows
            .iter()
            .map(|r| {
                let name = row_str(r, 0).unwrap_or_default();
                let data_type = row_str(r, 1).unwrap_or_default();
                let nullable = row_str(r, 2).as_deref() == Some("YES");
                let default_expr = row_str(r, 3);
                let is_pk = row_str(r, 4).as_deref() == Some("PRI");
                let comment = row_str(r, 5).filter(|s| !s.is_empty());
                let is_auto_increment = row_str(r, 6)
                    .as_deref()
                    .is_some_and(|e| e.to_ascii_lowercase().contains("auto_increment"));
                let enum_values = parse_mysql_enum_values(&data_type);
                let (fk_table, fk_column) = fk_map
                    .get(&name)
                    .map(|(t, c)| (Some(t.clone()), Some(c.clone())))
                    .unwrap_or((None, None));
                ColumnDef {
                    name,
                    data_type,
                    is_pk,
                    is_auto_increment,
                    fk_table,
                    fk_column,
                    nullable,
                    default_expr,
                    comment,
                    enum_values,
                }
            })
            .collect();

        let indexes: Vec<IndexDef> = idx_rows
            .unwrap_or_default()
            .iter()
            .map(|r| IndexDef {
                name: row_str(r, 0).unwrap_or_default(),
                is_unique: row_i64(r, 1) == 0,
                method: row_str(r, 2).unwrap_or_else(|| "BTREE".to_string()),
                columns: row_str(r, 3).unwrap_or_default(),
                size: "-".to_string(),
                scans: "-".to_string(),
            })
            .collect();

        let constraints: Vec<ConstraintDef> = con_rows
            .unwrap_or_default()
            .iter()
            .map(|r| {
                let cname = row_str(r, 0).unwrap_or_default();
                let ctype = row_str(r, 1).unwrap_or_default();
                ConstraintDef {
                    name: cname.clone(),
                    constraint_type: ctype.clone(),
                    definition: format!("{ctype} ({cname})"),
                }
            })
            .collect();

        let ddl = ddl_opt.unwrap_or_else(|| format!("-- Unable to fetch DDL for {fq}"));

        Ok(TableStructure {
            schema: schema.to_string(),
            table: table.to_string(),
            columns: columns.into(),
            indexes,
            constraints,
            ddl,
        })
    }
}
