use super::*;
use velodeck_core::ConnectionConfig;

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

    let dev = velodeck_drivers::create_adapter(
        ConnectionConfig::from_uri(&format!("sqlite://{}", dev_path.display())).unwrap(),
    )
    .unwrap();
    let prod = velodeck_drivers::create_adapter(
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
    let base_col = velodeck_core::ColumnDef {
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
        indexes: vec![velodeck_core::IndexDef {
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
    pg_src_changed.indexes = vec![velodeck_core::IndexDef {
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

#[test]
fn filter_tables_ranks_exact_matches_first() {
    let tables = vec![
        ("public".into(), "admin_users".into()),
        ("public".into(), "user_roles".into()),
        ("public".into(), "user".into()),
    ];
    assert_eq!(
        filter_tables(&tables, "user"),
        vec![
            ("public".to_string(), "user".to_string()),
            ("public".to_string(), "user_roles".to_string()),
            ("public".to_string(), "admin_users".to_string()),
        ]
    );
}
