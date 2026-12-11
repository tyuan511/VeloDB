use rusqlite::Connection;
use serde::Serialize;
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::Instant;
use velodeck::adapter::{ConnectionConfig, DbDriver, RowStore, SslMode};

#[derive(Clone, Copy)]
pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    #[inline]
    pub(crate) fn next_u64(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    #[inline]
    pub(crate) fn gen_range(&mut self, upper: usize) -> usize {
        (self.next_u64() as usize) % upper.max(1)
    }
}

#[derive(Serialize, Clone)]
pub(crate) struct BenchStats {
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
pub(crate) struct BenchReport {
    pub(crate) quick_mode: bool,
    pub(crate) results: Vec<BenchStats>,
}

pub(crate) struct CliOpts {
    pub(crate) json_out: Option<PathBuf>,
    pub(crate) filter: Option<String>,
    pub(crate) quick: bool,
}

pub(crate) fn parse_cli() -> CliOpts {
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

pub(crate) fn compute_stats(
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

pub(crate) fn run_sync_bench<F, R>(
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

pub(crate) fn run_async_bench<F, Fut, R>(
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

pub(crate) fn print_stat_line(s: &BenchStats) {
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

pub(crate) fn build_mixed_row_store(rows: usize, cols: usize) -> RowStore {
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

pub(crate) fn build_vec_rows(rows: usize, cols: usize) -> Vec<Vec<Option<String>>> {
    let store = build_mixed_row_store(rows, cols);
    (0..store.len())
        .filter_map(|i| store.get(i).map(|r| r.to_owned_vec()))
        .collect()
}

pub(crate) fn create_sqlite_bench_db(path: &Path, order_rows: usize, user_rows: usize) -> anyhow::Result<()> {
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

pub(crate) fn sqlite_conn_config(path: &Path, read_only: bool) -> ConnectionConfig {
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

pub(crate) fn build_large_sql_script(statements: usize) -> String {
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

pub(crate) fn build_large_csv(rows: usize) -> String {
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

