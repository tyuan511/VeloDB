use velodb_core::ColumnDef;
use super::*;


fn col(name: &str, data_type: &str, is_pk: bool, fk: Option<(&str, &str)>) -> ColumnDef {
    ColumnDef {
        name: name.into(),
        data_type: data_type.into(),
        is_pk,
        is_auto_increment: false,
        fk_table: fk.map(|(t, _)| t.into()),
        fk_column: fk.map(|(_, c)| c.into()),
        nullable: false,
        default_expr: None,
        comment: None,
        enum_values: Vec::new(),
    }
}

#[test]
fn builds_er_graph_layout_and_mermaid_export() {
    let users = TableStructure {
        schema: "public".into(),
        table: "users".into(),
        columns: vec![
            col("id", "bigint", true, None),
            col("email", "varchar(255)", false, None),
        ]
        .into(),
        indexes: Vec::new(),
        constraints: Vec::new(),
        ddl: String::new(),
    };
    let orders = TableStructure {
        schema: "public".into(),
        table: "orders".into(),
        columns: vec![
            col("id", "bigint", true, None),
            col("user_id", "bigint", false, Some(("users", "id"))),
        ]
        .into(),
        indexes: Vec::new(),
        constraints: Vec::new(),
        ddl: String::new(),
    };
    let (nodes, edges) = build_er_graph(&[users, orders]);
    assert_eq!(nodes.len(), 2);
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0].from_idx, 1);
    assert_eq!(edges[0].to_idx, 0);
    assert_ne!((nodes[0].x, nodes[0].y), (nodes[1].x, nodes[1].y));

    let md = export_mermaid_er(&nodes, &edges);
    assert!(md.starts_with("erDiagram"));
    assert!(md.contains("bigint id PK"));
    assert!(md.contains("orders }o--|| users : \"user_id -> id\""));

    // Self-referencing FK and schema-qualified FK target
    let categories = TableStructure {
        schema: "catalog".into(),
        table: "categories".into(),
        columns: vec![
            col("id", "int", true, None),
            col("parent_id", "int", false, Some(("catalog.categories", "id"))),
        ]
        .into(),
        indexes: Vec::new(),
        constraints: Vec::new(),
        ddl: String::new(),
    };
    let (self_nodes, self_edges) = build_er_graph(&[categories]);
    assert_eq!(self_nodes.len(), 1);
    assert_eq!(self_edges.len(), 1);
    assert_eq!(self_edges[0].from_idx, 0);
    assert_eq!(self_edges[0].to_idx, 0);
}

#[test]
fn zoom_at_point_preserves_world_coordinate_under_cursor_and_fits_view() {
    let (z1, px1, py1) = (1.0, 40.0, -20.0);
    let (ax, ay) = (320.0, 240.0);
    let world_before = ((ax - px1) / z1, (ay - py1) / z1);

    let (z2, px2, py2) = zoom_at_point(z1, px1, py1, ax, ay, 1.5);
    assert!((z2 - 1.5).abs() < 1e-4);
    let world_after = ((ax - px2) / z2, (ay - py2) / z2);
    assert!((world_before.0 - world_after.0).abs() < 1e-3);
    assert!((world_before.1 - world_after.1).abs() < 1e-3);

    // Clamps within [ER_MIN_ZOOM, ER_MAX_ZOOM]
    let (z_min, _, _) = zoom_at_point(0.25, 0.0, 0.0, 0.0, 0.0, 0.1);
    assert!((z_min - ER_MIN_ZOOM).abs() < 1e-4);
    let (z_max, _, _) = zoom_at_point(2.0, 0.0, 0.0, 0.0, 0.0, 5.0);
    assert!((z_max - ER_MAX_ZOOM).abs() < 1e-4);

    // Fit transform centers nodes within viewport
    let nodes = vec![
        ErNode {
            schema: "public".into(),
            table: "a".into(),
            columns: vec![col("id", "int", true, None)].into(),
            x: 0.0,
            y: 0.0,
        },
        ErNode {
            schema: "public".into(),
            table: "b".into(),
            columns: vec![col("id", "int", true, None)].into(),
            x: 1200.0,
            y: 800.0,
        },
    ];
    let (fz, fpx, fpy) = compute_fit_transform(&nodes, &[0, 1], 1000.0, 600.0).unwrap();
    assert!((ER_MIN_ZOOM..1.0).contains(&fz));
    // Leftmost card is inside viewport horizontally
    assert!(nodes[0].x * fz + fpx >= 0.0);
    // Rightmost card fits within viewport horizontally
    assert!((nodes[1].x + CARD_WIDTH) * fz + fpx <= 1000.5);
    assert!(nodes[0].y * fz + fpy >= 0.0);
}

#[test]
fn logical_fk_inference_layout_persistence_and_svg_export() {
    let mut nodes = vec![
        ErNode {
            schema: "public".into(),
            table: "users".into(),
            columns: vec![col("id", "bigint", true, None)].into(),
            x: 10.0,
            y: 20.0,
        },
        ErNode {
            schema: "public".into(),
            table: "orders".into(),
            columns: vec![
                col("id", "bigint", true, None),
                col("user_id", "bigint", false, None),
            ]
            .into(),
            x: 320.0,
            y: 20.0,
        },
        ErNode {
            schema: "public".into(),
            table: "audit_logs".into(),
            columns: vec![col("id", "bigint", true, None)].into(),
            x: 640.0,
            y: 20.0,
        },
    ];

    let inferred = infer_logical_edges(&nodes, &[]);
    assert_eq!(inferred.len(), 1);
    assert_eq!(inferred[0].from_idx, 1);
    assert_eq!(inferred[0].to_idx, 0);
    assert!(inferred[0].inferred);

    let svg = export_svg_er(&nodes, &inferred);
    assert!(svg.starts_with("<svg"));
    assert!(svg.contains("users"));
    assert!(svg.contains("orders"));
    assert!(svg.contains("stroke-dasharray"));

    let saved = HashMap::from([("public.users".to_string(), (500.0, 250.0))]);
    apply_saved_er_layout(&mut nodes, &saved);
    assert_eq!((nodes[0].x, nodes[0].y), (500.0, 250.0));
    assert!(nodes[1].y > nodes[0].y);
}

#[test]
fn layered_layout_places_parents_left_of_children_without_overlap() {
    let mut nodes = vec![
        ErNode {
            schema: "public".into(),
            table: "user".into(),
            columns: vec![
                col("id", "bigint", true, None),
                col("email", "varchar", false, None),
            ]
            .into(),
            x: 0.0,
            y: 0.0,
        },
        ErNode {
            schema: "public".into(),
            table: "node".into(),
            columns: vec![
                col("id", "bigint", true, None),
                col("user_id", "bigint", false, None),
            ]
            .into(),
            x: 0.0,
            y: 0.0,
        },
        ErNode {
            schema: "public".into(),
            table: "node_log".into(),
            columns: vec![
                col("id", "bigint", true, None),
                col("node_id", "bigint", false, None),
            ]
            .into(),
            x: 0.0,
            y: 0.0,
        },
    ];
    // Add 10 extra child tables referencing user to exercise high fan-out wrapping
    for k in 0..10 {
        nodes.push(ErNode {
            schema: "public".into(),
            table: format!("user_ext_{k}"),
            columns: vec![
                col("id", "bigint", true, None),
                col("user_id", "bigint", false, None),
            ]
            .into(),
            x: 0.0,
            y: 0.0,
        });
    }
    let edges = infer_logical_edges(&nodes, &[]);
    layout_er_graph(&mut nodes, &edges);

    // Parent `user` (0) sits to the left of `node` (1), which sits left of `node_log` (2)
    assert!(nodes[0].x < nodes[1].x);
    assert!(nodes[1].x < nodes[2].x);

    // Verify zero pairwise bounding-box overlap across all cards
    for i in 0..nodes.len() {
        for j in (i + 1)..nodes.len() {
            let hi = node_height(nodes[i].columns.len());
            let hj = node_height(nodes[j].columns.len());
            let overlap_x = nodes[i].x < nodes[j].x + CARD_WIDTH
                && nodes[j].x < nodes[i].x + CARD_WIDTH;
            let overlap_y = nodes[i].y < nodes[j].y + hj && nodes[j].y < nodes[i].y + hi;
            assert!(
                !(overlap_x && overlap_y),
                "nodes {} and {} overlap",
                nodes[i].table,
                nodes[j].table
            );
        }
    }
}

#[test]
fn orthogonal_router_avoids_blocking_cards_and_keeps_segments_axis_aligned() {
    // Place A (left), Blocker (middle), B (right) on the same horizontal line
    let nodes = vec![
        ErNode {
            schema: "public".into(),
            table: "a".into(),
            columns: vec![col("id", "bigint", true, None)].into(),
            x: 40.0,
            y: 100.0,
        },
        ErNode {
            schema: "public".into(),
            table: "blocker".into(),
            columns: vec![
                col("id", "bigint", true, None),
                col("c1", "text", false, None),
                col("c2", "text", false, None),
            ]
            .into(),
            x: 400.0,
            y: 100.0,
        },
        ErNode {
            schema: "public".into(),
            table: "b".into(),
            columns: vec![
                col("id", "bigint", true, None),
                col("a_id", "bigint", false, None),
            ]
            .into(),
            x: 760.0,
            y: 100.0,
        },
    ];
    let edges = vec![ErEdge {
        from_idx: 2,
        from_col: "a_id".into(),
        from_col_idx: 1,
        to_idx: 0,
        to_col: "id".into(),
        to_col_idx: 0,
        inferred: true,
    }];
    let vis: HashSet<usize> = [0, 1, 2].into_iter().collect();
    let routed = route_er_edges(&nodes, &vis, &edges, false);
    assert_eq!(routed.len(), 1);
    let pts = &routed[0].points;
    assert!(pts.len() >= 4, "expected detour around blocking card");
    let blocker_h = node_height(nodes[1].columns.len());
    for seg in pts.windows(2) {
        let (ax, ay) = seg[0];
        let (bx, by) = seg[1];
        // Every segment must be strictly horizontal or vertical
        assert!(
            (ax - bx).abs() < 1e-3 || (ay - by).abs() < 1e-3,
            "non-orthogonal segment: ({ax},{ay}) -> ({bx},{by})"
        );
        // Must not pass through blocker card interior
        let min_x = ax.min(bx);
        let max_x = ax.max(bx);
        let min_y = ay.min(by);
        let max_y = ay.max(by);
        let cuts_blocker = max_x > nodes[1].x + 1.0
            && min_x < nodes[1].x + CARD_WIDTH - 1.0
            && max_y > nodes[1].y + 1.0
            && min_y < nodes[1].y + blocker_h - 1.0;
        assert!(
            !cuts_blocker,
            "segment ({ax},{ay})->({bx},{by}) cuts through blocker card"
        );
    }
}

#[test]
fn readable_frame_keeps_large_schemas_above_compact_threshold() {
    let mut nodes = Vec::new();
    for i in 0..24 {
        nodes.push(ErNode {
            schema: "public".into(),
            table: format!("tbl_{i}"),
            columns: vec![
                col("id", "bigint", true, None),
                col("name", "varchar", false, None),
                col("status", "int", false, None),
                col("created_at", "timestamp", false, None),
            ]
            .into(),
            x: (i % 6) as f32 * (CARD_WIDTH + LAYOUT_COL_GAP_X),
            y: (i / 6) as f32 * 220.0,
        });
    }
    let vis: Vec<usize> = (0..nodes.len()).collect();
    let (fit_z, _, _) = compute_fit_transform(&nodes, &vis, 1100.0, 680.0).unwrap();
    let (read_z, _, _) = compute_readable_frame_transform(&nodes, &vis, 1100.0, 680.0).unwrap();
    assert!(fit_z < ER_READABLE_MIN_ZOOM);
    assert!(read_z >= ER_READABLE_MIN_ZOOM);
    assert!(read_z > ER_COMPACT_ZOOM_THRESHOLD);
}

#[test]
fn search_ranks_exact_then_prefix_then_substring_matches() {
    let nodes = vec![
        ErNode {
            schema: "public".into(),
            table: "admin_user_log".into(),
            columns: vec![col("id", "bigint", true, None)].into(),
            x: 0.0,
            y: 0.0,
        },
        ErNode {
            schema: "public".into(),
            table: "user_role".into(),
            columns: vec![col("id", "bigint", true, None)].into(),
            x: 0.0,
            y: 0.0,
        },
        ErNode {
            schema: "public".into(),
            table: "user".into(),
            columns: vec![col("id", "bigint", true, None)].into(),
            x: 0.0,
            y: 0.0,
        },
    ];
    let matches = rank_er_search_matches(&nodes, None, "user");
    assert_eq!(matches, vec![2, 1, 0]);
}
