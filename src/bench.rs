use crate::adapter::{
    ColumnDef, ConnectionConfig, DbDriver, RowStore, SchemaObject, SchemaObjectType, SslMode,
};
use crate::ui::data_grid::{
    build_displayed_table_rows, collect_grid_search_matches, compute_auto_fit_col_width,
    format_rows_as_csv, format_rows_as_insert_sql, format_rows_as_json, GridColumns,
};
use crate::ui::export_import::{
    build_import_insert_batches, infer_columns_from_rows, parse_import_text, parse_xlsx_file,
    write_xlsx_file,
};
use crate::ui::sql_lsp::SqlLspCatalog;
use crate::ui::sql_workbench::{
    compute_sql_result_row_order, extract_sql_parameters, split_sql_statements,
    substitute_sql_parameters, summarize_column,
};
use crate::ui::state::{ImportColumnMapping, ImportDataFormat, ImportModalState};
use crate::ui::syntax_highlighter::sql_highlight_runs;
use gpui::{px, HighlightStyle};
use gpui_base::input::HighlightStyleResolver;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BenchMode {
    Startup,
    Idle,
    GridScroll,
}

#[derive(Debug, Clone)]
pub struct BenchConfig {
    pub mode: BenchMode,
    pub db_path: Option<PathBuf>,
    pub table: String,
    pub limit: usize,
    pub scroll_steps: usize,
}

static PROCESS_START: OnceLock<Instant> = OnceLock::new();
static RUNTIME_INIT_MS: OnceLock<f64> = OnceLock::new();
static BENCH_CONFIG: OnceLock<Option<BenchConfig>> = OnceLock::new();
static STARTUP_STAGES: Mutex<Vec<(&'static str, f64)>> = Mutex::new(Vec::new());

/// Record a process-relative milestone only for the startup benchmark.
pub fn record_startup_stage(name: &'static str) {
    if bench_config().is_some_and(|cfg| cfg.mode == BenchMode::Startup) {
        let elapsed = elapsed_since_start_ms();
        STARTUP_STAGES.lock().unwrap().push((name, elapsed));
    }
}

pub(crate) fn startup_stages() -> BTreeMap<&'static str, f64> {
    STARTUP_STAGES.lock().unwrap().iter().copied().collect()
}

#[inline]
pub fn record_process_start() {
    let _ = PROCESS_START.set(Instant::now());
}

#[inline]
pub fn record_runtime_init() {
    let ms = elapsed_since_start_ms();
    let _ = RUNTIME_INIT_MS.set(ms);
}

#[inline]
pub fn elapsed_since_start_ms() -> f64 {
    PROCESS_START
        .get()
        .map_or(0.0, |t| t.elapsed().as_secs_f64() * 1000.0)
}

#[inline]
pub fn runtime_init_ms() -> f64 {
    *RUNTIME_INIT_MS.get().unwrap_or(&0.0)
}

pub fn bench_config() -> Option<&'static BenchConfig> {
    BENCH_CONFIG
        .get_or_init(|| {
            let mode_raw = std::env::var("VELODB_BENCH_MODE").ok()?;
            let mode = match mode_raw.trim().to_ascii_lowercase().as_str() {
                "startup" => BenchMode::Startup,
                "idle" => BenchMode::Idle,
                "grid_scroll" | "scroll" => BenchMode::GridScroll,
                _ => return None,
            };
            let db_path = std::env::var_os("VELODB_BENCH_DB")
                .filter(|v| !v.is_empty())
                .map(PathBuf::from);
            let table = std::env::var("VELODB_BENCH_TABLE")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "orders".to_string());
            let limit = std::env::var("VELODB_BENCH_LIMIT")
                .ok()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|&n| n > 0)
                .unwrap_or(50_000);
            let scroll_steps = std::env::var("VELODB_BENCH_SCROLL_STEPS")
                .ok()
                .and_then(|s| s.parse::<usize>().ok())
                .filter(|&n| n > 0)
                .unwrap_or(120);
            Some(BenchConfig {
                mode,
                db_path,
                table,
                limit,
                scroll_steps,
            })
        })
        .as_ref()
}

pub fn initial_bench_connection() -> Option<ConnectionConfig> {
    let cfg = bench_config()?;
    if cfg.mode != BenchMode::GridScroll {
        return None;
    }
    let db_path = cfg.db_path.as_ref()?;
    let path_str = db_path.to_string_lossy().into_owned();
    Some(ConnectionConfig {
        id: "velodb-bench-sqlite".into(),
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
        file_path: Some(path_str),
        driver_uri: None,
        ssl_mode: SslMode::Disable,
        ssh: None,
        read_only: true,
        mcp_allowed: false,
        group: None,
        pinned: false,
    })
}

pub fn emit_bench_json(value: &serde_json::Value) {
    println!("VELODB_BENCH_JSON:{}", value);
    let _ = std::io::Write::flush(&mut std::io::stdout());
}

// ---------------------------------------------------------------------------
// Kernel benchmark facades for `benches/velodb_bench.rs`
// ---------------------------------------------------------------------------

pub fn grid_visible_cols_bench(
    col_widths: &[f32],
    viewport_width: f32,
    scroll_positions: &[f32],
) -> usize {
    let cols = GridColumns::new(
        px(44.0),
        col_widths.iter().enumerate().map(|(i, &w)| (i, px(w))),
    );
    let mut visible_total = 0usize;
    let vp = px(viewport_width);
    for &x in scroll_positions {
        let vis = cols.visible_at(px(x), vp);
        visible_total = visible_total.wrapping_add(vis.cells.len());
    }
    visible_total
}

pub fn grid_build_displayed_rows(rows_len: usize) -> usize {
    let added = HashSet::new();
    let cancelled = HashSet::new();
    build_displayed_table_rows(rows_len, &added, &cancelled, None).len()
}

pub fn grid_search_matches(rows: &RowStore, visible_cols: &[usize], query: &str) -> usize {
    collect_grid_search_matches(rows, visible_cols, query).len()
}

pub fn grid_auto_fit_width(
    col_name: &str,
    data_type: &str,
    rows: &RowStore,
    col_idx: usize,
) -> f32 {
    compute_auto_fit_col_width(col_name, data_type, rows, col_idx)
}

pub fn grid_format_csv(columns: &[String], rows: &[&Vec<Option<String>>]) -> usize {
    format_rows_as_csv(columns, rows).len()
}

pub fn grid_format_json(columns: &[String], rows: &[&Vec<Option<String>>]) -> usize {
    format_rows_as_json(columns, None, rows).len()
}

pub fn grid_format_insert_sql(
    driver: DbDriver,
    schema: &str,
    table: &str,
    columns: &[String],
    rows: &[&Vec<Option<String>>],
) -> usize {
    format_rows_as_insert_sql(driver, schema, table, columns, None, rows).len()
}

pub fn sql_order_rows(
    rows: &RowStore,
    sort_col: Option<usize>,
    sort_asc: bool,
    search_query: &str,
) -> usize {
    compute_sql_result_row_order(rows, sort_col, sort_asc, search_query).len()
}

pub fn sql_summarize_col(col_name: &str, rows: &RowStore, col_idx: usize) -> Option<String> {
    summarize_column(col_name, rows, col_idx)
}

pub fn sql_split_statements(text: &str) -> usize {
    split_sql_statements(text).len()
}

pub fn sql_extract_and_sub_params(
    statements: &[String],
    bindings: &[(String, String, bool)],
    driver: DbDriver,
) -> usize {
    let extracted = extract_sql_parameters(statements, false);
    let out = substitute_sql_parameters(statements, bindings, driver, false);
    extracted.len().wrapping_add(out.iter().map(String::len).sum::<usize>())
}

struct BenchHighlightResolver;

impl HighlightStyleResolver for BenchHighlightResolver {
    fn style(&self, name: &str) -> Option<HighlightStyle> {
        let color = match name {
            "keyword" => gpui::blue(),
            "type" => gpui::yellow(),
            "function" => gpui::blue(),
            "string" => gpui::green(),
            "comment" => gpui::black(),
            "number" => gpui::red(),
            _ => return None,
        };
        Some(HighlightStyle {
            color: Some(color),
            ..Default::default()
        })
    }
}

pub fn sql_highlight_count(sql: &str) -> usize {
    sql_highlight_runs(sql, &BenchHighlightResolver).len()
}

pub struct BenchLspHarness {
    catalog: SqlLspCatalog,
}

impl BenchLspHarness {
    pub fn new(table_count: usize, cols_per_table: usize) -> Self {
        let mut catalog = SqlLspCatalog::default();
        let mut tables = Vec::with_capacity(table_count);
        for t in 0..table_count {
            let name = format!("bench_table_{t:04}");
            tables.push(SchemaObject {
                object_type: SchemaObjectType::Table,
                schema: "public".into(),
                name: name.clone(),
                meta: "table".into(),
            });
            let cols: Arc<[ColumnDef]> = (0..cols_per_table)
                .map(|c| ColumnDef {
                    name: format!("col_{c:02}"),
                    data_type: if c == 0 { "bigint" } else { "text" }.into(),
                    is_pk: c == 0,
                    is_auto_increment: c == 0,
                    fk_table: None,
                    fk_column: None,
                    nullable: c > 0,
                    default_expr: None,
                    comment: None,
                    enum_values: Vec::new(),
                })
                .collect::<Vec<_>>()
                .into();
            catalog.update_schema_table_columns("public", &name, cols);
        }
        let mut groups = BTreeMap::new();
        groups.insert("Tables".to_string(), tables);
        catalog.update_schema_objects(
            DbDriver::Postgres,
            "bench_db".into(),
            "public".into(),
            vec!["bench_db".into()],
            vec!["public".into()],
            Arc::new(groups),
        );
        Self { catalog }
    }

    pub fn complete_queries(&self, queries: &[(Option<&str>, &str, &str, &str)]) -> usize {
        let mut total = 0usize;
        for &(qual, prefix, full_sql, before) in queries {
            total += self.catalog.bench_complete_count(
                qual.map(str::to_string),
                prefix,
                full_sql,
                before,
            );
        }
        total
    }
}

pub fn import_parse_and_infer_csv(
    source_name: &str,
    raw: &str,
    table: &str,
) -> Result<(usize, usize), String> {
    let parsed = parse_import_text(source_name, raw)?;
    let inferred = infer_columns_from_rows(DbDriver::Sqlite, &parsed.headers, &parsed.rows);
    let mappings = parsed
        .headers
        .iter()
        .zip(inferred.iter())
        .map(|(h, c)| ImportColumnMapping {
            source_name: h.clone(),
            target_col: Some(c.name.clone()),
        })
        .collect();
    let state = ImportModalState {
        create_new_table: true,
        new_table_name: table.to_string(),
        source_name: source_name.to_string(),
        source_path: None,
        sheet_names: Vec::new(),
        selected_sheet: 0,
        header_skip_rows: 0,
        detected_encoding: String::new(),
        format: ImportDataFormat::Csv,
        source_headers: parsed.headers,
        rows: parsed.rows,
        mappings,
        inferred_columns: inferred,
        empty_as_null: true,
        on_conflict_ignore: false,
        busy: false,
        error: None,
    };
    let batches = build_import_insert_batches(DbDriver::Sqlite, "main", table, &state, 500)?;
    Ok((state.rows.len(), batches.len()))
}

pub fn import_write_xlsx(
    path: &Path,
    sheet: &str,
    columns: &[String],
    rows: &[Vec<Option<String>>],
) -> Result<usize, String> {
    write_xlsx_file(path, sheet, columns, rows)
}

pub fn import_parse_xlsx(path: &Path) -> Result<usize, String> {
    let (parsed, _sheets) = parse_xlsx_file(path, 0)?;
    Ok(parsed.rows.len())
}
