use super::*;

#[test]
fn builds_cross_table_search_sql_per_driver() {
    let cols = vec![ColumnDef {
        name: "order_no".into(),
        data_type: "varchar".into(),
        is_pk: false,
        is_auto_increment: false,
        fk_table: None,
        fk_column: None,
        nullable: false,
        default_expr: None,
        comment: None,
        enum_values: Vec::new(),
    }];
    let pg = build_table_search_sql(
        DbDriver::Postgres,
        "public",
        "orders",
        &cols,
        "ORD-1",
        5,
        false,
    )
    .unwrap();
    assert!(pg.contains("CAST(\"order_no\" AS TEXT) ILIKE '%ORD-1%'"));
    let my = build_table_search_sql(
        DbDriver::Mysql,
        "shop",
        "orders",
        &cols,
        "ORD-1",
        5,
        false,
    )
    .unwrap();
    assert!(my.contains("CAST(`order_no` AS CHAR) LIKE '%ORD-1%'"));

    // Exact match mode
    let pg_exact = build_table_search_sql(
        DbDriver::Postgres,
        "public",
        "orders",
        &cols,
        "ORD-1",
        5,
        true,
    )
    .unwrap();
    assert!(pg_exact.contains("CAST(\"order_no\" AS TEXT) = 'ORD-1'"));
    let mssql = build_table_search_sql(
        DbDriver::Sqlserver,
        "dbo",
        "orders",
        &cols,
        "ORD-1",
        5,
        false,
    )
    .unwrap();
    assert!(mssql.starts_with("SELECT TOP (5) * FROM [dbo].[orders] WHERE "));
    assert!(mssql.contains("CAST([order_no] AS NVARCHAR(MAX)) LIKE N'%ORD-1%'"));
    assert!(!mssql.contains("LIMIT"));
    assert!(cell_matches_keyword("ORD-1", "ORD-1", "ord-1", true));
    assert!(cell_matches_keyword("ord-1", "ORD-1", "ord-1", true));
    assert!(!cell_matches_keyword("ORD-10", "ORD-1", "ord-1", true));
    assert!(cell_matches_keyword("ORD-10", "ORD-1", "ord-1", false));

    // MSSQL escapes `[` wildcard in LIKE and skips non-NVARCHAR-castable column types
    let mssql_cols = vec![
        ColumnDef {
            name: "payload".into(),
            data_type: "image".into(),
            is_pk: false,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: true,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        },
        ColumnDef {
            name: "rv".into(),
            data_type: "rowversion".into(),
            is_pk: false,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: false,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        },
        ColumnDef {
            name: "msg".into(),
            data_type: "nvarchar(200)".into(),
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
    let mssql_bracket = build_table_search_sql(
        DbDriver::Sqlserver,
        "dbo",
        "logs",
        &mssql_cols,
        "[ERROR]",
        5,
        false,
    )
    .unwrap();
    assert!(!mssql_bracket.contains("[payload]"));
    assert!(!mssql_bracket.contains("[rv]"));
    assert!(mssql_bracket.contains(r"LIKE N'%\[ERROR]%' ESCAPE '\'"));
}
