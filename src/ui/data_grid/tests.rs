use super::cells::*;
use super::format::*;
use super::layout::*;
    use super::*;

    #[test]
    fn visible_columns_keep_geometry_and_source_indices_across_a_scroll_jump() {
        // Column 1 is hidden, column 3 was resized. The gutter always precedes column 0.
        let widths = [(0, 90.), (2, 60.), (3, 280.), (4, 80.), (5, 70.), (6, 100.)];
        let columns = GridColumns::new(px(44.), widths.into_iter().map(|(i, w)| (i, px(w))));
        assert_eq!(columns.width, px(724.));
        let first = columns.visible_at(px(0.), px(134.));
        assert_eq!(
            first.cells.iter().map(|c| c.index).collect::<Vec<_>>(),
            [0, 2]
        );
        assert_eq!(first.leading_space, px(0.));

        let last = columns.visible_at(px(554.), px(170.));
        assert_eq!(
            last.cells.iter().map(|c| c.index).collect::<Vec<_>>(),
            [4, 5, 6]
        );
        assert_eq!(last.leading_space + px(44.), px(474.));
        let partial = columns.visible_at(px(430.), px(80.));
        assert_eq!(
            partial.cells.iter().map(|c| c.index).collect::<Vec<_>>(),
            [2, 3, 4, 5]
        );
    }

    #[test]
    fn empty_grid_keeps_its_gutter_and_a_wide_viewport_includes_every_column() {
        let empty = GridColumns::new(px(44.), std::iter::empty());
        assert_eq!(empty.width, px(44.));
        assert!(empty.visible_at(px(0.), px(800.)).cells.is_empty());
        let columns = GridColumns::new(px(0.), (0..3).map(|i| (i, px(160.))));
        let visible = columns.visible_at(px(0.), px(800.));
        assert_eq!(visible.cells.len(), 3);
        assert_eq!(visible.leading_space, px(0.));
    }

    #[test]
    fn extracts_redis_row_from_json_document_column() {
        let cols = vec![crate::adapter::ColumnDef {
            name: "document".into(),
            data_type: "JSON".into(),
            is_pk: false,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: true,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }];
        let row = vec![Some(
            r#"{"key":"session:42","type":"hash","ttl":120}"#.into(),
        )];
        let info = parse_redis_row_info(&cols, &row).expect("redis row");
        assert_eq!(info, ("session:42".into(), "hash".into(), "120".into()));
        assert!(is_clickhouse_numeric_type("Nullable(UInt64)"));
        assert!(!is_clickhouse_numeric_type("String"));
        assert!(is_bool_type("boolean"));
        assert!(is_int_type("BIGINT(20)"));
        assert!(is_numeric_type("decimal(10,2)"));
        assert_eq!(format_redis_ttl("-1"), "永久");
        assert_eq!(format_redis_ttl("125"), "2m 5s");
        assert_eq!(format_redis_ttl("3665"), "1h 1m");
    }

    #[test]
    fn builds_visual_filter_builder_where_clause_per_driver() {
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
        let cols = vec![
            col("id", "bigint"),
            col("email", "varchar(255)"),
            col("status", "varchar(32)"),
            col("deleted_at", "timestamp"),
        ];
        let specs = vec![
            ("id".into(), FilterOp::Gte, "100".into()),
            ("email".into(), FilterOp::Contains, "alice".into()),
            ("status".into(), FilterOp::InList, "active, pending".into()),
            ("deleted_at".into(), FilterOp::IsNull, String::new()),
        ];

        let pg = build_filter_builder_where(DbDriver::Postgres, &cols, &specs, true);
        assert_eq!(
            pg,
            "\"id\" >= 100 AND CAST(\"email\" AS TEXT) ILIKE '%alice%' ESCAPE '\\' AND \"status\" IN ('active', 'pending') AND \"deleted_at\" IS NULL"
        );

        let my_or = build_filter_builder_where(
            DbDriver::Mysql,
            &cols,
            &[
                ("id".into(), FilterOp::Eq, "42".into()),
                ("email".into(), FilterOp::StartsWith, "bob".into()),
            ],
            false,
        );
        assert_eq!(
            my_or,
            "`id` = 42 OR CAST(`email` AS CHAR) LIKE 'bob%'"
        );
    }

    #[test]
    fn formats_loaded_row_summary_with_exact_or_estimated_total() {
        // Single page (exact total)
        assert_eq!(
            format_loaded_row_summary(42, 0, 100, false, false, 42, 3.2),
            "共 42 行 · 3.2 ms"
        );
        // Last page after paging (exact total)
        assert_eq!(
            format_loaded_row_summary(42, 1, 100, false, false, 142, 4.1),
            "显示 42 行 / 共 142 行 · 4.1 ms"
        );
        // Multi-page without filter and valid estimate
        assert_eq!(
            format_loaded_row_summary(100, 0, 100, true, false, 150_000, 5.0),
            "显示 100 行 / 约 150,000 行 · 5.0 ms"
        );
        // Multi-page with filter hides unfiltered table estimate
        assert_eq!(
            format_loaded_row_summary(100, 0, 100, true, true, 150_000, 5.0),
            "显示 100 行 · 5.0 ms"
        );
        // Multi-page with missing or stale estimate <= seen_total
        assert_eq!(
            format_loaded_row_summary(100, 0, 100, true, false, 0, 5.0),
            "显示 100 行 · 5.0 ms"
        );
        assert_eq!(
            format_loaded_row_summary(100, 0, 100, true, false, 100, 5.0),
            "显示 100 行 · 5.0 ms"
        );
        // Out-of-bounds empty page does not fabricate a total count
        assert_eq!(
            format_loaded_row_summary(0, 5, 100, false, false, 100, 2.3),
            "当前页无数据 · 2.3 ms"
        );
    }

    #[test]
    fn formats_rows_for_rich_copy_as_json_csv_tsv_insert_and_update() {
        let col = |name: &str, data_type: &str, is_pk: bool, default_expr: Option<&str>| ColumnDef {
            name: name.into(),
            data_type: data_type.into(),
            is_pk,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: !is_pk,
            default_expr: default_expr.map(str::to_string),
            comment: None,
            enum_values: Vec::new(),
        };
        let col_defs = vec![
            col("id", "bigint", true, Some("nextval('users_id_seq')")),
            col("name", "varchar(64)", false, None),
            col("active", "boolean", false, None),
            col("meta", "jsonb", false, None),
        ];
        let cols: Vec<String> = col_defs.iter().map(|c| c.name.clone()).collect();
        let types: Vec<String> = col_defs.iter().map(|c| c.data_type.clone()).collect();
        let r1 = vec![
            Some("42".into()),
            Some("Alice, \"A\"".into()),
            Some("true".into()),
            Some(r#"{"tier":1}"#.into()),
        ];
        let r2 = vec![Some("43".into()), Some("Bob\tB".into()), Some("false".into()), None];

        // Single-row JSON preserves types
        let json1 = format_rows_as_json(&cols, Some(&types), &[&r1]);
        let parsed1: serde_json::Value = serde_json::from_str(&json1).unwrap();
        assert_eq!(parsed1["id"], serde_json::json!(42));
        assert_eq!(parsed1["active"], serde_json::json!(true));
        assert_eq!(parsed1["meta"], serde_json::json!({"tier": 1}));

        // Multi-row JSON outputs an array
        let json2 = format_rows_as_json(&cols, Some(&types), &[&r1, &r2]);
        let parsed2: serde_json::Value = serde_json::from_str(&json2).unwrap();
        assert_eq!(parsed2.as_array().unwrap().len(), 2);
        assert!(parsed2[1]["meta"].is_null());

        // CSV & TSV escaping
        let csv = format_rows_as_csv(&cols, &[&r1, &r2]);
        assert!(csv.contains("\"Alice, \"\"A\"\"\""));
        let tsv = format_rows_as_tsv(&cols, &[&r2]);
        assert!(tsv.contains("43\tBob B\tfalse\t"));

        // INSERT & UPDATE SQL generation
        let insert_sql =
            format_rows_as_insert_sql(DbDriver::Postgres, "public", "users", &cols, Some(&types), &[&r1]);
        assert_eq!(
            insert_sql,
            "INSERT INTO \"public\".\"users\" (\"id\", \"name\", \"active\", \"meta\") VALUES (42, 'Alice, \"A\"', TRUE, '{\"tier\":1}');"
        );
        let update_sql = format_rows_as_update_sql(DbDriver::Postgres, "public", "users", &col_defs, &[&r1]);
        assert_eq!(
            update_sql,
            "UPDATE \"public\".\"users\" SET \"name\" = 'Alice, \"A\"', \"active\" = TRUE, \"meta\" = '{\"tier\":1}' WHERE \"id\" = 42;"
        );

        // Duplicated row omits auto-generated PK so DB assigns a fresh key
        let (dup_row, insert_map) = build_duplicated_row(&col_defs, &r1);
        assert_eq!(dup_row[0].as_deref(), Some("nextval('users_id_seq')"));
        assert!(!insert_map.contains_key("id"));
        assert_eq!(insert_map.get("name"), Some(&Some("Alice, \"A\"".into())));

        // Dialect-specific boolean (SQL Server BIT -> 1/0) and MySQL unsigned integers
        assert!(is_int_type("bigint unsigned"));
        assert!(is_int_type("int(11) unsigned"));
        assert!(is_numeric_type("decimal(10,2) unsigned"));
        let mssql_insert = format_rows_as_insert_sql(
            DbDriver::Sqlserver,
            "dbo",
            "flags",
            &["id".into(), "enabled".into()],
            Some(&["bigint unsigned".into(), "bit".into()]),
            &[&vec![Some("99".into()), Some("true".into())]],
        );
        assert_eq!(
            mssql_insert,
            "INSERT INTO [dbo].[flags] ([id], [enabled]) VALUES (99, 1);"
        );

        // Auto-increment PK metadata (MySQL AUTO_INCREMENT / SQLite INTEGER PK / PG IDENTITY)
        let mut auto_pk = col("id", "bigint", true, None);
        auto_pk.is_auto_increment = true;
        let auto_cols = vec![auto_pk, col("name", "varchar(64)", false, None)];
        let (_, auto_map) = build_duplicated_row(&auto_cols, &[Some("7".into()), Some("Bob".into())]);
        assert!(!auto_map.contains_key("id"));
        assert_eq!(auto_map.get("name"), Some(&Some("Bob".into())));

        // ClickHouse Nullable(Bool) & ALTER TABLE ... UPDATE syntax
        assert!(is_bool_type("Nullable(Bool)"));
        let ch_update = format_rows_as_update_sql(
            DbDriver::Clickhouse,
            "analytics",
            "users",
            &auto_cols,
            &[&vec![Some("7".into()), Some("Bob".into())]],
        );
        assert_eq!(
            ch_update,
            "ALTER TABLE `analytics`.`users` UPDATE `name` = 'Bob' WHERE `id` = 7;"
        );
    }

    #[test]
    fn three_state_sort_limit_step_autofit_and_grid_search_work() {
        // 3-state sort cycle: None -> ASC -> DESC -> None
        let (c1, a1) = next_sort_state(None, true, "id");
        assert_eq!((c1.as_deref(), a1), (Some("id"), true));
        let (c2, a2) = next_sort_state(c1.as_deref(), a1, "id");
        assert_eq!((c2.as_deref(), a2), (Some("id"), false));
        let (c3, a3) = next_sort_state(c2.as_deref(), a2, "id");
        assert_eq!((c3.as_deref(), a3), (None, true));
        let (c4, a4) = next_sort_state(Some("id"), false, "name");
        assert_eq!((c4.as_deref(), a4), (Some("name"), true));

        // Limit steps
        assert_eq!(next_limit_step(50), 100);
        assert_eq!(next_limit_step(100), 200);
        assert_eq!(next_limit_step(200), 500);
        assert_eq!(next_limit_step(500), 1000);
        assert_eq!(next_limit_step(1000), 2000);
        assert_eq!(next_limit_step(2000), 50);

        // Auto-fit width & in-grid search
        let rows = crate::adapter::RowStore::from_vecs(vec![
            vec![Some("1".into()), Some("alice@example.com".into())],
            vec![Some("2".into()), None],
            vec![Some("3".into()), Some("ALICE_ADMIN".into())],
        ]);
        let w_short = compute_auto_fit_col_width("id", "int", &rows, 0);
        let w_email = compute_auto_fit_col_width("email", "text", &rows, 1);
        assert!(w_email > w_short);
        assert!((90.0..=460.0).contains(&w_email));

        assert_eq!(
            collect_grid_search_matches(&rows, &[0, 1], "alice"),
            vec![(0, 1), (2, 1)]
        );
        assert_eq!(
            collect_grid_search_matches(&rows, &[0, 1], "NULL"),
            vec![(1, 1)]
        );
    }

    #[test]
    fn grid_search_preserves_ascii_unicode_and_null_matching() {
        let cells = [
            None,
            Some(""),
            Some("a"),
            Some("ship"),
            Some("SHIPped"),
            Some("xShIPPeD"),
            Some("xNULL"),
            Some("你好 SHIPPED"),
            Some("İstanbul"),
            Some("ÉCOLE"),
            Some("ΟΣ"),
            Some("KELVIN"),
            Some("Kelvin"),
        ];
        for query in [
            "", "  ", "a", "shipped", "NULL", "你好", "i\u{307}", "école", "ΟΣ", "οσ", "K",
        ] {
            let lower = query.trim().to_lowercase();
            let needle = GridSearchNeedle::new(query);
            for cell in cells {
                let expected = !lower.is_empty()
                    && match cell {
                        None => lower == "null",
                        Some(value) if lower.is_ascii() => {
                            value.to_ascii_lowercase().contains(&lower)
                        }
                        Some(value) => value.to_lowercase().contains(&lower),
                    };
                assert_eq!(
                    needle.as_ref().is_some_and(|needle| needle.matches(cell)),
                    expected,
                    "query={query:?}, cell={cell:?}",
                );
            }
        }
    }

    #[test]
    fn boolean_toggle_and_tsv_paste_parsing() {
        assert!(is_boolean_col_type("boolean"));
        assert!(is_boolean_col_type("tinyint(1)"));
        assert!(!is_boolean_col_type("varchar(10)"));

        assert_eq!(next_boolean_value(Some("true"), true), Some("false".into()));
        assert_eq!(next_boolean_value(Some("false"), true), None);
        assert_eq!(next_boolean_value(Some("false"), false), Some("true".into()));
        assert_eq!(next_boolean_value(None, true), Some("true".into()));

        let parsed = parse_tsv_clipboard_rows("1\tAlice\tNULL\n2\tBob\tadmin\n", 3);
        assert_eq!(
            parsed,
            vec![
                vec![Some("1".into()), Some("Alice".into()), None],
                vec![Some("2".into()), Some("Bob".into()), Some("admin".into())],
            ]
        );
        assert!(parse_tsv_clipboard_rows("single_word", 3).is_empty());
        assert!(parse_tsv_clipboard_rows("line one\nline two", 3).is_empty());
        assert_eq!(parse_tsv_clipboard_rows("a\nb", 1).len(), 2);
    }

    #[test]
    fn added_rows_pin_to_top_pick_initial_column_and_survive_page_reload() {
        let added: HashSet<usize> = [5, 3].into_iter().collect();
        let cancelled: HashSet<usize> = [4].into_iter().collect();
        // Added rows appear first in ascending order, cancelled rows are omitted.
        assert_eq!(
            build_displayed_table_rows(6, &added, &cancelled, None),
            vec![3, 5, 0, 1, 2]
        );
        // Search filter keeps added rows at the top and excludes cancelled rows.
        assert_eq!(
            build_displayed_table_rows(6, &added, &cancelled, Some(&[2, 4, 0])),
            vec![3, 5, 0, 2]
        );

        let col = |name: &str, data_type: &str, is_pk: bool, nullable: bool, default: Option<&str>| ColumnDef {
            name: name.into(),
            data_type: data_type.into(),
            is_pk,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable,
            default_expr: default.map(str::to_string),
            comment: None,
            enum_values: Vec::new(),
        };
        let cols = vec![
            col("id", "uuid", true, false, Some("gen_random_uuid()")),
            col("email", "text", false, false, None),
            col("username", "text", false, false, None),
            col("plan", "text", false, false, Some("'free'::text")),
            col("note", "text", false, true, None),
        ];
        let mut hidden = HashSet::new();
        assert_eq!(pick_initial_insert_col(&cols, &hidden, None), 1);
        let mut edited = BTreeMap::new();
        edited.insert("email".to_string(), Some("a@b.com".to_string()));
        assert_eq!(pick_initial_insert_col(&cols, &hidden, Some(&edited)), 2);
        hidden.insert("username".to_string());
        assert_eq!(pick_initial_insert_col(&cols, &hidden, Some(&edited)), 4);

        let insert_change = StagedChange {
            tab_id: "t1".into(),
            schema: "public".into(),
            table: "users".into(),
            row_idx: 10,
            pk_col: "id".into(),
            pk_val: None,
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Insert {
                values: edited.clone(),
            },
        };
        let (summary, detail, locate) = format_staged_bar_labels(std::slice::from_ref(&insert_change));
        assert_eq!(summary, "● 1 行待提交新增");
        assert!(detail.is_empty());
        assert_eq!(locate, "定位新增行");

        let update_change = StagedChange {
            tab_id: "t1".into(),
            schema: "public".into(),
            table: "users".into(),
            row_idx: 0,
            pk_col: "id".into(),
            pk_val: Some("1".into()),
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Update {
                col: "plan".into(),
                old_val: Some("free".into()),
                new_val: Some("pro".into()),
            },
        };
        let other_tab_change = StagedChange {
            tab_id: "t2".into(),
            schema: "public".into(),
            table: "orders".into(),
            row_idx: 0,
            pk_col: "id".into(),
            pk_val: Some("9".into()),
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Delete,
        };
        let (summary2, detail2, locate2) = format_staged_bar_labels(&[
            insert_change.clone(),
            update_change.clone(),
            other_tab_change.clone(),
        ]);
        assert_eq!(summary2, "● 3 项待提交修改");
        assert_eq!(detail2, "新增 1 · 修改 1 · 删除 1");
        assert_eq!(locate2, "定位修改");

        // Rebind preserves t1's Insert row across page reload, drops t1's Update, leaves t2 alone.
        let mut rows = crate::adapter::RowStore::from_vecs(vec![
            vec![
                Some("u1".into()),
                Some("u1@ex.com".into()),
                Some("u1".into()),
                Some("free".into()),
                None,
            ],
            vec![
                Some("u2".into()),
                Some("u2@ex.com".into()),
                Some("u2".into()),
                Some("pro".into()),
                None,
            ],
        ]);
        let mut added_rows = HashSet::new();
        let mut staged = vec![insert_change, update_change, other_tab_change];
        let (preserved, had_non_insert) = rebind_preserved_inserts(
            "t1",
            "public",
            "users",
            &cols,
            &mut rows,
            &mut added_rows,
            &mut staged,
        );
        assert_eq!(preserved, 1);
        assert!(had_non_insert);
        assert_eq!(rows.len(), 3);
        assert!(added_rows.contains(&2));
        assert_eq!(rows.cell(2, 0), Some("gen_random_uuid()"));
        assert_eq!(rows.cell(2, 1), Some("a@b.com"));
        assert_eq!(rows.cell(2, 3), Some("'free'::text"));
        assert_eq!(staged.len(), 2);
        assert_eq!(staged[0].row_idx, 2);
        assert_eq!(staged[1].tab_id, "t2");
    }

    #[test]
    fn compact_type_badge_label_shortens_verbose_types() {
        assert_eq!(
            compact_type_badge_label("enum('free','pro','enterprise')"),
            "enum(3)"
        );
        assert_eq!(
            compact_type_badge_label("enum('active','pending','suspended')"),
            "enum(3)"
        );
        assert_eq!(
            compact_type_badge_label("ENUM('a,b', 'c''d', 'e)f')"),
            "enum(3)"
        );
        assert_eq!(
            compact_type_badge_label("set('read','write','admin')"),
            "set(3)"
        );
        assert_eq!(
            compact_type_badge_label("Enum8('active' = 1, 'pending' = 2)"),
            "Enum8(2)"
        );
        assert_eq!(
            compact_type_badge_label("Nullable(Enum8('active' = 1, 'pending' = 2))"),
            "Nullable(Enum8(2))"
        );
        assert_eq!(
            compact_type_badge_label("character varying(255)"),
            "varchar(255)"
        );
        assert_eq!(
            compact_type_badge_label("timestamp without time zone"),
            "timestamp"
        );
        assert_eq!(
            compact_type_badge_label("timestamp(6) with time zone"),
            "timestamptz(6)"
        );
        assert_eq!(compact_type_badge_label("double precision"), "double");
        // Standard concise types stay intact
        assert_eq!(compact_type_badge_label("bigint"), "bigint");
        assert_eq!(compact_type_badge_label("varchar(191)"), "varchar(191)");
        assert_eq!(compact_type_badge_label("char(2)"), "char(2)");
        assert_eq!(compact_type_badge_label("json"), "json");
        assert_eq!(compact_type_badge_label("datetime"), "datetime");
        assert_eq!(compact_type_badge_label("  "), "");
        // Idempotence
        assert_eq!(compact_type_badge_label("enum(3)"), "enum(3)");
    }

    #[test]
    fn header_badge_layout_preserves_column_name_and_prevents_overflow() {
        // Very narrow column hides badge so column name gets full width
        assert!(header_badge_layout(64.0, "status", false, false, 12.0).is_none());
        assert!(header_badge_layout(92.0, "is_active", false, false, 12.0).is_none());

        // Default width column reserves room for both name and badge within inner width
        let (min_name, max_badge) =
            header_badge_layout(155.0, "full_name", false, false, 12.0).unwrap();
        assert!(min_name >= 60.0);
        assert!(max_badge >= 36.0);
        assert!(min_name + max_badge + 6.0 <= 155.0 - 20.0 + 0.01);

        // Short column name gives badge more room while keeping name readable
        let (short_name_min, short_badge_max) =
            header_badge_layout(155.0, "plan", false, false, 12.0).unwrap();
        assert!(short_badge_max > max_badge);
        assert!(short_name_min + short_badge_max + 6.0 <= 155.0 - 20.0 + 0.01);
    }

    #[test]
    fn frozen_columns_and_selection_summary_helpers() {
        let cols = GridColumns::new_with_frozen(
            px(44.0),
            [(0, px(120.0))].into_iter(),
            [(1, px(150.0)), (2, px(150.0)), (3, px(150.0))].into_iter(),
        );
        assert_eq!(cols.width, px(44.0 + 120.0 + 450.0));
        let vis = cols.visible_at(px(200.0), px(300.0));
        assert_eq!(vis.frozen_cells.len(), 1);
        assert_eq!(vis.frozen_cells[0].index, 0);
        assert_eq!(vis.frozen_width, px(120.0));
        assert_eq!(vis.scrolled_x, px(200.0));
        assert!(!vis.cells.is_empty());

        let summary = compute_selection_summary([Some("10"), Some("20.5"), None, Some("abc"), Some("30")])
            .expect("multi-cell summary");
        assert_eq!(summary.cell_count, 5);
        assert_eq!(summary.non_null_count, 4);
        assert_eq!(summary.numeric_count, 3);
        assert!((summary.sum - 60.5).abs() < 1e-9);
        assert!((summary.min - 10.0).abs() < 1e-9);
        assert!((summary.max - 30.0).abs() < 1e-9);
        assert!(summary.format_label().contains("Sum 60.5"));

        assert!(compute_selection_summary([Some("42")]).is_none());

        let tsv = format_cell_range_as_tsv(vec![
            vec![Some("1"), Some("a\tb"), None],
            vec![Some("2"), Some("x\ny"), Some("ok")],
        ]);
        assert_eq!(tsv, "1\ta b\tNULL\n2\tx y\tok");
    }
