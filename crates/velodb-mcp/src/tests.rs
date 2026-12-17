use super::*;
use super::session::{filter_mcp_connections, McpSession, Tool};
use velodb_core::ConnectionConfig;
use velodb_drivers::create_adapter;

    
    #[tokio::test]
    async fn pinned_clients_only_discover_the_original_database_without_credentials() {
        let mut config = ConnectionConfig::from_uri("postgres://reader@localhost/example").unwrap();
        config.id = "saved".into();
        config.password = "fixture".into();
        let mut session = McpSession {
            active: Some(create_adapter(config).unwrap()),
            pinned: true,
            read_only: true,
            check_settings_read_only: false,
            client_name: None,
            approval_socket: crate::approval::default_approval_socket_path(),
        };
        let listed = session
            .call(Tool::ListConnections, &json!({}))
            .await
            .unwrap();
        assert_eq!(
            listed,
            json!([{"connection_id":"saved", "name":"example@localhost",
            "driver":"postgres","database":"example","read_only":true}])
        );
        assert_eq!(
            session
                .call(Tool::ListDatabases, &json!({"connection_id":"saved"}))
                .await
                .unwrap(),
            json!(["example"])
        );
        for args in [
            json!({"connection_id":"other"}),
            json!({"connection_id":"saved","database":"other"}),
        ] {
            assert!(session.call(Tool::ConnectDatabase, &args).await.is_err());
        }
    }

    #[tokio::test]
    async fn sqlite_mcp_uses_the_saved_file_and_main_schema() -> anyhow::Result<()> {
        let file = tempfile::NamedTempFile::new()?;
        rusqlite::Connection::open(file.path())?.execute("CREATE TABLE notes(id INTEGER PRIMARY KEY)", [])?;
        let cfg = ConnectionConfig::from_uri(&format!("sqlite://{}", file.path().display()))?;
        let id = cfg.id.clone();
        let mut session = McpSession {
            active: Some(create_adapter(cfg)?),
            pinned: true,
            read_only: true,
            check_settings_read_only: false,
            client_name: None,
            approval_socket: crate::approval::default_approval_socket_path(),
        };
        session.call(Tool::ConnectDatabase, &json!({"connection_id": id})).await?;
        assert_eq!(session.call(Tool::ListSchemas, &json!({})).await?, json!(["main"]));
        assert_eq!(session.call(Tool::DescribeTable, &json!({"table":"notes"})).await?["schema"], "main");
        let found = session.call(Tool::SearchObjects, &json!({"query":"not"})).await?;
        assert_eq!(found.as_array().unwrap().len(), 1);
        assert_eq!(found[0]["name"], "notes");
        assert_eq!(session.call(Tool::RunReadQuery, &json!({"sql":"SELECT count(*) FROM notes"})).await?["rows"], json!([["0"]]));
        assert!(session.call(Tool::RunReadQuery, &json!({"sql":"INSERT INTO notes DEFAULT VALUES"})).await.is_err());
        assert!(session.call(Tool::ConnectDatabase, &json!({"connection_id":id, "database":"/other.db"})).await.is_err());
        Ok(())
    }

    #[tokio::test]
    async fn a_new_session_can_discover_tools_before_selecting_a_database() {
        let mut session = McpSession {
            active: None,
            pinned: false,
            read_only: true,
            check_settings_read_only: false,
            client_name: None,
            approval_socket: crate::approval::default_approval_socket_path(),
        };
        let response = handle_request(&mut session, json!(1), "tools/list", None).await;
        let tools = response.result.unwrap()["tools"]
            .as_array()
            .unwrap()
            .clone();
        for name in [
            "list_connections",
            "list_databases",
            "connect_database",
            "search_objects",
            "sample_table_rows",
            "get_server_health",
        ] {
            assert!(tools.iter().any(|tool| tool["name"] == name));
        }
        let error = session
            .call(Tool::RunReadQuery, &json!({"sql":"select 1"}))
            .await
            .unwrap_err();
        assert!(error.to_string().contains("connect_database"));
    }

    #[test]
    fn mcp_allowed_filters_out_disabled_connections() {
        let mut allowed = ConnectionConfig::from_uri("postgres://u@localhost/a").unwrap();
        allowed.mcp_allowed = true;
        let mut blocked = ConnectionConfig::from_uri("postgres://u@localhost/b").unwrap();
        blocked.mcp_allowed = false;
        let visible = filter_mcp_connections(vec![allowed.clone(), blocked]);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].database, "a");
    }

    #[tokio::test]
    async fn sample_table_rows_masks_sensitive_columns_and_truncates_large_cells() -> anyhow::Result<()> {
        let file = tempfile::NamedTempFile::new()?;
        let conn = rusqlite::Connection::open(file.path())?;
        conn.execute(
            "CREATE TABLE users(id INTEGER PRIMARY KEY, email TEXT, phone TEXT, password_hash TEXT, bio TEXT)",
            [],
        )?;
        let long_bio = "x".repeat(300);
        conn.execute(
            "INSERT INTO users(id, email, phone, password_hash, bio) VALUES (1, 'alice@example.com', '13812345678', 's3cr3t', ?1)",
            [&long_bio],
        )?;
        let cfg = ConnectionConfig::from_uri(&format!("sqlite://{}", file.path().display()))?;
        let mut session = McpSession {
            active: Some(create_adapter(cfg)?),
            pinned: true,
            read_only: true,
            check_settings_read_only: false,
            client_name: None,
            approval_socket: crate::approval::default_approval_socket_path(),
        };
        let sampled = session
            .call(
                Tool::SampleTableRows,
                &json!({"table": "users", "limit": 5, "max_cell_chars": 50}),
            )
            .await?;
        assert_eq!(sampled["sampled_rows"], 1);
        assert_eq!(sampled["truncated_cells"], 1);
        let row = sampled["rows"][0].as_array().unwrap();
        assert_eq!(row[1], "a***@example.com");
        assert_eq!(row[2], "138****5678");
        assert_eq!(row[3], "[REDACTED]");
        assert!(row[4].as_str().unwrap().contains("[truncated, 300 bytes total]"));
        Ok(())
    }

    #[tokio::test]
    async fn write_queries_require_manual_approval_and_reads_bypass_prompt() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let db_path = dir.path().join("approval.db");
        rusqlite::Connection::open(&db_path)?
            .execute("CREATE TABLE items(id INTEGER PRIMARY KEY, name TEXT)", [])?;
        let cfg = ConnectionConfig::from_uri(&format!("sqlite://{}", db_path.display()))?;

        let sock_path = dir.path().join("mcp-approval-test.sock");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let monitor = crate::approval::McpApprovalMonitor::new(Some(tx));
        let srv = Arc::clone(&monitor);
        let sock_srv = sock_path.clone();
        std::thread::spawn(move || srv.serve(&sock_srv));
        for _ in 0..40 {
            if sock_path.exists() {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }

        let mut session = McpSession {
            active: Some(create_adapter(cfg)?),
            pinned: true,
            read_only: false,
            check_settings_read_only: false,
            client_name: Some("Claude Code".to_string()),
            approval_socket: sock_path,
        };

        // Read queries never prompt for approval.
        let count_res = session
            .call(Tool::RunReadQuery, &json!({"sql": "SELECT count(*) FROM items"}))
            .await?;
        assert_eq!(count_res["rows"], json!([["0"]]));
        assert!(rx.try_recv().is_err());

        // Deny path: write is NOT executed.
        let mon_deny = Arc::clone(&monitor);
        let deny_task = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                if let crate::approval::McpApprovalEvent::Requested(req) = ev {
                    assert_eq!(req.client, "Claude Code");
                    assert!(req.sql.contains("INSERT INTO items"));
                    mon_deny.resolve_approval(req.id, false);
                    return Some((rx, req.id));
                }
            }
            None
        });
        let deny_err = session
            .call(
                Tool::RunWriteQuery,
                &json!({"sql": "INSERT INTO items(id, name) VALUES (1, 'denied')"}),
            )
            .await
            .unwrap_err();
        assert!(deny_err.to_string().contains("denied"));
        let (mut rx, _) = deny_task.await?.unwrap();
        let after_deny = session
            .call(Tool::RunReadQuery, &json!({"sql": "SELECT count(*) FROM items"}))
            .await?;
        assert_eq!(after_deny["rows"], json!([["0"]]));

        // Approve path: write executes only after approval.
        let mon_approve = Arc::clone(&monitor);
        let approve_task = tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                if let crate::approval::McpApprovalEvent::Requested(req) = ev {
                    mon_approve.resolve_approval(req.id, true);
                    break;
                }
            }
        });
        session
            .call(
                Tool::RunWriteQuery,
                &json!({"sql": "INSERT INTO items(id, name) VALUES (1, 'approved')"}),
            )
            .await?;
        approve_task.await?;
        let after_approve = session
            .call(Tool::RunReadQuery, &json!({"sql": "SELECT name FROM items WHERE id = 1"}))
            .await?;
        assert_eq!(after_approve["rows"], json!([["approved"]]));
        Ok(())
    }
