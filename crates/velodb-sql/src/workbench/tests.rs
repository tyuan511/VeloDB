use super::*;



#[test]
fn formats_markdown_table_and_summarizes_columns() {
    let cols = vec!["id".into(), "note".into()];
    let rows = vec![
        vec![Some("10".into()), Some("a|b".into())],
        vec![Some("20".into()), None],
    ];
    let md = format_markdown_table(&cols, &rows);
    assert_eq!(
        md,
        "| id | note |\n| --- | --- |\n| 10 | a\\|b |\n| 20 | NULL |"
    );
    let store = velodb_core::RowStore::from_vecs(rows);
    assert_eq!(
        summarize_column("id", &store, 0).as_deref(),
        Some("id: 非空 2 · SUM 30 · AVG 15 · MIN 10 · MAX 20")
    );
    assert_eq!(
        summarize_column("note", &store, 1).as_deref(),
        Some("note: 非空 1/2 · NULL 1 · 去重 1")
    );
}

#[test]
fn sql_card_preview_preserves_utf8_boundaries_and_only_marks_a_truncated_query() {
    assert_eq!(sql_preview("SELECT\n'值'"), "SELECT '值'");
    let full = "字".repeat(180);
    assert_eq!(sql_preview(&full), full);
    assert_eq!(sql_preview(&format!("{full}😀")), format!("{full}…"));
}

#[test]
fn splits_sql_respecting_quotes_comments_and_dollar_blocks() {
    let script = r#"
-- first; ignored
SELECT 'a;b' AS s;
/* multi;
   line; comment */
CREATE FUNCTION f() RETURNS void AS $$
BEGIN
  PERFORM 1;
  PERFORM 2;
END;
$$ LANGUAGE plpgsql;
SELECT 42
"#;
    let spans = split_sql_statements(script);
    assert_eq!(spans.len(), 3);
    assert!(spans[0].sql.ends_with("SELECT 'a;b' AS s"));
    assert!(spans[1].sql.contains("CREATE FUNCTION f()"));
    assert!(spans[1].sql.ends_with("$$ LANGUAGE plpgsql"));
    assert_eq!(spans[2].sql, "SELECT 42");

    // Trailing comment-only tail is ignored
    let with_tail = format!("{script};\n-- trailing comment\n/* block */");
    assert_eq!(split_sql_statements(&with_tail).len(), 3);

    // Cursor inside second statement
    let mid = spans[1].start + 20;
    assert_eq!(
        statement_at_cursor(script, mid, false).as_deref(),
        Some(spans[1].sql.as_str())
    );

    // Selection overrides run_behavior
    let sel_run = select_sql_to_run(
        script,
        spans[0].start..spans[0].end,
        spans[2].start,
        "statement",
        false,
        false,
    );
    assert_eq!(sel_run, vec![spans[0].sql.clone()]);

    // "all" runs every statement
    let all_run = select_sql_to_run(script, 0..0, 0, "all", false, false);
    assert_eq!(all_run.len(), 3);

    // PostgreSQL standard_conforming_strings: backslash is literal in '...'
    let pg_backslash = "SELECT 'C:\\'; SELECT 2;";
    let pg_spans = split_sql_statements(pg_backslash);
    assert_eq!(pg_spans.len(), 2);
    assert_eq!(pg_spans[0].sql, "SELECT 'C:\\'");
    assert_eq!(pg_spans[1].sql, "SELECT 2");

    // PostgreSQL E'...' supports backslash escapes
    let pg_escape = "SELECT E'a\\'b;c'; SELECT 2;";
    let pg_esc_spans = split_sql_statements(pg_escape);
    assert_eq!(pg_esc_spans.len(), 2);
    assert_eq!(pg_esc_spans[0].sql, "SELECT E'a\\'b;c'");
    assert_eq!(pg_esc_spans[1].sql, "SELECT 2");
}

#[test]
fn detects_dangerous_sql_and_ignores_safe_queries() {
    assert!(detect_dangerous_sql(&["SELECT * FROM users".into()], false).is_empty());
    assert!(detect_dangerous_sql(&["DELETE FROM users WHERE id = 1".into()], false).is_empty());
    assert!(detect_dangerous_sql(
        &["UPDATE users SET active = false WHERE id = 1".into()],
        false
    )
    .is_empty());

    // Missing WHERE (including WHERE hidden in comments or strings)
    assert!(!detect_dangerous_sql(&["DELETE FROM users".into()], false).is_empty());
    assert!(
        !detect_dangerous_sql(&["DELETE FROM users -- WHERE id = 1".into()], false).is_empty()
    );
    assert!(
        !detect_dangerous_sql(&["UPDATE users SET note = 'WHERE id=1'".into()], false)
            .is_empty()
    );

    // DROP / TRUNCATE / ALTER DROP
    assert!(!detect_dangerous_sql(&["/* c */ DROP TABLE users".into()], false).is_empty());
    assert!(!detect_dangerous_sql(&["TRUNCATE TABLE audit_logs".into()], false).is_empty());
    assert!(
        !detect_dangerous_sql(&["ALTER TABLE users DROP COLUMN phone".into()], false)
            .is_empty()
    );

    // Dollar-quoted strings and CTEs
    assert!(
        !detect_dangerous_sql(&["UPDATE users SET body = $$WHERE id = 1$$".into()], false)
            .is_empty()
    );
    assert!(!detect_dangerous_sql(
        &["WITH stale AS (SELECT id FROM users WHERE active = false) DELETE FROM users".into()],
        false
    )
    .is_empty());
    assert!(detect_dangerous_sql(
        &["WITH stale AS (SELECT id FROM users) DELETE FROM users WHERE id IN (SELECT id FROM stale)".into()],
        false
    )
    .is_empty());

    // Redis FLUSHALL (JSON, plain CLI, and quoted CLI command)
    assert!(!detect_dangerous_sql(&[r#"{"command":["FLUSHALL"]}"#.into()], true).is_empty());
    assert!(!detect_dangerous_sql(&["FLUSHDB".into()], true).is_empty());
    assert!(!detect_dangerous_sql(&[r#""FLUSHALL""#.into()], true).is_empty());
    assert!(detect_dangerous_sql(&[r#"{"command":["GET","k"]}"#.into()], true).is_empty());
}

#[test]
fn ignores_pg_escape_strings_and_array_slices_in_parameter_scan() {
    let sqls = vec![
        r"SELECT E'it\'s :not_a_param', arr[:n], arr[1 : m], col FROM t WHERE id = :real_id"
            .to_string(),
    ];
    let params = super::extract_sql_parameters(&sqls, false);
    assert_eq!(params, vec![(":real_id".to_string(), "real_id".to_string())]);
}

#[test]
fn extracts_and_substitutes_sql_parameters_ignoring_casts_strings_and_comments() {
    let sqls = vec![
        "SELECT id::bigint, ':not_a_param' /* :ignored */ FROM orders WHERE user_id = :uid AND status = {{status}} AND total >= $1 AND created_at > '2026-01-01 12:30:00' -- $2\nAND tenant_id = :uid".to_string(),
    ];
    let params = super::extract_sql_parameters(&sqls, false);
    assert_eq!(
        params,
        vec![
            (":uid".to_string(), "uid".to_string()),
            ("{{status}}".to_string(), "status".to_string()),
            ("$1".to_string(), "$1".to_string()),
        ]
    );

    let bound = super::substitute_sql_parameters(
        &sqls,
        &[
            (":uid".into(), "42".into(), false),
            ("{{status}}".into(), "paid".into(), false),
            ("$1".into(), "100.5".into(), false),
        ],
        velodb_core::DbDriver::Postgres,
        false,
    );
    assert!(bound[0].contains("user_id = 42"));
    assert!(bound[0].contains("status = 'paid'"));
    assert!(bound[0].contains("total >= 100.5"));
    assert!(bound[0].contains("tenant_id = 42"));
    assert!(bound[0].contains("id::bigint"));
    assert!(bound[0].contains("':not_a_param'"));

    // Leading-zero codes remain strings; raw SQL mode inserts verbatim
    let code_bound = super::substitute_sql_parameters(
        &["SELECT * FROM t WHERE zip = :zip AND id IN (:ids) AND note = :note".into()],
        &[
            (":zip".into(), "00123".into(), false),
            (":ids".into(), "1, 2, 3".into(), true),
            (":note".into(), "NULL".into(), false),
        ],
        velodb_core::DbDriver::Postgres,
        false,
    );
    assert_eq!(
        code_bound[0],
        "SELECT * FROM t WHERE zip = '00123' AND id IN (1, 2, 3) AND note = NULL"
    );
}

#[test]
fn sorts_and_filters_sql_results_numerically_with_nulls_last() {
    let rows = velodb_core::RowStore::from_vecs(vec![
        vec![Some("10".into()), Some("Beta".into())],
        vec![None, Some("Gamma".into())],
        vec![Some("2".into()), Some("alpha".into())],
    ]);
    assert_eq!(
        super::compute_sql_result_row_order(&rows, Some(0), true, ""),
        vec![2, 0, 1]
    );
    assert_eq!(
        super::compute_sql_result_row_order(&rows, Some(0), false, ""),
        vec![0, 2, 1]
    );
    assert_eq!(
        super::compute_sql_result_row_order(&rows, Some(1), true, "a"),
        vec![2, 0, 1]
    );
    assert_eq!(
        super::compute_sql_result_row_order(&rows, None, true, "alp"),
        vec![2]
    );

    // Regression: mixed numeric/text column must define a strict total order (no driftsort panic)
    // and preserve 64-bit integer precision beyond f64's 2^53 mantissa.
    let mut mixed = velodb_core::RowStore::new();
    for _ in 0..40 {
        mixed.push(vec![Some("10".into())]);
        mixed.push(vec![Some("2".into())]);
        mixed.push(vec![Some("1a".into())]);
        mixed.push(vec![None]);
    }
    mixed.push(vec![Some("9007199254740993".into())]);
    mixed.push(vec![Some("9007199254740992".into())]);
    let asc = super::compute_sql_result_row_order(&mixed, Some(0), true, "");
    assert_eq!(asc.len(), mixed.len());
    let vals: Vec<Option<&str>> = asc.iter().map(|&i| mixed.cell(i, 0)).collect();
    let pos_992 = vals.iter().position(|v| *v == Some("9007199254740992")).unwrap();
    let pos_993 = vals.iter().position(|v| *v == Some("9007199254740993")).unwrap();
    assert!(pos_992 < pos_993);
    assert_eq!(vals.last().copied().flatten(), None);
}

#[test]
fn text_sort_preserves_case_ties_unicode_and_original_row_order() {
    let rows = velodb_core::RowStore::from_vecs(
        [
            Some("beta"),
            Some("Beta"),
            Some("beta"),
            None,
            Some("ΟΣ"),
            Some("Ος"),
            Some("ος"),
            Some("οσ"),
            Some("İ"),
            Some("i\u{307}"),
        ]
        .into_iter()
        .map(|value| vec![value.map(str::to_owned)])
        .collect(),
    );
    assert_eq!(
        super::compute_sql_result_row_order(&rows, Some(0), true, ""),
        vec![1, 0, 2, 9, 8, 5, 6, 4, 7, 3],
    );
    assert_eq!(
        super::compute_sql_result_row_order(&rows, Some(0), false, ""),
        vec![7, 4, 6, 5, 8, 9, 0, 2, 1, 3],
    );
    assert_eq!(
        super::compute_sql_result_row_order(&rows, Some(0), false, "BETA"),
        vec![0, 2, 1],
    );
}

#[test]
fn parameter_scan_handles_array_literals_clickhouse_escapes_phones_and_comments() {
    // PostgreSQL ARRAY[:t1, :t2] and ClickHouse IN [:a, :b] must extract params,
    // while arr[:n] slices remain ignored.
    let pg_params = super::extract_sql_parameters(
        &["SELECT arr[:n] FROM t WHERE tags && ARRAY[:t1, :t2] AND status = {{ status }} AND s2 = {{status}}".into()],
        false,
    );
    assert_eq!(
        pg_params,
        vec![
            (":t1".into(), "t1".into()),
            (":t2".into(), "t2".into()),
            ("{{status}}".into(), "status".into()),
        ]
    );

    // ClickHouse backslash escaping in parameter substitution prevents quote breakout.
    let ch_bound = super::substitute_sql_parameters(
        &["SELECT * FROM t WHERE id IN [:a, :b] AND path = :p".into()],
        &[
            (":a".into(), "1".into(), false),
            (":b".into(), "+8613800138000".into(), false),
            (":p".into(), r"C:\logs\".into(), false),
        ],
        velodb_core::DbDriver::Clickhouse,
        true,
    );
    assert_eq!(
        ch_bound[0],
        r"SELECT * FROM t WHERE id IN [1, '+8613800138000'] AND path = 'C:\\logs\\'"
    );

    // Unclosed dollar tag & MySQL `#` comment must not leak false parameters; `$1$` is not a dollar tag.
    assert!(super::extract_sql_parameters(&["SELECT $longtag$:hidden".into()], false).is_empty());
    assert!(super::extract_sql_parameters(&["# filter :commented\nSELECT 1".into()], true).is_empty());

    // Safe Mode catches MongoDB $out / $merge write pipelines and Redis SWAPDB / EVAL.
    assert!(!detect_dangerous_sql(
        &[r#"{"collection":"tmp","aggregate":[{"$out":"prod_users"}]}"#.into()],
        true
    )
    .is_empty());
    assert!(!detect_dangerous_sql(&["SWAPDB 0 1".into()], true).is_empty());

    // Markdown escaping preserves `\|` without splitting GFM columns.
    let md = super::format_markdown_table(
        &["expr".into()],
        &[vec![Some(r"a\|b".into())]],
    );
    assert!(md.contains(r"| a\\\|b |"), "unexpected markdown: {md}");
}

#[test]
fn analyze_single_table_select_identifies_editable_and_readonly_queries() {
    use super::{analyze_single_table_select, SelectColumnOrigin};

    let star = analyze_single_table_select("SELECT * FROM `jobs` WHERE id = 8;").unwrap();
    assert_eq!(star.schema, None);
    assert_eq!(star.table, "jobs");
    assert!(star.table_quoted);
    assert_eq!(star.columns, vec![SelectColumnOrigin::Wildcard]);

    let aliased = analyze_single_table_select(
        "SELECT j.id, j.hardware AS hw, 1 + 1 AS two FROM mydb.jobs AS j WHERE j.id IN (SELECT id FROM other) ORDER BY j.id DESC LIMIT 50",
    )
    .unwrap();
    assert_eq!(aliased.schema.as_deref(), Some("mydb"));
    assert_eq!(aliased.table, "jobs");
    assert_eq!(aliased.alias.as_deref(), Some("j"));
    assert_eq!(
        aliased.columns,
        vec![
            SelectColumnOrigin::Column {
                source_col: "id".into(),
                output_name: "id".into(),
            },
            SelectColumnOrigin::Column {
                source_col: "hardware".into(),
                output_name: "hw".into(),
            },
            SelectColumnOrigin::Computed,
        ]
    );

    assert!(analyze_single_table_select("SELECT DISTINCT user_id FROM jobs").is_none());
    assert!(analyze_single_table_select("SELECT * FROM jobs JOIN users ON jobs.user_id = users.id").is_none());
    assert!(analyze_single_table_select("SELECT * FROM jobs, users").is_none());
    assert!(analyze_single_table_select("SELECT user_id, COUNT(*) FROM jobs GROUP BY user_id").is_none());
    assert!(analyze_single_table_select("WITH cte AS (SELECT * FROM jobs) SELECT * FROM cte").is_none());
    assert!(analyze_single_table_select("SELECT * FROM (SELECT * FROM jobs) t").is_none());
    assert!(analyze_single_table_select("SELECT * FROM jobs UNION ALL SELECT * FROM jobs").is_none());
}

#[test]
fn editor_actions_comment_duplicate_delete_move_select_and_case() {
    use super::{
        delete_lines, duplicate_line_or_selection, move_lines_down, move_lines_up,
        select_line_range, toggle_block_comment, toggle_case, toggle_line_comments,
    };

    let apply = |s: &str, edit: super::EditorTextEdit| -> String {
        let mut out = s.to_string();
        out.replace_range(edit.replace_range, &edit.replacement);
        out
    };

    // 1. Line comment & uncomment on single line (including UTF-8 and caret tracking)
    let sql = "SELECT 查询 FROM users;";
    let c1 = toggle_line_comments(sql, 7, 7, false, "-- ").unwrap();
    let res1 = apply(sql, c1.clone());
    assert_eq!(res1, "-- SELECT 查询 FROM users;");
    assert_eq!(c1.new_selection, 10..10);

    let c2 = toggle_line_comments(&res1, c1.new_selection.start, c1.new_selection.end, false, "-- ").unwrap();
    assert_eq!(apply(&res1, c2.clone()), sql);
    assert_eq!(c2.new_selection, 7..7);

    // 2. Line comment on empty line & multi-line selection with indentation + trailing newline
    let empty_edit = toggle_line_comments("", 0, 0, false, "-- ").unwrap();
    assert_eq!(apply("", empty_edit.clone()), "-- ");
    assert_eq!(empty_edit.new_selection, 3..3);

    let multi = "  SELECT id\n    FROM jobs\n  WHERE id = 1;\n";
    let mc1 = toggle_line_comments(multi, 0, 26, false, "-- ").unwrap();
    let mres1 = apply(multi, mc1.clone());
    assert_eq!(mres1, "  -- SELECT id\n  --   FROM jobs\n  WHERE id = 1;\n");
    let mc2 = toggle_line_comments(&mres1, mc1.new_selection.start, mc1.new_selection.end, false, "-- ").unwrap();
    assert_eq!(apply(&mres1, mc2), multi);

    // Uncomment tight `--foo` without trailing space
    let tight = "--SELECT 1\n--SELECT 2";
    let tu = toggle_line_comments(tight, 0, tight.len(), false, "-- ").unwrap();
    assert_eq!(apply(tight, tu), "SELECT 1\nSELECT 2");

    // 3. Block comment wrap & unwrap
    let bc_src = "SELECT id FROM jobs";
    let bc1 = toggle_block_comment(bc_src, 7, 9, false);
    let bres1 = apply(bc_src, bc1.clone());
    assert_eq!(bres1, "SELECT /* id */ FROM jobs");
    assert_eq!(bc1.new_selection, 10..12);
    let bc2 = toggle_block_comment(&bres1, bc1.new_selection.start, bc1.new_selection.end, false);
    assert_eq!(apply(&bres1, bc2.clone()), bc_src);
    assert_eq!(bc2.new_selection, 7..9);

    // 4. Duplicate line & duplicate selection
    let dup_line = duplicate_line_or_selection("SELECT 1;\nSELECT 2;", 3, 3, false);
    assert_eq!(apply("SELECT 1;\nSELECT 2;", dup_line.clone()), "SELECT 1;\nSELECT 1;\nSELECT 2;");
    assert_eq!(dup_line.new_selection, 13..13);

    let dup_sel = duplicate_line_or_selection("SELECT id FROM t", 7, 9, false);
    assert_eq!(apply("SELECT id FROM t", dup_sel.clone()), "SELECT idid FROM t");
    assert_eq!(dup_sel.new_selection, 9..11);

    // 5. Delete line
    let del1 = delete_lines("a\nbbbbb\ncc", 6, 6).unwrap();
    assert_eq!(apply("a\nbbbbb\ncc", del1.clone()), "a\ncc");
    assert_eq!(del1.new_selection, 4..4);
    let del_last = delete_lines("a\nbb", 3, 3).unwrap();
    assert_eq!(apply("a\nbb", del_last.clone()), "a");
    assert_eq!(del_last.new_selection, 1..1);

    // 6. Move lines up & down
    let doc = "line1\nline2\nline3";
    let up = move_lines_up(doc, 8, 8, false).unwrap();
    let up_doc = apply(doc, up.clone());
    assert_eq!(up_doc, "line2\nline1\nline3");
    assert_eq!(up.new_selection, 2..2);

    let down = move_lines_down(&up_doc, up.new_selection.start, up.new_selection.end, false).unwrap();
    assert_eq!(apply(&up_doc, down.clone()), doc);
    assert_eq!(down.new_selection, 8..8);

    // 7. Select line & extend
    let s1 = select_line_range(doc, 2, 2);
    assert_eq!(s1, 0..6);
    let s2 = select_line_range(doc, s1.start, s1.end);
    assert_eq!(s2, 0..12);

    // 8. Toggle case on selection and on word under caret
    let tc1 = toggle_case("select * from jobs", 0, 6, false).unwrap();
    assert_eq!(apply("select * from jobs", tc1), "SELECT * from jobs");
    let tc2 = toggle_case("SELECT * FROM JOBS", 15, 15, false).unwrap();
    assert_eq!(apply("SELECT * FROM JOBS", tc2), "SELECT * FROM jobs");
}

#[test]
fn cursor_statement_index_dangerous_target_and_bare_filter() {
    let sql = "SELECT 1;\nSELECT 2;\nSELECT 3;";
    assert_eq!(super::cursor_statement_index(sql, 2, false), Some((1, 3)));
    assert_eq!(super::cursor_statement_index(sql, 12, false), Some((2, 3)));
    assert_eq!(super::cursor_statement_index(sql, 22, false), Some((3, 3)));

    assert_eq!(
        super::extract_dangerous_target_table("DELETE FROM public.orders;"),
        Some("public.orders".to_string())
    );
    assert_eq!(
        super::extract_dangerous_target_table("UPDATE users SET a = 1"),
        Some("users".to_string())
    );
    assert_eq!(
        super::extract_dangerous_target_table("TRUNCATE TABLE audit_logs"),
        Some("audit_logs".to_string())
    );
    assert_eq!(super::extract_dangerous_target_table("SELECT * FROM users"), None);

    assert!(super::is_bare_term_filter("alice"));
    assert!(!super::is_bare_term_filter(""));
    assert!(!super::is_bare_term_filter("id = 123"));
    assert!(!super::is_bare_term_filter("name ILIKE '%alice%'"));
    assert!(!super::is_bare_term_filter("deleted_at IS NULL"));
}
