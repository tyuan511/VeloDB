use super::*;
use serde_json::json;

#[test]
fn cache_tracks_edits_column_type_null_and_staged_original() {
    let cache = InspectorCache::default();
    let text = Rope::from(r#"{"a":1}"#);
    let a = cache.snapshot(&text, true, false);
    assert!(Rc::ptr_eq(&a, &cache.snapshot(&text.clone(), true, false)));
    assert!(!a.is_modified(Some("{ \"a\": 1 }")));
    assert!(a.is_modified(Some("{\"a\":2}")));
    assert!(!a.is_modified(Some("{\"a\":1}")));
    let edited = Rope::from(r#"{"a":2}"#);
    let b = cache.snapshot(&edited, true, false);
    assert!(!Rc::ptr_eq(&a, &b));
    assert!(b.is_modified(Some(r#"{"a":1}"#)));
    let invalid = Rope::from("x");
    assert!(matches!(
        cache.snapshot(&invalid, true, false).content,
        InspectorContentState::InvalidJson { .. }
    ));
    assert!(matches!(
        cache.snapshot(&invalid, false, false).content,
        InspectorContentState::PlainText { .. }
    ));
    let null = cache.snapshot(&invalid, false, true);
    assert!(!null.is_modified(None));
    assert!(null.is_modified(Some("")));
    assert!(matches!(null.content, InspectorContentState::Null));
}

#[test]
fn tree_actions_resolve_exact_keys_and_copy_complete_values() {
    let text = "中文".repeat(200);
    let root = Rc::new(json!({"a/b~": {"": text}, "a.b": [true, null]}));
    let mut tree = InspectorTree::default();
    let full = tree.rows(&root);
    assert!(Rc::ptr_eq(&full, &tree.rows(&root)));
    for row in &full.rows {
        assert!(root.pointer(&row.path).is_some());
    }
    assert_eq!(node_copy_text(root.pointer("/a~1b~0/").unwrap()), text);
    assert_eq!(
        node_copy_text(root.pointer("/a.b").unwrap()),
        "[\n  true,\n  null\n]"
    );
    tree.reset(true);
    assert_eq!(tree.rows(&root).rows.len(), 3);
    tree.toggle("/a~1b~0");
    assert!(tree.rows(&root).rows.iter().any(|r| r.path == "/a~1b~0/"));
    tree.toggle("");
    assert_eq!(tree.rows(&root).rows.len(), 1);
    tree.reset(false);
    assert_eq!(tree.rows(&root).rows.len(), full.rows.len());
    let wide = Rc::new(json!(vec![1; 800]));
    let rows = tree.rows(&wide);
    assert!(rows.truncated);
    assert_eq!(rows.rows.len(), 800);
    assert_eq!(node_copy_text(&wide).lines().count(), 802);
}

#[test]
fn toolbar_capabilities_match_column_type_and_content() {
    let dt = analyze_inspector_content("2026-12-02 11:00:32", false);
    assert_eq!(
        inspector_toolbar_capabilities("datetime", &dt),
        InspectorToolbarCapabilities {
            show_json_controls: false,
            show_wrap_toggle: false,
        }
    );
    assert_eq!(
        inspector_toolbar_capabilities("timestamp with time zone", &dt),
        InspectorToolbarCapabilities {
            show_json_controls: false,
            show_wrap_toggle: false,
        }
    );
    assert_eq!(
        inspector_toolbar_capabilities("int(11) unsigned", &InspectorContentState::Null),
        InspectorToolbarCapabilities {
            show_json_controls: false,
            show_wrap_toggle: false,
        }
    );

    let plain_text = analyze_inspector_content("hello world", false);
    assert_eq!(
        inspector_toolbar_capabilities("varchar(255)", &plain_text),
        InspectorToolbarCapabilities {
            show_json_controls: false,
            show_wrap_toggle: true,
        }
    );

    let json_in_text = analyze_inspector_content(r#"{"a":1}"#, false);
    assert_eq!(
        inspector_toolbar_capabilities("text", &json_in_text),
        InspectorToolbarCapabilities {
            show_json_controls: true,
            show_wrap_toggle: true,
        }
    );

    assert_eq!(
        inspector_toolbar_capabilities("jsonb", &InspectorContentState::Null),
        InspectorToolbarCapabilities {
            show_json_controls: true,
            show_wrap_toggle: true,
        }
    );
}

#[test]
fn timestamp_preview_parses_iso_and_unix_epochs() {
    let now = Utc.with_ymd_and_hms(2026, 12, 4, 12, 0, 0).unwrap();
    let iso = parse_timestamp_preview_at("timestamptz", "2026-12-04T11:57:00Z", now).unwrap();
    assert_eq!(iso.utc, "2026-12-04 11:57:00 UTC");
    assert_eq!(iso.relative, "3 分钟前");

    let unix_s = parse_timestamp_preview_at("bigint", "1764849600", now).unwrap();
    assert!(unix_s.is_unix_secs);
    assert_eq!(unix_s.unix_secs, 1764849600);

    let unix_ms = parse_timestamp_preview_at("bigint", "1764849600123", now).unwrap();
    assert!(unix_ms.is_unix_millis);
    assert_eq!(unix_ms.unix_secs, 1764849600);

    assert!(parse_timestamp_preview_at("int", "42", now).is_none());
}
