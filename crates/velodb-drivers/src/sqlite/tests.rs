use super::*;


    #[tokio::test]
    async fn catalog_paging_and_atomic_edits() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("示例 data.db");
        Connection::open(&path)?;
        let url = url::Url::from_file_path(&path)
            .unwrap()
            .to_string()
            .replacen("file:", "sqlite:", 1);
        let config = ConnectionConfig::from_uri(&url)?;
        assert_eq!(config.file_path.as_deref(), path.to_str());
        let adapter = create_adapter(config)?;
        assert!(adapter
            .test_connection()
            .await?
            .server_version
            .starts_with("SQLite "));
        adapter.execute_sql(
            "CREATE TABLE parent(id INTEGER PRIMARY KEY);
             CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT UNIQUE, parent_id INTEGER REFERENCES parent, data BLOB);
             CREATE VIEW item_names AS SELECT name FROM items;
             INSERT INTO parent VALUES(7);
             INSERT INTO items VALUES(1,'first',7,X'00FF'), (2,NULL,NULL,NULL);", false).await?;
        let schema = adapter.list_schema_objects("main").await?;
        assert_eq!(schema.groups["数据表"].len(), 2);
        assert_eq!(schema.groups["视图"][0].name, "item_names");
        let table = adapter.get_table_structure("main", "items").await?;
        assert!(table.columns[0].is_pk);
        assert_eq!(table.columns[2].fk_column.as_deref(), Some("id"));
        assert!(table
            .indexes
            .iter()
            .any(|i| i.is_unique && i.columns == "name"));
        assert!(table.ddl.contains("REFERENCES parent"));
        let mut q = TableDataQuery {
            schema: "main".into(),
            table: "items".into(),
            where_clause: Some("id > 0".into()),
            sort_col: Some("id".into()),
            sort_asc: false,
            limit: 1,
            offset: 0,
        };
        let page = adapter.query_table_page(&q, &table.columns).await?;
        assert!(page.has_more);
        assert_eq!(page.rows.get(0).unwrap(), [Some("2".into()), None, None, None]);
        q.offset = 1;
        let last = adapter.query_table_page(&q, &table.columns).await?;
        assert!(!last.has_more);
        assert_eq!(last.rows.cell(0, 3), Some("0x00ff"));
        assert!(adapter
            .explain_sql("SELECT * FROM items WHERE id=1")
            .await?
            .nodes[0]
            .detail
            .contains("SEARCH"));
        let change = StagedChange {
            tab_id: String::new(),
            schema: "main".into(),
            table: "items".into(),
            row_idx: 0,
            pk_col: "id".into(),
            pk_val: Some("1".into()),
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Update {
                col: "name".into(),
                old_val: Some("first".into()),
                new_val: Some("O'Brien".into()),
            },
        };
        let mut bad = change.clone();
        bad.pk_val = Some("99".into());
        assert!(adapter
            .commit_staged_changes(&[change.clone(), bad])
            .await
            .is_err());
        assert_eq!(
            adapter
                .execute_sql("SELECT name FROM items WHERE id=1", false)
                .await?
                .rows
                .cell(0, 0),
            Some("first")
        );
        assert_eq!(adapter.commit_staged_changes(&[change]).await?, 1);
        assert_eq!(
            adapter
                .execute_sql("SELECT name FROM items WHERE id=1", false)
                .await?
                .rows
                .cell(0, 0),
            Some("O'Brien")
        );
        Ok(())
    }

    #[tokio::test]
    async fn read_only_files_and_missing_paths() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("original.db");
        let uri = format!("sqlite://{}", path.display());
        let cfg = ConnectionConfig::from_uri(&uri)?;
        let adapter = create_adapter(cfg)?;
        assert!(adapter.test_connection().await.is_err());
        assert!(!path.exists());
        Connection::open(&path)?.execute("CREATE TABLE t(id INTEGER PRIMARY KEY)", [])?;
        let locked = create_adapter(ConnectionConfig::from_uri(&format!("{uri}?mode=ro"))?)?;
        for (adapter, read_override) in [(&locked, false), (&adapter, true)] {
            assert!(adapter
                .execute_sql("SELECT count(*) FROM t", read_override)
                .await
                .is_ok());
            assert!(adapter
                .execute_sql(
                    "WITH v AS (SELECT 1) INSERT INTO t SELECT * FROM v",
                    read_override
                )
                .await
                .is_err());
            assert!(adapter
                .execute_sql("SELECT 1; DELETE FROM t", read_override)
                .await
                .is_err());
            assert!(adapter
                .execute_sql("PRAGMA user_version = 2", read_override)
                .await
                .is_err());
        }
        assert!(locked.get_table_structure("main", "t").await?.columns[0].is_pk);
        let other = dir.path().join("other.db");
        assert!(locked
            .execute_sql(&format!("ATTACH '{}' AS other", other.display()), false)
            .await
            .is_err());
        assert!(!other.exists());
        assert!(ConnectionConfig::from_uri("sqlite://remote/path.db").is_err());
        assert!(ConnectionConfig::from_uri("sqlite:relative.db").is_err());
        Ok(())
    }

    #[tokio::test]
    async fn concurrent_operations_share_only_the_workspace_handle() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("concurrent.db");
        Connection::open(&path)?;
        let cfg = ConnectionConfig::from_uri(&format!("sqlite://{}", path.display()))?;
        let adapter = SqliteAdapter::new(cfg)?;
        adapter
            .execute_sql("CREATE TEMP TABLE counter(value INT)", false)
            .await?;
        adapter.execute_sql("BEGIN", false).await?;

        futures_util::future::try_join_all((1..=16).map(|value| {
            let adapter = &adapter;
            async move {
                adapter
                    .execute_sql(&format!("INSERT INTO temp.counter VALUES ({value})"), false)
                    .await
            }
        }))
        .await?;
        assert_eq!(
            adapter
                .execute_sql("SELECT sum(value) FROM temp.counter", false)
                .await?
                .rows
                .cell(0, 0),
            Some("136"),
        );
        assert!(adapter
            .execute_sql("SELECT * FROM temp.counter", true)
            .await
            .is_err());
        adapter.execute_sql("ROLLBACK", false).await?;
        assert_eq!(
            adapter
                .execute_sql("SELECT count(*) FROM temp.counter", false)
                .await?
                .rows
                .cell(0, 0),
            Some("0"),
        );
        Ok(())
    }

    #[tokio::test]
    async fn pagination_three_pages_without_duplicates_for_pk_keyless_and_views() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("paging.db");
        Connection::open(&path)?;
        let url = url::Url::from_file_path(&path)
            .unwrap()
            .to_string()
            .replacen("file:", "sqlite:", 1);
        let adapter = create_adapter(ConnectionConfig::from_uri(&url)?)?;

        adapter
            .execute_sql(
                "CREATE TABLE orders(id INTEGER PRIMARY KEY, status TEXT, amount INT);
                 CREATE TABLE events(kind TEXT, seq INT);
                 CREATE VIEW v_events AS SELECT kind, seq FROM events;",
                false,
            )
            .await?;
        for i in 1..=9 {
            adapter
                .execute_sql(
                    &format!("INSERT INTO orders VALUES({i}, 'open', {});", i * 10),
                    false,
                )
                .await?;
            adapter
                .execute_sql(&format!("INSERT INTO events VALUES('click', {i});"), false)
                .await?;
        }

        // 1. Primary-key table: 3 pages with no sort_col and with tied sort_col.
        let orders_cols = adapter.get_table_structure("main", "orders").await?.columns;
        for sort_col in [None, Some("status".to_string())] {
            let mut seen_pks = Vec::new();
            for page_idx in 0..3 {
                let page = adapter
                    .query_table_page(
                        &TableDataQuery {
                            schema: "main".into(),
                            table: "orders".into(),
                            where_clause: None,
                            sort_col: sort_col.clone(),
                            sort_asc: true,
                            limit: 3,
                            offset: page_idx * 3,
                        },
                        &orders_cols,
                    )
                    .await?;
                assert_eq!(page.rows.len(), 3);
                assert_eq!(page.has_more, page_idx < 2);
                for row in page.rows.iter() {
                    seen_pks.push(row.cell(0).unwrap().to_owned());
                }
            }
            assert_eq!(seen_pks, ["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
        }

        // 2. Keyless table (no PK) falls back to _rowid_ across 3 pages.
        let events_cols = adapter.get_table_structure("main", "events").await?.columns;
        assert!(events_cols.iter().all(|c| !c.is_pk));
        let mut seen_seqs = Vec::new();
        for page_idx in 0..3 {
            let page = adapter
                .query_table_page(
                    &TableDataQuery {
                        schema: "main".into(),
                        table: "events".into(),
                        where_clause: None,
                        sort_col: Some("kind".into()),
                        sort_asc: true,
                        limit: 3,
                        offset: page_idx * 3,
                    },
                    &events_cols,
                )
                .await?;
            assert_eq!(page.rows.len(), 3);
            for row in page.rows.iter() {
                seen_seqs.push(row.cell(1).unwrap().to_owned());
            }
        }
        assert_eq!(seen_seqs, ["1", "2", "3", "4", "5", "6", "7", "8", "9"]);

        // 3. View (no PK, no _rowid_) falls back to all columns cleanly.
        let view_cols = adapter.get_table_structure("main", "v_events").await?.columns;
        let mut seen_view_seqs = Vec::new();
        for page_idx in 0..3 {
            let page = adapter
                .query_table_page(
                    &TableDataQuery {
                        schema: "main".into(),
                        table: "v_events".into(),
                        where_clause: None,
                        sort_col: None,
                        sort_asc: true,
                        limit: 3,
                        offset: page_idx * 3,
                    },
                    &view_cols,
                )
                .await?;
            assert_eq!(page.rows.len(), 3);
            for row in page.rows.iter() {
                seen_view_seqs.push(row.cell(1).unwrap().to_owned());
            }
        }
        assert_eq!(seen_view_seqs, ["1", "2", "3", "4", "5", "6", "7", "8", "9"]);
        Ok(())
    }
