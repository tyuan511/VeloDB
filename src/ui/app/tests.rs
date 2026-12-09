    use super::*;

    #[test]
    fn table_ddl_sql_builders_quote_per_driver() {
        assert_eq!(
            build_qualified_table_sql(DbDriver::Postgres, "public", "users"),
            "\"public\".\"users\""
        );
        assert_eq!(
            build_qualified_table_sql(DbDriver::Mysql, "app_db", "users"),
            "`app_db`.`users`"
        );
        assert_eq!(
            build_rename_table_sql(DbDriver::Postgres, "public", "old_tbl", "new_tbl"),
            "ALTER TABLE \"public\".\"old_tbl\" RENAME TO \"new_tbl\";"
        );
        assert_eq!(
            build_rename_table_sql(DbDriver::Mysql, "app_db", "old_tbl", "new_tbl"),
            "RENAME TABLE `app_db`.`old_tbl` TO `app_db`.`new_tbl`;"
        );
        assert_eq!(
            build_danger_table_sql(
                DbDriver::Postgres,
                TableDangerAction::Truncate,
                "public",
                "logs"
            ),
            "TRUNCATE TABLE \"public\".\"logs\";"
        );
        assert_eq!(
            build_danger_table_sql(DbDriver::Mysql, TableDangerAction::Drop, "app_db", "logs"),
            "DROP TABLE `app_db`.`logs`;"
        );

        let cols = vec![
            crate::adapter::ColumnDef {
                name: "id".into(),
                data_type: "bigint".into(),
                is_pk: true,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
            crate::adapter::ColumnDef {
                name: "email".into(),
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
        assert_eq!(
            build_dml_template_sql(
                DbDriver::Postgres,
                "public",
                "users",
                &cols,
                crate::ui::state::DmlTemplateKind::Insert
            ),
            "INSERT INTO \"public\".\"users\" (\"id\", \"email\")\nVALUES (:id, :email);"
        );
        assert_eq!(
            build_dml_template_sql(
                DbDriver::Postgres,
                "public",
                "users",
                &cols,
                crate::ui::state::DmlTemplateKind::Update
            ),
            "UPDATE \"public\".\"users\"\nSET\n  \"email\" = :email\nWHERE \"id\" = :id;"
        );
        assert!(build_clone_table_sql(DbDriver::Mysql, "app", "orders")
            .contains("CREATE TABLE `app`.`orders_copy` LIKE `app`.`orders`;"));
        assert!(build_clone_table_sql(DbDriver::Sqlserver, "dbo", "orders")
            .contains("SELECT * INTO [dbo].[orders_copy]"));
        assert!(build_clone_table_sql(DbDriver::Clickhouse, "analytics", "events")
            .contains("CREATE TABLE `analytics`.`events_copy` AS `analytics`.`events`;"));

        // Non-ASCII / digit-prefixed / all-PK columns produce valid, non-colliding parameter tokens
        let tricky_cols = vec![
            crate::adapter::ColumnDef {
                name: "姓名".into(),
                data_type: "text".into(),
                is_pk: true,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
            crate::adapter::ColumnDef {
                name: "年龄".into(),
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
            crate::adapter::ColumnDef {
                name: "2fa_enabled".into(),
                data_type: "bool".into(),
                is_pk: true,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
        ];
        let tricky_ins = build_dml_template_sql(
            DbDriver::Postgres,
            "public",
            "t",
            &tricky_cols,
            crate::ui::state::DmlTemplateKind::Insert,
        );
        assert!(tricky_ins.contains("VALUES (:col, :col_2, :p_2fa_enabled);"), "{tricky_ins}");
        let tricky_upd = build_dml_template_sql(
            DbDriver::Clickhouse,
            "analytics",
            "t",
            &tricky_cols,
            crate::ui::state::DmlTemplateKind::Update,
        );
        assert!(tricky_upd.starts_with("ALTER TABLE `analytics`.`t`\nUPDATE"), "{tricky_upd}");
        assert!(tricky_upd.contains(":where_col"), "{tricky_upd}");
        assert!(tricky_upd.contains(":where_p_2fa_enabled"), "{tricky_upd}");
    }

    #[test]
    fn sql_result_table_meta_maps_columns_aliases_and_pks() {
        use crate::ui::sql_workbench::{analyze_single_table_select, build_sql_result_table_meta};

        let make_col = |name: &str, data_type: &str, is_pk: bool| crate::adapter::ColumnDef {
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
        };
        let structure = crate::adapter::TableStructure {
            schema: "matcloud".into(),
            table: "jobs".into(),
            columns: Arc::from(vec![
                make_col("id", "bigint", true),
                make_col("hardware", "json", false),
                make_col("is_active", "tinyint(1)", false),
            ]),
            indexes: Vec::new(),
            constraints: Vec::new(),
            ddl: String::new(),
        };

        // Wildcard SELECT * preserves full ColumnDef and PK
        let info_star = analyze_single_table_select("SELECT * FROM jobs WHERE id = 8").unwrap();
        let meta_star = build_sql_result_table_meta(
            &info_star,
            &structure,
            &["id".into(), "hardware".into(), "is_active".into()],
        )
        .unwrap();
        assert!(meta_star.is_editable());
        assert!(meta_star.is_col_writable(1));
        assert_eq!(meta_star.col_def(1).unwrap().data_type, "json");
        assert_eq!(meta_star.pk_result_cols, vec![("id".into(), 0)]);

        // Aliased + computed projection maps real ColumnDef and marks computed col read-only
        let info_alias = analyze_single_table_select(
            "SELECT id AS job_id, hardware AS hw, 1 + 1 AS calc FROM jobs",
        )
        .unwrap();
        let meta_alias = build_sql_result_table_meta(
            &info_alias,
            &structure,
            &["job_id".into(), "hw".into(), "calc".into()],
        )
        .unwrap();
        assert!(meta_alias.is_editable());
        assert!(meta_alias.is_col_writable(0));
        assert!(meta_alias.is_col_writable(1));
        assert!(!meta_alias.is_col_writable(2));
        assert_eq!(meta_alias.col_def(1).unwrap().name, "hardware");
        assert_eq!(
            meta_alias.extract_row_pks(
                &[Some("8".into()), Some("{}".into()), Some("2".into())],
                "tab-1",
                0,
                &[],
            ),
            Some(("id".into(), Some("8".into()), Vec::new()))
        );

        // Missing PK disables editing while preserving column types
        let info_no_pk = analyze_single_table_select("SELECT hardware FROM jobs").unwrap();
        let meta_no_pk =
            build_sql_result_table_meta(&info_no_pk, &structure, &["hardware".into()]).unwrap();
        assert!(!meta_no_pk.is_editable());
        assert!(!meta_no_pk.is_col_writable(0));
        assert_eq!(meta_no_pk.col_def(0).unwrap().data_type, "json");
    }
