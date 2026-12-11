use rusqlite::{Connection, OpenFlags};
use std::hint::black_box;
use std::path::Path;
use std::sync::Arc;
use velodeck::adapter::sqlite::SqliteAdapter;
use velodeck::adapter::{ColumnDef, DatabaseAdapter, DbDriver, TableDataQuery};
use velodeck::bench::{
    grid_format_csv, grid_format_insert_sql, grid_format_json, import_parse_and_infer_csv,
    import_parse_xlsx, import_write_xlsx,
};

use super::common::*;

pub(crate) fn run_data_loading_suite(
    rt: &tokio::runtime::Runtime,
    results: &mut Vec<BenchStats>,
    filter: Option<&str>,
    scale: usize,
    quick: bool,
    tmp_dir_path: &Path,
    sqlite_path: &Path,
    db_orders: usize,
    adapter_ro: &SqliteAdapter,
) -> anyhow::Result<()> {
    let structure = rt.block_on(adapter_ro.get_table_structure("main", "orders"))?;
    let order_cols: Arc<[ColumnDef]> = structure.columns;

    let q_first_100 = TableDataQuery {
        schema: "main".into(),
        table: "orders".into(),
        where_clause: None,
        sort_col: None,
        sort_asc: true,
        limit: 100,
        offset: 0,
    };
    run_async_bench(
        rt,
        results,
        filter,
        "data_loading",
        "sqlite_page_first_100",
        3,
        30 / scale,
        Some((100.0, "rows/s")),
        None,
        None,
        || async {
            adapter_ro
                .query_table_page(&q_first_100, &order_cols)
                .await
                .unwrap()
        },
    );

    let deep_offset = db_orders / 2;
    let q_deep = TableDataQuery {
        schema: "main".into(),
        table: "orders".into(),
        where_clause: None,
        sort_col: None,
        sort_asc: true,
        limit: 100,
        offset: deep_offset,
    };
    run_async_bench(
        rt,
        results,
        filter,
        "data_loading",
        &format!("sqlite_page_offset_{}k_limit_100", deep_offset / 1000),
        2,
        20 / scale,
        Some((100.0, "rows/s")),
        None,
        None,
        || async {
            adapter_ro
                .query_table_page(&q_deep, &order_cols)
                .await
                .unwrap()
        },
    );

    let q_10k = TableDataQuery {
        schema: "main".into(),
        table: "orders".into(),
        where_clause: None,
        sort_col: None,
        sort_asc: true,
        limit: 10_000,
        offset: 0,
    };
    run_async_bench(
        rt,
        results,
        filter,
        "data_loading",
        "sqlite_page_bulk_10k",
        2,
        10 / scale.min(2),
        Some((10_000.0, "rows/s")),
        None,
        None,
        || async {
            adapter_ro
                .query_table_page(&q_10k, &order_cols)
                .await
                .unwrap()
        },
    );

    let bulk_50k = if quick { 25_000 } else { 50_000 };
    let q_50k = TableDataQuery {
        schema: "main".into(),
        table: "orders".into(),
        where_clause: None,
        sort_col: None,
        sort_asc: true,
        limit: bulk_50k,
        offset: 0,
    };
    let bulk_page = rt.block_on(adapter_ro.query_table_page(&q_50k, &order_cols))?;
    assert_eq!(bulk_page.rows.len(), bulk_50k);
    let bulk_50k_mem = bulk_page.rows.estimated_heap_bytes();
    run_async_bench(
        rt,
        results,
        filter,
        "data_loading",
        &format!("sqlite_page_bulk_{}k", bulk_50k / 1000),
        1,
        5,
        Some((bulk_50k as f64, "rows/s")),
        Some(bulk_50k_mem),
        None,
        || async {
            adapter_ro
                .query_table_page(&q_50k, &order_cols)
                .await
                .unwrap()
        },
    );

    let q_filtered_sorted = TableDataQuery {
        schema: "main".into(),
        table: "orders".into(),
        where_clause: Some("status = 'paid' AND amount > 250".into()),
        sort_col: Some("amount".into()),
        sort_asc: false,
        limit: 1_000,
        offset: 0,
    };
    run_async_bench(
        rt,
        results,
        filter,
        "data_loading",
        "sqlite_page_filtered_sorted_1k",
        2,
        15 / scale,
        Some((1_000.0, "rows/s")),
        None,
        None,
        || async {
            adapter_ro
                .query_table_page(&q_filtered_sorted, &order_cols)
                .await
                .unwrap()
        },
    );

    let scans = [
        (format!("sqlite_scan_step_only_{}k", bulk_50k / 1000), false),
        (format!("sqlite_scan_value_refs_{}k", bulk_50k / 1000), true),
    ];
    if filter.is_none_or(|f| "data_loading".contains(f) || scans.iter().any(|(n, _)| n.contains(f)))
    {
        // Use the same fixture, projection, order and look-ahead row as the bulk page.
        // These controls deliberately exclude the adapter and RowStore.
        let db = Connection::open_with_flags(
            sqlite_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let mut stmt = db.prepare("SELECT * FROM main.orders ORDER BY id ASC LIMIT ?1")?;
        let columns = stmt.column_count();
        let scan_rows = bulk_50k + 1;
        for (name, read_cells) in scans {
            run_sync_bench(
                results,
                filter,
                "data_loading",
                &name,
                2,
                8,
                Some((scan_rows as f64, "rows/s")),
                None,
                Some("prepared scan, no RowStore".into()),
                || {
                    let mut rows = stmt.query([scan_rows as i64]).unwrap();
                    let mut count = 0;
                    while let Some(row) = rows.next().unwrap() {
                        if read_cells {
                            for col in 0..columns {
                                black_box(row.get_ref(col).unwrap());
                            }
                        } else {
                            black_box(row);
                        }
                        count += 1;
                    }
                    assert_eq!(count, scan_rows);
                },
            );
        }
    }

    let csv_rows = if quick { 15_000 } else { 50_000 };
    let csv_payload = build_large_csv(csv_rows);
    let csv_mb = csv_payload.len() as f64 / (1024.0 * 1024.0);
    run_sync_bench(
        results,
        filter,
        "data_loading",
        &format!("csv_parse_infer_batch_{}k", csv_rows / 1000),
        1,
        5,
        Some((csv_rows as f64, "rows/s")),
        None,
        Some(format!("{csv_mb:.2} MB input")),
        || import_parse_and_infer_csv("orders.csv", &csv_payload, "orders").unwrap(),
    );
    drop(csv_payload);

    let xlsx_rows_n = if quick { 3_000 } else { 10_000 };
    let xlsx_cols: Vec<String> = (0..8).map(|i| format!("col_{i}")).collect();
    let xlsx_data = build_vec_rows(xlsx_rows_n, 8);
    let xlsx_path = tmp_dir_path.join("bench.xlsx");
    run_sync_bench(
        results,
        filter,
        "data_loading",
        &format!("xlsx_write_{}k_x8", xlsx_rows_n / 1000),
        1,
        3,
        Some((xlsx_rows_n as f64, "rows/s")),
        None,
        None,
        || import_write_xlsx(&xlsx_path, "bench", &xlsx_cols, &xlsx_data).unwrap(),
    );
    run_sync_bench(
        results,
        filter,
        "data_loading",
        &format!("xlsx_parse_{}k_x8", xlsx_rows_n / 1000),
        1,
        3,
        Some((xlsx_rows_n as f64, "rows/s")),
        None,
        None,
        || import_parse_xlsx(&xlsx_path).unwrap(),
    );
    drop(xlsx_data);

    let export_rows_n = if quick { 15_000 } else { 50_000 };
    let export_cols: Vec<String> = (0..10).map(|i| format!("c_{i}")).collect();
    let export_rows = build_vec_rows(export_rows_n, 10);
    let export_refs: Vec<&Vec<Option<String>>> = export_rows.iter().collect();
    run_sync_bench(
        results,
        filter,
        "data_loading",
        &format!("export_format_csv_{}k_x10", export_rows_n / 1000),
        1,
        5,
        Some((export_rows_n as f64, "rows/s")),
        None,
        None,
        || grid_format_csv(&export_cols, &export_refs),
    );
    run_sync_bench(
        results,
        filter,
        "data_loading",
        &format!("export_format_json_{}k_x10", export_rows_n / 1000),
        1,
        5,
        Some((export_rows_n as f64, "rows/s")),
        None,
        None,
        || grid_format_json(&export_cols, &export_refs),
    );
    run_sync_bench(
        results,
        filter,
        "data_loading",
        &format!("export_format_insert_sql_{}k_x10", export_rows_n / 1000),
        1,
        5,
        Some((export_rows_n as f64, "rows/s")),
        None,
        None,
        || grid_format_insert_sql(DbDriver::Postgres, "public", "orders", &export_cols, &export_refs),
    );
    drop(export_refs);
    drop(export_rows);

    // -----------------------------------------------------------------------
    Ok(())
}
