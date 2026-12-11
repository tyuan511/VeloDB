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
            "list_object_storages",
            "s3_list",
            "s3_read",
            "s3_write",
            "s3_metadata",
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

    async fn spawn_mock_s3_mcp_server() -> (
        String,
        Arc<std::sync::Mutex<std::collections::HashMap<String, Vec<u8>>>>,
    ) {
        use std::collections::HashMap;
        use std::sync::Mutex;
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        use tokio::net::TcpListener;

        let objects: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::from([
            ("app/hello.txt".to_string(), b"hello-s3-mcp".to_vec()),
        ])));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let store = objects.clone();

        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let store = store.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let header_end;
                    loop {
                        let n = stream.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let content_len = head
                        .lines()
                        .find_map(|line| {
                            let (k, v) = line.split_once(':')?;
                            k.trim()
                                .eq_ignore_ascii_case("content-length")
                                .then(|| v.trim().parse::<usize>().ok())
                                .flatten()
                        })
                        .unwrap_or(0);
                    while buf.len() < header_end + content_len {
                        let n = stream.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let req_body = &buf[header_end..header_end + content_len.min(buf.len() - header_end)];
                    let first_line = head.lines().next().unwrap_or("");
                    let mut parts = first_line.split_whitespace();
                    let method = parts.next().unwrap_or("GET");
                    let raw_target = parts.next().unwrap_or("/");
                    let (path, query) = raw_target.split_once('?').unwrap_or((raw_target, ""));
                    let key = path.trim_start_matches('/').strip_prefix("logs-prod/").unwrap_or("");

                    if method == "GET" && query.contains("list-type=2") {
                        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult>
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>tok-2</NextContinuationToken>
  <CommonPrefixes><Prefix>app/sub/</Prefix></CommonPrefixes>
  <Contents>
    <Key>app/hello.txt</Key>
    <Size>12</Size>
    <ETag>"etag-hello"</ETag>
  </Contents>
</ListBucketResult>"#;
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\n\r\n{}",
                            xml.len(),
                            xml
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                    } else if method == "HEAD" {
                        let len = store.lock().unwrap().get(key).map(|v| v.len()).unwrap_or(0);
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {len}\r\nETag: \"etag-hello\"\r\nx-amz-storage-class: STANDARD\r\nx-amz-meta-owner: qa\r\n\r\n"
                        );
                        let _ = stream.write_all(resp.as_bytes()).await;
                    } else if method == "PUT" {
                        store.lock().unwrap().insert(key.to_string(), req_body.to_vec());
                        let _ = stream
                            .write_all(b"HTTP/1.1 200 OK\r\nETag: \"etag-put\"\r\nContent-Length: 0\r\n\r\n")
                            .await;
                    } else if method == "GET" {
                        let bytes = store.lock().unwrap().get(key).cloned().unwrap_or_default();
                        let header = format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
                            bytes.len()
                        );
                        let _ = stream.write_all(header.as_bytes()).await;
                        let _ = stream.write_all(&bytes).await;
                    }
                });
            }
        });

        (format!("http://{addr}"), objects)
    }

    #[tokio::test]
    async fn s3_mcp_lists_reads_writes_metadata_and_enforces_read_only_and_mcp_allowed() {
        let (endpoint, objects) = spawn_mock_s3_mcp_server().await;
        let s3_rw = ObjectStorageConfig {
            id: "s3-rw".into(),
            name: "prod-logs".into(),
            provider: ObjectStorageProvider::Minio,
            endpoint: endpoint.clone(),
            region: "us-east-1".into(),
            bucket: "logs-prod".into(),
            prefix: "app".into(),
            access_key_id: "AKIA_TEST_KEY".into(),
            secret_access_key: "SECRET_TEST_KEY".into(),
            session_token: Some("TOKEN_TEST".into()),
            force_path_style: true,
            mcp_allowed: true,
            read_only: false,
            ..ObjectStorageConfig::default()
        };
        let mut s3_ro = s3_rw.clone();
        s3_ro.id = "s3-ro".into();
        s3_ro.name = "ro-logs".into();
        s3_ro.read_only = true;

        let mut s3_blocked = s3_rw.clone();
        s3_blocked.id = "s3-blocked".into();
        s3_blocked.mcp_allowed = false;

        let mut session = McpSession::new(None, false, false);
        session.object_storage_override = Some(vec![s3_rw.clone(), s3_ro.clone(), s3_blocked]);

        let listed = session.call(Tool::ListObjectStorages, &json!({})).await.unwrap();
        let raw = serde_json::to_string(&listed).unwrap();
        assert!(!raw.contains("AKIA_TEST_KEY"));
        assert!(!raw.contains("SECRET_TEST_KEY"));
        assert!(!raw.contains("TOKEN_TEST"));
        assert_eq!(listed.as_array().unwrap().len(), 2);

        let page = session
            .call(Tool::S3List, &json!({ "storage_id": "s3-rw" }))
            .await
            .unwrap();
        assert_eq!(page["path"], "/app");
        assert_eq!(page["next_cursor"], "tok-2");
        assert_eq!(page["entries"].as_array().unwrap().len(), 2);

        let meta = session
            .call(Tool::S3Metadata, &json!({ "storage_id": "s3-rw", "path": "/app/hello.txt" }))
            .await
            .unwrap();
        assert_eq!(meta["metadata"]["content_type"], "text/plain");
        assert_eq!(meta["metadata"]["storage_class"], "STANDARD");
        assert_eq!(meta["metadata"]["custom"][0][0], "owner");

        let read_utf8 = session
            .call(Tool::S3Read, &json!({ "storage_id": "s3-rw", "path": "/app/hello.txt" }))
            .await
            .unwrap();
        assert_eq!(read_utf8["encoding"], "utf8");
        assert_eq!(read_utf8["content"], "hello-s3-mcp");

        session
            .call(
                Tool::S3Write,
                &json!({
                    "storage_id": "s3-rw",
                    "path": "/app/out.txt",
                    "content": "saved-from-mcp"
                }),
            )
            .await
            .unwrap();
        assert_eq!(
            objects.lock().unwrap().get("app/out.txt").unwrap(),
            b"saved-from-mcp"
        );

        let ro_err = session
            .call(
                Tool::S3Write,
                &json!({
                    "storage_id": "s3-ro",
                    "path": "/app/denied.txt",
                    "content": "nope"
                }),
            )
            .await
            .unwrap_err();
        assert!(ro_err.to_string().contains("read-only"));

        let blocked_err = session
            .call(Tool::S3List, &json!({ "storage_id": "s3-blocked" }))
            .await
            .unwrap_err();
        assert!(blocked_err.to_string().contains("MCP access is disabled"));

        let mut ro_session = McpSession::new(None, false, true);
        ro_session.object_storage_override = Some(vec![s3_rw]);
        let session_ro_err = ro_session
            .call(
                Tool::S3Write,
                &json!({
                    "storage_id": "s3-rw",
                    "path": "/app/denied.txt",
                    "content": "nope"
                }),
            )
            .await
            .unwrap_err();
        assert!(session_ro_err.to_string().contains("--read-only"));
    }
