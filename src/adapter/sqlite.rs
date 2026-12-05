use super::postgres::{quote_ident, staged_statement};
use super::*;
use crate::i18n::tr;
use crate::tf;
use rusqlite::fallible_iterator::FallibleIterator;
use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
use rusqlite::types::ValueRef;
use rusqlite::{Batch, Connection, OpenFlags, Params, Row, Statement};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

impl From<rusqlite::Error> for AdapterError {
    fn from(error: rusqlite::Error) -> Self {
        match error.sqlite_error_code() {
            Some(rusqlite::ErrorCode::ReadOnly) => Self::ReadOnlyViolation,
            _ => Self::Query(error.to_string()),
        }
    }
}

pub struct SqliteAdapter {
    config: ConnectionConfig,
    path: PathBuf,
    connection: Arc<Mutex<Option<Connection>>>,
}

impl SqliteAdapter {
    pub fn new(mut config: ConnectionConfig) -> AdapterResult<Self> {
        let path = PathBuf::from(config.file_path.as_deref().unwrap_or(&config.database));
        if !path.is_absolute() || path.file_name().is_none() {
            return Err(AdapterError::InvalidConfig(
                tr(
                    "请选择 SQLite 文件或输入绝对路径",
                    "Please choose a SQLite file or enter an absolute path",
                )
                .into(),
            ));
        }
        config.file_path = Some(path.to_string_lossy().into_owned());
        config.database = "main".into();
        Ok(Self {
            config,
            path,
            connection: Arc::default(),
        })
    }

    // A workspace keeps its connection so transactions and temporary tables survive
    // editor runs. The blocking SQLite API never holds up Tokio or the UI thread.
    async fn run<T: Send + 'static>(
        &self,
        read_only_override: bool,
        work: impl FnOnce(&mut Connection) -> AdapterResult<T> + Send + 'static,
    ) -> AdapterResult<T> {
        let path = self.path.clone();
        let read_only = self.config.read_only;
        let connection = self.connection.clone();
        tokio::task::spawn_blocking(move || {
            if read_only_override && !read_only {
                return work(&mut open(&path, true)?);
            }
            let mut guard = connection
                .lock()
                .map_err(|_| AdapterError::Connection("SQLite connection interrupted".into()))?;
            let db = match guard.as_mut() {
                Some(db) => db,
                None => guard.insert(open(&path, read_only)?),
            };
            work(db)
        })
        .await
        .map_err(|e| AdapterError::Connection(e.to_string()))?
    }
}

fn open(path: &Path, read_only: bool) -> AdapterResult<Connection> {
    let flags = if read_only {
        OpenFlags::SQLITE_OPEN_READ_ONLY
    } else {
        OpenFlags::SQLITE_OPEN_READ_WRITE
    };
    // Rusqlite connections are Send, not Sync. `run` locks the shared handle
    // for the entire operation; read-only overrides own a separate handle.
    // Use rusqlite's default threading mode to avoid locking again per column.
    let mut db = Connection::open_with_flags(path, flags | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| AdapterError::Connection(e.to_string()))?;
    db.pragma_update(None, "foreign_keys", true)?;
    if read_only {
        db.pragma_update(None, "query_only", true)?;
    }
    // Keep SQL within the file selected in the workspace or saved MCP connection.
    db.authorizer(Some(move |ctx: AuthContext<'_>| match ctx.action {
        AuthAction::Attach { .. } | AuthAction::Detach { .. } => Authorization::Deny,
        AuthAction::Pragma {
            pragma_name,
            pragma_value,
        } if read_only => {
            let allowed = match pragma_name.to_ascii_lowercase().as_str() {
                "table_info" | "table_xinfo" | "index_info" | "index_xinfo" | "index_list"
                | "foreign_key_list" | "table_list" | "integrity_check" | "quick_check"
                | "foreign_key_check" => true,
                "database_list" | "user_version" | "schema_version" | "page_count"
                | "page_size" | "foreign_keys" | "query_only" | "journal_mode"
                | "compile_options" => pragma_value.is_none(),
                _ => false,
            };
            if allowed {
                Authorization::Allow
            } else {
                Authorization::Deny
            }
        }
        _ => Authorization::Allow,
    }))?;
    Ok(db)
}

fn main_schema(schema: &str) -> AdapterResult<()> {
    if schema.is_empty() || schema.eq_ignore_ascii_case("main") {
        Ok(())
    } else {
        Err(AdapterError::InvalidConfig(format!(
            "Unknown SQLite schema: {schema}"
        )))
    }
}

fn collect<T>(
    db: &Connection,
    sql: &str,
    params: impl Params,
    map: impl FnMut(&Row<'_>) -> rusqlite::Result<T>,
) -> rusqlite::Result<Vec<T>> {
    let mut stmt = db.prepare(sql)?;
    let rows = stmt.query_map(params, map)?;
    rows.collect()
}

fn structure(db: &Connection, table: &str) -> AdapterResult<TableStructure> {
    let ddl = db.query_row(
        "SELECT sql FROM main.sqlite_schema
         WHERE name = ?1 COLLATE NOCASE AND type IN ('table', 'view')",
        [table],
        |r| r.get(0),
    )?;
    let mut pk_cols: Vec<(i64, String)> = Vec::new();
    let mut columns = collect(
        db,
        r#"SELECT name, type, pk, "notnull", dflt_value FROM pragma_table_xinfo(?1,'main') WHERE hidden != 1 ORDER BY cid"#,
        [table],
        |r| {
            let name: String = r.get(0)?;
            let pk_ord: i64 = r.get(2)?;
            if pk_ord > 0 {
                pk_cols.push((pk_ord, name.clone()));
            }
            Ok(ColumnDef {
                name,
                data_type: r.get(1)?,
                is_pk: pk_ord > 0,
                is_auto_increment: false,
                nullable: !r.get::<_, bool>(3)?,
                default_expr: r.get(4)?,
                fk_table: None,
                fk_column: None,
                comment: None,
                enum_values: vec![],
            })
        },
    )?;
    let mut constraints = Vec::new();
    pk_cols.sort_by_key(|(ord, _)| *ord);
    let primary: Vec<String> = pk_cols.into_iter().map(|(_, n)| n).collect();
    if !primary.is_empty() {
        if primary.len() == 1 {
            let pk_name = &primary[0];
            if let Some(col) = columns.iter_mut().find(|c| c.name == *pk_name) {
                if col.data_type.trim().eq_ignore_ascii_case("integer") {
                    col.is_auto_increment = true;
                }
            }
        }
        constraints.push(ConstraintDef {
            name: "PRIMARY KEY".into(),
            constraint_type: "PRIMARY KEY".into(),
            definition: primary.join(", "),
        });
    }
    let foreign_keys = collect(
        db,
        r#"SELECT f.id, f."from", f."table", coalesce(f."to", p.name)
           FROM pragma_foreign_key_list(?1, 'main') f
           LEFT JOIN pragma_table_xinfo(f."table", 'main') p ON p.pk = f.seq + 1
           ORDER BY f.id, f.seq"#,
        [table],
        |r| {
            Ok((
                r.get::<_, u32>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        },
    )?;
    for (id, from, target, to) in foreign_keys {
        constraints.push(ConstraintDef {
            name: format!("FK {id}"),
            constraint_type: "FOREIGN KEY".into(),
            definition: format!(
                "{} → {}.{}",
                from,
                target,
                to.as_deref().unwrap_or("PRIMARY KEY")
            ),
        });
        if let Some(c) = columns
            .iter_mut()
            .find(|c| c.name.eq_ignore_ascii_case(&from))
        {
            c.fk_table = Some(target);
            c.fk_column = to;
        }
    }
    let index_entries = collect(
        db,
        r#"SELECT i.name, i."unique", i.origin, k.seqno,
                  CASE WHEN k.seqno IS NULL THEN NULL ELSE coalesce(k.name, '(expression)') END
           FROM pragma_index_list(?1, 'main') i
           LEFT JOIN pragma_index_info(i.name, 'main') k ON 1
           ORDER BY i.name, k.seqno"#,
        [table],
        |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, bool>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(4)?,
            ))
        },
    )?;
    let mut indexes: Vec<IndexDef> = Vec::new();
    let mut origins: Vec<String> = Vec::new();
    for (name, is_unique, origin, col) in index_entries {
        if let Some(last) = indexes.last_mut().filter(|idx| idx.name == name) {
            if let Some(col_name) = col {
                if !last.columns.is_empty() {
                    last.columns.push_str(", ");
                }
                last.columns.push_str(&col_name);
            }
        } else {
            indexes.push(IndexDef {
                name,
                is_unique,
                columns: col.unwrap_or_default(),
                method: "B-tree".into(),
                scans: "-".into(),
                size: "-".into(),
            });
            origins.push(origin);
        }
    }
    for (index, origin) in indexes.iter().zip(origins.iter()) {
        if origin == "u" {
            constraints.push(ConstraintDef {
                name: index.name.clone(),
                constraint_type: "UNIQUE".into(),
                definition: index.columns.clone(),
            });
        }
    }
    Ok(TableStructure {
        schema: "main".into(),
        table: table.into(),
        ddl,
        indexes,
        columns: columns.into(),
        constraints,
    })
}

fn read_rows(stmt: &mut Statement<'_>) -> rusqlite::Result<RowStore> {
    let count = stmt.column_count();
    let mut store = RowStore::new();
    let mut raw = stmt.query([])?;
    while let Some(row) = raw.next()? {
        let mut rb = store.begin_row();
        for i in 0..count {
            match row.get_ref(i)? {
                ValueRef::Null => rb.push_null(),
                ValueRef::Integer(x) => rb.push_display(x),
                ValueRef::Real(x) => rb.push_display(x),
                ValueRef::Text(x) => match std::str::from_utf8(x) {
                    Ok(s) => rb.push_str(s),
                    Err(_) => rb.push_str(&String::from_utf8_lossy(x)),
                },
                ValueRef::Blob(x) => {
                    let s = format!("0x{}", hex::encode(x));
                    rb.push_str(&s);
                }
            }
        }
        rb.finish();
    }
    Ok(store)
}

#[async_trait]
impl DatabaseAdapter for SqliteAdapter {
    fn driver(&self) -> DbDriver {
        DbDriver::Sqlite
    }
    fn config(&self) -> &ConnectionConfig {
        &self.config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        let start = Instant::now();
        self.run(false, move |db| {
            // Touch the catalog as well as the library to catch invalid database files.
            db.query_row("SELECT count(*) FROM main.sqlite_schema", [], |_| Ok(()))?;
            Ok(ConnectionTestInfo {
                server_version: format!("SQLite {}", rusqlite::version()),
                rtt_ms: start.elapsed().as_millis() as u64,
            })
        })
        .await
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        self.list_schemas().await
    }
    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        self.run(false, |db| {
            Ok(collect(
                db,
                "SELECT name FROM pragma_database_list WHERE name='main'",
                [],
                |r| r.get(0),
            )?)
        })
        .await
    }
    async fn list_schema_objects(&self, schema: &str) -> AdapterResult<SchemaObjects> {
        main_schema(schema)?;
        self.run(false, |db| {
            let objects = collect(
                db,
                "SELECT name, type FROM pragma_table_list
                 WHERE schema = 'main' AND type IN ('table', 'virtual', 'view')
                   AND name NOT GLOB 'sqlite_*' ORDER BY name",
                [],
                |r| {
                    let kind: String = r.get(1)?;
                    Ok(SchemaObject {
                        object_type: if kind == "view" {
                            SchemaObjectType::View
                        } else {
                            SchemaObjectType::Table
                        },
                        schema: "main".into(),
                        name: r.get(0)?,
                        meta: kind,
                    })
                },
            )?;
            let mut groups: BTreeMap<String, Vec<SchemaObject>> = BTreeMap::new();
            for obj in objects {
                let label = if obj.object_type == SchemaObjectType::View {
                    "视图"
                } else {
                    "数据表"
                };
                groups.entry(label.into()).or_default().push(obj);
            }
            Ok(SchemaObjects {
                schemas: vec!["main".into()],
                groups,
            })
        })
        .await
    }
    async fn get_table_structure(
        &self,
        schema: &str,
        table: &str,
    ) -> AdapterResult<TableStructure> {
        main_schema(schema)?;
        let table = table.to_owned();
        self.run(false, move |db| structure(db, &table)).await
    }

    async fn query_table_page(
        &self,
        query: &TableDataQuery,
        columns: &[ColumnDef],
    ) -> AdapterResult<TablePage> {
        main_schema(&query.schema)?;
        let fields = if columns.is_empty() {
            "*".into()
        } else {
            columns
                .iter()
                .map(|c| quote_ident(&c.name))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let q = query.clone();
        let cols_owned = columns.to_vec();
        self.run(false, move |db| {
            let start = Instant::now();
            let fq = format!("main.{}", quote_ident(&q.table));
            let mut sql = format!("SELECT {fields} FROM {fq}");
            if let Some(filter) = q.where_clause.as_deref().filter(|s| !s.trim().is_empty()) {
                sql.push_str(&format!(" WHERE ({filter})"));
            }
            let pk_strictly_unique = cols_owned.iter().any(|c| c.is_pk)
                && cols_owned
                    .iter()
                    .filter(|c| c.is_pk)
                    .all(|c| !c.nullable || c.data_type.trim().eq_ignore_ascii_case("integer"));
            let has_explicit_rowid = cols_owned
                .iter()
                .any(|c| c.name.eq_ignore_ascii_case("_rowid_"));
            let fallback_keys = if !pk_strictly_unique && !has_explicit_rowid {
                let probe = format!("SELECT _rowid_ FROM {fq} LIMIT 0");
                if db.prepare(&probe).is_ok() {
                    vec!["_rowid_".to_string()]
                } else {
                    Vec::new()
                }
            } else {
                Vec::new()
            };
            let order_terms = build_stable_order_terms(
                DbDriver::Sqlite,
                q.sort_col.as_deref(),
                q.sort_asc,
                &cols_owned,
                &fallback_keys,
            );
            if !order_terms.is_empty() {
                sql.push_str(&format!(" ORDER BY {}", order_terms.join(", ")));
            }
            sql.push_str(&format!(
                " LIMIT {} OFFSET {}",
                q.limit.saturating_add(1),
                q.offset
            ));
            let mut rows = read_rows(&mut db.prepare(&sql)?)?;
            let has_more = rows.len() > q.limit;
            rows.truncate(q.limit);
            let total_estimate = if !has_more {
                (q.offset + rows.len()) as i64
            } else if q.where_clause.as_deref().unwrap_or("").trim().is_empty() {
                db.query_row(&format!("SELECT count(*) FROM {fq}"), [], |r| r.get(0))?
            } else {
                0
            };
            Ok(TablePage {
                rows,
                has_more,
                total_estimate,
                elapsed_ms: start.elapsed().as_secs_f64() * 1000.0,
            })
        })
        .await
    }
    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        let sql = sql.to_owned();
        let read_only = self.config.read_only || read_only_override;
        self.run(read_only_override, move |db| {
            let started = Instant::now();
            let before = db.total_changes();
            let mut batch = Batch::new(db, &sql);
            let mut output = None;
            while let Some(mut stmt) = batch.next()? {
                if read_only && !stmt.readonly() {
                    return Err(AdapterError::ReadOnlyViolation);
                }
                let columns: Vec<_> = stmt.column_names().into_iter().map(str::to_owned).collect();
                let column_types = stmt
                    .columns()
                    .map(|c| c.decl_type().unwrap_or("").to_owned())
                    .collect();
                let rows = read_rows(&mut stmt)?;
                output = Some((columns, column_types, rows));
            }
            let (columns, column_types, rows) = output.ok_or_else(|| {
                AdapterError::Query(tr("请输入 SQL", "Please enter a SQL statement").into())
            })?;
            let affected_rows = db.total_changes() - before;
            let elapsed_ms = started.elapsed().as_secs_f64() * 1000.0;
            let message = if columns.is_empty() {
                tf!(
                    "执行成功，影响 {affected_rows} 行",
                    "Executed, {affected_rows} rows affected"
                )
            } else {
                tf!("返回 {} 行", "Returned {} rows", rows.len())
            };
            Ok(QueryResult {
                columns,
                column_types,
                rows,
                affected_rows,
                elapsed_ms,
                message,
            })
        })
        .await
    }

    async fn explain_sql(&self, sql: &str) -> AdapterResult<ExplainPlan> {
        let inner = super::strip_explain_prefix(sql);
        let query = format!("EXPLAIN QUERY PLAN {inner}");
        self.run(false, move |db| {
            let rows = collect(db, &query, [], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(3)?,
                ))
            })?;
            let mut depths = BTreeMap::new();
            let mut nodes = Vec::new();
            for (id, parent, detail) in &rows {
                let depth = depths.get(parent).map_or(0, |v| v + 1);
                depths.insert(*id, depth);
                nodes.push(ExplainNode {
                    depth,
                    operation: detail.split_whitespace().next().unwrap_or("").into(),
                    detail: detail.clone(),
                    actual_rows: "-".into(),
                    time_pct: 0.0,
                    time_ms: "-".into(),
                    is_warn: detail.starts_with("SCAN "),
                });
            }
            Ok(ExplainPlan {
                warnings: nodes.iter().filter(|n| n.is_warn).count(),
                nodes,
                planning_time_ms: 0.0,
                total_time_ms: 0.0,
                shared_hit_blocks: 0,
                raw_json: serde_json::json!(rows).to_string(),
            })
        })
        .await
    }

    async fn commit_staged_changes(&self, changes: &[StagedChange]) -> AdapterResult<u64> {
        if self.config.read_only {
            return Err(AdapterError::ReadOnlyViolation);
        }
        let changes = changes.to_vec();
        self.run(false, move |db| {
            let tx = db.transaction()?;
            let mut affected = 0;
            for ch in &changes {
                main_schema(&ch.schema)?;
                if !matches!(ch.kind, StagedChangeKind::Insert { .. }) {
                    let mut stmt = tx.prepare(
                        "SELECT name FROM pragma_table_xinfo(?1, 'main') WHERE pk > 0 ORDER BY pk",
                    )?;
                    let pk_cols: Vec<String> = stmt
                        .query_map([&ch.table], |r| r.get(0))?
                        .collect::<Result<Vec<_>, _>>()?;
                    let provided = ch.pk_pairs();
                    let valid = !pk_cols.is_empty()
                        && pk_cols.len() == provided.len()
                        && pk_cols.iter().all(|expected| {
                            provided
                                .iter()
                                .any(|(col, val)| col == expected && val.is_some())
                        });
                    if !valid {
                        return Err(AdapterError::Query(
                            tr(
                                "编辑或删除行需要完整的主键列，且主键值不能为空",
                                "Editing or deleting rows requires complete, non-null primary key columns",
                            )
                            .into(),
                        ));
                    }
                }
                let count = tx.execute(&staged_statement(ch), [])?;
                if count != 1 {
                    return Err(AdapterError::Query(format!(
                        "Expected one changed row, found {count}"
                    )));
                }
                affected += count as u64;
            }
            tx.commit()?;
            Ok(affected)
        })
        .await
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        Err(AdapterError::Query(
            tr(
                "SQLite 文件连接没有服务器会话监控",
                "SQLite file connections do not have server session monitoring",
            )
            .into(),
        ))
    }
    async fn cancel_session(&self, _: i32, _: bool) -> AdapterResult<bool> {
        Err(AdapterError::Query(
            tr(
                "SQLite 文件连接没有服务器会话",
                "SQLite file connections do not have server sessions",
            )
            .into(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn catalog_paging_and_atomic_edits() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("示例 data.db");
        Connection::open(&path)?;
        let url = url::Url::from_file_path(&path)
            .unwrap()
            .to_string()
            .replacen("file:", "sqlite:", 1);
        let config = ConnectionConfig::from_uri(&url)?;
        assert_eq!(config.file_path.as_deref(), path.to_str());
        let adapter = create_adapter(config)?;
        assert!(adapter
            .test_connection()
            .await?
            .server_version
            .starts_with("SQLite "));
        adapter.execute_sql(
            "CREATE TABLE parent(id INTEGER PRIMARY KEY);
             CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT UNIQUE, parent_id INTEGER REFERENCES parent, data BLOB);
             CREATE VIEW item_names AS SELECT name FROM items;
             INSERT INTO parent VALUES(7);
             INSERT INTO items VALUES(1,'first',7,X'00FF'), (2,NULL,NULL,NULL);", false).await?;
        let schema = adapter.list_schema_objects("main").await?;
        assert_eq!(schema.groups["数据表"].len(), 2);
        assert_eq!(schema.groups["视图"][0].name, "item_names");
        let table = adapter.get_table_structure("main", "items").await?;
        assert!(table.columns[0].is_pk);
        assert_eq!(table.columns[2].fk_column.as_deref(), Some("id"));
        assert!(table
            .indexes
            .iter()
            .any(|i| i.is_unique && i.columns == "name"));
        assert!(table.ddl.contains("REFERENCES parent"));
        let mut q = TableDataQuery {
            schema: "main".into(),
            table: "items".into(),
            where_clause: Some("id > 0".into()),
            sort_col: Some("id".into()),
            sort_asc: false,
            limit: 1,
            offset: 0,
        };
        let page = adapter.query_table_page(&q, &table.columns).await?;
        assert!(page.has_more);
        assert_eq!(page.rows.get(0).unwrap(), [Some("2".into()), None, None, None]);
        q.offset = 1;
        let last = adapter.query_table_page(&q, &table.columns).await?;
        assert!(!last.has_more);
        assert_eq!(last.rows.cell(0, 3), Some("0x00ff"));
        assert!(adapter
            .explain_sql("SELECT * FROM items WHERE id=1")
            .await?
            .nodes[0]
            .detail
            .contains("SEARCH"));
        let change = StagedChange {
            tab_id: String::new(),
            schema: "main".into(),
            table: "items".into(),
            row_idx: 0,
            pk_col: "id".into(),
            pk_val: Some("1".into()),
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Update {
                col: "name".into(),
                old_val: Some("first".into()),
                new_val: Some("O'Brien".into()),
            },
        };
        let mut bad = change.clone();
        bad.pk_val = Some("99".into());
        assert!(adapter
            .commit_staged_changes(&[change.clone(), bad])
            .await
            .is_err());
        assert_eq!(
            adapter
                .execute_sql("SELECT name FROM items WHERE id=1", false)
                .await?
                .rows
                .cell(0, 0),
            Some("first")
        );
        assert_eq!(adapter.commit_staged_changes(&[change]).await?, 1);
        assert_eq!(
            adapter
                .execute_sql("SELECT name FROM items WHERE id=1", false)
                .await?
                .rows
                .cell(0, 0),
            Some("O'Brien")
        );
        Ok(())
    }

    #[tokio::test]
    async fn read_only_files_and_missing_paths() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("original.db");
        let uri = format!("sqlite://{}", path.display());
        let cfg = ConnectionConfig::from_uri(&uri)?;
        let adapter = create_adapter(cfg)?;
        assert!(adapter.test_connection().await.is_err());
        assert!(!path.exists());
        Connection::open(&path)?.execute("CREATE TABLE t(id INTEGER PRIMARY KEY)", [])?;
        let locked = create_adapter(ConnectionConfig::from_uri(&format!("{uri}?mode=ro"))?)?;
        for (adapter, read_override) in [(&locked, false), (&adapter, true)] {
            assert!(adapter
                .execute_sql("SELECT count(*) FROM t", read_override)
                .await
                .is_ok());
            assert!(adapter
                .execute_sql(
                    "WITH v AS (SELECT 1) INSERT INTO t SELECT * FROM v",
                    read_override
                )
                .await
                .is_err());
            assert!(adapter
                .execute_sql("SELECT 1; DELETE FROM t", read_override)
                .await
                .is_err());
            assert!(adapter
                .execute_sql("PRAGMA user_version = 2", read_override)
                .await
                .is_err());
        }
        assert!(locked.get_table_structure("main", "t").await?.columns[0].is_pk);
        let other = dir.path().join("other.db");
        assert!(locked
            .execute_sql(&format!("ATTACH '{}' AS other", other.display()), false)
            .await
            .is_err());
        assert!(!other.exists());
        assert!(ConnectionConfig::from_uri("sqlite://remote/path.db").is_err());
        assert!(ConnectionConfig::from_uri("sqlite:relative.db").is_err());
        Ok(())
    }

    #[tokio::test]
    async fn concurrent_operations_share_only_the_workspace_handle() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("concurrent.db");
        Connection::open(&path)?;
        let cfg = ConnectionConfig::from_uri(&format!("sqlite://{}", path.display()))?;
        let adapter = SqliteAdapter::new(cfg)?;
        adapter
            .execute_sql("CREATE TEMP TABLE counter(value INT)", false)
            .await?;
        adapter.execute_sql("BEGIN", false).await?;

        futures_util::future::try_join_all((1..=16).map(|value| {
            let adapter = &adapter;
            async move {
                adapter
                    .execute_sql(&format!("INSERT INTO temp.counter VALUES ({value})"), false)
                    .await
            }
        }))
        .await?;
        assert_eq!(
            adapter
                .execute_sql("SELECT sum(value) FROM temp.counter", false)
                .await?
                .rows
                .cell(0, 0),
            Some("136"),
        );
        assert!(adapter
            .execute_sql("SELECT * FROM temp.counter", true)
            .await
            .is_err());
        adapter.execute_sql("ROLLBACK", false).await?;
        assert_eq!(
            adapter
                .execute_sql("SELECT count(*) FROM temp.counter", false)
                .await?
                .rows
                .cell(0, 0),
            Some("0"),
        );
        Ok(())
    }

    #[tokio::test]
    async fn pagination_three_pages_without_duplicates_for_pk_keyless_and_views() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("paging.db");
        Connection::open(&path)?;
        let url = url::Url::from_file_path(&path)
            .unwrap()
            .to_string()
            .replacen("file:", "sqlite:", 1);
        let adapter = create_adapter(ConnectionConfig::from_uri(&url)?)?;

        adapter
            .execute_sql(
                "CREATE TABLE orders(id INTEGER PRIMARY KEY, status TEXT, amount INT);
                 CREATE TABLE events(kind TEXT, seq INT);
                 CREATE VIEW v_events AS SELECT kind, seq FROM events;",
                false,
            )
            .await?;
        for i in 1..=9 {
            adapter
                .execute_sql(
                    &format!("INSERT INTO orders VALUES({i}, 'open', {});", i * 10),
                    false,
                )
                .await?;
            adapter
                .execute_sql(&format!("INSERT INTO events VALUES('click', {i});"), false)
                .await?;
        }

        // 1. Primary-key table: 3 pages with no sort_col and with tied sort_col.
        let orders_cols = adapter.get_table_structure("main", "orders").await?.columns;
        for sort_col in [None, Some("status".to_string())] {
            let mut seen_pks = Vec::new();
            for page_idx in 0..3 {
                let page = adapter
                    .query_table_page(
                        &TableDataQuery {
                            schema: "main".into(),
                            table: "orders".into(),
                            where_clause: None,
                            sort_col: sort_col.clone(),
                            sort_asc: true,
                            limit: 3,
                            offset: page_idx * 3,
                        },
                        &orders_cols,
                    )
                    .await?;
                assert_eq!(page.rows.len(), 3);
                assert_eq!(page.has_more, page_idx < 2);
                for row in page.rows.iter() {
                    seen_pks.push(row.cell(0).unwrap().to_owned());
                }
            }
            assert_eq!(seen_pks, ["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
        }

        // 2. Keyless table (no PK) falls back to _rowid_ across 3 pages.
        let events_cols = adapter.get_table_structure("main", "events").await?.columns;
        assert!(events_cols.iter().all(|c| !c.is_pk));
        let mut seen_seqs = Vec::new();
        for page_idx in 0..3 {
            let page = adapter
                .query_table_page(
                    &TableDataQuery {
                        schema: "main".into(),
                        table: "events".into(),
                        where_clause: None,
                        sort_col: Some("kind".into()),
                        sort_asc: true,
                        limit: 3,
                        offset: page_idx * 3,
                    },
                    &events_cols,
                )
                .await?;
            assert_eq!(page.rows.len(), 3);
            for row in page.rows.iter() {
                seen_seqs.push(row.cell(1).unwrap().to_owned());
            }
        }
        assert_eq!(seen_seqs, ["1", "2", "3", "4", "5", "6", "7", "8", "9"]);

        // 3. View (no PK, no _rowid_) falls back to all columns cleanly.
        let view_cols = adapter.get_table_structure("main", "v_events").await?.columns;
        let mut seen_view_seqs = Vec::new();
        for page_idx in 0..3 {
            let page = adapter
                .query_table_page(
                    &TableDataQuery {
                        schema: "main".into(),
                        table: "v_events".into(),
                        where_clause: None,
                        sort_col: None,
                        sort_asc: true,
                        limit: 3,
                        offset: page_idx * 3,
                    },
                    &view_cols,
                )
                .await?;
            assert_eq!(page.rows.len(), 3);
            for row in page.rows.iter() {
                seen_view_seqs.push(row.cell(1).unwrap().to_owned());
            }
        }
        assert_eq!(seen_view_seqs, ["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
        Ok(())
    }
}
