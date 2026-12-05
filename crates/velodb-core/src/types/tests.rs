use super::*;
use crate::sql_dialect::build_stable_order_terms;

#[test]
fn connection_to_dsn_roundtrips_credentials_and_options() {
    let mut pg = ConnectionConfig::from_uri(
        "postgresql://admin:p%40ss%3Aword@db.example.com:5433/app_db?sslmode=require",
    )
    .unwrap();
    let dsn = pg.to_dsn();
    assert_eq!(
        dsn,
        "postgresql://admin:p%40ss%3Aword@db.example.com:5433/app_db?sslmode=require"
    );
    let reparsed = ConnectionConfig::from_uri(&dsn).unwrap();
    assert_eq!(reparsed.username, "admin");
    assert_eq!(reparsed.password, "p@ss:word");
    assert_eq!(reparsed.host, "db.example.com");
    assert_eq!(reparsed.port, 5433);
    assert_eq!(reparsed.database, "app_db");
    assert_eq!(reparsed.ssl_mode, SslMode::Require);

    pg.ssl_mode = SslMode::Prefer;
    assert_eq!(
        pg.to_dsn(),
        "postgresql://admin:p%40ss%3Aword@db.example.com:5433/app_db"
    );

    let sqlite = ConnectionConfig::from_uri("sqlite:///tmp/my%20data.db?mode=ro").unwrap();
    assert_eq!(sqlite.to_dsn(), "sqlite:///tmp/my%20data.db?mode=ro");

    let mongo = ConnectionConfig::from_uri(
        "mongodb+srv://u:p@cluster0.example.net/shop?retryWrites=true",
    )
    .unwrap();
    assert_eq!(
        mongo.to_dsn(),
        "mongodb+srv://u:p@cluster0.example.net/shop?retryWrites=true"
    );
}

#[test]
fn staged_change_extract_row_pks_isolates_edits_across_tabs() {
    let cols = vec![
        ColumnDef {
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
        },
        ColumnDef {
            name: "name".into(),
            data_type: "text".into(),
            is_pk: false,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: true,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        },
    ];
    let staged = vec![StagedChange {
        tab_id: "tab-a".into(),
        schema: "public".into(),
        table: "users".into(),
        row_idx: 0,
        pk_col: "id".into(),
        pk_val: Some("10".into()),
        extra_pk: Vec::new(),
        kind: StagedChangeKind::Update {
            col: "id".into(),
            old_val: Some("10".into()),
            new_val: Some("11".into()),
        },
    }];

    let tab_a_row = vec![Some("11".into()), Some("Alice".into())];
    let tab_b_row = vec![Some("99".into()), Some("Bob".into())];

    let pk_a = StagedChange::extract_row_pks(
        &cols, &tab_a_row, "tab-a", "public", "users", 0, &staged,
    )
    .unwrap();
    assert_eq!(pk_a.1, Some("10".into()));

    let pk_b = StagedChange::extract_row_pks(
        &cols, &tab_b_row, "tab-b", "public", "users", 0, &staged,
    )
    .unwrap();
    assert_eq!(pk_b.1, Some("99".into()));
}

fn test_col(name: &str, data_type: &str, is_pk: bool) -> ColumnDef {
    ColumnDef {
        name: name.into(),
        data_type: data_type.into(),
        is_pk,
        is_auto_increment: false,
        fk_table: None,
        fk_column: None,
        nullable: !is_pk,
        default_expr: None,
        comment: None,
        enum_values: Vec::new(),
    }
}

#[test]
fn stable_order_terms_cover_pk_tiebreakers_fallbacks_and_unsortable_types() {
    let pk_cols = vec![
        test_col("order_id", "int4", true),
        test_col("item_id", "int4", true),
        test_col("status", "text", false),
    ];
    assert_eq!(
        build_stable_order_terms(DbDriver::Postgres, None, true, &pk_cols, &[]),
        vec!["\"order_id\" ASC", "\"item_id\" ASC"]
    );
    assert_eq!(
        build_stable_order_terms(DbDriver::Postgres, Some("status"), false, &pk_cols, &[]),
        vec!["\"status\" DESC", "\"order_id\" ASC", "\"item_id\" ASC"]
    );
    assert_eq!(
        build_stable_order_terms(DbDriver::Sqlserver, Some("ORDER_ID"), false, &pk_cols, &[]),
        vec!["[ORDER_ID] DESC", "[item_id] ASC"]
    );

    let view_cols = vec![
        test_col("status", "text", false),
        test_col("raw_json", "json", false),
        test_col("doc_jsonb", "jsonb", false),
        test_col("loc", "point", false),
    ];
    let ctid = vec!["ctid".to_string()];
    assert_eq!(
        build_stable_order_terms(DbDriver::Postgres, Some("status"), true, &view_cols, &ctid),
        vec!["\"status\" ASC", "\"ctid\" ASC"]
    );
    assert_eq!(
        build_stable_order_terms(DbDriver::Postgres, None, true, &view_cols, &[]),
        vec!["\"status\" ASC", "\"doc_jsonb\" ASC"]
    );

    let ch_cols = vec![
        test_col("tenant", "String", true),
        test_col("created_at", "Nullable(DateTime)", false),
        test_col("tags", "Array(String)", false),
    ];
    assert_eq!(
        build_stable_order_terms(DbDriver::Clickhouse, None, true, &ch_cols, &[]),
        vec!["`tenant` ASC", "`created_at` ASC"]
    );
}
