use super::*;
use velodb_core::sql_dialect::{
    export_rows, generate_staged_sql, is_explainable_read_only_sql,
    is_postgres_read_only_sql as is_read_only_sql, strip_explain_prefix,
};


    #[tokio::test]
    #[ignore = "requires VELODB_TEST_POSTGRES_URI with temporary table privileges"]
    async fn large_enum_page_and_changed_prepared_result() {
        let uri = std::env::var("VELODB_TEST_POSTGRES_URI").unwrap();
        let adapter = PostgresAdapter::new(ConnectionConfig::from_uri(&uri).unwrap()).unwrap();
        let client = adapter.get_client().await.unwrap();
        client
            .batch_execute(
                "CREATE TEMP TABLE velo_source AS SELECT i FROM generate_series(1, 5001) i;
             CREATE TYPE pg_temp.velo_label AS ENUM ('active');
             CREATE TEMP VIEW velo_page AS SELECT i, 'active'::pg_temp.velo_label AS label,
               repeat('x', 1024) AS payload FROM pg_temp.velo_source;",
            )
            .await
            .unwrap();
        drop(client);

        let q = TableDataQuery {
            schema: "pg_temp".into(),
            table: "velo_page".into(),
            where_clause: None,
            sort_col: None,
            sort_asc: true,
            limit: 5000,
            offset: 0,
        };
        let page = tokio::time::timeout(
            std::time::Duration::from_secs(15),
            adapter.query_table_page(&q, &[]),
        )
        .await
        .expect("a large page must drain even when enum metadata is cold")
        .unwrap();
        assert_eq!(page.rows.len(), 5000);
        assert!(page.has_more);
        assert_eq!(page.rows.cell(4999, 1), Some("active"));
        drop(page);

        let client = adapter.get_client().await.unwrap();
        client
            .batch_execute(
                "DROP VIEW pg_temp.velo_page;
             CREATE TEMP VIEW velo_page AS SELECT 42::oid AS id;",
            )
            .await
            .unwrap();
        drop(client);
        let page = adapter.query_table_page(&q, &[]).await.unwrap();
        assert_eq!(page.rows, [vec![Some("42".to_owned())]]);
        assert!(!page.has_more);

        let client = adapter.get_client().await.unwrap();
        client.batch_execute("DEALLOCATE ALL").await.unwrap();
        drop(client);
        let page = adapter.query_table_page(&q, &[]).await.unwrap();
        assert_eq!(page.rows, [vec![Some("42".to_owned())]]);

        let mut filtered = q;
        filtered.where_clause = Some("id::text = '$1'".into());
        assert!(adapter.query_table_page(&filtered, &[]).await.unwrap().rows.is_empty());
        filtered.where_clause = Some("id = $1".into());
        assert!(adapter.query_table_page(&filtered, &[]).await.is_err());

        let empty = adapter
            .execute_sql("SELECT 1 AS id WHERE false", true)
            .await
            .unwrap();
        assert!(empty.rows.is_empty());
        assert_eq!(empty.columns, ["id"]);
        assert_eq!(empty.column_types, ["int4"]);
    }

    #[tokio::test]
    #[ignore = "requires VELODB_TEST_POSTGRES_URI with temporary table privileges"]
    async fn dedicated_sql_session_and_manual_tx() {
        let uri = std::env::var("VELODB_TEST_POSTGRES_URI").unwrap();
        let adapter = PostgresAdapter::new(ConnectionConfig::from_uri(&uri).unwrap()).unwrap();
        let session = adapter.open_sql_session().await.unwrap();
        assert!(!session.in_transaction());

        // Cross-statement session state (TEMP TABLE)
        session
            .execute_sql("CREATE TEMP TABLE velo_sess_test (id INT PRIMARY KEY, v TEXT)", false)
            .await
            .unwrap();
        session
            .execute_sql("INSERT INTO velo_sess_test VALUES (1, 'init')", false)
            .await
            .unwrap();

        // Explicit begin_tx -> insert -> rollback_tx
        session.begin_tx().await.unwrap();
        assert!(session.in_transaction());
        session
            .execute_sql("INSERT INTO velo_sess_test VALUES (2, 'rolled_back')", false)
            .await
            .unwrap();
        session.rollback_tx().await.unwrap();
        assert!(!session.in_transaction());
        let after_rb = session
            .execute_sql("SELECT count(*)::int FROM velo_sess_test", false)
            .await
            .unwrap();
        assert_eq!(after_rb.rows.cell(0, 0), Some("1"));

        // Explicit begin_tx -> insert -> commit_tx
        session.begin_tx().await.unwrap();
        session
            .execute_sql("INSERT INTO velo_sess_test VALUES (3, 'committed')", false)
            .await
            .unwrap();
        session.commit_tx().await.unwrap();
        assert!(!session.in_transaction());
        let after_cm = session
            .execute_sql("SELECT count(*)::int FROM velo_sess_test", false)
            .await
            .unwrap();
        assert_eq!(after_cm.rows.cell(0, 0), Some("2"));

        // Standalone BEGIN / error inside tx / ROLLBACK via execute_sql
        session.execute_sql("BEGIN;", false).await.unwrap();
        assert!(session.in_transaction());
        assert!(session.execute_sql("SELECT * FROM nonexistent_table_xyz", false).await.is_err());
        assert!(session.in_transaction());
        // Read-only override should still allow ROLLBACK while in_tx
        session.execute_sql("ROLLBACK;", true).await.unwrap();
        assert!(!session.in_transaction());

        // Read-only override blocks writes
        assert!(session
            .execute_sql("INSERT INTO velo_sess_test VALUES (4, 'blocked')", true)
            .await
            .is_err());

        // Cancel active query without deadlocking
        let sess_cancel = Arc::clone(&session);
        let cancel_task = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
            sess_cancel.cancel_active().await.unwrap_or(false)
        });
        let qres = session.execute_sql("SELECT pg_sleep(5)", false).await;
        let cancelled = cancel_task.await.unwrap();
        assert!(cancelled, "cancel_active should succeed");
        assert!(qres.is_err(), "sleeping query should abort when cancelled");
    }

    #[test]
    fn test_uri_parsing_and_adapter_factory() {
        let cfg = ConnectionConfig::from_postgres_uri(
            "postgresql://alice:secret@db.internal:5433/velodb?sslmode=require",
        )
        .unwrap();
        assert_eq!(cfg.driver, DbDriver::Postgres);
        assert_eq!(cfg.host, "db.internal");
        assert_eq!(cfg.port, 5433);
        assert_eq!(cfg.database, "velodb");
        assert_eq!(cfg.username, "alice");
        assert_eq!(cfg.ssl_mode, SslMode::Require);
        assert!(create_adapter(cfg).is_ok());

        assert!(ConnectionConfig::from_uri("unknown://localhost/db").is_err());
    }

    #[test]
    fn test_staged_sql_generation() {
        let changes = vec![
            StagedChange {
                tab_id: String::new(),
                schema: "public".into(),
                table: "users".into(),
                row_idx: 0,
                pk_col: "id".into(),
                pk_val: Some("42".into()),
                extra_pk: Vec::new(),
                kind: StagedChangeKind::Update {
                    col: "plan".into(),
                    old_val: Some("free".into()),
                    new_val: Some("enterprise".into()),
                },
            },
            StagedChange {
                tab_id: String::new(),
                schema: "public".into(),
                table: "order_items".into(),
                row_idx: 1,
                pk_col: "order_id".into(),
                pk_val: Some("10".into()),
                extra_pk: vec![("item_id".into(), Some("3".into()))],
                kind: StagedChangeKind::Delete,
            },
        ];
        let sql = generate_staged_sql(&changes);
        assert!(sql.starts_with("BEGIN;"));
        assert!(sql.contains("UPDATE \"public\".\"users\" SET \"plan\" = 'enterprise' WHERE \"id\" = '42';"));
        assert!(sql.contains("DELETE FROM \"public\".\"order_items\" WHERE \"order_id\" = '10' AND \"item_id\" = '3';"));
        assert!(sql.ends_with("COMMIT;"));
    }

    #[test]
    fn test_export_formats_and_readonly_guard() {
        let cols = vec!["id".into(), "email".into()];
        let rows = vec![vec![Some("1".into()), Some("a@b.com".into())]];
        let csv = export_rows(&cols, &rows, "public", "users", ExportFormat::Csv);
        assert_eq!(csv, "id,email\n1,a@b.com");

        let sql = export_rows(&cols, &rows, "public", "users", ExportFormat::SqlInsert);
        assert_eq!(
            sql,
            "INSERT INTO \"public\".\"users\" (\"id\", \"email\") VALUES ('1', 'a@b.com');"
        );
        let tsv = export_rows(&cols, &rows, "public", "users", ExportFormat::Tsv);
        assert_eq!(tsv, "id\temail\n1\ta@b.com");
        let md = export_rows(&cols, &rows, "public", "users", ExportFormat::Markdown);
        assert_eq!(md, "| id | email |\n| --- | --- |\n| 1 | a@b.com |");
        let ndjson = export_rows(&cols, &rows, "public", "users", ExportFormat::Ndjson);
        let parsed: serde_json::Value = serde_json::from_str(&ndjson).unwrap();
        assert_eq!(parsed["email"], "a@b.com");

        assert!(is_read_only_sql("SELECT * FROM public.users"));
        assert!(is_read_only_sql("/* leading comment */ SELECT 1"));
        assert!(is_read_only_sql("EXPLAIN ANALYZE SELECT 1"));
        assert!(!is_read_only_sql("DELETE FROM public.users"));
        assert!(!is_read_only_sql("WITH d AS (DELETE FROM users RETURNING *) SELECT * FROM d"));
        assert!(is_explainable_read_only_sql("WITH cte AS (SELECT 1) SELECT * FROM cte"));
        assert!(!is_explainable_read_only_sql("SHOW search_path"));
        assert!(!is_explainable_read_only_sql("WITH d AS (DELETE FROM users RETURNING *) SELECT * FROM d"));
        assert_eq!(strip_explain_prefix("/* c */ EXPLAIN (ANALYZE) SELECT 1;"), "SELECT 1");
        assert_eq!(strip_explain_prefix("EXPLAIN QUERY PLAN SELECT 1;"), "SELECT 1");
        assert_eq!(strip_explain_prefix("EXPLAIN FORMAT=JSON SELECT 1"), "SELECT 1");
    }

#[tokio::test]
#[ignore = "requires VELODB_TEST_POSTGRES_URI with CREATE FUNCTION privileges in public"]
async fn lists_regular_functions_on_every_catalog_generation() {
    let uri = std::env::var("VELODB_TEST_POSTGRES_URI").unwrap();
    let adapter = PostgresAdapter::new(ConnectionConfig::from_uri(&uri).unwrap()).unwrap();
    let client = adapter.get_client().await.unwrap();
    client
        .batch_execute(
            "DROP FUNCTION IF EXISTS public.velo_fn() CASCADE;
             DROP FUNCTION IF EXISTS public.velo_win() CASCADE;
             DROP AGGREGATE IF EXISTS public.velo_agg(int) CASCADE;
             CREATE FUNCTION public.velo_fn() RETURNS int LANGUAGE sql AS 'SELECT 1';
             CREATE FUNCTION public.velo_win() RETURNS int LANGUAGE sql WINDOW AS 'SELECT 1';
             CREATE AGGREGATE public.velo_agg(int) (SFUNC = int4pl, STYPE = int);",
        )
        .await
        .unwrap();
    drop(client);

    let objects = adapter.list_schema_objects("public").await.unwrap();
    let functions: Vec<&str> = objects
        .groups
        .get("视图与函数")
        .map(|objs| objs.iter().map(|o| o.name.as_str()).collect())
        .unwrap_or_default();
    assert!(
        functions.contains(&"velo_fn()"),
        "regular function missing from {functions:?}"
    );
    assert!(
        !functions.contains(&"velo_win()") && !functions.contains(&"velo_agg()"),
        "window/aggregate leaked into {functions:?}"
    );

    let client = adapter.get_client().await.unwrap();
    client
        .batch_execute(
            "DROP FUNCTION public.velo_fn() CASCADE;
             DROP FUNCTION public.velo_win() CASCADE;
             DROP AGGREGATE public.velo_agg(int) CASCADE;",
        )
        .await
        .unwrap();
}

#[test]
fn bare_term_search_skips_binary_and_geometric_columns() {
    assert!(is_text_searchable_type("text"));
    assert!(is_text_searchable_type("varchar(255)"));
    assert!(is_text_searchable_type("jsonb"));
    assert!(is_text_searchable_type("integer"));
    assert!(!is_text_searchable_type("bytea"));
    assert!(!is_text_searchable_type("BYTEA"));
    assert!(!is_text_searchable_type(" point "));
    assert!(!is_text_searchable_type("_circle"));
}
