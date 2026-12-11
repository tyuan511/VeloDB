use super::*;
use super::session::{
    check_ssh_write_allowed, filter_mcp_connections, filter_mcp_object_storage,
    filter_mcp_ssh_hosts, McpSession, Tool,
};
use velodeck_core::resource::{ObjectStorageConfig, ObjectStorageProvider};
use velodeck_core::{ConnectionConfig, SshResourceConfig};
use velodeck_drivers::create_adapter;

    
    #[tokio::test]
    async fn pinned_clients_only_discover_the_original_database_without_credentials() {
        let mut config = ConnectionConfig::from_uri("postgres://reader@localhost/example").unwrap();
        config.id = "saved".into();
        config.password = "fixture".into();
        let mut session = McpSession::new(Some(create_adapter(config).unwrap()), true, true);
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
        let mut session = McpSession::new(Some(create_adapter(cfg)?), true, true);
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
        let mut session = McpSession::new(None, false, true);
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
            "list_resources",
            "list_hosts",
            "open_host_session",
            "execute_command",
            "close_host_session",
            "sftp_list",
            "sftp_read",
            "sftp_write",
        ] {
            assert!(tools.iter().any(|tool| tool["name"] == name), "missing tool {name}");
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
        let mut session = McpSession::new(Some(create_adapter(cfg)?), true, true);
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
    async fn ssh_mcp_filters_hosts_enforces_mcp_allowed_and_masks_secrets() {
        let mut db_allowed = ConnectionConfig::from_uri("postgres://u:secret_pw@localhost/prod").unwrap();
        db_allowed.id = "db-1".into();
        db_allowed.name = "prod-db".into();
        db_allowed.mcp_allowed = true;

        let ssh_allowed = SshResourceConfig {
            id: "ssh-1".into(),
            name: "bastion".into(),
            address: "10.0.0.2".into(),
            port: 22,
            username: "ops".into(),
            password: "ssh_secret_password".into(),
            passphrase: "ssh_secret_passphrase".into(),
            mcp_allowed: true,
            ..SshResourceConfig::default()
        };
        let mut ssh_blocked = ssh_allowed.clone();
        ssh_blocked.id = "ssh-blocked".into();
        ssh_blocked.name = "blocked".into();
        ssh_blocked.mcp_allowed = false;

        let visible = filter_mcp_ssh_hosts(vec![ssh_allowed.clone(), ssh_blocked.clone()]);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, "ssh-1");

        let mut session = McpSession::new(None, false, false);
        session.db_connections_override = Some(vec![db_allowed]);
        session.ssh_hosts_override = Some(vec![ssh_allowed, ssh_blocked]);
        session.object_storage_override = Some(Vec::new());

        let all_res = session
            .call(Tool::ListResources, &json!({}))
            .await
            .unwrap();
        let all_text = serde_json::to_string(&all_res).unwrap();
        assert!(!all_text.contains("secret_pw"));
        assert!(!all_text.contains("ssh_secret_password"));
        assert!(!all_text.contains("ssh_secret_passphrase"));
        let arr = all_res.as_array().unwrap();
        assert_eq!(arr.len(), 2);
        assert!(arr.iter().any(|r| r["kind"] == "database" && r["id"] == "db-1"));
        assert!(arr.iter().any(|r| r["kind"] == "ssh" && r["id"] == "ssh-1"));

        let ssh_only = session
            .call(Tool::ListResources, &json!({"kind": "ssh"}))
            .await
            .unwrap();
        assert_eq!(ssh_only.as_array().unwrap().len(), 1);
        assert_eq!(ssh_only[0]["id"], "ssh-1");

        let denied = session
            .call(Tool::OpenHostSession, &json!({"host_id": "ssh-blocked"}))
            .await
            .unwrap_err();
        assert!(denied.to_string().contains("MCP access is disabled"));
    }

    #[test]
    fn ssh_write_guards_block_when_session_or_host_is_read_only() {
        assert!(check_ssh_write_allowed(true, false, "execute_command").is_err());
        assert!(check_ssh_write_allowed(false, true, "execute_command").is_err());
        assert!(check_ssh_write_allowed(true, false, "sftp_write").is_err());
        assert!(check_ssh_write_allowed(false, true, "sftp_write").is_err());
        assert!(check_ssh_write_allowed(false, false, "execute_command").is_ok());
        assert!(check_ssh_write_allowed(false, false, "sftp_write").is_ok());
    }

    #[tokio::test]
    async fn mcp_list_resources_includes_allowed_object_storage_without_secrets() {
        let s3_allowed = ObjectStorageConfig {
            id: "s3-1".into(),
            name: "prod-logs".into(),
            provider: ObjectStorageProvider::CloudflareR2,
            endpoint: "https://acct.r2.cloudflarestorage.com".into(),
            region: "auto".into(),
            bucket: "logs-prod".into(),
            prefix: "app".into(),
            access_key_id: "S3_SECRET_KEY_ID".into(),
            secret_access_key: "S3_SECRET_ACCESS_KEY".into(),
            session_token: Some("S3_SESSION_TOKEN".into()),
            group: Some("Prod".into()),
            mcp_allowed: true,
            ..ObjectStorageConfig::default()
        };
        let mut s3_blocked = s3_allowed.clone();
        s3_blocked.id = "s3-blocked".into();
        s3_blocked.name = "blocked-bucket".into();
        s3_blocked.mcp_allowed = false;

        let visible = filter_mcp_object_storage(vec![s3_allowed.clone(), s3_blocked.clone()]);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, "s3-1");

        let mut session = McpSession::new(None, false, false);
        session.db_connections_override = Some(Vec::new());
        session.ssh_hosts_override = Some(Vec::new());
        session.object_storage_override = Some(vec![s3_allowed, s3_blocked]);

        let all_res = session
            .call(Tool::ListResources, &json!({}))
            .await
            .unwrap();
        let raw_text = serde_json::to_string(&all_res).unwrap();
        assert!(!raw_text.contains("S3_SECRET_KEY_ID"));
        assert!(!raw_text.contains("S3_SECRET_ACCESS_KEY"));
        assert!(!raw_text.contains("S3_SESSION_TOKEN"));

        let s3_only = session
            .call(Tool::ListResources, &json!({"kind": "object_storage"}))
            .await
            .unwrap();
        let arr = s3_only.as_array().unwrap();
        assert_eq!(arr.len(), 1);
        assert_eq!(arr[0]["id"], "s3-1");
        assert_eq!(arr[0]["kind"], "object_storage");
        assert_eq!(arr[0]["bucket"], "logs-prod");
    }
