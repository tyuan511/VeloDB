use super::*;

#[test]
fn object_search_preserves_catalog_order_and_refreshes_with_the_schema() {
    let group = |names: &[&str]| {
        Arc::new(BTreeMap::from([(
            "tables".into(),
            names
                .iter()
                .map(|&name| SchemaObject {
                    name: name.into(),
                    schema: "public".into(),
                    object_type: crate::adapter::SchemaObjectType::Table,
                    meta: String::new(),
                })
                .collect(),
        )]))
    };
    let mut cat = SqlLspCatalog::default();
    let update = |cat: &mut SqlLspCatalog, names: &[&str]| {
        cat.update_schema_objects(
            DbDriver::Postgres,
            "db".into(),
            "public".into(),
            vec![],
            vec![],
            group(names),
        );
    };
    update(&mut cat, &["FooFoo", "Bar", "Key", "FOO", "İx"]);
    assert_eq!(cat.matching_objects("").count(), 5);
    assert!(cat.object_names.get().is_none());
    let names = cat
        .matching_objects("oo")
        .map(|o| o.name.as_str())
        .collect::<Vec<_>>();
    assert_eq!(names, ["FooFoo", "FOO"]);
    assert!(cat.matching_objects("ob").next().is_none());
    assert_eq!(cat.object_named("foo").unwrap().name, "FOO");
    assert_eq!(cat.object_named("key").unwrap().name, "Key");
    assert_eq!(cat.object_named("i\u{307}x").unwrap().name, "İx");
    update(&mut cat, &["Replacement"]);
    assert!(cat.object_named("foo").is_none());
    assert_eq!(
        cat.matching_objects("place").next().unwrap().name,
        "Replacement"
    );
}

#[test]
fn completion_and_hover_read_the_identifier_at_a_byte_offset() {
    let text = Rope::from("查询：`Orders`.ID 后缀");
    let end = "查询：`Orders`.ID".len();
    assert_eq!(
        extract_prefix_and_qualifier(&text, end),
        (Some("orders".into()), "id".into())
    );
    assert_eq!(word_at_offset(&text, end - 1).as_deref(), Some("ID"));
    assert_eq!(word_at_offset(&text, 1), None);
}

#[test]
fn resolves_table_aliases_and_suggests_fk_join_on_conditions() {
    let mut cat = SqlLspCatalog::default();
    cat.update_table_columns(
        "users",
        vec![crate::adapter::ColumnDef {
            name: "id".into(),
            data_type: "int8".into(),
            is_pk: true,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: false,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }]
        .into(),
    );
    cat.update_table_columns(
        "orders",
        vec![crate::adapter::ColumnDef {
            name: "user_id".into(),
            data_type: "int8".into(),
            is_pk: false,
            is_auto_increment: false,
            fk_table: Some("users".into()),
            fk_column: Some("id".into()),
            nullable: false,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }]
        .into(),
    );
    let sql = "SELECT u. FROM users u JOIN orders o ON ";
    let CompletionResponse::Array(alias_items) =
        cat.complete_with_context(Some("u".into()), "", sql, "SELECT u.")
    else {
        panic!("expected array");
    };
    assert!(alias_items.iter().any(|i| i.label == "id"));

    let CompletionResponse::Array(on_items) =
        cat.complete_with_context(None, "", sql, sql)
    else {
        panic!("expected array");
    };
    assert!(on_items
        .iter()
        .any(|i| i.label == "o.user_id = u.id"));
}

#[test]
fn missing_tables_detects_cold_tables_and_respects_cache() {
    let mut cat = SqlLspCatalog::default();
    let groups = Arc::new(BTreeMap::from([(
        "tables".into(),
        vec![
            SchemaObject {
                name: "users".into(),
                schema: "public".into(),
                object_type: SchemaObjectType::Table,
                meta: String::new(),
            },
            SchemaObject {
                name: "orders".into(),
                schema: "public".into(),
                object_type: SchemaObjectType::Table,
                meta: String::new(),
            },
        ],
    )]));
    cat.update_schema_objects(
        DbDriver::Postgres,
        "app".into(),
        "public".into(),
        vec![],
        vec![],
        groups,
    );
    let missing = cat.missing_tables_for_names(&["users".into(), "orders".into()]);
    assert_eq!(
        missing,
        vec![
            ("public".to_string(), "users".to_string()),
            ("public".to_string(), "orders".to_string())
        ]
    );
    cat.update_schema_table_columns("public", "users", Arc::from([]));
    let missing_after = cat.missing_tables_for_names(&["users".into(), "orders".into()]);
    assert_eq!(missing_after, vec![("public".to_string(), "orders".to_string())]);
}

#[test]
fn completion_ranks_exact_table_and_column_matches_first() {
    let mut cat = SqlLspCatalog::default();
    let groups = Arc::new(BTreeMap::from([(
        "tables".into(),
        ["admin_user_logs", "user_orders", "user"]
            .iter()
            .map(|&name| SchemaObject {
                name: name.into(),
                schema: "public".into(),
                object_type: SchemaObjectType::Table,
                meta: String::new(),
            })
            .collect(),
    )]));
    cat.update_schema_objects(
        DbDriver::Postgres,
        "app".into(),
        "public".into(),
        vec![],
        vec![],
        groups,
    );
    let ranked_tables: Vec<&str> = cat
        .ranked_matching_objects("user", 10)
        .into_iter()
        .map(|o| o.name.as_str())
        .collect();
    assert_eq!(
        ranked_tables,
        vec!["user", "user_orders", "admin_user_logs"]
    );

    let make_col = |name: &str| ColumnDef {
        name: name.into(),
        data_type: "int8".into(),
        is_pk: false,
        is_auto_increment: false,
        fk_table: None,
        fk_column: None,
        nullable: false,
        default_expr: None,
        comment: None,
        enum_values: Vec::new(),
    };
    cat.update_table_columns(
        "user",
        vec![make_col("parent_id"), make_col("id_extra"), make_col("id")].into(),
    );
    let CompletionResponse::Array(items) =
        cat.complete_with_context(Some("user".into()), "id", "SELECT user.id", "SELECT user.id")
    else {
        panic!("expected array");
    };
    let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, vec!["id", "id_extra", "parent_id"]);
}

#[test]
fn does_not_suggest_table_names_after_from_table_name() {
    let mut cat = SqlLspCatalog::default();
    let groups = Arc::new(BTreeMap::from([(
        "tables".into(),
        ["user", "orders", "edu_verify_whitelist", "trusted_user_whitelist"]
            .iter()
            .map(|&name| SchemaObject {
                name: name.into(),
                schema: "public".into(),
                object_type: SchemaObjectType::Table,
                meta: String::new(),
            })
            .collect(),
    )]));
    cat.update_schema_objects(
        DbDriver::Postgres,
        "app".into(),
        "public".into(),
        vec!["app".into()],
        vec!["public".into()],
        groups,
    );
    let make_col = |name: &str| ColumnDef {
        name: name.into(),
        data_type: "text".into(),
        is_pk: false,
        is_auto_increment: false,
        fk_table: None,
        fk_column: None,
        nullable: true,
        default_expr: None,
        comment: None,
        enum_values: Vec::new(),
    };
    cat.update_table_columns("user", vec![make_col("id"), make_col("name")].into());
    cat.update_table_columns("edu_verify_whitelist", vec![make_col("wh_code")].into());

    let labels_for = |sql: &str, prefix: &str| -> Vec<String> {
        let CompletionResponse::Array(items) =
            cat.complete_with_context(None, prefix, sql, sql)
        else {
            panic!("expected array");
        };
        items.into_iter().map(|i| i.label).collect()
    };

    // Exact issue #1 repro: after `FROM user`, typing `wh` suggests WHERE/WHEN only, no *_whitelist tables.
    assert_eq!(
        labels_for("select * from user wh", "wh"),
        vec!["WHERE", "WHEN"]
    );
    assert_eq!(
        labels_for("select * from user u wh", "wh"),
        vec!["WHERE", "WHEN"]
    );
    assert_eq!(
        labels_for("select * from user as u wh", "wh"),
        vec!["WHERE", "WHEN"]
    );
    assert_eq!(
        labels_for("select * from public.user wh", "wh"),
        vec!["WHERE", "WHEN"]
    );
    assert_eq!(
        labels_for("select * from (select * from user) u wh", "wh"),
        vec!["WHERE", "WHEN"]
    );
    assert_eq!(
        labels_for("select * from user join orders wh", "wh"),
        vec!["WHERE", "WHEN"]
    );
    assert_eq!(
        labels_for("delete from user wh", "wh"),
        vec!["WHERE", "WHEN"]
    );
    assert_eq!(
        labels_for("update user se", "se"),
        vec!["SELECT", "SET"]
    );

    // After `AS`, user is naming an alias: do not suggest tables or keywords.
    assert!(labels_for("select * from user as wh", "wh").is_empty());

    // Immediately after FROM / comma / JOIN / subquery FROM, table names ARE expected.
    assert_eq!(
        labels_for("select * from wh", "wh"),
        vec!["edu_verify_whitelist", "trusted_user_whitelist"]
    );
    assert_eq!(
        labels_for("select * from user, wh", "wh"),
        vec!["edu_verify_whitelist", "trusted_user_whitelist"]
    );
    assert_eq!(
        labels_for("select * from user join wh", "wh"),
        vec!["edu_verify_whitelist", "trusted_user_whitelist"]
    );
    assert_eq!(
        labels_for("select * from (select * from wh", "wh"),
        vec!["edu_verify_whitelist", "trusted_user_whitelist"]
    );

    // Inside WHERE / GROUP BY / statement start, unrelated tables/columns do not crowd out keywords.
    assert_eq!(
        labels_for("select * from user where wh", "wh"),
        vec!["WHERE", "WHEN"]
    );
    assert_eq!(
        labels_for("select * from user where id = 1 or", "or"),
        vec!["OR", "ORDER BY"]
    );
    assert_eq!(
        labels_for("select * from user group by id, na", "na"),
        vec!["name"]
    );
    assert_eq!(labels_for("sel", "sel"), vec!["SELECT"]);
    assert_eq!(
        labels_for("select * from user; sel", "sel"),
        vec!["SELECT"]
    );
    assert_eq!(
        labels_for("with cte as (select * from user) sel", "sel"),
        vec!["SELECT"]
    );
}

#[test]
fn detects_clause_context_from_token_structure_without_a_grammar() {
    let ctx = |sql: &str, prefix: &str| detect_sql_clause(sql, prefix);
    // Table positions
    assert_eq!(ctx("select * from ", ""), SqlClauseContext::ExpectTable);
    assert_eq!(ctx("select * from user join ", ""), SqlClauseContext::ExpectTable);
    assert_eq!(ctx("select * from user left join ", ""), SqlClauseContext::ExpectTable);
    assert_eq!(ctx("select * from user, ", ""), SqlClauseContext::ExpectTable);
    assert_eq!(ctx("delete from ", ""), SqlClauseContext::ExpectTable);
    assert_eq!(ctx("update ", ""), SqlClauseContext::ExpectTable);
    assert_eq!(ctx("insert into ", ""), SqlClauseContext::ExpectTable);
    assert_eq!(ctx("drop table ", ""), SqlClauseContext::ExpectTable);
    assert_eq!(ctx("select * from (select * from ", ""), SqlClauseContext::ExpectTable);
    assert_eq!(ctx("select * from user, (", ""), SqlClauseContext::StatementStart);
    assert_eq!(ctx("select * from (", ""), SqlClauseContext::StatementStart);

    // After a relation: keywords only, even through aliases and subqueries
    assert_eq!(ctx("select * from user ", ""), SqlClauseContext::AfterTable);
    assert_eq!(ctx("select * from \"user\" ", ""), SqlClauseContext::AfterTable);
    assert_eq!(ctx("select * from user u ", ""), SqlClauseContext::AfterTable);
    assert_eq!(ctx("select * from (select 1) u ", ""), SqlClauseContext::AfterTable);
    assert_eq!(ctx("select * from (select 1) as u ", ""), SqlClauseContext::AfterTable);
    assert_eq!(ctx("select * from user join orders ", ""), SqlClauseContext::AfterTable);
    assert_eq!(ctx("select 1 limit ", ""), SqlClauseContext::AfterTable);

    // Alias and expression positions
    assert_eq!(ctx("select * from user as ", ""), SqlClauseContext::ExpectAlias);
    assert_eq!(ctx("select count(*) as ", ""), SqlClauseContext::ExpectAlias);
    assert_eq!(ctx("create table ", ""), SqlClauseContext::ExpectAlias);
    assert_eq!(ctx("select ", ""), SqlClauseContext::ColumnExpr);
    assert_eq!(ctx("select a, ", ""), SqlClauseContext::ColumnExpr);
    assert_eq!(ctx("select * from user where ", ""), SqlClauseContext::ColumnExpr);
    assert_eq!(ctx("select * from user where id in (", ""), SqlClauseContext::ColumnExpr);
    assert_eq!(ctx("select * from user where exists (", ""), SqlClauseContext::StatementStart);
    assert_eq!(ctx("select * from user where exists (select 1) ", ""), SqlClauseContext::ColumnExpr);
    assert_eq!(ctx("select count(", ""), SqlClauseContext::ColumnExpr);
    assert_eq!(ctx("select * from user group by id, ", ""), SqlClauseContext::ColumnExpr);
    assert_eq!(ctx("update user set a = 1, ", ""), SqlClauseContext::ColumnExpr);
    assert_eq!(ctx("insert into t (a, ", ""), SqlClauseContext::ColumnExpr);
    assert_eq!(ctx("select * from user where case when ", ""), SqlClauseContext::ColumnExpr);

    // JOIN ... ON keeps suggesting join conditions until the next clause
    assert_eq!(ctx("select * from user join orders on ", ""), SqlClauseContext::OnClause);
    assert_eq!(ctx("select * from user join orders on orders.user_id = ", ""), SqlClauseContext::OnClause);
    assert_eq!(ctx("select * from user join orders on (", ""), SqlClauseContext::ColumnExpr);
    assert_eq!(ctx("select * from user join orders on orders.user_id = user.id where ", ""), SqlClauseContext::ColumnExpr);

    // Statement boundaries
    assert_eq!(ctx("", ""), SqlClauseContext::StatementStart);
    assert_eq!(ctx("select 1; ", ""), SqlClauseContext::StatementStart);
    assert_eq!(ctx("select 1 union ", ""), SqlClauseContext::StatementStart);
    assert_eq!(ctx("with cte as (select 1) ", ""), SqlClauseContext::StatementStart);
    assert_eq!(ctx("with cte as (select 1), other as (select 2) ", ""), SqlClauseContext::StatementStart);
    assert_eq!(ctx("with cte (a) as (select 1) ", ""), SqlClauseContext::StatementStart);
    assert_eq!(ctx("explain ", ""), SqlClauseContext::StatementStart);
    assert_eq!(ctx("select * from user -- comment\n", ""), SqlClauseContext::AfterTable);
    assert_eq!(ctx("select 'from ' || ", ""), SqlClauseContext::ColumnExpr);
}
