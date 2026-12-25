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

    #[tokio::test]
    async fn mcp_v2_resources_table_stats_risk_classifier_and_http_transport() -> anyhow::Result<()> {
        use crate::session::{
            classify_write_risk, is_sensitive_col_name_with_custom, parse_db_resource_uri,
            WriteRiskLevel,
        };
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        // Risk classification (including adversarial bypass tests)
        assert_eq!(
            classify_write_risk("INSERT INTO logs(msg) VALUES ('ok')"),
            WriteRiskLevel::SafeWrite
        );
        assert_eq!(
            classify_write_risk("UPDATE users SET active = 1 WHERE id = 42"),
            WriteRiskLevel::SafeWrite
        );
        assert_eq!(
            classify_write_risk("UPDATE users SET active = 1"),
            WriteRiskLevel::HighRiskWrite
        );
        assert_eq!(
            classify_write_risk("DROP TABLE users"),
            WriteRiskLevel::HighRiskWrite
        );
        // Multi-statement smuggling must always be HighRiskWrite
        assert_eq!(
            classify_write_risk("INSERT INTO logs VALUES (1); DROP TABLE users;"),
            WriteRiskLevel::HighRiskWrite
        );
        assert_eq!(
            classify_write_risk("UPDATE users SET a = 1 WHERE id = 1; TRUNCATE users;"),
            WriteRiskLevel::HighRiskWrite
        );
        // Comment/string/identifier WHERE spoofing must be HighRiskWrite
        assert_eq!(
            classify_write_risk("UPDATE users SET bio = 'where'"),
            WriteRiskLevel::HighRiskWrite
        );
        assert_eq!(
            classify_write_risk("UPDATE users SET a = 1 -- WHERE id = 1"),
            WriteRiskLevel::HighRiskWrite
        );
        assert_eq!(
            classify_write_risk("UPDATE users SET \"where\" = 1"),
            WriteRiskLevel::HighRiskWrite
        );
        // DELETE always requires desktop approval (HighRiskWrite)
        assert_eq!(
            classify_write_risk("DELETE FROM users WHERE id = 1"),
            WriteRiskLevel::HighRiskWrite
        );

        // Custom masking
        assert_eq!(
            is_sensitive_col_name_with_custom("monthly_salary", "salary,wechat"),
            Some("custom")
        );
        assert_eq!(
            is_sensitive_col_name_with_custom("order_total", "salary,wechat"),
            None
        );

        // Resource URI parsing
        assert_eq!(
            parse_db_resource_uri("db://conn-1/public/orders"),
            Some(("conn-1".into(), "public".into(), "orders".into()))
        );
        assert_eq!(parse_db_resource_uri("http://invalid"), None);

        // TableStats + resources/list + resources/read + Streamable HTTP roundtrip
        let file = tempfile::NamedTempFile::new()?;
        let conn = rusqlite::Connection::open(file.path())?;
        conn.execute(
            "CREATE TABLE products(id INTEGER PRIMARY KEY, sku TEXT, price REAL)",
            [],
        )?;
        conn.execute("INSERT INTO products VALUES (1, 'SKU-1', 99.5)", [])?;
        drop(conn);

        let mut cfg = ConnectionConfig::from_uri(&format!("sqlite://{}", file.path().display()))?;
        cfg.id = "sqlite-test".to_string();
        let adapter = create_adapter_async(cfg).await?;
        let mut session = McpSession {
            active: Some(adapter),
            pinned: true,
            read_only: false,
            check_settings_read_only: false,
            client_name: Some("TestAgent".into()),
            approval_socket: crate::approval::default_approval_socket_path(),
        };

        // run_read_query must refuse write statements even when session is writable
        let read_write_err = session
            .call(
                Tool::RunReadQuery,
                &json!({"sql": "INSERT INTO products VALUES (2, 'SKU-2', 1.0)"}),
            )
            .await;
        assert!(read_write_err.is_err());

        let stats = session
            .call(Tool::TableStats, &json!({"table": "products"}))
            .await?;
        assert_eq!(stats["column_count"], json!(3));
        assert_eq!(stats["primary_keys"], json!(["id"]));

        let res_list = handle_request(&mut session, json!(2), "resources/list", None).await;
        let uris = res_list.result.unwrap()["resources"].as_array().unwrap().clone();
        assert!(uris.iter().any(|r| r["uri"] == "db://sqlite-test/main/products"));

        let res_read = handle_request(
            &mut session,
            json!(3),
            "resources/read",
            Some(json!({"uri": "db://sqlite-test/main/products"})),
        )
        .await;
        let read_text = res_read.result.unwrap()["contents"][0]["text"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(read_text.contains("products"));

        // Streamable HTTP transport over loopback with Bearer auth + Origin/Host protection
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
        let bound_addr = listener.local_addr()?;
        let port = bound_addr.port();
        let shared = Arc::new(tokio::sync::Mutex::new(session));
        let token = "test-secret-token";
        let server_sess = Arc::clone(&shared);
        tokio::spawn(async move {
            for _ in 0..3 {
                if let Ok((stream, _)) = listener.accept().await {
                    let s = Arc::clone(&server_sess);
                    tokio::spawn(async move {
                        let _ = crate::http::handle_http_connection(stream, s, bound_addr, token).await;
                    });
                }
            }
        });
        let body = r#"{"jsonrpc":"2.0","id":10,"method":"tools/list","params":{}}"#;
        // 1. Missing Bearer token -> 401
        let mut c1 = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
        c1.write_all(
            format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            )
            .as_bytes(),
        )
        .await?;
        let mut r1 = String::new();
        c1.read_to_string(&mut r1).await?;
        assert!(r1.contains("401 Unauthorized"));

        // 2. Cross-origin browser request -> 403
        let mut c2 = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
        c2.write_all(
            format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: https://evil.example\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            )
            .as_bytes(),
        )
        .await?;
        let mut r2 = String::new();
        c2.read_to_string(&mut r2).await?;
        assert!(r2.contains("403 Forbidden"));

        // 3. Valid loopback + Bearer token -> 200 OK
        let mut c3 = tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
        c3.write_all(
            format!(
                "POST /mcp HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            )
            .as_bytes(),
        )
        .await?;
        let mut r3 = String::new();
        c3.read_to_string(&mut r3).await?;
        assert!(r3.contains("200 OK"));
        assert!(r3.contains("table_stats"));
        assert!(!r3.contains("Access-Control-Allow-Origin: *"));
        Ok(())
    }
