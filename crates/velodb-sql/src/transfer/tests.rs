use super::*;


fn sample_cols() -> Vec<ColumnDef> {
    vec![
        ColumnDef {
            name: "id".into(),
            data_type: "int4".into(),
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
            name: "email".into(),
            data_type: "text".into(),
            is_pk: false,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: false,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        },
    ]
}

#[test]
fn parses_csv_and_maps_columns_case_insensitively() {
    let csv = "\u{feff}ID,Email,extra\n1,a@b.com,ignore\n2,\"\",skip\n";
    let parsed = parse_import_text("users.csv", csv).unwrap();
    assert_eq!(parsed.format, ImportDataFormat::Csv);
    assert_eq!(parsed.headers, vec!["ID", "Email", "extra"]);
    assert_eq!(parsed.rows.len(), 2);

    let mappings = auto_map_columns(&parsed.headers, &sample_cols());
    assert_eq!(mappings[0].target_col.as_deref(), Some("id"));
    assert_eq!(mappings[1].target_col.as_deref(), Some("email"));
    assert_eq!(mappings[2].target_col, None);

    let batches = build_import_insert_batches(
        DbDriver::Postgres,
        "public",
        "users",
        parsed.format,
        &parsed.rows,
        &mappings,
        true,
        true,
        10,
    )
    .unwrap();
    assert_eq!(batches.len(), 1);
    assert_eq!(
        batches[0],
        "INSERT INTO \"public\".\"users\" (\"id\", \"email\") VALUES ('1', 'a@b.com'), ('2', NULL) ON CONFLICT DO NOTHING;"
    );
}

#[test]
fn parses_json_array_and_ndjson_and_builds_mysql_batches() {
    let json = r#"[{"id": 1, "email": "x@y.com"}, {"id": 2, "email": null}]"#;
    let parsed = parse_import_text("data.json", json).unwrap();
    assert_eq!(parsed.format, ImportDataFormat::Json);
    assert_eq!(parsed.rows.len(), 2);

    let ndjson = "{\"id\":10,\"email\":\"a\"}\n{\"id\":11,\"email\":\"b\"}\n";
    let nd_parsed = parse_import_text("rows.ndjson", ndjson).unwrap();
    assert_eq!(nd_parsed.rows.len(), 2);

    let mappings = auto_map_columns(&parsed.headers, &sample_cols());
    let batches = build_import_insert_batches(
        DbDriver::Mysql,
        "shop",
        "users",
        parsed.format,
        &parsed.rows,
        &mappings,
        false,
        true,
        1,
    )
    .unwrap();
    assert_eq!(batches.len(), 2);
    assert!(batches[0].contains("INSERT IGNORE INTO `shop`.`users`"));
}

#[test]
fn xlsx_roundtrip_and_auto_type_inference_for_new_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sales_2026.xlsx");
    let cols = vec![
        "id".to_string(),
        "amount".to_string(),
        "active".to_string(),
        "created_at".to_string(),
        "phone".to_string(),
        "zip_code".to_string(),
        "meta".to_string(),
    ];
    let rows = vec![
        vec![
            Some("1".into()),
            Some("99.5".into()),
            Some("true".into()),
            Some("2026-12-04T10:00:00Z".into()),
            Some("13812345678".into()),
            Some("01001".into()),
            Some(r#"{"vip":true}"#.into()),
        ],
        vec![
            Some("2".into()),
            Some("120.0".into()),
            Some("false".into()),
            Some("2026-12-04T11:30:00Z".into()),
            None,
            Some("00700".into()),
            Some(r#"{"vip":false}"#.into()),
        ],
    ];
    let written = write_xlsx_file(&path, "Sales", &cols, &rows).unwrap();
    assert_eq!(written, 2);

    let (parsed, sheets) = parse_xlsx_file(&path, 0).unwrap();
    assert_eq!(sheets, vec!["Sales"]);
    assert_eq!(parsed.format, ImportDataFormat::Xlsx);
    assert_eq!(parsed.headers, cols);
    assert_eq!(parsed.rows.len(), 2);
    // 11-digit mobile and leading-zero zip must roundtrip verbatim as text
    assert_eq!(parsed.rows[0][4].as_deref(), Some("13812345678"));
    assert_eq!(parsed.rows[0][5].as_deref(), Some("01001"));

    let inferred = infer_columns_from_rows(DbDriver::Postgres, &parsed.headers, &parsed.rows);
    assert_eq!(inferred[0].data_type, "BIGINT");
    assert!(inferred[0].is_pk);
    assert_eq!(inferred[1].data_type, "DOUBLE PRECISION");
    assert_eq!(inferred[2].data_type, "BOOLEAN");
    assert_eq!(inferred[3].data_type, "TIMESTAMPTZ");
    assert!(inferred[4].nullable);
    assert_eq!(inferred[5].data_type, "TEXT");
    assert_eq!(inferred[6].data_type, "JSONB");

    let tbl_name = derive_table_name_from_source("Sales 2026.xlsx");
    assert_eq!(tbl_name, "sales_2026");
    let ddl =
        build_create_table_sql_for_import(DbDriver::Postgres, "public", &tbl_name, &inferred)
            .unwrap();
    assert!(ddl.contains("CREATE TABLE \"public\".\"sales_2026\""));
    assert!(ddl.contains("PRIMARY KEY (\"id\")"));
}

#[test]
fn decodes_gb18030_csv_and_skips_leading_title_rows() {
    let utf8_csv = "月度销售报表\n姓名,城市,金额\n张三,北京,128.5\n李四,上海,256\n";
    let (gb_bytes, _, _) = encoding_rs::GB18030.encode(utf8_csv);
    let (decoded, enc) = decode_import_text_bytes(&gb_bytes);
    assert_eq!(enc, "GB18030");
    let parsed = parse_import_text_with_skip("report.csv", &decoded, 1).unwrap();
    assert_eq!(parsed.headers, vec!["姓名", "城市", "金额"]);
    assert_eq!(parsed.rows.len(), 2);
    assert_eq!(parsed.rows[0][0].as_deref(), Some("张三"));
    assert_eq!(parsed.rows[1][1].as_deref(), Some("上海"));

    let (utf8_out, enc2) = decode_import_text_bytes(b"id,name\n1,alice\n");
    assert_eq!(enc2, "UTF-8");
    assert!(utf8_out.contains("alice"));
}
