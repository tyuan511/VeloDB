use crate::adapter::ColumnDef;
use super::*;

#[test]
fn formats_dump_ddl_and_batched_inserts() {
    let ddl = format_dump_ddl(
        DbDriver::Postgres,
        "public",
        "users",
        "CREATE TABLE public.users (id int)",
        true,
    );
    assert!(ddl.contains("DROP TABLE IF EXISTS \"public\".\"users\";"));
    assert!(ddl.contains("CREATE TABLE public.users (id int);"));

    let col = |name: &str, data_type: &str| ColumnDef {
        name: name.into(),
        data_type: data_type.into(),
        is_pk: name == "id",
        is_auto_increment: false,
        fk_table: None,
        fk_column: None,
        nullable: true,
        default_expr: None,
        comment: None,
        enum_values: Vec::new(),
    };
    let cols = vec![col("id", "bigint"), col("name", "varchar(64)")];
    let rows = crate::adapter::RowStore::from_vecs(vec![
        vec![Some("1".to_string()), Some("Alice".to_string())],
        vec![Some("2".to_string()), None],
    ]);
    let sql = format_dump_inserts(DbDriver::Mysql, "shop", "users", &cols, &rows);
    assert!(sql.contains("INSERT INTO `shop`.`users` (`id`, `name`) VALUES"));
    assert!(sql.contains("(1, 'Alice')"));
    assert!(sql.contains("(2, NULL)"));
}

#[tokio::test]
async fn sqlite_dump_export_and_script_reimport_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let src_db = dir.path().join("source.sqlite");
    let dst_db = dir.path().join("target.sqlite");
    let dump_file = dir.path().join("backup.sql");
    rusqlite::Connection::open(&src_db).unwrap();
    rusqlite::Connection::open(&dst_db).unwrap();

    let src_cfg = crate::adapter::ConnectionConfig::from_uri(&format!(
        "sqlite://{}",
        src_db.display()
    ))
    .unwrap();
    let src_adapter = crate::adapter::create_adapter(src_cfg).unwrap();
    src_adapter
        .execute_sql(
            "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, score REAL)",
            false,
        )
        .await
        .unwrap();
    src_adapter
        .execute_sql(
            "INSERT INTO users (id, name, score) VALUES (1, 'O''Brien', 98.5), (2, NULL, 75.0)",
            false,
        )
        .await
        .unwrap();

    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    run_dump_export_task(
        src_adapter,
        DbDriver::Sqlite,
        "main",
        vec![("main".into(), "users".into())],
        true,
        true,
        true,
        false,
        dump_file.clone(),
        Arc::new(AtomicBool::new(false)),
        tx,
    )
    .await
    .unwrap();

    let dump_text = std::fs::read_to_string(&dump_file).unwrap();
    let stmts = split_sql_statements_with_escapes(
        dump_text.trim_start_matches('\u{feff}'),
        false,
    );
    assert!(stmts.len() >= 3);

    let dst_cfg = crate::adapter::ConnectionConfig::from_uri(&format!(
        "sqlite://{}",
        dst_db.display()
    ))
    .unwrap();
    let dst_adapter = crate::adapter::create_adapter(dst_cfg).unwrap();
    for s in stmts {
        dst_adapter.execute_sql(&s.sql, false).await.unwrap();
    }
    let res = dst_adapter
        .execute_sql("SELECT id, name, score FROM users ORDER BY id", true)
        .await
        .unwrap();
    assert_eq!(res.rows.len(), 2);
    assert_eq!(res.rows.cell(0, 1), Some("O'Brien"));
    assert_eq!(res.rows.cell(1, 1), None);
}
