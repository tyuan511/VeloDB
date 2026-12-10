use super::*;

fn col(name: &str, data_type: &str) -> ColumnDef {
    ColumnDef {
        name: name.to_string(),
        data_type: data_type.to_string(),
        is_pk: name == "id",
        is_auto_increment: name == "id",
        fk_table: None,
        fk_column: None,
        nullable: name != "id",
        default_expr: None,
        comment: None,
        enum_values: Vec::new(),
    }
}

#[test]
fn ranks_exact_prefix_segment_and_substring_matches() {
    let cols = vec![
        col("memo", "text"),
        col("user_mobile", "varchar(32)"),
        col("mobile", "varchar(128)"),
        col("email", "varchar(128)"),
        col("modified_at", "datetime"),
    ];

    let (ctx, items) = build_where_completions("mo", 2, &cols, DbDriver::Mysql, false).unwrap();
    assert_eq!(ctx.replace_range, 0..2);
    let names: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(names, vec!["mobile", "modified_at", "user_mobile", "memo"]);
    assert_eq!(items[0].match_range, Some(0..2));
    assert_eq!(items[2].match_range, Some(5..7));
    assert_eq!(items[3].match_range, Some(2..4));
}

#[test]
fn completes_token_inside_multi_condition_where_and_middle_cursor() {
    let cols = vec![
        col("id", "bigint(20)"),
        col("mobile", "varchar(128)"),
        col("email", "varchar(128)"),
    ];

    let sql = "id = 79311 AND mo";
    let (ctx, items) =
        build_where_completions(sql, sql.len(), &cols, DbDriver::Mysql, false).unwrap();
    assert_eq!(ctx.replace_range, 15..17);
    assert_eq!(items[0].label, "mobile");

    let mid = "em AND id = 1";
    let (ctx, items) = build_where_completions(mid, 2, &cols, DbDriver::Mysql, false).unwrap();
    assert_eq!(ctx.replace_range, 0..2);
    assert_eq!(items[0].label, "email");
}

#[test]
fn suppresses_inside_strings_comments_numbers_and_null_literals() {
    let cols = vec![
        col("id", "bigint"),
        col("mobile", "varchar(128)"),
        col("nullable_at", "datetime"),
        col("col_1", "int"),
    ];

    assert!(build_where_completions("mobile = 'mo", 12, &cols, DbDriver::Mysql, false).is_none());
    assert!(
        build_where_completions("mobile = 'a''mo", 15, &cols, DbDriver::Mysql, false).is_none()
    );
    let after_str = "mobile = '173' AND mo";
    assert!(
        build_where_completions(after_str, after_str.len(), &cols, DbDriver::Mysql, false)
            .is_some()
    );
    assert!(build_where_completions("id = 1", 6, &cols, DbDriver::Mysql, false).is_none());
    let is_null = "nullable_at IS NULL";
    assert!(
        build_where_completions(is_null, is_null.len(), &cols, DbDriver::Mysql, false).is_none()
    );
    assert!(build_where_completions("-- mo", 5, &cols, DbDriver::Mysql, false).is_none());
    assert!(build_where_completions("/* mo", 5, &cols, DbDriver::Mysql, false).is_none());
}

#[test]
fn skips_auto_popup_when_sole_match_is_already_typed_verbatim() {
    let cols = vec![col("id", "bigint"), col("mobile", "varchar(128)")];
    assert!(build_where_completions("mobile", 6, &cols, DbDriver::Mysql, false).is_none());
    let (_, items) = build_where_completions("mobile", 6, &cols, DbDriver::Mysql, true).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].label, "mobile");
}

#[test]
fn supports_quoted_identifiers_and_driver_quoting_rules() {
    let cols = vec![
        col("mobile", "varchar(128)"),
        col("firstName", "varchar(64)"),
        col("order", "int"),
    ];

    let (ctx, items) = build_where_completions("`mo`", 3, &cols, DbDriver::Mysql, false).unwrap();
    assert_eq!(ctx.replace_range, 0..4);
    assert_eq!(ctx.leading_quote, Some('`'));
    assert_eq!(items[0].insert_text, "`mobile`");

    assert_eq!(
        format_where_completion("firstName", DbDriver::Postgres, None, false),
        "\"firstName\""
    );
    assert_eq!(
        format_where_completion("order", DbDriver::Mysql, None, false),
        "`order`"
    );
    assert_eq!(
        format_where_completion("mobile", DbDriver::Mysql, None, false),
        "mobile"
    );
}

#[test]
fn supports_mongodb_json_filter_keys_only() {
    let cols = vec![col("mobile", "string"), col("status", "int")];

    let json_key = r#"{"mo"#;
    let (ctx, items) =
        build_where_completions(json_key, json_key.len(), &cols, DbDriver::Mongodb, false)
            .unwrap();
    assert!(ctx.is_json_key);
    assert_eq!(ctx.replace_range, 1..4);
    assert_eq!(items[0].insert_text, "\"mobile\"");

    let json_val = r#"{"status": "mo"#;
    assert!(
        build_where_completions(json_val, json_val.len(), &cols, DbDriver::Mongodb, false)
            .is_none()
    );
}

#[test]
fn manual_trigger_lists_columns_first_followed_by_functions() {
    let cols = vec![col("id", "bigint"), col("mobile", "varchar(128)")];
    assert!(build_where_completions("", 0, &cols, DbDriver::Mysql, false).is_none());
    let (ctx, items) = build_where_completions("", 0, &cols, DbDriver::Mysql, true).unwrap();
    assert_eq!(ctx.replace_range, 0..0);
    assert_eq!(items[0].kind, WhereCompletionKind::Column);
    assert_eq!(items[0].label, "id");
    assert_eq!(items[1].kind, WhereCompletionKind::Column);
    assert_eq!(items[1].label, "mobile");
    assert!(items.iter().any(|i| i.kind == WhereCompletionKind::Function));
}

#[test]
fn suggests_driver_functions_with_smart_cursor_and_json_col_template() {
    let cols = vec![col("id", "bigint"), col("hardware", "json")];

    let (ctx, items) = build_where_completions("json_ex", 7, &cols, DbDriver::Mysql, false).unwrap();
    assert_eq!(ctx.replace_range, 0..7);
    assert_eq!(items[0].kind, WhereCompletionKind::Function);
    assert_eq!(items[0].label, "JSON_EXTRACT(col, '$.path')");
    // Sole JSON column `hardware` is prefilled and cursor lands right at `$.|`.
    assert_eq!(items[0].insert_text, "JSON_EXTRACT(hardware, '$.')");
    assert_eq!(items[0].cursor_offset, "JSON_EXTRACT(hardware, '$.".len());
    assert!(items[0].auto_retrigger);

    // ClickHouse suggests ClickHouse JSON functions rather than MySQL `JSON_EXTRACT`.
    let (_, ch_items) =
        build_where_completions("json", 4, &cols, DbDriver::Clickhouse, false).unwrap();
    assert!(ch_items.iter().any(|i| i.label.starts_with("JSONExtractString")));
    assert!(!ch_items.iter().any(|i| i.label.starts_with("JSON_EXTRACT(")));
}

#[test]
fn extracts_json_fields_and_completes_paths_in_functions_operators_and_dot_shorthand() {
    let cols = vec![
        col("id", "bigint"),
        col("hardware", "json"),
        col("mount_info", "text"),
    ];
    let json_fields = extract_json_fields_for_columns(&cols, 2, |ri, ci| match (ri, ci) {
        (0, 1) => Some(r#"{"IDs": [1], "gpu": "RTX 4090", "meta": {"owner": "alice"}}"#),
        (1, 1) => Some(r#"{"gpu_count": 2, "meta": {"region": "cn"}}"#),
        (0, 2) => Some(r#"{"Mounts": [{"key": "data", "size": 100}]}"#),
        _ => None,
    });

    // 1. Inside MySQL `JSON_EXTRACT(hardware, '$.|')`
    let sql = "JSON_EXTRACT(hardware, '$.')";
    let cursor = "JSON_EXTRACT(hardware, '$.".len();
    let (ctx, items) = build_where_completions_with_json(
        sql,
        cursor,
        &cols,
        &json_fields,
        DbDriver::Mysql,
        true,
    )
    .unwrap();
    assert_eq!(ctx.replace_range, 23..27);
    assert!(items.iter().any(|i| i.insert_text == "'$.gpu'" && i.detail == "string"));
    assert!(items
        .iter()
        .any(|i| i.insert_text == "'$.meta.owner'" && i.detail == "string"));

    // 2. Typing inside `JSON_UNQUOTE(JSON_EXTRACT(hardware, '$.ow'))`
    let nested_sql = "JSON_UNQUOTE(JSON_EXTRACT(hardware, '$.ow'))";
    let nested_cursor = "JSON_UNQUOTE(JSON_EXTRACT(hardware, '$.ow".len();
    let (ctx, items) = build_where_completions_with_json(
        nested_sql,
        nested_cursor,
        &cols,
        &json_fields,
        DbDriver::Mysql,
        false,
    )
    .unwrap();
    assert_eq!(ctx.replace_range, 36..42);
    assert_eq!(items[0].insert_text, "'$.meta.owner'");

    // 3. MySQL dot shorthand on text column containing JSON (`mount_info.key`)
    let dot_sql = "mount_info.key";
    let (ctx, items) = build_where_completions_with_json(
        dot_sql,
        dot_sql.len(),
        &cols,
        &json_fields,
        DbDriver::Mysql,
        false,
    )
    .unwrap();
    assert_eq!(ctx.replace_range, 0..dot_sql.len());
    assert_eq!(
        items[0].insert_text,
        "JSON_UNQUOTE(JSON_EXTRACT(mount_info, '$.Mounts[0].key'))"
    );

    // 4. Postgres `->>` chain & dot shorthand
    let pg_sql = "hardware->'meta'->>'o";
    let (ctx, items) = build_where_completions_with_json(
        pg_sql,
        pg_sql.len(),
        &cols,
        &json_fields,
        DbDriver::Postgres,
        false,
    )
    .unwrap();
    assert_eq!(ctx.replace_range, 19..21);
    assert_eq!(items[0].insert_text, "'owner'");

    let pg_dot = "hardware.meta.ow";
    let (_, items) = build_where_completions_with_json(
        pg_dot,
        pg_dot.len(),
        &cols,
        &json_fields,
        DbDriver::Postgres,
        false,
    )
    .unwrap();
    assert_eq!(items[0].insert_text, "hardware #>> '{meta,owner}'");

    // 5. ClickHouse `JSONExtractString(hardware, '`
    let ch_sql = "JSONExtractString(hardware, '";
    let (_, items) = build_where_completions_with_json(
        ch_sql,
        ch_sql.len(),
        &cols,
        &json_fields,
        DbDriver::Clickhouse,
        true,
    )
    .unwrap();
    assert!(items.iter().any(|i| i.insert_text == "'meta', 'owner'"));
}
