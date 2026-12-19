#![allow(clippy::type_complexity, clippy::too_many_arguments)]

use std::time::Instant;
use velodb::adapter::sqlite::SqliteAdapter;
use velodb::adapter::{ConnectionConfig, RowStore};

mod suites;
use suites::common::*;

fn main() -> anyhow::Result<()> {
    let opts = parse_cli();
    let filter = opts.filter.as_deref();
    let scale = if opts.quick { 4 } else { 1 };

    println!("==================================================================");
    println!(
        "VeloDB Rust Benchmark Suite ({})",
        if opts.quick { "quick mode" } else { "full mode" }
    );
    println!("==================================================================");

    let mut results = Vec::new();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .max_blocking_threads(16)
        .enable_all()
        .build()?;

    let tmp_dir = tempfile::tempdir()?;

    // -----------------------------------------------------------------------
    // 1. Startup & Config Subsystem
    // -----------------------------------------------------------------------
    println!("\n[1/5] Startup & Config Subsystem");
    let cfg_dir = tmp_dir.path().join("cfg");
    std::fs::create_dir_all(&cfg_dir)?;
    let settings = velodb::config::AppSettings::default();
    std::fs::write(
        cfg_dir.join("settings.json"),
        serde_json::to_string_pretty(&settings)?,
    )?;
    let sample_conns: Vec<ConnectionConfig> = (0..100)
        .map(|i| {
            let mut c = sqlite_conn_config(&tmp_dir.path().join(format!("db_{i}.sqlite")), false);
            c.id = format!("conn-{i}");
            c.name = format!("Connection {i}");
            c
        })
        .collect();
    let conns_json = serde_json::to_string_pretty(&sample_conns)?;
    let settings_json = serde_json::to_string_pretty(&settings)?;

    run_sync_bench(
        &mut results,
        filter,
        "startup_config",
        "settings_json_deserialize",
        10,
        200 / scale,
        Some((1.0, "ops/s")),
        None,
        None,
        || serde_json::from_str::<velodb::config::AppSettings>(&settings_json).unwrap(),
    );

    run_sync_bench(
        &mut results,
        filter,
        "startup_config",
        "connections_100_deserialize",
        5,
        100 / scale,
        Some((100.0, "conns/s")),
        None,
        None,
        || serde_json::from_str::<Vec<ConnectionConfig>>(&conns_json).unwrap(),
    );

    run_sync_bench(
        &mut results,
        filter,
        "startup_config",
        "tokio_runtime_4t_build",
        2,
        15 / scale.min(3),
        None,
        None,
        None,
        || {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .max_blocking_threads(16)
                .enable_all()
                .build()
                .unwrap()
        },
    );

    // -----------------------------------------------------------------------
    // 2. RowStore Memory Efficiency & Core Throughput
    // -----------------------------------------------------------------------
    println!("\n[2/5] Memory Efficiency & RowStore Core");
    let rs_100k_rows = if opts.quick { 25_000 } else { 100_000 };
    let rs_1m_rows = if opts.quick { 200_000 } else { 1_000_000 };

    let sample_100k = build_mixed_row_store(rs_100k_rows, 16);
    let bytes_100k = sample_100k.estimated_heap_bytes();
    let bytes_per_row_16 = bytes_100k as f64 / rs_100k_rows as f64;
    // Lower-bound heap footprint of Vec<Vec<Option<String>>> (outer + inner Vec + ~32B malloc per non-null cell)
    let non_null_100k = (rs_100k_rows * 16 * 7) / 8;
    let legacy_est_bytes = rs_100k_rows * 24 + rs_100k_rows * 16 * 24 + non_null_100k * 32;
    let mem_saving_pct = (1.0 - (bytes_100k as f64 / legacy_est_bytes as f64)) * 100.0;

    run_sync_bench(
        &mut results,
        filter,
        "memory_rowstore",
        &format!("row_store_build_{}k_x16", rs_100k_rows / 1000),
        1,
        5,
        Some(((rs_100k_rows * 16) as f64, "cells/s")),
        Some(bytes_100k),
        Some(format!("{bytes_per_row_16:.0} B/row, -{mem_saving_pct:.1}% vs nested Vec")),
        || build_mixed_row_store(rs_100k_rows, 16),
    );

    let sample_1m = build_mixed_row_store(rs_1m_rows, 8);
    let bytes_1m = sample_1m.estimated_heap_bytes();
    run_sync_bench(
        &mut results,
        filter,
        "memory_rowstore",
        &format!("row_store_build_{}k_x8", rs_1m_rows / 1000),
        1,
        3,
        Some(((rs_1m_rows * 8) as f64, "cells/s")),
        Some(bytes_1m),
        Some(format!("{:.0} B/row", bytes_1m as f64 / rs_1m_rows as f64)),
        || build_mixed_row_store(rs_1m_rows, 8),
    );

    run_sync_bench(
        &mut results,
        filter,
        "memory_rowstore",
        &format!("row_store_linear_scan_{}k_x8", rs_1m_rows / 1000),
        2,
        10 / scale.min(2),
        Some(((rs_1m_rows * 8) as f64, "cells/s")),
        Some(bytes_1m),
        None,
        || {
            let mut total_bytes = 0usize;
            for row in sample_1m.iter() {
                for cell in row.iter().flatten() {
                    total_bytes += cell.len();
                }
            }
            total_bytes
        },
    );

    let store_10k = build_mixed_row_store(10_000, 12);
    let store_10k_json = serde_json::to_string(&store_10k)?;
    run_sync_bench(
        &mut results,
        filter,
        "memory_rowstore",
        "row_store_serde_json_roundtrip_10k_x12",
        1,
        5,
        Some((10_000.0, "rows/s")),
        Some(store_10k_json.len()),
        None,
        || {
            let encoded = serde_json::to_string(&store_10k).unwrap();
            let decoded: RowStore = serde_json::from_str(&encoded).unwrap();
            decoded.len()
        },
    );
    drop(store_10k_json);
    drop(sample_1m);

    // -----------------------------------------------------------------------
    // 3. Data Loading & Import/Export Speed
    // -----------------------------------------------------------------------
    println!("\n[3/5] Data Loading & Import/Export Throughput");
    let db_orders = if opts.quick { 40_000 } else { 100_000 };
    let db_users = if opts.quick { 4_000 } else { 10_000 };
    let sqlite_path = tmp_dir.path().join("bench.sqlite");
    let seed_t0 = Instant::now();
    create_sqlite_bench_db(&sqlite_path, db_orders, db_users)?;
    println!(
        "  (seeded SQLite DB: {db_orders} orders + {db_users} users in {:.1} ms)",
        seed_t0.elapsed().as_secs_f64() * 1000.0
    );

    let adapter_ro = SqliteAdapter::new(sqlite_conn_config(&sqlite_path, true))?;
    suites::transfer::run_data_loading_suite(
        &rt,
        &mut results,
        filter,
        scale,
        opts.quick,
        tmp_dir.path(),
        &sqlite_path,
        db_orders,
        &adapter_ro,
    )?;
    suites::sql_grid::run_sql_and_grid_suite(
        &rt,
        &mut results,
        filter,
        scale,
        tmp_dir.path(),
        &adapter_ro,
        db_orders,
        rs_100k_rows,
        bytes_100k,
        &sample_100k,
    );
    if let Some(out_path) = opts.json_out {
        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let report = BenchReport {
            quick_mode: opts.quick,
            results,
        };
        std::fs::write(&out_path, serde_json::to_string_pretty(&report)?)?;
        println!("\nSaved Rust benchmark JSON to {}", out_path.display());
    }

    Ok(())
}
