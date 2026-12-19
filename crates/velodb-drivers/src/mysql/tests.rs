use std::collections::BTreeMap;
use super::*;
use super::decode::parse_mysql_enum_values;
use velodb_core::sql_dialect::{
    generate_mysql_staged_sql, is_mysql_read_only_sql as is_read_only_sql,
};


    #[test]
    fn test_mysql_uri_parsing_and_adapter_factory() {
        let cfg = ConnectionConfig::from_uri(
            "mysql://root:pass123@127.0.0.1:3307/shop_db?sslmode=disable",
        )
        .unwrap();
        assert_eq!(cfg.driver, DbDriver::Mysql);
        assert_eq!(cfg.host, "127.0.0.1");
        assert_eq!(cfg.port, 3307);
        assert_eq!(cfg.database, "shop_db");
        assert_eq!(cfg.username, "root");
        assert_eq!(cfg.password, "pass123");
        assert_eq!(cfg.ssl_mode, SslMode::Disable);
        assert!(create_adapter(cfg).is_ok());
    }

    #[tokio::test]
    #[ignore = "requires VELODB_TEST_MARIADB_URI with a writable test database"]
    async fn mariadb_catalog_reads_and_edits() -> anyhow::Result<()> {
        let config = ConnectionConfig::from_uri(&std::env::var("VELODB_TEST_MARIADB_URI")?)?;
        let schema = config.database.clone();
        let adapter = create_adapter(config)?;
        assert_eq!(adapter.driver(), DbDriver::Mariadb);
        assert!(adapter.test_connection().await?.server_version.starts_with("MariaDB "));
        assert!(adapter.list_databases().await?.contains(&schema));
        let name = format!("velodb_test_{}", uuid::Uuid::new_v4().simple());
        adapter.execute_sql(&format!("CREATE TABLE {name}(id INT PRIMARY KEY, name VARCHAR(100))"), false).await?;
        let result = async {
            let catalog = adapter.list_schema_objects(&schema).await?;
            assert!(catalog.groups["数据表"].iter().any(|t| t.name == name));
            let structure = adapter.get_table_structure(&schema, &name).await?;
            assert!(structure.columns[0].is_pk);
            let change = StagedChange {
                tab_id: String::new(),
                schema: schema.clone(), table: name.clone(), pk_col: "id".into(),
                pk_val: None, extra_pk: Vec::new(), row_idx: 0, kind: StagedChangeKind::Insert {
                    values: BTreeMap::from([("id".into(), Some("1".into())), ("name".into(), Some("样例".into()))])
                },
            };
            assert_eq!(adapter.commit_staged_changes(&[change]).await?, 1);
            let sql = format!("SELECT name FROM {name}");
            assert_eq!(adapter.execute_sql(&sql, true).await?.rows.cell(0, 0), Some("样例"));
            assert!(!adapter.explain_sql(&sql).await?.nodes.is_empty());
            assert!(adapter.execute_sql(&format!("DELETE FROM {name}"), true).await.is_err());
            anyhow::Ok(())
        }.await;
        adapter.execute_sql(&format!("DROP TABLE {name}"), false).await?;
        result
    }

    #[tokio::test]
    #[ignore = "requires VELODB_TEST_MYSQL_URI with a writable test database"]
    async fn dedicated_mysql_session_and_manual_tx() -> anyhow::Result<()> {
        let config = ConnectionConfig::from_uri(&std::env::var("VELODB_TEST_MYSQL_URI")?)?;
        let adapter = create_adapter(config)?;
        let session = adapter.open_sql_session().await?;
        assert!(!session.in_transaction());

        // Cross-statement session variable
        session.execute_sql("SET @velo_var = 42", false).await?;
        let var_res = session.execute_sql("SELECT @velo_var", false).await?;
        assert_eq!(var_res.rows.cell(0, 0), Some("42"));

        let name = format!("velodb_sess_{}", uuid::Uuid::new_v4().simple());
        session
            .execute_sql(
                &format!("CREATE TABLE {name}(id INT PRIMARY KEY, v VARCHAR(32))"),
                false,
            )
            .await?;
        let test_res = async {
            // begin_tx -> insert -> rollback_tx
            session.begin_tx().await?;
            assert!(session.in_transaction());
            session
                .execute_sql(&format!("INSERT INTO {name} VALUES (1, 'rb')"), false)
                .await?;
            session.rollback_tx().await?;
            assert!(!session.in_transaction());
            let c1 = session
                .execute_sql(&format!("SELECT COUNT(*) FROM {name}"), false)
                .await?;
            assert_eq!(c1.rows.cell(0, 0), Some("0"));

            // begin_tx -> insert -> commit_tx
            session.begin_tx().await?;
            session
                .execute_sql(&format!("INSERT INTO {name} VALUES (2, 'cm')"), false)
                .await?;
            session.commit_tx().await?;
            assert!(!session.in_transaction());
            let c2 = session
                .execute_sql(&format!("SELECT COUNT(*) FROM {name}"), false)
                .await?;
            assert_eq!(c2.rows.cell(0, 0), Some("1"));

            // Standalone START TRANSACTION -> ROLLBACK (even with read_only_override=true)
            session.execute_sql("START TRANSACTION;", false).await?;
            assert!(session.in_transaction());
            session
                .execute_sql(&format!("INSERT INTO {name} VALUES (3, 'tmp')"), false)
                .await?;
            session.execute_sql("ROLLBACK;", true).await?;
            assert!(!session.in_transaction());
            let c3 = session
                .execute_sql(&format!("SELECT COUNT(*) FROM {name}"), false)
                .await?;
            assert_eq!(c3.rows.cell(0, 0), Some("1"));

            // Read-only override blocks writes
            assert!(session
                .execute_sql(&format!("DELETE FROM {name}"), true)
                .await
                .is_err());

            // Cancel active SLEEP query via separate killer connection
            let sess_cancel = Arc::clone(&session);
            let cancel_task = tokio::spawn(async move {
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                sess_cancel.cancel_active().await.unwrap_or(false)
            });
            let _ = session.execute_sql("SELECT SLEEP(5)", false).await;
            let cancelled = cancel_task.await?;
            assert!(cancelled, "MySQL KILL QUERY should succeed");

            anyhow::Ok(())
        }
        .await;
        let _ = session.execute_sql(&format!("DROP TABLE IF EXISTS {name}"), false).await;
        test_res
    }

    #[test]
    fn test_mysql_staged_sql_and_enum_parsing() {
        let changes = vec![StagedChange {
            tab_id: String::new(),
            schema: "shop".into(),
            table: "orders".into(),
            row_idx: 0,
            pk_col: "id".into(),
            pk_val: Some("101".into()),
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Update {
                col: "status".into(),
                old_val: Some("pending".into()),
                new_val: Some("paid".into()),
            },
        }];
        let sql = generate_mysql_staged_sql(&changes);
        assert!(sql.starts_with("START TRANSACTION;"));
        assert!(sql.contains("UPDATE `shop`.`orders` SET `status` = 'paid' WHERE `id` = '101';"));
        assert!(sql.ends_with("COMMIT;"));

        assert_eq!(
            parse_mysql_enum_values("enum('active','pending','canceled')"),
            vec!["active", "pending", "canceled"]
        );
        assert!(is_read_only_sql("SHOW TABLES"));
        assert!(is_read_only_sql("DESCRIBE users"));
        assert!(!is_read_only_sql("DROP TABLE users"));
    }

    #[test]
    fn test_format_mysql_column_type() {
        use super::decode::format_mysql_column_type;
        use mysql_async::consts::{ColumnFlags, ColumnType};
        use mysql_async::Column;

        assert_eq!(
            format_mysql_column_type(&Column::new(ColumnType::MYSQL_TYPE_LONG)),
            "int"
        );
        assert_eq!(
            format_mysql_column_type(
                &Column::new(ColumnType::MYSQL_TYPE_LONGLONG)
                    .with_flags(ColumnFlags::UNSIGNED_FLAG)
            ),
            "bigint unsigned"
        );
        assert_eq!(
            format_mysql_column_type(
                &Column::new(ColumnType::MYSQL_TYPE_TINY).with_column_length(1)
            ),
            "tinyint(1)"
        );
        assert_eq!(
            format_mysql_column_type(&Column::new(ColumnType::MYSQL_TYPE_VAR_STRING)),
            "varchar"
        );
        assert_eq!(
            format_mysql_column_type(
                &Column::new(ColumnType::MYSQL_TYPE_VAR_STRING)
                    .with_flags(ColumnFlags::BINARY_FLAG)
                    .with_character_set(63)
            ),
            "varbinary"
        );
        assert_eq!(
            format_mysql_column_type(&Column::new(ColumnType::MYSQL_TYPE_JSON)),
            "json"
        );
        assert_eq!(
            format_mysql_column_type(
                &Column::new(ColumnType::MYSQL_TYPE_STRING).with_flags(ColumnFlags::ENUM_FLAG)
            ),
            "enum"
        );
        assert_eq!(
            format_mysql_column_type(
                &Column::new(ColumnType::MYSQL_TYPE_BLOB).with_character_set(45)
            ),
            "text"
        );
        assert_eq!(
            format_mysql_column_type(
                &Column::new(ColumnType::MYSQL_TYPE_BLOB).with_character_set(63)
            ),
            "blob"
        );
    }
