use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use velodb::adapter::sqlite::SqliteAdapter;
use velodb::adapter::{
    ColumnDef, ConnectionConfig, DatabaseAdapter, DbDriver, RowStore, SslMode, TableDataQuery,
};
use velodb::bench::{
    grid_auto_fit_width, grid_build_displayed_rows, grid_format_csv, grid_format_insert_sql,
    grid_format_json, grid_search_matches, grid_visible_cols_bench, import_parse_and_infer_csv,
    import_parse_xlsx, import_write_xlsx, sql_extract_and_sub_params, sql_highlight_count,
    sql_order_rows, sql_split_statements, sql_summarize_col, BenchLspHarness,
};

#[derive(Clone, Copy)]
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    #[inline]
    fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    #[inline]
    fn gen_range(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper.max(1)
    }
}

#[derive(Serialize, Clone)]
struct BenchStats {
    name: String,
    category: String,
    iterations: usize,
    min_ms: f64,
    median_ms: f64,
    mean_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
    max_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    throughput_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    throughput_value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    memory_bytes: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<String>,
}

#[derive(Serialize)]
struct BenchReport {
    quick_mode: bool,
    results: Vec<BenchStats>,
}

struct CliOpts {
    json_out: Option<PathBuf>,
    filter: Option<String>,
    quick: bool,
}

fn parse_cli() -> CliOpts {
    let mut json_out = std::env::var_os("VELODB_BENCH_JSON_OUT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);
    let mut filter = None;
    let mut quick = std::env::var_os("VELODB_BENCH_QUICK").is_some();

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--json" => {
                if let Some(path) = args.next() {
                    json_out = Some(PathBuf::from(path));
                }
            }
            "--filter" => {
                filter = args.next();
            }
            "--quick" => {
                quick = true;
            }
            _ => {}
        }
    }
    CliOpts {
        json_out,
        filter,
        quick,
    }
}

fn compute_stats(
    category: &str,
    name: &str,
    samples_ms: &[f64],
    work_units: Option<(f64, &str)>,
    memory_bytes: Option<usize>,
    note: Option<String>,
) -> BenchStats {
    let mut sorted = samples_ms.to_vec();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let n = sorted.len().max(1);
    let sum: f64 = sorted.iter().sum();
    let mean_ms = sum / n as f64;
    let median_ms = sorted[n / 2];
    let p95_ms = sorted[((n - 1) * 95) / 100];
    let p99_ms = sorted[((n - 1) * 99) / 100];
    let min_ms = *sorted.first().unwrap_or(&0.0);
    let max_ms = *sorted.last().unwrap_or(&0.0);

    let (throughput_value, throughput_label) = if let Some((units, unit_label)) = work_units {
        if median_ms > 0.0 {
            (Some(units / (median_ms / 1000.0)), Some(unit_label.to_string()))
        } else {
            (None, None)
        }
    } else {
        (None, None)
    };

    BenchStats {
        name: name.to_string(),
        category: category.to_string(),
        iterations: samples_ms.len(),
        min_ms,
        median_ms,
        mean_ms,
        p95_ms,
        p99_ms,
        max_ms,
        throughput_label,
        throughput_value,
        memory_bytes,
        note,
    }
}

fn run_sync_bench<F, R>(
    results: &mut Vec<BenchStats>,
    filter: Option<&str>,
    category: &str,
    name: &str,
    warmup: usize,
    iters: usize,
    work_units: Option<(f64, &str)>,
    memory_bytes: Option<usize>,
    note: Option<String>,
    mut f: F,
) where
    F: FnMut() -> R,
{
    if let Some(flt) = filter {
        if !name.contains(flt) && !category.contains(flt) {
            return;
        }
    }
    for _ in 0..warmup {
        black_box(f());
    }
    let mut samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let t0 = Instant::now();
        black_box(f());
        samples.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let st = compute_stats(category, name, &samples, work_units, memory_bytes, note);
    print_stat_line(&st);
    results.push(st);
}

fn run_async_bench<F, Fut, R>(
    rt: &tokio::runtime::Runtime,
    results: &mut Vec<BenchStats>,
    filter: Option<&str>,
    category: &str,
    name: &str,
    warmup: usize,
    iters: usize,
    work_units: Option<(f64, &str)>,
    memory_bytes: Option<usize>,
    note: Option<String>,
    mut f: F,
) where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = R>,
{
    if let Some(flt) = filter {
        if !name.contains(flt) && !category.contains(flt) {
            return;
        }
    }
    for _ in 0..warmup {
        black_box(rt.block_on(f()));
    }
    let mut samples = Vec::with_capacity(iters);
    for _ in 0..iters {
        let t0 = Instant::now();
        black_box(rt.block_on(f()));
        samples.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    let st = compute_stats(category, name, &samples, work_units, memory_bytes, note);
    print_stat_line(&st);
    results.push(st);
}

fn print_stat_line(s: &BenchStats) {
    let tp = match (s.throughput_value, s.throughput_label.as_deref()) {
        (Some(v), Some(lbl)) if v >= 1_000_000.0 => format!(" | {:.2}M {lbl}", v / 1_000_000.0),
        (Some(v), Some(lbl)) if v >= 1_000.0 => format!(" | {:.1}K {lbl}", v / 1_000.0),
        (Some(v), Some(lbl)) => format!(" | {:.1} {lbl}", v),
        _ => String::new(),
    };
    let mem = s
        .memory_bytes
        .map(|b| format!(" | mem {:.2} MB", b as f64 / (1024.0 * 1024.0)))
        .unwrap_or_default();
    let note = s
        .note
        .as_deref()
        .map(|n| format!(" | {n}"))
        .unwrap_or_default();
    println!(
        "  [{:<14}] {:<36} med {:>8.3} ms | p95 {:>8.3} ms | min {:>8.3} ms{}{}{}",
        s.category, s.name, s.median_ms, s.p95_ms, s.min_ms, tp, mem, note
    );
}

fn build_mixed_row_store(rows: usize, cols: usize) -> RowStore {
    let mut rng = Rng::new(0x5eed_cafe_1234_5678);
    let categories = ["electronics", "books", "apparel", "home", "sports", "cloud"];
    let statuses = ["paid", "pending", "shipped", "refunded"];
    let mut store = RowStore::with_capacity(rows, cols, rows * cols * 12);
    for r in 0..rows {
        let mut rb = store.begin_row();
        for c in 0..cols {
            match c % 8 {
                0 => rb.push_display(r as i64 + 1),
                1 => rb.push_display((rng.next_u64() % 100_000) as i64),
                2 => {
                    let v = (rng.next_u64() % 50_000) as f64 / 100.0;
                    rb.push_display(format_args!("{v:.2}"));
                }
                3 => rb.push_str(categories[rng.gen_range(categories.len())]),
                4 => rb.push_str(statuses[rng.gen_range(statuses.len())]),
                5 => {
                    if r % 7 == 0 {
                        rb.push_null();
                    } else {
                        rb.push_str(&format!("user_{}@velodb.dev", r % 10_000));
                    }
                }
                6 => rb.push_str("2026-12-04 14:22:08"),
                _ => rb.push_str("你好 VeloDB item payload"),
            }
        }
        rb.finish();
    }
    store
}

fn build_vec_rows(rows: usize, cols: usize) -> Vec<Vec<Option<String>>> {
    let store = build_mixed_row_store(rows, cols);
    (0..store.len())
        .filter_map(|i| store.get(i).map(|r| r.to_owned_vec()))
        .collect()
}

fn create_sqlite_bench_db(path: &Path, order_rows: usize, user_rows: usize) -> anyhow::Result<()> {
    let mut conn = Connection::open(path)?;
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        CREATE TABLE users (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            email TEXT NOT NULL,
            tier TEXT NOT NULL,
            country TEXT NOT NULL,
            created_at TEXT NOT NULL
        );
        CREATE TABLE orders (
            id INTEGER PRIMARY KEY,
            user_id INTEGER NOT NULL,
            category TEXT NOT NULL,
            status TEXT NOT NULL,
            amount REAL NOT NULL,
            currency TEXT NOT NULL,
            region TEXT NOT NULL,
            created_at TEXT NOT NULL,
            notes TEXT,
            payload TEXT NOT NULL
        );
        ",
    )?;

    let categories = ["electronics", "books", "apparel", "home", "sports", "cloud"];
    let statuses = ["paid", "pending", "shipped", "refunded"];
    let tiers = ["free", "pro", "team", "enterprise"];
    let countries = ["US", "CN", "JP", "DE", "GB", "SG"];
    let mut rng = Rng::new(0xdead_beef_cafe_0001);

    {
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO users (id, name, email, tier, country, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            )?;
            for i in 1..=user_rows {
                let tier = tiers[rng.gen_range(tiers.len())];
                let country = countries[rng.gen_range(countries.len())];
                stmt.execute(rusqlite::params![
                    i as i64,
                    format!("User {i}"),
                    format!("user{i}@example.com"),
                    tier,
                    country,
                    "2026-01-15 08:30:00",
                ])?;
            }
        }
        tx.commit()?;
    }

    {
        let tx = conn.transaction()?;
        {
            let mut stmt = tx.prepare(
                "INSERT INTO orders (id, user_id, category, status, amount, currency, region, created_at, notes, payload)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for i in 1..=order_rows {
                let uid = (rng.gen_range(user_rows) + 1) as i64;
                let cat = categories[rng.gen_range(categories.len())];
                let st = statuses[rng.gen_range(statuses.len())];
                let amount = ((rng.next_u64() % 100_000) as f64) / 100.0 + 1.0;
                let region = countries[rng.gen_range(countries.len())];
                let notes = if i % 5 == 0 {
                    None
                } else {
                    Some(format!("order note #{i}"))
                };
                let payload = format!(r#"{{"sku":"SKU-{:06}","qty":{},"vip":{}}}"#, i % 5000, (i % 7) + 1, i % 9 == 0);
                stmt.execute(rusqlite::params![
                    i as i64,
                    uid,
                    cat,
                    st,
                    amount,
                    "USD",
                    region,
                    "2026-12-04 10:15:30",
                    notes,
                    payload,
                ])?;
            }
        }
        tx.commit()?;
    }

    conn.execute_batch(
        "
        CREATE INDEX idx_orders_user_id ON orders(user_id);
        CREATE INDEX idx_orders_status_amount ON orders(status, amount);
        CREATE INDEX idx_orders_category ON orders(category);
        ANALYZE;
        ",
    )?;
    Ok(())
}

fn sqlite_conn_config(path: &Path, read_only: bool) -> ConnectionConfig {
    ConnectionConfig {
        id: "bench-sqlite".into(),
        driver: DbDriver::Sqlite,
        name: "BenchSQLite".into(),
        env: "local".into(),
        label: "Bench".into(),
        color: "#3b82f6".into(),
        host: String::new(),
        port: 0,
        database: "main".into(),
        username: String::new(),
        password: String::new(),
        file_path: Some(path.to_string_lossy().into_owned()),
        driver_uri: None,
        ssl_mode: SslMode::Disable,
        ssh: None,
        read_only,
        mcp_allowed: false,
        group: None,
        pinned: false,
    }
}

fn build_large_sql_script(statements: usize) -> String {
    let mut out = String::with_capacity(statements * 140);
    for i in 0..statements {
        out.push_str(&format!(
            "-- statement {i}\nSELECT o.id, o.user_id, o.amount, u.name FROM main.orders AS o \
             JOIN main.users AS u ON u.id = o.user_id \
             WHERE o.status = 'paid' AND o.amount > {} ORDER BY o.id DESC LIMIT 100;\n",
            (i % 500) + 10
        ));
    }
    out
}

fn build_large_csv(rows: usize) -> String {
    let mut out = String::with_capacity(rows * 96);
    out.push_str("id,user_id,category,status,amount,currency,region,created_at,flag,note\n");
    for i in 1..=rows {
        out.push_str(&format!(
            "{i},{},electronics,paid,{:.2},USD,US,2026-12-04 12:00:00,true,\"item {i} note\"\n",
            (i % 10_000) + 1,
            (i % 9999) as f64 / 10.0 + 1.5
        ));
    }
    out
}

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
        &rt,
        &mut results,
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
        &rt,
        &mut results,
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
        &rt,
        &mut results,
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

    let bulk_50k = if opts.quick { 25_000 } else { 50_000 };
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
        &rt,
        &mut results,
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
        &rt,
        &mut results,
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
            &sqlite_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        let mut stmt = db.prepare("SELECT * FROM main.orders ORDER BY id ASC LIMIT ?1")?;
        let columns = stmt.column_count();
        let scan_rows = bulk_50k + 1;
        for (name, read_cells) in scans {
            run_sync_bench(
                &mut results,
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

    let csv_rows = if opts.quick { 15_000 } else { 50_000 };
    let csv_payload = build_large_csv(csv_rows);
    let csv_mb = csv_payload.len() as f64 / (1024.0 * 1024.0);
    run_sync_bench(
        &mut results,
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

    let xlsx_rows_n = if opts.quick { 3_000 } else { 10_000 };
    let xlsx_cols: Vec<String> = (0..8).map(|i| format!("col_{i}")).collect();
    let xlsx_data = build_vec_rows(xlsx_rows_n, 8);
    let xlsx_path = tmp_dir.path().join("bench.xlsx");
    run_sync_bench(
        &mut results,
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
        &mut results,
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

    let export_rows_n = if opts.quick { 15_000 } else { 50_000 };
    let export_cols: Vec<String> = (0..10).map(|i| format!("c_{i}")).collect();
    let export_rows = build_vec_rows(export_rows_n, 10);
    let export_refs: Vec<&Vec<Option<String>>> = export_rows.iter().collect();
    run_sync_bench(
        &mut results,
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
        &mut results,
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
        &mut results,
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
    // 4. SQL Execution Speed & SQL Workbench / LSP / Highlighter
    // -----------------------------------------------------------------------
    println!("\n[4/5] SQL Execution & Workbench / LSP");
    run_async_bench(
        &rt,
        &mut results,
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
        &rt,
        &mut results,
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
        &rt,
        &mut results,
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
        &rt,
        &mut results,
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
        &rt,
        &mut results,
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
        &rt,
        &mut results,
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
    let write_db_path = tmp_dir.path().join("bench_write.sqlite");
    {
        let c = Connection::open(&write_db_path)?;
        c.execute_batch(
            "PRAGMA journal_mode=WAL; CREATE TABLE batch_t (id INTEGER PRIMARY KEY, k TEXT, v REAL);",
        )?;
    }
    let adapter_rw = SqliteAdapter::new(sqlite_conn_config(&write_db_path, false))?;
    let mut batch_sql = String::from("BEGIN;\n");
    for i in 1..=2_000 {
        batch_sql.push_str(&format!(
            "INSERT INTO main.batch_t (k, v) VALUES ('k_{i}', {:.2});\n",
            i as f64 * 1.25
        ));
    }
    batch_sql.push_str("COMMIT;");
    run_async_bench(
        &rt,
        &mut results,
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
        &mut results,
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
        &mut results,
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
        &mut results,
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
        &mut results,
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
        &mut results,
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
        &mut results,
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
        &mut results,
        filter,
        "large_grid",
        &format!("grid_search_{}k_x16_ascii", rs_100k_rows / 1000),
        1,
        5,
        Some(((rs_100k_rows * 16) as f64, "cells/s")),
        Some(bytes_100k),
        None,
        || grid_search_matches(&sample_100k, &all_cols, "shipped"),
    );

    run_sync_bench(
        &mut results,
        filter,
        "large_grid",
        &format!("grid_search_{}k_x16_unicode", rs_100k_rows / 1000),
        1,
        5,
        Some(((rs_100k_rows * 16) as f64, "cells/s")),
        Some(bytes_100k),
        None,
        || grid_search_matches(&sample_100k, &all_cols, "你好"),
    );

    run_sync_bench(
        &mut results,
        filter,
        "large_grid",
        &format!("grid_sort_numeric_{}k", rs_100k_rows / 1000),
        1,
        5,
        Some((rs_100k_rows as f64, "rows/s")),
        None,
        None,
        || sql_order_rows(&sample_100k, Some(2), false, ""),
    );

    run_sync_bench(
        &mut results,
        filter,
        "large_grid",
        &format!("grid_sort_text_{}k", rs_100k_rows / 1000),
        1,
        5,
        Some((rs_100k_rows as f64, "rows/s")),
        None,
        None,
        || sql_order_rows(&sample_100k, Some(5), true, ""),
    );

    run_sync_bench(
        &mut results,
        filter,
        "large_grid",
        &format!("grid_filter_and_sort_{}k", rs_100k_rows / 1000),
        1,
        5,
        Some((rs_100k_rows as f64, "rows/s")),
        None,
        None,
        || sql_order_rows(&sample_100k, Some(2), false, "paid"),
    );

    run_sync_bench(
        &mut results,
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
                sum += grid_auto_fit_width(&format!("col_{c}"), "varchar(64)", &sample_100k, c);
            }
            sum
        },
    );

    run_sync_bench(
        &mut results,
        filter,
        "large_grid",
        &format!("grid_summarize_column_{}k", rs_100k_rows / 1000),
        1,
        5,
        Some((rs_100k_rows as f64, "rows/s")),
        None,
        None,
        || sql_summarize_col("amount", &sample_100k, 2),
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
