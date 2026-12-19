use super::decode::{format_compact_count, query_error};
use super::PostgresAdapter;
use crate::*;
use std::collections::BTreeMap;
use tokio_postgres::types::{ToSql, Type};
use velodb_core::sql_dialect::postgres_quote_ident as quote_ident;

impl PostgresAdapter {
    pub(super) async fn list_databases_impl(&self) -> AdapterResult<Vec<String>> {
        let client = self.get_client().await?;
        let rows = client
            .query_typed(
                "SELECT datname
                 FROM pg_database
                 WHERE datistemplate = false
                 ORDER BY datname",
                &[],
            )
            .await
            .map_err(query_error)?;
        let mut dbs: Vec<String> = rows.into_iter().map(|r| r.get(0)).collect();
        if !self.config.database.is_empty() {
            if let Some(pos) = dbs.iter().position(|d| d == &self.config.database) {
                let active = dbs.remove(pos);
                dbs.insert(0, active);
            } else {
                dbs.insert(0, self.config.database.clone());
            }
        }
        if dbs.is_empty() {
            dbs.push(self.config.database.clone());
        }
        Ok(dbs)
    }

    pub(super) async fn list_schemas_impl(&self) -> AdapterResult<Vec<String>> {
        let client = self.get_client().await?;
        let rows = client
            .query_typed(
                "SELECT schema_name
                 FROM information_schema.schemata
                 WHERE schema_name NOT LIKE 'pg_temp_%'
                   AND schema_name NOT LIKE 'pg_toast%'
                   AND schema_name NOT IN ('pg_catalog', 'information_schema', 'crdb_internal')
                 ORDER BY CASE WHEN schema_name = 'public' THEN 0 ELSE 1 END, schema_name",
                &[],
            )
            .await
            .map_err(query_error)?;
        Ok(rows.into_iter().map(|r| r.get(0)).collect())
    }

    pub(super) async fn list_schema_objects_impl(&self, schema: &str) -> AdapterResult<SchemaObjects> {
        let schemas = self.list_schemas_impl().await?;
        let client = self.get_client().await?;
        let mut groups: BTreeMap<String, Vec<SchemaObject>> = BTreeMap::new();

        // Pipeline independent catalog queries on the same pooled connection.
        let schema = if schema.is_empty() {
            schemas.first().map(String::as_str).unwrap_or("public")
        } else {
            schema
        };
        if self.config.driver == DbDriver::Cockroachdb {
            let rows = client
                .query(
                    "SELECT table_name, table_type
                     FROM information_schema.tables
                     WHERE table_schema = $1
                     ORDER BY table_name",
                    &[&schema],
                )
                .await
                .map_err(query_error)?;
            let mut tables = Vec::new();
            let mut views = Vec::new();
            for r in rows {
                let name: String = r.get(0);
                let kind: String = r.get(1);
                if kind.eq_ignore_ascii_case("VIEW") {
                    views.push(SchemaObject {
                        object_type: SchemaObjectType::View,
                        name,
                        meta: "视图".to_string(),
                        schema: schema.to_string(),
                    });
                } else {
                    tables.push(SchemaObject {
                        object_type: SchemaObjectType::Table,
                        name,
                        meta: "表".to_string(),
                        schema: schema.to_string(),
                    });
                }
            }
            if !tables.is_empty() {
                groups.insert("数据表".to_string(), tables);
            }
            if !views.is_empty() {
                groups.insert("视图与函数".to_string(), views);
            }
            return Ok(SchemaObjects { schemas, groups });
        }
        let params: &[(&(dyn ToSql + Sync), Type)] = &[(&schema, Type::NAME)];
        let functions_sql = format!(
            "SELECT p.proname || '()'
             FROM pg_proc p
             JOIN pg_namespace n ON n.oid = p.pronamespace
             WHERE n.nspname = $1 AND {}
             ORDER BY p.proname
             LIMIT 60",
            regular_function_predicate(self.server_version_num(&client).await)
        );
        let (table_rows, view_rows, func_rows, seq_rows, enum_rows, ext_rows) = tokio::join!(
            client.query_typed(
                "SELECT c.relname,
                        GREATEST(c.reltuples, 0)::float8 AS est_rows,
                        pg_size_pretty(pg_total_relation_size(c.oid)) AS total_size
                 FROM pg_class c
                 JOIN pg_namespace n ON n.oid = c.relnamespace
                 WHERE n.nspname = $1 AND c.relkind IN ('r', 'p')
                 ORDER BY c.relname",
                params,
            ),
            client.query_typed(
                "SELECT c.relname, c.relkind::text
                 FROM pg_class c
                 JOIN pg_namespace n ON n.oid = c.relnamespace
                 WHERE n.nspname = $1 AND c.relkind IN ('v', 'm')
                 ORDER BY c.relname",
                params,
            ),
            client.query_typed(&functions_sql, params),
            client.query_typed(
                "SELECT sequence_name FROM information_schema.sequences WHERE sequence_schema = $1 ORDER BY sequence_name",
                params,
            ),
            client.query_typed(
                "SELECT t.typname
                 FROM pg_type t
                 JOIN pg_namespace n ON n.oid = t.typnamespace
                 WHERE n.nspname = $1 AND t.typtype = 'e'
                 ORDER BY t.typname",
                params,
            ),
            client.query_typed(
                "SELECT extname, 'v' || extversion FROM pg_extension ORDER BY extname",
                &[],
            ),
        );

        // Tables
        let table_rows = table_rows.map_err(query_error)?;
        let tables: Vec<SchemaObject> = table_rows
            .into_iter()
            .map(|r| {
                let name: String = r.get(0);
                let est: f64 = r.get(1);
                let size: String = r.get(2);
                SchemaObject {
                    object_type: SchemaObjectType::Table,
                    name,
                    meta: format!("{} · {}", format_compact_count(est), size.replace(' ', "")),
                    schema: schema.to_string(),
                }
            })
            .collect();
        if !tables.is_empty() {
            groups.insert("数据表".to_string(), tables);
        }

        // Views & Materialized Views
        let view_rows = view_rows.map_err(query_error)?;
        let mut vf_objs: Vec<SchemaObject> = view_rows
            .into_iter()
            .map(|r| {
                let name: String = r.get(0);
                let kind: String = r.get(1);
                let is_mv = kind == "m";
                SchemaObject {
                    object_type: if is_mv {
                        SchemaObjectType::MaterializedView
                    } else {
                        SchemaObjectType::View
                    },
                    name,
                    meta: if is_mv { "物化视图" } else { "视图" }.to_string(),
                    schema: schema.to_string(),
                }
            })
            .collect();

        // Functions
        let func_rows = func_rows.unwrap_or_default();
        for r in func_rows {
            vf_objs.push(SchemaObject {
                object_type: SchemaObjectType::Function,
                name: r.get(0),
                meta: "函数".to_string(),
                schema: schema.to_string(),
            });
        }
        if !vf_objs.is_empty() {
            groups.insert("视图与函数".to_string(), vf_objs);
        }

        // Enums, Sequences & Extensions
        let mut type_objs = Vec::new();
        let seq_rows = seq_rows.unwrap_or_default();
        for r in seq_rows {
            type_objs.push(SchemaObject {
                object_type: SchemaObjectType::Sequence,
                name: r.get(0),
                meta: "序列".to_string(),
                schema: schema.to_string(),
            });
        }

        let enum_rows = enum_rows.unwrap_or_default();
        for r in enum_rows {
            type_objs.push(SchemaObject {
                object_type: SchemaObjectType::Enum,
                name: r.get(0),
                meta: "枚举".to_string(),
                schema: schema.to_string(),
            });
        }

        let ext_rows = ext_rows.unwrap_or_default();
        for r in ext_rows {
            type_objs.push(SchemaObject {
                object_type: SchemaObjectType::Extension,
                name: r.get(0),
                meta: r.get(1),
                schema: schema.to_string(),
            });
        }
        if !type_objs.is_empty() {
            groups.insert("类型与扩展".to_string(), type_objs);
        }

        Ok(SchemaObjects { schemas, groups })
    }

    pub(super) async fn get_table_structure_impl(&self, schema: &str, table: &str) -> AdapterResult<TableStructure> {
        let client = self.get_client().await?;

        let params: &[(&(dyn ToSql + Sync), Type)] = &[(&schema, Type::NAME), (&table, Type::NAME)];
        // These catalog reads are independent. Send them together on the same connection.
        let (col_rows, idx_rows, con_rows) = tokio::join!(
            client.query_typed(
                "SELECT
                    c.column_name,
                    c.udt_name,
                    c.is_nullable = 'YES' AS nullable,
                    c.column_default,
                    pgd.description,
                    EXISTS (
                        SELECT 1 FROM pg_constraint pk
                        WHERE pk.conrelid = rel.oid AND pk.contype = 'p'
                          AND attr.attnum = ANY(pk.conkey)
                    ) AS is_pk,
                    fk.target_table, fk.target_column,
                    ARRAY(
                        SELECT e.enumlabel::text
                        FROM pg_enum e
                        JOIN pg_type t ON t.oid = e.enumtypid
                        JOIN pg_namespace n ON n.oid = t.typnamespace
                        WHERE t.typname = c.udt_name AND n.nspname = c.udt_schema
                        ORDER BY e.enumsortorder
                    ) AS enum_values,
                    c.is_identity = 'YES' AS is_identity
                 FROM information_schema.columns c
                 JOIN pg_namespace ns ON ns.nspname = c.table_schema
                 JOIN pg_class rel ON rel.relnamespace = ns.oid AND rel.relname = c.table_name
                 JOIN pg_attribute attr ON attr.attrelid = rel.oid AND attr.attname = c.column_name
                 LEFT JOIN pg_description pgd ON pgd.objoid = rel.oid
                   AND pgd.classoid = 'pg_class'::regclass AND pgd.objsubid = attr.attnum
                 LEFT JOIN LATERAL (
                     SELECT target.relname AS target_table, ref.attname AS target_column
                     FROM pg_constraint k
                     JOIN pg_class target ON target.oid = k.confrelid
                     JOIN pg_attribute ref ON ref.attrelid = k.confrelid
                       AND ref.attnum = k.confkey[array_position(k.conkey, attr.attnum)]
                     WHERE k.conrelid = rel.oid AND k.contype = 'f' AND attr.attnum = ANY(k.conkey)
                     ORDER BY k.oid LIMIT 1
                 ) fk ON true
                 WHERE c.table_schema = $1 AND c.table_name = $2
                 ORDER BY c.ordinal_position",
                params,
            ),
            client.query_typed(
                "SELECT
                    i.relname AS index_name,
                    array_to_string(array_agg(a.attname ORDER BY x.ordinality), ', ') AS cols,
                    am.amname AS method,
                    ix.indisunique AS is_unique,
                    pg_size_pretty(pg_relation_size(i.oid)) AS idx_size,
                    COALESCE(s.idx_scan, 0)::text AS scans
                 FROM pg_index ix
                 JOIN pg_class t ON t.oid = ix.indrelid
                 JOIN pg_namespace n ON n.oid = t.relnamespace
                 JOIN pg_class i ON i.oid = ix.indexrelid
                 JOIN pg_am am ON am.oid = i.relam
                 LEFT JOIN pg_stat_user_indexes s ON s.indexrelid = i.oid
                 JOIN unnest(ix.indkey) WITH ORDINALITY AS x(attnum, ordinality) ON true
                 JOIN pg_attribute a ON a.attrelid = t.oid AND a.attnum = x.attnum
                 WHERE n.nspname = $1 AND t.relname = $2
                 GROUP BY i.relname, am.amname, ix.indisunique, i.oid, s.idx_scan
                 ORDER BY i.relname",
                params,
            ),
            client.query_typed(
                "SELECT
                    con.conname,
                    CASE con.contype
                        WHEN 'p' THEN 'PRIMARY KEY'
                        WHEN 'f' THEN 'FOREIGN KEY'
                        WHEN 'u' THEN 'UNIQUE'
                        WHEN 'c' THEN 'CHECK'
                        ELSE 'OTHER'
                    END AS ctype,
                    pg_get_constraintdef(con.oid) AS def
                 FROM pg_constraint con
                 JOIN pg_class c ON c.oid = con.conrelid
                 JOIN pg_namespace n ON n.oid = c.relnamespace
                 WHERE n.nspname = $1 AND c.relname = $2
                 ORDER BY con.contype, con.conname",
                params,
            ),
        );
        let col_rows = col_rows.map_err(query_error)?;
        let mut columns = Vec::with_capacity(col_rows.len());
        for r in col_rows {
            let udt_name: String = r.get(1);
            let default_expr: Option<String> = r.get(3);
            let is_identity: bool = r.get(9);
            let is_auto_increment = is_identity
                || default_expr
                    .as_deref()
                    .is_some_and(|d| d.to_ascii_lowercase().contains("nextval("));
            columns.push(ColumnDef {
                name: r.get(0),
                data_type: udt_name,
                nullable: r.get(2),
                default_expr,
                comment: r.get(4),
                is_pk: r.get(5),
                is_auto_increment,
                fk_table: r.get(6),
                fk_column: r.get(7),
                enum_values: r.get(8),
            });
        }

        // Indexes
        let indexes: Vec<IndexDef> = idx_rows
            .unwrap_or_default()
            .into_iter()
            .map(|r| IndexDef {
                name: r.get(0),
                columns: r.get(1),
                method: r.get(2),
                is_unique: r.get(3),
                size: r.get(4),
                scans: r.get(5),
            })
            .collect();

        // Constraints
        let constraints: Vec<ConstraintDef> = con_rows
            .unwrap_or_default()
            .into_iter()
            .map(|r| ConstraintDef {
                name: r.get(0),
                constraint_type: r.get(1),
                definition: r.get(2),
            })
            .collect();

        // Generate DDL
        let col_lines: Vec<String> = columns
            .iter()
            .map(|c| {
                let mut line = format!("  {} {}", quote_ident(&c.name), c.data_type);
                if !c.nullable {
                    line.push_str(" NOT NULL");
                }
                if let Some(def) = &c.default_expr {
                    line.push_str(&format!(" DEFAULT {def}"));
                }
                line
            })
            .collect();
        let mut ddl = format!(
            "CREATE TABLE {}.{} (\n{}\n);",
            quote_ident(schema),
            quote_ident(table),
            col_lines.join(",\n")
        );
        if !indexes.is_empty() {
            ddl.push_str("\n\n");
            let idx_lines: Vec<String> = indexes
                .iter()
                .map(|x| {
                    format!(
                        "CREATE {}INDEX {} ON {}.{} USING {} ({});",
                        if x.is_unique { "UNIQUE " } else { "" },
                        quote_ident(&x.name),
                        quote_ident(schema),
                        quote_ident(table),
                        x.method,
                        x.columns
                    )
                })
                .collect();
            ddl.push_str(&idx_lines.join("\n"));
        }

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

/// `pg_proc.prokind` only exists on PostgreSQL 11+; older servers and the
/// PostgreSQL-compatible forks built on ≤ 10 cores still expose `proisagg` /
/// `proiswindow` instead, and referencing `prokind` there fails the whole listing.
pub(super) fn regular_function_predicate(server_version_num: u32) -> &'static str {
    if server_version_num >= 110_000 {
        "p.prokind = 'f'"
    } else {
        "NOT p.proisagg AND NOT p.proiswindow"
    }
}

#[cfg(test)]
mod predicate_tests {
    use super::regular_function_predicate;

    #[test]
    fn function_predicate_follows_the_server_catalog_generation() {
        assert_eq!(regular_function_predicate(90_204), "NOT p.proisagg AND NOT p.proiswindow");
        assert_eq!(regular_function_predicate(100_022), "NOT p.proisagg AND NOT p.proiswindow");
        assert_eq!(regular_function_predicate(110_000), "p.prokind = 'f'");
        assert_eq!(regular_function_predicate(160_004), "p.prokind = 'f'");
        assert_eq!(regular_function_predicate(u32::MAX), "p.prokind = 'f'");
    }
}
