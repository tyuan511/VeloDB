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
    fn unified_launcher_sections_fuse_db_ssh_and_s3_by_group_and_pin() {
        use velodeck_core::resource::{ObjectStorageConfig, ObjectStorageProvider};
        let conns = vec![
            make_conn("1", "orders-prod", DbDriver::Postgres, "10.0.0.1", "生产", Some("核心业务"), true),
            make_conn("2", "users-prod", DbDriver::Mysql, "10.0.0.2", "生产", Some("核心业务"), false),
            make_conn("3", "analytics", DbDriver::Clickhouse, "10.0.0.3", "数仓", Some("分析"), false),
            make_conn("4", "local-dev", DbDriver::Sqlite, "", "本地", None, false),
        ];
        let hosts = vec![
            SshResourceConfig {
                id: "s1".into(),
                name: "core-bastion".into(),
                address: "10.0.1.5".into(),
                username: "ops".into(),
                group: Some("核心业务".into()),
                pinned: false,
                ..SshResourceConfig::default()
            },
            SshResourceConfig {
                id: "s2".into(),
                name: "pinned-edge".into(),
                address: "10.0.2.8".into(),
                username: "deploy".into(),
                group: None,
                pinned: true,
                ..SshResourceConfig::default()
            },
        ];
        let stores = vec![ObjectStorageConfig {
            id: "s3-1".into(),
            name: "core-artifacts".into(),
            provider: ObjectStorageProvider::AwsS3,
            bucket: "core-artifacts".into(),
            group: Some("核心业务".into()),
            pinned: false,
            ..ObjectStorageConfig::default()
        }];
        let groups = vec!["核心业务".to_string(), "空分组".to_string(), "分析".to_string()];

        let all = build_unified_launcher_sections(
            &conns,
            &hosts,
            &stores,
            &groups,
            &LauncherGroupFilter::All,
            LauncherResourceFilter::All,
            None,
            "",
        );
        let titles: Vec<&str> = all.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(titles, vec!["星标置顶", "核心业务", "分析", "未分组"]);
        assert_eq!(
            all[0].items,
            vec![LauncherItem::Database(0), LauncherItem::Ssh(1)]
        );
        assert_eq!(
            all[1].items,
            vec![
                LauncherItem::Database(0),
                LauncherItem::Database(1),
                LauncherItem::Ssh(0),
                LauncherItem::ObjectStorage(0),
            ]
        );
        assert_eq!(all[2].items, vec![LauncherItem::Database(2)]);
        assert_eq!(
            all[3].items,
            vec![LauncherItem::Ssh(1), LauncherItem::Database(3)]
        );

        // Specific group view fuses DB + SSH + S3 cleanly without redundant heading
        let core = build_unified_launcher_sections(
            &conns,
            &hosts,
            &stores,
            &groups,
            &LauncherGroupFilter::Group("核心业务".into()),
            LauncherResourceFilter::All,
            None,
            "",
        );
        assert_eq!(core.len(), 1);
        assert!(core[0].title.is_empty());
        assert_eq!(core[0].items.len(), 4);

        // Search + resource + driver filter combine cleanly
        let db_filtered = build_unified_launcher_sections(
            &conns,
            &hosts,
            &stores,
            &groups,
            &LauncherGroupFilter::All,
            LauncherResourceFilter::Database,
            Some(DbDriver::Mysql),
            "prod",
        );
        assert_eq!(db_filtered.len(), 1);
        assert_eq!(db_filtered[0].title, "核心业务");
        assert_eq!(db_filtered[0].items, vec![LauncherItem::Database(1)]);

        // SSH-only resource filter hides DB and S3
        let ssh_only = build_unified_launcher_sections(
            &conns,
            &hosts,
            &stores,
            &groups,
            &LauncherGroupFilter::All,
            LauncherResourceFilter::Ssh,
            None,
            "",
        );
        let ssh_titles: Vec<&str> = ssh_only.iter().map(|s| s.title.as_str()).collect();
        assert_eq!(ssh_titles, vec!["星标置顶", "核心业务", "未分组"]);
        assert_eq!(ssh_only[1].items, vec![LauncherItem::Ssh(0)]);
    }

    #[test]
    fn launcher_without_groups_fuses_pinned_and_other_resources_without_duplicates() {
        let conns = vec![
            make_conn("1", "alpha", DbDriver::Postgres, "127.0.0.1", "本地", None, true),
            make_conn("2", "beta", DbDriver::Mysql, "127.0.0.1", "本地", None, false),
        ];
        let hosts = vec![SshResourceConfig {
            id: "s1".into(),
            name: "bastion".into(),
            address: "10.0.0.5".into(),
            username: "ops".into(),
            pinned: false,
            ..SshResourceConfig::default()
        }];
        let sections = build_unified_launcher_sections(
            &conns,
            &hosts,
            &[],
            &[],
            &LauncherGroupFilter::All,
            LauncherResourceFilter::All,
            None,
            "",
        );
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[0].title, "星标置顶");
        assert_eq!(sections[0].items, vec![LauncherItem::Database(0)]);
        assert_eq!(sections[1].title, "其他资源");
        assert_eq!(
            sections[1].items,
            vec![LauncherItem::Database(1), LauncherItem::Ssh(0)]
        );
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
        let sections = build_unified_launcher_sections(
            &conns,
            &[],
            &[],
            &[],
            &LauncherGroupFilter::All,
            LauncherResourceFilter::All,
            None,
            "prod",
        );
        assert_eq!(sections.len(), 1);
        assert_eq!(
            sections[0].items,
            vec![
                LauncherItem::Database(2),
                LauncherItem::Database(1),
                LauncherItem::Database(0),
            ]
        );
    }

    #[test]
    fn launcher_ssh_and_s3_filters_match_search_tags_and_groups() {
        use velodeck_core::resource::{ObjectStorageConfig, ObjectStorageProvider};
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
        let stores = vec![
            ObjectStorageConfig {
                id: "s3-1".into(),
                name: "prod-logs".into(),
                provider: ObjectStorageProvider::AwsS3,
                bucket: "app-logs-prod".into(),
                region: "us-east-1".into(),
                group: Some("生产环境".into()),
                tags: vec!["audit".into()],
                ..ObjectStorageConfig::default()
            },
            ObjectStorageConfig {
                id: "s3-2".into(),
                name: "r2-assets".into(),
                provider: ObjectStorageProvider::CloudflareR2,
                endpoint: "https://acct.r2.cloudflarestorage.com".into(),
                bucket: "cdn-static".into(),
                region: "auto".into(),
                pinned: true,
                ..ObjectStorageConfig::default()
            },
        ];

        let pinned = build_unified_launcher_sections(
            &[],
            &hosts,
            &stores,
            &[],
            &LauncherGroupFilter::Pinned,
            LauncherResourceFilter::All,
            None,
            "",
        );
        assert_eq!(
            pinned[0].items,
            vec![LauncherItem::Ssh(1), LauncherItem::ObjectStorage(1)]
        );

        let prod = build_unified_launcher_sections(
            &[],
            &hosts,
            &stores,
            &["生产环境".into()],
            &LauncherGroupFilter::Group("生产环境".into()),
            LauncherResourceFilter::All,
            None,
            "",
        );
        assert_eq!(
            prod[0].items,
            vec![LauncherItem::Ssh(0), LauncherItem::ObjectStorage(0)]
        );

        let by_query = build_unified_launcher_sections(
            &[],
            &hosts,
            &stores,
            &[],
            &LauncherGroupFilter::All,
            LauncherResourceFilter::All,
            None,
            "cloudflare cdn",
        );
        assert_eq!(by_query[0].items, vec![LauncherItem::ObjectStorage(1)]);

        let by_tags = build_unified_launcher_sections(
            &[],
            &hosts,
            &stores,
            &[],
            &LauncherGroupFilter::All,
            LauncherResourceFilter::Ssh,
            None,
            "k8s ops",
        );
        assert_eq!(by_tags[0].items, vec![LauncherItem::Ssh(0)]);
    }
