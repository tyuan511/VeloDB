use super::*;

#[test]
fn roundtrip_nulls_empty_strings_and_unicode() {
    let mut store = RowStore::new();
    assert_eq!(store.estimated_heap_bytes(), 0);
    {
        let mut rb = store.begin_row();
        rb.push_display(42);
        rb.push_null();
        rb.push_str("");
        rb.push_str("你好 VeloDB 🚀");
    }
    store.push_row(vec![
        Some("99".into()),
        Some("ok".into()),
        None,
        Some("tail".into()),
    ]);

    assert_eq!(store.len(), 2);
    assert_eq!(store.cell(0, 0), Some("42"));
    assert_eq!(store.cell_opt(0, 1), Some(None));
    assert_eq!(store.cell(0, 2), Some(""));
    assert_eq!(store.cell(0, 3), Some("你好 VeloDB 🚀"));
    assert_eq!(store.cell_opt(0, 99), None);

    let r0 = store.get(0).unwrap();
    assert_eq!(
        r0,
        [Some("42".into()), None, Some("".into()), Some("你好 VeloDB 🚀".into())]
    );

    let json = serde_json::to_string(&store).unwrap();
    let decoded: RowStore = serde_json::from_str(&json).unwrap();
    assert_eq!(decoded, store);
}

#[test]
fn set_cell_truncate_and_extend_store() {
    let mut a = RowStore::from_vecs(vec![
        vec![Some("1".into()), Some("alice".into())],
        vec![Some("2".into()), None],
    ]);
    let rev0 = a.rev();
    assert!(a.set_cell(1, 1, Some("bob")));
    assert!(a.rev() > rev0);
    assert_eq!(a.cell(1, 1), Some("bob"));
    assert!(a.set_cell(0, 1, None));
    assert_eq!(a.cell_opt(0, 1), Some(None));
    assert!(!a.set_cell(0, 5, Some("x")));

    let b = RowStore::from_vecs(vec![vec![Some("3".into()), Some("carol".into())]]);
    a.extend_store(&b);
    assert_eq!(a.len(), 3);
    assert_eq!(a.cell(2, 1), Some("carol"));

    a.truncate(2);
    assert_eq!(a.len(), 2);
    a.truncate(0);
    assert!(a.is_empty());
}

#[test]
fn memory_footprint_is_dramatically_smaller_than_nested_vecs() {
    let rows = 10_000usize;
    let cols = 20usize;
    let mut store = RowStore::with_capacity(rows, cols, rows * cols * 12);
    let mut raw_text_bytes = 0usize;
    for r in 0..rows {
        let mut rb = store.begin_row();
        for c in 0..cols {
            if (r + c) % 5 == 0 {
                rb.push_null();
            } else {
                let s = format!("val_{r}_{c}");
                raw_text_bytes += s.len();
                rb.push_str(&s);
            }
        }
    }
    store.shrink_to_fit();

    // Nested Vec<Vec<Option<String>>> lower-bound heap overhead:
    // outer Vec (rows * 24) + inner Vecs (rows * cols * 24)
    // + individual String heap allocations (non_null_cells * 32B min malloc bucket)
    let non_null_cells = rows * cols * 4 / 5;
    let nested_est = rows * 24 + rows * cols * 24 + non_null_cells * 32;
    let flat_bytes = store.estimated_heap_bytes();

    assert!(
        flat_bytes < nested_est / 2,
        "RowStore ({flat_bytes} B) should be <50% of nested Vec estimate ({nested_est} B; raw text = {raw_text_bytes} B)"
    );
}

#[test]
fn cache_ptr_is_unique_across_distinct_stores_and_set_cell_guards_overflow() {
    let a = RowStore::from_vecs(vec![vec![Some("1".into()), Some("x".into())]]);
    let key_a = a.cache_ptr();
    drop(a);
    let mut b = RowStore::from_vecs(vec![vec![Some("1".into()), Some("x".into())]]);
    assert_ne!(
        key_a,
        b.cache_ptr(),
        "fresh RowStore must not collide with dropped store's cache_ptr"
    );
    assert!(!b.set_cell(0, usize::MAX, Some("overflow")));
    assert!(!b.set_cell(usize::MAX, 0, Some("overflow")));
    assert_eq!(b.cell(0, 1), Some("x"));
}
