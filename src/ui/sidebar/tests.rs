use super::*;

fn sample_objects(names: &[&str]) -> Vec<SchemaObject> {
    names
        .iter()
        .map(|name| SchemaObject {
            name: name.to_string(),
            schema: "public".into(),
            object_type: SchemaObjectType::Table,
            meta: String::new(),
        })
        .collect()
}

#[test]
fn tree_ranges_preserve_group_counts_and_original_object_indices() {
    let catalog = Arc::new(BTreeMap::from([
        ("A".into(), sample_objects(&["hidden", "Find_1", "Find_2"])),
        ("B".into(), sample_objects(&["search", "FIND_3"])),
        ("C".into(), sample_objects(&[])),
    ]));
    let empty_favs = HashSet::new();
    // When searching, collapsed groups auto-expand so matches are visible.
    let tree = SidebarTree::new(
        Arc::clone(&catalog),
        " find ",
        &HashSet::from(["A".into()]),
        &empty_favs,
        false,
    );
    assert_eq!(tree.rows, 5);
    assert_eq!(tree.matched_objects, 3);
    assert_eq!(tree.total_objects, 5);
    assert!(matches!(tree.row(0), Some(TreeRow::Header(g)) if g.name == "A" && g.count == 2));
    assert!(matches!(tree.row(1), Some(TreeRow::Object(_, 1, obj)) if obj.name == "Find_1"));
    assert!(matches!(tree.row(2), Some(TreeRow::Object(_, 2, obj)) if obj.name == "Find_2"));
    assert!(matches!(tree.row(3), Some(TreeRow::Header(g)) if g.name == "B" && g.count == 1));
    assert!(matches!(tree.row(4), Some(TreeRow::Object(_, 1, obj)) if obj.name == "FIND_3"));
    assert!(tree.row(5).is_none());

    // When not searching, collapsed groups stay collapsed.
    let collapsed_tree = SidebarTree::new(
        Arc::clone(&catalog),
        "",
        &HashSet::from(["A".into()]),
        &empty_favs,
        false,
    );
    assert_eq!(collapsed_tree.rows, 4);
    assert!(matches!(collapsed_tree.row(0), Some(TreeRow::Header(g)) if g.name == "A" && g.count == 3));
    assert!(matches!(collapsed_tree.row(1), Some(TreeRow::Header(g)) if g.name == "B" && g.count == 2));

    let all = SidebarTree::new(Arc::clone(&catalog), "", &HashSet::new(), &empty_favs, false);
    assert_eq!(all.rows, 7);
    assert!(matches!(all.row(6), Some(TreeRow::Object(_, 1, obj)) if obj.name == "FIND_3"));
    assert!(SidebarTree::new(catalog, "absent", &HashSet::new(), &empty_favs, false)
        .row(0)
        .is_none());
}

#[test]
fn tree_pins_favorites_and_supports_favorites_only_and_fuzzy_search() {
    let catalog = Arc::new(BTreeMap::from([(
        "数据表".into(),
        sample_objects(&["users", "user_orders", "audit_logs"]),
    )]));
    let favs = HashSet::from([("public".to_string(), "user_orders".to_string())]);

    let tree = SidebarTree::new(Arc::clone(&catalog), "", &HashSet::new(), &favs, false);
    // Header(收藏) + user_orders + Header(数据表) + 3 tables = 6 rows
    assert_eq!(tree.rows, 6);
    assert!(matches!(tree.row(0), Some(TreeRow::Header(g)) if g.is_favorites && g.count == 1));
    assert!(matches!(tree.row(1), Some(TreeRow::Object(_, _, obj)) if obj.name == "user_orders"));
    assert_eq!(
        tree.first_openable(),
        Some(("public".to_string(), "user_orders".to_string()))
    );

    let fav_only = SidebarTree::new(Arc::clone(&catalog), "", &HashSet::new(), &favs, true);
    assert_eq!(fav_only.rows, 2);
    assert_eq!(fav_only.matched_objects, 1);

    // Multi-token + fuzzy subsequence search
    assert!(matches_search_query("public", "user_orders", "usr ord"));
    assert!(matches_search_query("public", "user_orders", "pub.user"));
    assert!(matches_search_query("public", "user_orders", "uo"));
    assert!(!matches_search_query("public", "user_orders", "xyz"));
}

#[test]
fn search_ranks_exact_matches_before_prefix_substring_and_fuzzy() {
    assert_eq!(search_match_rank("public", "users", ""), 0);
    assert_eq!(search_match_rank("public", "users", "users"), 0);
    assert_eq!(search_match_rank("public", "users", "PUBLIC.USERS"), 0);
    assert_eq!(search_match_rank("public", "users_log", "users"), 1);
    assert_eq!(search_match_rank("public", "admin_users", "users"), 2);
    assert_eq!(search_match_rank("public", "u_s_e_r_s", "users"), 3);

    // Within a group and across groups, exact match surfaces first.
    let catalog = Arc::new(BTreeMap::from([
        (
            "视图".into(),
            sample_objects(&["v_users", "users_view", "users"]),
        ),
        ("数据表".into(), sample_objects(&["admin_users", "u_s_r"])),
    ]));
    let empty_favs = HashSet::new();
    let tree = SidebarTree::new(
        Arc::clone(&catalog),
        "users",
        &HashSet::new(),
        &empty_favs,
        false,
    );
    // Group "视图" has exact match `users` (rank 0) so it precedes "数据表" (rank 2).
    assert!(matches!(tree.row(0), Some(TreeRow::Header(g)) if g.name == "视图"));
    assert!(matches!(tree.row(1), Some(TreeRow::Object(_, _, obj)) if obj.name == "users"));
    assert!(matches!(tree.row(2), Some(TreeRow::Object(_, _, obj)) if obj.name == "users_view"));
    assert!(matches!(tree.row(3), Some(TreeRow::Object(_, _, obj)) if obj.name == "v_users"));
    assert!(matches!(tree.row(4), Some(TreeRow::Header(g)) if g.name == "数据表"));
    assert!(matches!(tree.row(5), Some(TreeRow::Object(_, _, obj)) if obj.name == "admin_users"));
}
