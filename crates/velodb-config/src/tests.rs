use super::*;

#[test]
fn saved_connections_skip_retired_drivers_gracefully() {
    use velodb_core::DbDriver;

    let dir = tempfile::tempdir().unwrap();
    let pg = ConnectionConfig::from_uri("postgresql://localhost/example").unwrap();
    let ch = ConnectionConfig::from_uri("clickhouse://default@localhost:8123/default").unwrap();
    let raw = serde_json::json!([
        pg,
        {
            "id": "conn-retired",
            "driver": "snowflake",
            "name": "old_snowflake",
            "env": "custom",
            "label": "旧连接",
            "color": "#3b82f6",
            "host": "account",
            "port": 443,
            "database": "demo",
            "username": "user",
            "password": "",
            "file_path": null,
            "driver_uri": "snowflake://user@account/demo/public",
            "ssl_mode": "prefer",
            "ssh": null,
            "read_only": false
        },
        ch,
    ]);
    fs::write(
        dir.path().join("connections.json"),
        serde_json::to_string_pretty(&raw).unwrap(),
    )
    .unwrap();
    let text = fs::read_to_string(dir.path().join("connections.json")).unwrap();
    let parsed: Vec<ConnectionConfig> = serde_json::from_str::<Vec<serde_json::Value>>(&text)
        .unwrap()
        .into_iter()
        .filter_map(|v| serde_json::from_value::<ConnectionConfig>(v).ok())
        .collect();
    assert_eq!(parsed.len(), 2);
    assert_eq!(parsed[0].driver, DbDriver::Postgres);
    assert_eq!(parsed[1].driver, DbDriver::Clickhouse);
}

#[test]
fn execution_logs_migrate_legacy_history_and_cap_entries() {
    let dir = tempfile::tempdir().unwrap();
    let sql = "SELECT '雪';\nSELECT 2;";
    let legacy_history = serde_json::json!([
        {"time": "09:00", "elapsed_ms": "1 ms", "sql": sql, "conn_id": "c1", "conn_name": "Local PG"}
    ]);
    fs::write(
        dir.path().join("history.json"),
        serde_json::to_string_pretty(&legacy_history).unwrap(),
    )
    .unwrap();

    let migrated = load_execution_logs_in(dir.path());
    assert_eq!(migrated.len(), 1);
    assert_eq!(migrated[0].timestamp, "09:00");
    assert_eq!(migrated[0].source, ExecutionLogSource::SqlWorkbench);
    assert_eq!(migrated[0].conn_id.as_deref(), Some("c1"));
    assert!(dir.path().join("execution_logs.json").exists());

    let extra: Vec<ExecutionLogEntry> = (0..(MAX_EXECUTION_LOGS + 5))
        .map(|i| ExecutionLogEntry {
            timestamp: format!("2026-12-04 23:00:{:02}", i % 60),
            elapsed_ms: "2.0 ms".into(),
            sql: Arc::from(format!("INSERT INTO t VALUES ({i});")),
            source: ExecutionLogSource::GridCommit,
            conn_id: Some("c1".into()),
            conn_name: Some("Local PG".into()),
            driver: Some("PostgreSQL".into()),
            database: Some("app".into()),
            affected_rows: Some(1),
            row_count: None,
            is_error: false,
            error_message: None,
        })
        .collect();
    let updated = append_execution_logs_in(dir.path(), extra);
    assert_eq!(updated.len(), MAX_EXECUTION_LOGS);
    assert_eq!(
        updated[0].sql.as_ref(),
        format!("INSERT INTO t VALUES ({});", MAX_EXECUTION_LOGS + 4)
    );

    let snippet = serde_json::json!({"id": "example", "name": "demo", "sql": sql});
    let saved: SqlSnippet = serde_json::from_value(snippet.clone()).unwrap();
    assert_eq!(serde_json::to_value(saved).unwrap(), snippet);
}

#[test]
fn connection_groups_normalize_and_merge_from_connections() {
    let mut pg = ConnectionConfig::from_uri("postgresql://localhost/orders").unwrap();
    pg.group = Some(" 核心业务 ".into());
    let mut my = ConnectionConfig::from_uri("mysql://localhost/analytics").unwrap();
    my.group = Some("数仓".into());
    let groups = normalize_connection_groups(
        &[
            " ".into(),
            "核心业务".into(),
            "空分组".into(),
            "核心业务".into(),
        ],
        &[pg, my],
    );
    assert_eq!(groups, vec!["核心业务", "空分组", "数仓"]);
}

#[test]
fn recent_quick_connections_dedupe_order_and_cap() {
    let mut list = Vec::new();
    let t0 = chrono::Utc::now();
    for i in 0..(MAX_RECENT_QUICK_CONNECTIONS + 3) {
        let cfg = ConnectionConfig::from_uri(&format!("postgresql://localhost:5432/db_{i}"))
            .unwrap();
        upsert_recent_quick_connection(&mut list, cfg, t0 + chrono::Duration::seconds(i as i64));
    }
    assert_eq!(list.len(), MAX_RECENT_QUICK_CONNECTIONS);
    assert_eq!(list[0].config.database, format!("db_{}", MAX_RECENT_QUICK_CONNECTIONS + 2));

    // Reconnecting an existing DSN moves it back to the top without duplicating.
    let again = ConnectionConfig::from_uri("postgresql://localhost:5432/db_5").unwrap();
    upsert_recent_quick_connection(&mut list, again, t0 + chrono::Duration::seconds(999));
    assert_eq!(list.len(), MAX_RECENT_QUICK_CONNECTIONS);
    assert_eq!(list[0].config.database, "db_5");
}

#[test]
fn sync_recent_quick_on_save_updates_by_prev_and_source_dsn_without_dupes() {
    let t0 = chrono::Utc::now();
    let mut quick = ConnectionConfig::from_uri("postgresql://localhost:5432/old_db").unwrap();
    quick.id = "quick-1".into();
    let old_dsn = quick.to_dsn();

    let mut list = vec![RecentQuickConnection {
        config: quick,
        connected_at: t0,
    }];

    // Case 1: Promoting a recent quick connection to a newly saved connection with edited DSN.
    let mut saved = ConnectionConfig::from_uri("postgresql://localhost:5432/new_db").unwrap();
    saved.id = "conn-100".into();
    let changed = sync_recent_quick_connections_on_save(&mut list, &saved, None, Some(&old_dsn));
    assert!(changed);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].config.id, "conn-100");
    assert_eq!(list[0].config.database, "new_db");

    // Case 2: Editing a saved connection whose recent entry had a different id, changing DSN again.
    list[0].config.id = "quick-legacy".into();
    let prev_dsn = saved.to_dsn();
    saved.database = "renamed_db".into();
    let changed =
        sync_recent_quick_connections_on_save(&mut list, &saved, Some(&prev_dsn), None);
    assert!(changed);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].config.id, "conn-100");
    assert_eq!(list[0].config.database, "renamed_db");
}

#[test]
fn sql_drafts_roundtrip_and_prune_empty_entries() {
    let dir = tempfile::tempdir().unwrap();
    let mut map = std::collections::BTreeMap::new();
    map.insert(
        "conn-1".to_string(),
        vec![SqlDraftTab {
            title: "report.sql".into(),
            sql: "SELECT count(*) FROM orders;".into(),
            file_path: Some("/tmp/report.sql".into()),
        }],
    );
    save_all_sql_drafts_in(dir.path(), &map);
    let loaded = load_all_sql_drafts_in(dir.path());
    assert_eq!(loaded.get("conn-1").unwrap().len(), 1);
    assert_eq!(
        loaded.get("conn-1").unwrap()[0].file_path.as_deref(),
        Some("/tmp/report.sql")
    );
}

#[test]
fn app_settings_font_resolution_and_legacy_defaults() {
    let legacy: AppSettings = serde_json::from_str(r#"{"font_family":"SF Mono"}"#).unwrap();
    assert_eq!(legacy.ui_font_family, "system");
    assert_eq!(legacy.font_family, "SF Mono");

    let installed = vec![
        "Inter".to_string(),
        "JetBrains Mono".to_string(),
        "Menlo".to_string(),
        "Monaco".to_string(),
    ];

    assert_eq!(legacy.resolve_ui_font_family(&installed), SYSTEM_UI_FONT);
    // When "SF Mono" is not installed, it safely resolves to platform mono default (Menlo on macOS).
    let expected_default = AppSettings::platform_default_mono_font(&installed);
    assert_eq!(legacy.resolve_mono_font_family(&installed), expected_default);

    let mut custom = legacy;
    custom.ui_font_family = "Inter".to_string();
    custom.font_family = "JetBrains Mono".to_string();
    assert_eq!(custom.resolve_ui_font_family(&installed), "Inter");
    assert_eq!(custom.resolve_mono_font_family(&installed), "JetBrains Mono");

    // Missing custom fonts fall back cleanly instead of passing broken names.
    custom.ui_font_family = "MissingFont".to_string();
    custom.font_family = "MissingMono".to_string();
    assert_eq!(custom.resolve_ui_font_family(&installed), SYSTEM_UI_FONT);
    assert_eq!(custom.resolve_mono_font_family(&installed), expected_default);

    custom.editor_font_size = 18;
    assert_eq!(custom.effective_editor_font_size(), 18.0);
    custom.editor_font_size = 99;
    assert_eq!(
        custom.effective_editor_font_size(),
        MAX_EDITOR_FONT_SIZE as f32
    );

    let toml = custom.to_toml_string();
    assert!(toml.contains("write_policy = \"read_only\""));
    assert!(toml.contains("prod_force_readonly = true"));
    assert!(toml.contains("custom_mask_cols = \"\""));
}

#[test]
fn mcp_audit_and_workspace_tabs_roundtrip_on_disk() {
    let dir = tempfile::tempdir().unwrap();
    let entry = McpAuditEntry::new(
        "Claude Code",
        "prod-pg",
        "prod",
        "orders_db",
        "run_write_query",
        "DELETE FROM orders",
        "blocked_prod",
        vec![],
        1.2,
    );
    let list = append_mcp_audit_entry_in(dir.path(), entry.clone());
    assert_eq!(list.len(), 1);
    assert_eq!(load_mcp_audit_logs_in(dir.path())[0], entry);

    let mut map = std::collections::BTreeMap::new();
    map.insert(
        "c1".to_string(),
        vec![SavedTableTab {
            database: "app".into(),
            schema: "public".into(),
            table: "orders".into(),
            where_clause: "status = 'paid'".into(),
            sort_col: Some("created_at".into()),
            sort_asc: false,
            frozen_cols: vec!["id".into()],
        }],
    );
    save_all_workspace_tabs_in(dir.path(), &map);
    let reloaded = load_all_workspace_tabs_in(dir.path());
    assert_eq!(reloaded["c1"][0].database, "app");
    assert_eq!(reloaded["c1"][0].frozen_cols, vec!["id"]);
    assert!(!reloaded["c1"][0].sort_asc);

    // Verify TOML basic string escaping handles backslashes and newlines cleanly
    let s = AppSettings {
        mcp_custom_mask_cols: "a\\b,\"c\"\nd".to_string(),
        ..Default::default()
    };
    let toml_out = s.to_toml_string();
    assert!(toml_out.contains("custom_mask_cols = \"a\\\\b,\\\"c\\\"\\nd\""));
}
