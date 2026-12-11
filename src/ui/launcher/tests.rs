    use super::*;
    use crate::adapter::SslMode;

    fn make_conn(
        id: &str,
        name: &str,
        driver: DbDriver,
        host: &str,
        label: &str,
        group: Option<&str>,
        pinned: bool,
    ) -> ConnectionConfig {
        ConnectionConfig {
            id: id.into(),
            driver,
            name: name.into(),
            env: "custom".into(),
            label: label.into(),
            color: "#3b82f6".into(),
            host: host.into(),
            port: driver.default_port(),
            database: "app".into(),
            username: "root".into(),
            password: String::new(),
            file_path: None,
            driver_uri: None,
            ssl_mode: SslMode::Prefer,
            ssh: None,
            read_only: false,
            mcp_allowed: true,
            group: group.map(str::to_string),
            pinned,
        }
    }

    #[test]
    fn launcher_sections_group_and_pin_connections_cleanly() {
        let conns = vec![
            make_conn("1", "orders-prod", DbDriver::Postgres, "10.0.0.1", "生产", Some("核心业务"), true),
            make_conn("2", "users-prod", DbDriver::Mysql, "10.0.0.2", "生产", Some("核心业务"), false),
            make_conn("3", "analytics", DbDriver::Clickhouse, "10.0.0.3", "数仓", Some("分析"), false),
            make_conn("4", "local-dev", DbDriver::Sqlite, "", "本地", None, false),
        ];
        let groups = vec!["核心业务".to_string(), "空分组".to_string(), "分析".to_string()];

        let all = build_launcher_sections(&conns, &groups, &LauncherGroupFilter::All, None, "");
        let titles: Vec<&str> = all.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, vec!["星标置顶", "核心业务", "分析", "未分组"]);
        assert_eq!(all[0].indices, vec![0]);
        assert_eq!(all[1].indices, vec![0, 1]);
        assert_eq!(all[2].indices, vec![2]);
        assert_eq!(all[3].indices, vec![3]);

        // Specific group view returns flat list without duplicate section heading
        let core = build_launcher_sections(
            &conns,
            &groups,
            &LauncherGroupFilter::Group("核心业务".into()),
            None,
            "",
        );
        assert_eq!(core.len(), 1);
        assert!(core[0].title.is_empty());
        assert_eq!(core[0].indices, vec![0, 1]);

        // Search + driver filter combine cleanly
        let filtered = build_launcher_sections(
            &conns,
            &groups,
            &LauncherGroupFilter::All,
            Some(DbDriver::Mysql),
            "prod",
        );
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].title, "核心业务");
        assert_eq!(filtered[0].indices, vec![1]);
    }

    #[test]
    fn launcher_without_groups_avoids_duplicate_pinned_cards() {
        let conns = vec![
            make_conn("1", "alpha", DbDriver::Postgres, "127.0.0.1", "本地", None, true),
            make_conn("2", "beta", DbDriver::Mysql, "127.0.0.1", "本地", None, false),
        ];
        let sections = build_launcher_sections(&conns, &[], &LauncherGroupFilter::All, None, "");
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].title, "星标置顶");
        assert_eq!(sections[0].indices, vec![0]);
        assert_eq!(sections[1].title, "其他连接");
        assert_eq!(sections[1].indices, vec![1]);
    }

    #[test]
    fn launcher_search_matches_name_host_label_group_and_driver() {
        let conn = make_conn(
            "1",
            "billing-main",
            DbDriver::Postgres,
            "db.internal.prod",
            "生产环境",
            Some("支付组"),
            false,
        );
        assert!(matches_connection_query(&conn, "billing"));
        assert!(matches_connection_query(&conn, "internal.prod"));
        assert!(matches_connection_query(&conn, "生产"));
        assert!(matches_connection_query(&conn, "支付"));
        assert!(matches_connection_query(&conn, "postgres"));
        assert!(!matches_connection_query(&conn, "mongodb"));
    }

    #[test]
    fn launcher_search_ranks_exact_connection_names_first() {
        let conns = vec![
            make_conn("1", "my_prod_db", DbDriver::Postgres, "10.0.0.1", "", None, false),
            make_conn("2", "prod_read", DbDriver::Postgres, "10.0.0.2", "", None, false),
            make_conn("3", "prod", DbDriver::Postgres, "10.0.0.3", "", None, false),
        ];
        let sections =
            build_launcher_sections(&conns, &[], &LauncherGroupFilter::All, None, "prod");
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].indices, vec![2, 1, 0]);
    }

    #[test]
    fn launcher_ssh_filter_matches_search_tags_and_groups() {
        let hosts = vec![
            SshResourceConfig {
                id: "s1".into(),
                name: "bastion-prod".into(),
                address: "10.0.1.5".into(),
                username: "ops".into(),
                group: Some("生产环境".into()),
                tags: vec!["k8s".into(), "gateway".into()],
                pinned: false,
                ..SshResourceConfig::default()
            },
            SshResourceConfig {
                id: "s2".into(),
                name: "worker-staging".into(),
                address: "10.0.2.8".into(),
                username: "deploy".into(),
                group: None,
                pinned: true,
                ..SshResourceConfig::default()
            },
        ];

        assert_eq!(
            filter_ssh_indices(&hosts, &LauncherGroupFilter::All, ""),
            vec![1, 0]
        );
        assert_eq!(
            filter_ssh_indices(&hosts, &LauncherGroupFilter::Pinned, ""),
            vec![1]
        );
        assert_eq!(
            filter_ssh_indices(&hosts, &LauncherGroupFilter::Ungrouped, ""),
            vec![1]
        );
        assert_eq!(
            filter_ssh_indices(&hosts, &LauncherGroupFilter::Group("生产环境".into()), ""),
            vec![0]
        );
        assert_eq!(
            filter_ssh_indices(&hosts, &LauncherGroupFilter::All, "k8s ops"),
            vec![0]
        );
    }

    #[test]
    fn launcher_s3_filter_matches_search_groups_and_pins() {
        use velodeck_core::resource::{ObjectStorageConfig, ObjectStorageProvider};
        let mut s1 = ObjectStorageConfig {
            id: "s3-1".into(),
            name: "prod-logs".into(),
            provider: ObjectStorageProvider::AwsS3,
            bucket: "app-logs-prod".into(),
            region: "us-east-1".into(),
            group: Some("生产环境".into()),
            tags: vec!["audit".into()],
            ..ObjectStorageConfig::default()
        };
        let mut s2 = ObjectStorageConfig {
            id: "s3-2".into(),
            name: "r2-assets".into(),
            provider: ObjectStorageProvider::CloudflareR2,
            endpoint: "https://acct.r2.cloudflarestorage.com".into(),
            bucket: "cdn-static".into(),
            region: "auto".into(),
            pinned: true,
            ..ObjectStorageConfig::default()
        };
        s1.last_connected_at = Some(10);
        s2.last_connected_at = Some(20);
        let stores = vec![s1, s2];

        assert_eq!(
            filter_s3_indices(&stores, &LauncherGroupFilter::All, ""),
            vec![1, 0]
        );
        assert_eq!(
            filter_s3_indices(&stores, &LauncherGroupFilter::Pinned, ""),
            vec![1]
        );
        assert_eq!(
            filter_s3_indices(&stores, &LauncherGroupFilter::Ungrouped, ""),
            vec![1]
        );
        assert_eq!(
            filter_s3_indices(&stores, &LauncherGroupFilter::Group("生产环境".into()), ""),
            vec![0]
        );
        assert_eq!(
            filter_s3_indices(&stores, &LauncherGroupFilter::All, "cloudflare cdn"),
            vec![1]
        );
    }
