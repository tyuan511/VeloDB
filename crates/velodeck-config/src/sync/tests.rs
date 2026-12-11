use super::*;
use super::s3::{build_s3_object_url, sign_s3_headers};
use super::webdav::build_webdav_urls;
use reqwest::header::AUTHORIZATION;
use reqwest::Method;

    use velodeck_core::{DbDriver, SslMode};
    use chrono::TimeZone;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn sample_conn(id: &str, name: &str, host: &str) -> ConnectionConfig {
        ConnectionConfig {
            id: id.to_string(),
            driver: DbDriver::Postgres,
            name: name.to_string(),
            env: "local".to_string(),
            label: "本地".to_string(),
            color: "#3b82f6".to_string(),
            host: host.to_string(),
            port: 5432,
            database: "postgres".to_string(),
            username: "postgres".to_string(),
            password: "secret".to_string(),
            file_path: None,
            driver_uri: None,
            ssl_mode: SslMode::Prefer,
            ssh: None,
            read_only: false,
            mcp_allowed: true,
            group: None,
            pinned: false,
        }
    }

    #[test]
    fn s3_url_path_style_and_virtual_hosted() {
        let mut cfg = S3SyncConfig {
            endpoint: "http://127.0.0.1:9000".into(),
            region: "us-east-1".into(),
            bucket: "my-bucket".into(),
            access_key_id: "ak".into(),
            secret_access_key: "sk".into(),
            session_token: String::new(),
            object_key: "velodb/config sync.json".into(),
            path_style: true,
        };
        let (url, uri) = build_s3_object_url(&cfg).unwrap();
        assert_eq!(url.as_str(), "http://127.0.0.1:9000/my-bucket/velodb/config%20sync.json");
        assert_eq!(uri, "/my-bucket/velodb/config%20sync.json");

        cfg.endpoint = "https://s3.us-east-1.amazonaws.com".into();
        cfg.path_style = false;
        let (url, uri) = build_s3_object_url(&cfg).unwrap();
        assert_eq!(
            url.as_str(),
            "https://my-bucket.s3.us-east-1.amazonaws.com/velodb/config%20sync.json"
        );
        assert_eq!(uri, "/velodb/config%20sync.json");
    }

    #[test]
    fn s3_sigv4_headers_are_deterministic() {
        let cfg = S3SyncConfig {
            endpoint: "https://s3.amazonaws.com".into(),
            region: "us-east-1".into(),
            bucket: "examplebucket".into(),
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            session_token: String::new(),
            object_key: "test.txt".into(),
            path_style: false,
        };
        let (url, uri) = build_s3_object_url(&cfg).unwrap();
        let now = Utc.with_ymd_and_hms(2013, 5, 24, 0, 0, 0).unwrap();
        let headers = sign_s3_headers(&Method::GET, &url, &uri, &[], &cfg, now).unwrap();
        let auth = headers.get(AUTHORIZATION).unwrap().to_str().unwrap();
        assert!(auth.starts_with(
            "AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request, SignedHeaders=host;x-amz-content-sha256;x-amz-date, Signature="
        ));
        assert_eq!(
            headers.get("x-amz-content-sha256").unwrap().to_str().unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn webdav_urls_include_parent_dirs() {
        let cfg = WebDavSyncConfig {
            endpoint: "https://dav.example.com/dav".into(),
            username: "u".into(),
            password: "p".into(),
            remote_path: "/velodb/sub/config-sync.json".into(),
        };
        let (base, parents, file) = build_webdav_urls(&cfg).unwrap();
        assert_eq!(base.as_str(), "https://dav.example.com/dav/");
        assert_eq!(parents.len(), 2);
        assert_eq!(parents[0].as_str(), "https://dav.example.com/dav/velodb/");
        assert_eq!(parents[1].as_str(), "https://dav.example.com/dav/velodb/sub/");
        assert_eq!(
            file.as_str(),
            "https://dav.example.com/dav/velodb/sub/config-sync.json"
        );
    }

    #[test]
    fn merge_vs_overwrite_connections() {
        let local = vec![
            sample_conn("c1", "local_v1", "127.0.0.1"),
            sample_conn("c2", "local_only", "10.0.0.2"),
        ];
        let remote = vec![
            sample_conn("c1", "remote_v2", "192.168.1.10"),
            sample_conn("c3", "remote_new", "192.168.1.20"),
        ];

        let merged = merge_connections(&local, &remote, SyncPullStrategy::Merge);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].name, "remote_v2");
        assert_eq!(merged[1].id, "c3");
        assert_eq!(merged[2].id, "c2");

        let overwritten = merge_connections(&local, &remote, SyncPullStrategy::Overwrite);
        assert_eq!(overwritten.len(), 2);
        assert_eq!(overwritten[0].id, "c1");
        assert_eq!(overwritten[1].id, "c3");
    }

    async fn spawn_mock_server() -> (String, tokio::task::JoinHandle<()>) {
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let store = store.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 4096];
                    // Read headers
                    let header_end;
                    loop {
                        let n = socket.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let header_str = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let mut lines = header_str.lines();
                    let req_line = lines.next().unwrap_or("");
                    let mut parts = req_line.split_whitespace();
                    let method = parts.next().unwrap_or("GET").to_string();
                    let path = parts.next().unwrap_or("/").to_string();
                    let mut content_len = 0usize;
                    for line in lines {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.eq_ignore_ascii_case("content-length") {
                                content_len = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    let mut body = buf[header_end..].to_vec();
                    while body.len() < content_len {
                        let n = socket.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        body.extend_from_slice(&tmp[..n]);
                    }
                    body.truncate(content_len);

                    let (status, resp_body) = match method.as_str() {
                        "PROPFIND" => ("207 Multi-Status", Vec::new()),
                        "MKCOL" => ("201 Created", Vec::new()),
                        "PUT" => {
                            store.lock().unwrap().insert(path, body);
                            ("200 OK", Vec::new())
                        }
                        "HEAD" => {
                            if store.lock().unwrap().contains_key(&path) {
                                ("200 OK", Vec::new())
                            } else {
                                ("404 Not Found", Vec::new())
                            }
                        }
                        "GET" => {
                            if let Some(data) = store.lock().unwrap().get(&path).cloned() {
                                ("200 OK", data)
                            } else {
                                ("404 Not Found", Vec::new())
                            }
                        }
                        _ => ("405 Method Not Allowed", Vec::new()),
                    };

                    let resp_head = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        resp_body.len()
                    );
                    let _ = socket.write_all(resp_head.as_bytes()).await;
                    let _ = socket.write_all(&resp_body).await;
                });
            }
        });

        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn end_to_end_s3_and_webdav_roundtrip() {
        let (base_url, handle) = spawn_mock_server().await;

        let mut settings = AppSettings::default();
        settings.theme = "dark".into();
        settings.default_limit = 500;
        let conns = vec![sample_conn("c1", "prod_pg", "db.example.com")];
        let mut favs = HashSet::new();
        favs.insert("c1::postgres::public::users".to_string());
        let snapshot = SyncSnapshot::build(
            "dev-test".into(),
            settings,
            conns,
            Some(vec![SqlSnippet {
                id: "s1".into(),
                name: "Ping".into(),
                sql: "SELECT 1;".into(),
            }]),
            Some(&favs),
        );

        // 1. S3 roundtrip
        let s3_cfg = SyncConfig {
            enabled: true,
            provider: SyncProvider::S3,
            s3: S3SyncConfig {
                endpoint: base_url.clone(),
                region: "us-east-1".into(),
                bucket: "velodb-sync".into(),
                access_key_id: "test-ak".into(),
                secret_access_key: "test-sk".into(),
                session_token: String::new(),
                object_key: "velodb/config.json".into(),
                path_style: true,
            },
            ..Default::default()
        };
        let test_before = test_sync_connection(&s3_cfg).await.unwrap();
        assert!(!test_before.remote_exists);
        assert!(pull_snapshot(&s3_cfg).await.unwrap().is_none());
        push_snapshot(&s3_cfg, &snapshot).await.unwrap();
        let test_after = test_sync_connection(&s3_cfg).await.unwrap();
        assert!(test_after.remote_exists);
        let pulled = pull_snapshot(&s3_cfg).await.unwrap().unwrap();
        assert_eq!(pulled.settings.theme, "dark");
        assert_eq!(pulled.settings.default_limit, 500);
        assert_eq!(pulled.connections.len(), 1);
        assert_eq!(pulled.connections[0].host, "db.example.com");

        // 2. WebDAV roundtrip
        let dav_cfg = SyncConfig {
            enabled: true,
            provider: SyncProvider::WebDav,
            webdav: WebDavSyncConfig {
                endpoint: format!("{base_url}/dav"),
                username: "alice".into(),
                password: "secret".into(),
                remote_path: "velodb/sync.json".into(),
            },
            ..Default::default()
        };
        let dav_test_before = test_sync_connection(&dav_cfg).await.unwrap();
        assert!(!dav_test_before.remote_exists);
        push_snapshot(&dav_cfg, &snapshot).await.unwrap();
        let dav_test_after = test_sync_connection(&dav_cfg).await.unwrap();
        assert!(dav_test_after.remote_exists);
        let dav_pulled = pull_snapshot(&dav_cfg).await.unwrap().unwrap();
        assert_eq!(dav_pulled.connections[0].name, "prod_pg");
        assert_eq!(dav_pulled.snippets.unwrap().len(), 1);

        handle.abort();
    }

    #[test]
    fn sync_v2_roundtrips_all_resources_and_deserializes_v1_payloads() {
        let v1_json = serde_json::json!({
            "schema_version": 1,
            "updated_at": "2026-12-01T00:00:00Z",
            "device_id": "dev-old",
            "device_name": "Legacy",
            "settings": AppSettings::default(),
            "connections": [sample_conn("c1", "legacy_db", "localhost")],
            "snippets": null,
            "favorites": null,
            "connection_groups": ["Prod"]
        });
        let parsed_v1: SyncSnapshot = serde_json::from_value(v1_json).unwrap();
        assert_eq!(parsed_v1.schema_version, 1);
        assert!(parsed_v1.ssh_resources.is_none());
        assert!(parsed_v1.object_storage_resources.is_none());

        let ssh = SshResourceConfig {
            id: "ssh-1".into(),
            name: "bastion".into(),
            address: "10.0.0.5".into(),
            password: "ssh-secret".into(),
            ..SshResourceConfig::default()
        };
        let s3 = ObjectStorageConfig {
            id: "s3-1".into(),
            name: "logs".into(),
            bucket: "prod-logs".into(),
            access_key_id: "AKIA".into(),
            secret_access_key: "s3-secret".into(),
            session_token: Some("tok".into()),
            ..ObjectStorageConfig::default()
        };
        let snip = ShellSnippet {
            id: "sh-1".into(),
            name: "disk".into(),
            command: "df -h".into(),
            group: String::new(),
            tags: Vec::new(),
            auto_enter: true,
        };
        let tun = PortForwardRule {
            id: "tun-1".into(),
            name: "pg".into(),
            resource_id: "ssh-1".into(),
            kind: velodeck_core::resource::TunnelKind::Local,
            bind_address: "127.0.0.1".into(),
            bind_port: 15432,
            target_host: "127.0.0.1".into(),
            target_port: 5432,
        };

        let snap = SyncSnapshot::build(
            "dev-2".into(),
            AppSettings::default(),
            vec![sample_conn("c1", "db", "db.internal")],
            None,
            None,
        )
        .with_ssh_resources(vec![ssh])
        .with_object_storage_resources(vec![s3])
        .with_shell_snippets(vec![snip])
        .with_port_forwards(vec![tun])
        .with_resource_groups(vec!["Prod".into()]);

        let serialized = serde_json::to_string(&snap).unwrap();
        let roundtrip: SyncSnapshot = serde_json::from_str(&serialized).unwrap();
        assert_eq!(roundtrip.schema_version, SYNC_SCHEMA_VERSION);
        assert_eq!(roundtrip.ssh_resources.unwrap().len(), 1);
        assert_eq!(roundtrip.object_storage_resources.unwrap().len(), 1);
        assert_eq!(roundtrip.shell_snippets.unwrap().len(), 1);
        assert_eq!(roundtrip.port_forwards.unwrap().len(), 1);
        assert_eq!(roundtrip.resource_groups.unwrap(), vec!["Prod".to_string()]);
    }

    #[test]
    fn strip_secrets_and_merge_preserves_local_credentials() {
        let local_conn = sample_conn("c1", "prod_local", "db.prod");
        let local_ssh = SshResourceConfig {
            id: "ssh-1".into(),
            name: "bastion".into(),
            password: "ssh-local-pw".into(),
            passphrase: "ssh-local-pp".into(),
            jump_relay_password: "relay-local-pw".into(),
            ..SshResourceConfig::default()
        };
        let local_s3 = ObjectStorageConfig {
            id: "s3-1".into(),
            name: "bucket".into(),
            secret_access_key: "local-sk".into(),
            session_token: Some("local-tok".into()),
            ..ObjectStorageConfig::default()
        };

        let stripped = SyncSnapshot::build(
            "dev-2".into(),
            AppSettings::default(),
            vec![local_conn.clone()],
            None,
            None,
        )
        .with_ssh_resources(vec![local_ssh.clone()])
        .with_object_storage_resources(vec![local_s3.clone()])
        .strip_secrets();

        assert!(stripped.connections[0].password.is_empty());
        assert!(stripped.ssh_resources.as_ref().unwrap()[0].password.is_empty());
        assert!(stripped.object_storage_resources.as_ref().unwrap()[0]
            .secret_access_key
            .is_empty());

        let merged_conns =
            merge_connections(&[local_conn], &stripped.connections, SyncPullStrategy::Merge);
        assert_eq!(merged_conns[0].password, "secret");

        let merged_ssh = merge_ssh_resources(
            &[local_ssh],
            stripped.ssh_resources.as_ref().unwrap(),
            SyncPullStrategy::Merge,
        );
        assert_eq!(merged_ssh[0].password, "ssh-local-pw");
        assert_eq!(merged_ssh[0].passphrase, "ssh-local-pp");
        assert_eq!(merged_ssh[0].jump_relay_password, "relay-local-pw");

        let merged_s3 = merge_object_storage_resources(
            &[local_s3],
            stripped.object_storage_resources.as_ref().unwrap(),
            SyncPullStrategy::Merge,
        );
        assert_eq!(merged_s3[0].secret_access_key, "local-sk");
        assert_eq!(merged_s3[0].session_token.as_deref(), Some("local-tok"));
    }
