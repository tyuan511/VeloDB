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
