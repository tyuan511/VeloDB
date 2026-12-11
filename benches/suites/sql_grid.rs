use rusqlite::Connection;
use std::path::Path;
use velodeck::adapter::sqlite::SqliteAdapter;
use velodeck::adapter::{DatabaseAdapter, DbDriver, RowStore};
use velodeck::bench::{
    grid_auto_fit_width, grid_build_displayed_rows, grid_search_matches, grid_visible_cols_bench,
    sql_extract_and_sub_params, sql_highlight_count, sql_order_rows, sql_split_statements,
    sql_summarize_col, BenchLspHarness,
};

use super::common::*;

#[allow(clippy::too_many_arguments)]
pub(crate) fn run_sql_and_grid_suite(
    rt: &tokio::runtime::Runtime,
    results: &mut Vec<BenchStats>,
    filter: Option<&str>,
    scale: usize,
    tmp_dir_path: &Path,
    adapter_ro: &SqliteAdapter,
    db_orders: usize,
    rs_100k_rows: usize,
    bytes_100k: usize,
    sample_100k: &RowStore,
) {
    // 4. SQL Execution Speed & SQL Workbench / LSP / Highlighter
    // -----------------------------------------------------------------------
    println!("\n[4/5] SQL Execution & Workbench / LSP");
    run_async_bench(
        rt,
        results,
        filter,
        "sql_execution",
        "sqlite_point_lookup_pk",
        5,
        50 / scale,
        Some((1.0, "queries/s")),
        None,
        None,
        || adapter_ro.execute_sql("SELECT * FROM main.orders WHERE id = 24242;", true),
    );

    run_async_bench(
        rt,
        results,
        filter,
        "sql_execution",
        "sqlite_indexed_range_1k",
        3,
        30 / scale,
        Some((1_000.0, "rows/s")),
        None,
        None,
        || {
            adapter_ro.execute_sql(
                "SELECT id, user_id, amount, status FROM main.orders WHERE user_id BETWEEN 100 AND 400 LIMIT 1000;",
                true,
            )
        },
    );

    run_async_bench(
        rt,
        results,
        filter,
        "sql_execution",
        &format!("sqlite_aggregate_{}k", db_orders / 1000),
        2,
        15 / scale,
        Some((db_orders as f64, "rows/s")),
        None,
        None,
        || {
            adapter_ro.execute_sql(
                "SELECT category, status, COUNT(*), SUM(amount), AVG(amount) FROM main.orders GROUP BY category, status;",
                true,
            )
        },
    );

    run_async_bench(
        rt,
        results,
        filter,
        "sql_execution",
        "sqlite_join_order_limit_500",
        2,
        15 / scale,
        Some((500.0, "rows/s")),
        None,
        None,
        || {
            adapter_ro.execute_sql(
                "SELECT o.id, u.name, u.tier, o.amount, o.status \
                 FROM main.orders o JOIN main.users u ON u.id = o.user_id \
                 WHERE o.status = 'paid' AND o.amount > 500.0 \
                 ORDER BY o.amount DESC LIMIT 500;",
                true,
            )
        },
    );

    run_async_bench(
        rt,
        results,
        filter,
        "sql_execution",
        "sqlite_explain_query_plan",
        3,
        30 / scale,
        Some((1.0, "plans/s")),
        None,
        None,
        || {
            adapter_ro.explain_sql(
                "SELECT o.id, u.name FROM main.orders o JOIN main.users u ON u.id = o.user_id WHERE o.status = 'paid';",
            )
        },
    );

    run_async_bench(
        rt,
        results,
        filter,
        "sql_execution",
        "sqlite_concurrent_4x_queries",
        2,
        15 / scale,
        Some((4.0, "queries/s")),
        None,
        None,
        || async {
            let (a, b, c, d) = tokio::join!(
                adapter_ro.execute_sql("SELECT COUNT(*) FROM main.orders WHERE status = 'paid';", true),
                adapter_ro.execute_sql("SELECT COUNT(*) FROM main.orders WHERE status = 'shipped';", true),
                adapter_ro.execute_sql("SELECT * FROM main.orders WHERE user_id = 42 LIMIT 100;", true),
                adapter_ro.execute_sql("SELECT * FROM main.users WHERE id = 42;", true),
            );
            (a.is_ok(), b.is_ok(), c.is_ok(), d.is_ok())
        },
    );

    // Batch insert benchmark against a dedicated writable SQLite file
    let write_db_path = tmp_dir_path.join("bench_write.sqlite");
    {
        let c = Connection::open(&write_db_path).expect("open bench write sqlite");
        c.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE batch_t (id INTEGER PRIMARY KEY, k TEXT, v REAL);",
        ).expect("create bench_write table");
    }
    let adapter_rw = SqliteAdapter::new(sqlite_conn_config(&write_db_path, false)).expect("sqlite rw adapter");
    let mut batch_sql = String::from("BEGIN;\n");
    for i in 1..=2_000 {
        batch_sql.push_str(&format!(
            "INSERT INTO main.batch_t (k, v) VALUES ('k_{i}', {:.2});\n",
            i as f64 * 1.25
        ));
    }
    batch_sql.push_str("COMMIT;");
    run_async_bench(
        rt,
        results,
        filter,
        "sql_execution",
        "sqlite_batch_insert_2k_tx",
        1,
        5,
        Some((2_000.0, "rows/s")),
        None,
        None,
        || adapter_rw.execute_sql(&batch_sql, false),
    );

    let sql_1000 = build_large_sql_script(1_000);
    let sql_bytes = sql_1000.len();
    run_sync_bench(
        results,
        filter,
        "sql_execution",
        "sql_split_1000_statements",
        3,
        30 / scale,
        Some((1_000.0, "stmts/s")),
        None,
        Some(format!("{:.1} KB SQL", sql_bytes as f64 / 1024.0)),
        || sql_split_statements(&sql_1000),
    );

    run_sync_bench(
        results,
        filter,
        "sql_execution",
        "sql_highlight_runs_fast_lexer",
        3,
        30 / scale,
        Some((sql_bytes as f64 / (1024.0 * 1024.0), "MB/s")),
        None,
        Some(format!("{:.1} KB SQL", sql_bytes as f64 / 1024.0)),
        || sql_highlight_count(&sql_1000),
    );

    let param_stmts = vec![
        "SELECT * FROM orders WHERE tenant_id = :tenant AND status = {{status}} AND created_at >= $start_dt AND amount > :min_amt;".to_string(),
    ];
    let param_vals = vec![
        ("tenant".to_string(), "acme".to_string(), false),
        ("status".to_string(), "paid".to_string(), false),
        ("start_dt".to_string(), "2026-01-01".to_string(), false),
        ("min_amt".to_string(), "100".to_string(), true),
    ];
    run_sync_bench(
        results,
        filter,
        "sql_execution",
        "sql_param_extract_and_sub_1k",
        10,
        50,
        Some((1_000.0, "ops/s")),
        None,
        None,
        || {
            let mut acc = 0usize;
            for _ in 0..1_000 {
                acc = acc.wrapping_add(sql_extract_and_sub_params(
                    &param_stmts,
                    &param_vals,
                    DbDriver::Postgres,
                ));
            }
            acc
        },
    );

    let lsp = BenchLspHarness::new(500, 20);
    let lsp_queries: Vec<(Option<&str>, &str, &str, &str)> = vec![
        (None, "bench_table_04", "SELECT * FROM bench_table_04", "SELECT * FROM bench_table_04"),
        (
            Some("o"),
            "col_1",
            "SELECT o.col_1 FROM bench_table_0123 o JOIN bench_table_0456 u ON u.col_00 = o.col_01",
            "SELECT o.col_1",
        ),
        (
            None,
            "col_",
            "SELECT * FROM bench_table_0010 WHERE col_",
            "SELECT * FROM bench_table_0010 WHERE col_",
        ),
    ];
    run_sync_bench(
        results,
        filter,
        "sql_execution",
        "sql_lsp_500_tables_300_queries",
        3,
        20 / scale,
        Some((300.0, "completions/s")),
        None,
        None,
        || {
            let mut acc = 0usize;
            for _ in 0..100 {
                acc += lsp.complete_queries(&lsp_queries);
            }
            acc
        },
    );

    // -----------------------------------------------------------------------
    // 5. Large DataGrid Virtualization, Search, Sort & Viewport Kernels
    // -----------------------------------------------------------------------
    println!("\n[5/5] Large DataGrid Kernels");
    let wide_col_widths: Vec<f32> = (0..500).map(|i| 110.0 + ((i % 7) as f32) * 24.0).collect();
    let scroll_positions: Vec<f32> = (0..1_000).map(|i| (i as f32) * 65.0).collect();
    run_sync_bench(
        results,
        filter,
        "large_grid",
        "grid_col_culling_500cols_x1k",
        10,
        100 / scale,
        Some((1_000.0, "frames/s")),
        None,
        None,
        || grid_visible_cols_bench(&wide_col_widths, 1440.0, &scroll_positions),
    );

    run_sync_bench(
        results,
        filter,
        "large_grid",
        &format!("grid_displayed_rows_{}k", rs_100k_rows / 1000),
        3,
        30 / scale,
        Some((rs_100k_rows as f64, "rows/s")),
        None,
        None,
        || grid_build_displayed_rows(rs_100k_rows),
    );

    let all_cols: Vec<usize> = (0..16).collect();
    run_sync_bench(
        results,
        filter,
        "large_grid",
        &format!("grid_search_{}k_x16_ascii", rs_100k_rows / 1000),
        1,
        5,
        Some(((rs_100k_rows * 16) as f64, "cells/s")),
        Some(bytes_100k),
        None,
        || grid_search_matches(sample_100k, &all_cols, "shipped"),
    );

    run_sync_bench(
        results,
        filter,
        "large_grid",
        &format!("grid_search_{}k_x16_unicode", rs_100k_rows / 1000),
        1,
        5,
        Some(((rs_100k_rows * 16) as f64, "cells/s")),
        Some(bytes_100k),
        None,
        || grid_search_matches(sample_100k, &all_cols, "你好"),
    );

    run_sync_bench(
        results,
        filter,
        "large_grid",
        &format!("grid_sort_numeric_{}k", rs_100k_rows / 1000),
        1,
        5,
        Some((rs_100k_rows as f64, "rows/s")),
        None,
        None,
        || sql_order_rows(sample_100k, Some(2), false, ""),
    );

    run_sync_bench(
        results,
        filter,
        "large_grid",
        &format!("grid_sort_text_{}k", rs_100k_rows / 1000),
        1,
        5,
        Some((rs_100k_rows as f64, "rows/s")),
        None,
        None,
        || sql_order_rows(sample_100k, Some(5), true, ""),
    );

    run_sync_bench(
        results,
        filter,
        "large_grid",
        &format!("grid_filter_and_sort_{}k", rs_100k_rows / 1000),
        1,
        5,
        Some((rs_100k_rows as f64, "rows/s")),
        None,
        None,
        || sql_order_rows(sample_100k, Some(2), false, "paid"),
    );

    run_sync_bench(
        results,
        filter,
        "large_grid",
        "grid_auto_fit_16_columns",
        5,
        50 / scale,
        Some((16.0, "cols/s")),
        None,
        None,
        || {
            let mut sum = 0.0f32;
            for c in 0..16 {
                sum += grid_auto_fit_width(&format!("col_{c}"), "varchar(64)", sample_100k, c);
            }
            sum
        },
    );

    run_sync_bench(
        results,
        filter,
        "large_grid",
        &format!("grid_summarize_column_{}k", rs_100k_rows / 1000),
        1,
        5,
        Some((rs_100k_rows as f64, "rows/s")),
        None,
        None,
        || sql_summarize_col("amount", sample_100k, 2),
    );

}
