use crate::adapter::postgres::export_rows_for_driver;
use crate::adapter::{
    AdapterResult, ColumnDef, DatabaseAdapter, DbDriver, ExportFormat, TableDataQuery,
};
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::icons::hgi;
use crate::ui::modals::dialog_button;
use crate::ui::state::{
    ActiveModal, ExportModalState, ExportScope, ExportTarget, ImportColumnMapping,
    ImportDataFormat, ImportModalState,
};
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, ExternalPaths, InteractiveElement, ParentElement,
    Styled,
};
use gpui_component::scroll::ScrollableElement;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct ParsedImportData {
    pub format: ImportDataFormat,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
}

fn json_value_to_cell(v: &serde_json::Value) -> Option<String> {
    match v {
        serde_json::Value::Null => None,
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Bool(b) => Some(b.to_string()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            Some(serde_json::to_string(v).unwrap_or_default())
        }
    }
}

fn objects_to_table(objects: Vec<serde_json::Map<String, serde_json::Value>>) -> ParsedImportData {
    let mut headers = Vec::new();
    let mut seen = HashSet::new();
    for obj in &objects {
        for key in obj.keys() {
            if seen.insert(key.clone()) {
                headers.push(key.clone());
            }
        }
    }
    let rows = objects
        .into_iter()
        .map(|obj| {
            headers
                .iter()
                .map(|h| obj.get(h).and_then(json_value_to_cell))
                .collect()
        })
        .collect();
    ParsedImportData {
        format: ImportDataFormat::Json,
        headers,
        rows,
    }
}

fn parse_json_import(text: &str) -> Result<ParsedImportData, String> {
    if let Ok(val) = serde_json::from_str::<serde_json::Value>(text) {
        match val {
            serde_json::Value::Array(items) => {
                if items.is_empty() {
                    return Err("JSON 数组为空，没有可导入的数据行".into());
                }
                let mut objects = Vec::with_capacity(items.len());
                for (idx, item) in items.into_iter().enumerate() {
                    let serde_json::Value::Object(map) = item else {
                        return Err(format!("JSON 第 {} 项不是对象（需要对象数组）", idx + 1));
                    };
                    objects.push(map);
                }
                return Ok(objects_to_table(objects));
            }
            serde_json::Value::Object(map) => {
                return Ok(objects_to_table(vec![map]));
            }
            _ => return Err("JSON 根元素必须为对象数组或单条对象".into()),
        }
    }

    // Fallback: NDJSON / JSON Lines
    let mut objects = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let val: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|e| format!("JSON 解析失败（第 {} 行）：{e}", idx + 1))?;
        let serde_json::Value::Object(map) = val else {
            return Err(format!("NDJSON 第 {} 行不是 JSON 对象", idx + 1));
        };
        objects.push(map);
    }
    if objects.is_empty() {
        return Err("JSON 内容为空".into());
    }
    Ok(objects_to_table(objects))
}

fn parse_csv_import(text: &str) -> Result<ParsedImportData, String> {
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(true)
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = reader
        .headers()
        .map_err(|e| format!("读取 CSV 表头失败：{e}"))?
        .iter()
        .map(|h| h.trim().to_string())
        .collect();
    if headers.is_empty() {
        return Err("CSV 缺少表头行".into());
    }
    let mut rows = Vec::new();
    for record in reader.records() {
        let rec = record.map_err(|e| format!("解析 CSV 数据行失败：{e}"))?;
        let row: Vec<Option<String>> = (0..headers.len())
            .map(|i| rec.get(i).map(|s| s.to_string()))
            .collect();
        rows.push(row);
    }
    if rows.is_empty() {
        return Err("CSV 只有表头，没有可导入的数据行".into());
    }
    Ok(ParsedImportData {
        format: ImportDataFormat::Csv,
        headers,
        rows,
    })
}

pub(super) fn parse_import_text(source_name: &str, raw: &str) -> Result<ParsedImportData, String> {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw).trim();
    if text.is_empty() {
        return Err("导入内容为空".into());
    }
    let lower_name = source_name.to_ascii_lowercase();
    let looks_json = lower_name.ends_with(".json")
        || lower_name.ends_with(".jsonl")
        || lower_name.ends_with(".ndjson")
        || text.starts_with('[')
        || text.starts_with('{');
    if looks_json {
        parse_json_import(text)
    } else {
        parse_csv_import(text)
    }
}

pub(super) fn auto_map_columns(
    headers: &[String],
    table_cols: &[ColumnDef],
) -> Vec<ImportColumnMapping> {
    let mut used_targets = HashSet::new();
    headers
        .iter()
        .map(|h| {
            let matched = table_cols
                .iter()
                .find(|c| c.name.eq_ignore_ascii_case(h) && !used_targets.contains(&c.name))
                .map(|c| c.name.clone());
            if let Some(ref target) = matched {
                used_targets.insert(target.clone());
            }
            ImportColumnMapping {
                source_name: h.clone(),
                target_col: matched,
            }
        })
        .collect()
}

pub(super) fn build_import_insert_batches(
    driver: DbDriver,
    schema: &str,
    table: &str,
    state: &ImportModalState,
    chunk_size: usize,
) -> Result<Vec<String>, String> {
    if !driver.supports_ddl() {
        return Err(format!(
            "{} 暂不支持批量 SQL 导入",
            driver.display_name()
        ));
    }
    let active_cols: Vec<(usize, &str)> = state
        .mappings
        .iter()
        .enumerate()
        .filter_map(|(idx, m)| m.target_col.as_deref().map(|t| (idx, t)))
        .collect();
    if active_cols.is_empty() {
        return Err("请至少映射一列到目标表字段".into());
    }
    if state.rows.is_empty() {
        return Err("没有可导入的数据行".into());
    }

    let fq = if schema.trim().is_empty() {
        driver.quote_ident(table)
    } else {
        format!("{}.{}", driver.quote_ident(schema), driver.quote_ident(table))
    };
    let col_list = active_cols
        .iter()
        .map(|(_, target)| driver.quote_ident(target))
        .collect::<Vec<_>>()
        .join(", ");

    let (insert_kw, suffix) = if state.on_conflict_ignore {
        if driver.is_mysql_family() {
            ("INSERT IGNORE INTO", "")
        } else if driver.supports_grid_edit() {
            ("INSERT INTO", " ON CONFLICT DO NOTHING")
        } else {
            ("INSERT INTO", "")
        }
    } else {
        ("INSERT INTO", "")
    };

    let chunk_size = chunk_size.max(1);
    let mut batches = Vec::new();
    for chunk in state.rows.chunks(chunk_size) {
        let values_sql: Vec<String> = chunk
            .iter()
            .map(|row| {
                let cells: Vec<String> = active_cols
                    .iter()
                    .map(|(src_idx, _)| {
                        let raw = row.get(*src_idx).and_then(|v| v.as_ref());
                        let normalized = match raw {
                            None => None,
                            Some(s)
                                if state.empty_as_null
                                    && state.format == ImportDataFormat::Csv
                                    && s.is_empty() =>
                            {
                                None
                            }
                            Some(s) => Some(s.clone()),
                        };
                        driver.sql_literal(&normalized)
                    })
                    .collect();
                format!("({})", cells.join(", "))
            })
            .collect();
        let stmt = format!(
            "{insert_kw} {fq} ({col_list}) VALUES {}{suffix};",
            values_sql.join(", ")
        );
        batches.push(stmt);
    }
    Ok(batches)
}

fn csv_escape_cell(cell: &str) -> String {
    if cell.contains(',') || cell.contains('"') || cell.contains('\n') || cell.contains('\r') {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

async fn write_rows_chunk<W: tokio::io::AsyncWrite + Unpin>(
    writer: &mut tokio::io::BufWriter<W>,
    driver: DbDriver,
    columns: &[String],
    rows: &[Vec<Option<String>>],
    schema: &str,
    table: &str,
    fmt: ExportFormat,
    written_so_far: &mut usize,
) -> Result<(), String> {
    use tokio::io::AsyncWriteExt;
    match fmt {
        ExportFormat::Csv => {
            for r in rows {
                let line = r
                    .iter()
                    .map(|cell| match cell {
                        None => String::new(),
                        Some(s) => csv_escape_cell(s),
                    })
                    .collect::<Vec<_>>()
                    .join(",");
                writer
                    .write_all(b"\n")
                    .await
                    .map_err(|e| format!("写入文件失败：{e}"))?;
                writer
                    .write_all(line.as_bytes())
                    .await
                    .map_err(|e| format!("写入文件失败：{e}"))?;
                *written_so_far += 1;
            }
        }
        ExportFormat::Tsv => {
            let clean = |s: &str| s.replace('\t', " ").replace('\r', "").replace('\n', " ");
            for r in rows {
                let line = (0..columns.len())
                    .map(|idx| {
                        r.get(idx)
                            .and_then(|v| v.as_deref())
                            .map(clean)
                            .unwrap_or_default()
                    })
                    .collect::<Vec<_>>()
                    .join("\t");
                writer
                    .write_all(b"\n")
                    .await
                    .map_err(|e| format!("写入文件失败：{e}"))?;
                writer
                    .write_all(line.as_bytes())
                    .await
                    .map_err(|e| format!("写入文件失败：{e}"))?;
                *written_so_far += 1;
            }
        }
        ExportFormat::Json => {
            for r in rows {
                let mut map = serde_json::Map::new();
                for (idx, col) in columns.iter().enumerate() {
                    let jv = match r.get(idx).and_then(|v| v.as_ref()) {
                        None => serde_json::Value::Null,
                        Some(s) => serde_json::Value::String(s.clone()),
                    };
                    map.insert(col.clone(), jv);
                }
                if *written_so_far > 0 {
                    writer
                        .write_all(b",\n")
                        .await
                        .map_err(|e| format!("写入文件失败：{e}"))?;
                }
                let encoded = serde_json::to_string_pretty(&serde_json::Value::Object(map))
                    .unwrap_or_else(|_| "{}".to_string());
                writer
                    .write_all(encoded.as_bytes())
                    .await
                    .map_err(|e| format!("写入文件失败：{e}"))?;
                *written_so_far += 1;
            }
        }
        ExportFormat::Ndjson => {
            for r in rows {
                let mut map = serde_json::Map::new();
                for (idx, col) in columns.iter().enumerate() {
                    let jv = match r.get(idx).and_then(|v| v.as_ref()) {
                        None => serde_json::Value::Null,
                        Some(s) => serde_json::Value::String(s.clone()),
                    };
                    map.insert(col.clone(), jv);
                }
                if *written_so_far > 0 {
                    writer
                        .write_all(b"\n")
                        .await
                        .map_err(|e| format!("写入文件失败：{e}"))?;
                }
                let encoded = serde_json::to_string(&serde_json::Value::Object(map))
                    .unwrap_or_else(|_| "{}".to_string());
                writer
                    .write_all(encoded.as_bytes())
                    .await
                    .map_err(|e| format!("写入文件失败：{e}"))?;
                *written_so_far += 1;
            }
        }
        ExportFormat::Markdown => {
            if columns.is_empty() {
                return Ok(());
            }
            let esc = crate::adapter::escape_markdown_cell;
            for r in rows {
                let line = (0..columns.len())
                    .map(|idx| {
                        r.get(idx)
                            .and_then(|v| v.as_deref())
                            .map(esc)
                            .unwrap_or_else(|| "NULL".to_string())
                    })
                    .collect::<Vec<_>>()
                    .join(" | ");
                let row_str = format!("\n| {line} |");
                writer
                    .write_all(row_str.as_bytes())
                    .await
                    .map_err(|e| format!("写入文件失败：{e}"))?;
                *written_so_far += 1;
            }
        }
        ExportFormat::SqlInsert => {
            let fq = if schema.trim().is_empty() {
                driver.quote_ident(table)
            } else {
                format!("{}.{}", driver.quote_ident(schema), driver.quote_ident(table))
            };
            let col_list = columns
                .iter()
                .map(|c| driver.quote_ident(c))
                .collect::<Vec<_>>()
                .join(", ");
            for r in rows {
                if *written_so_far > 0 {
                    writer
                        .write_all(b"\n")
                        .await
                        .map_err(|e| format!("写入文件失败：{e}"))?;
                }
                let vals = r
                    .iter()
                    .map(|cell| driver.sql_literal(cell))
                    .collect::<Vec<_>>()
                    .join(", ");
                let line = format!("INSERT INTO {fq} ({col_list}) VALUES ({vals});");
                writer
                    .write_all(line.as_bytes())
                    .await
                    .map_err(|e| format!("写入文件失败：{e}"))?;
                *written_so_far += 1;
            }
        }
    }
    Ok(())
}

async fn stream_export_to_file(
    dest_path: &std::path::Path,
    driver: DbDriver,
    columns: &[String],
    schema: &str,
    table: &str,
    fmt: ExportFormat,
    full_query: Option<(Arc<dyn DatabaseAdapter>, TableDataQuery, Vec<ColumnDef>)>,
    col_projection: Option<Vec<usize>>,
    snapshot_rows: Vec<Vec<Option<String>>>,
) -> Result<usize, String> {
    use tokio::io::AsyncWriteExt;
    let file = tokio::fs::File::create(dest_path)
        .await
        .map_err(|e| format!("创建文件失败：{e}"))?;
    let mut writer = tokio::io::BufWriter::new(file);
    let mut written = 0usize;

    match fmt {
        ExportFormat::Csv => {
            let header = columns
                .iter()
                .map(|c| csv_escape_cell(c))
                .collect::<Vec<_>>()
                .join(",");
            writer
                .write_all(header.as_bytes())
                .await
                .map_err(|e| format!("写入文件失败：{e}"))?;
        }
        ExportFormat::Tsv => {
            let clean = |s: &str| s.replace('\t', " ").replace('\r', "").replace('\n', " ");
            let header = columns.iter().map(|c| clean(c)).collect::<Vec<_>>().join("\t");
            writer
                .write_all(header.as_bytes())
                .await
                .map_err(|e| format!("写入文件失败：{e}"))?;
        }
        ExportFormat::Markdown => {
            if !columns.is_empty() {
                let esc = crate::adapter::escape_markdown_cell;
                let header = format!(
                    "| {} |\n| {} |",
                    columns.iter().map(|c| esc(c)).collect::<Vec<_>>().join(" | "),
                    vec!["---"; columns.len()].join(" | ")
                );
                writer
                    .write_all(header.as_bytes())
                    .await
                    .map_err(|e| format!("写入文件失败：{e}"))?;
            }
        }
        ExportFormat::Json => {
            writer
                .write_all(b"[\n")
                .await
                .map_err(|e| format!("写入文件失败：{e}"))?;
        }
        ExportFormat::Ndjson | ExportFormat::SqlInsert => {}
    }

    if let Some((adapter, mut query, col_defs)) = full_query {
        query.limit = 1000;
        query.offset = 0;
        loop {
            let page = adapter
                .query_table_page(&query, &col_defs)
                .await
                .map_err(|e| e.to_string())?;
            let fetched = page.rows.len();
            if fetched > 0 {
                let projected: Vec<Vec<Option<String>>>;
                let chunk_rows: &[Vec<Option<String>>] = if let Some(ref idxs) = col_projection {
                    projected = page
                        .rows
                        .iter()
                        .map(|r| idxs.iter().map(|&i| r.get(i).cloned().unwrap_or(None)).collect())
                        .collect();
                    &projected
                } else {
                    &page.rows
                };
                write_rows_chunk(
                    &mut writer,
                    driver,
                    columns,
                    chunk_rows,
                    schema,
                    table,
                    fmt,
                    &mut written,
                )
                .await?;
            }
            if !page.has_more || fetched == 0 {
                break;
            }
            query.offset += fetched;
        }
    } else {
        write_rows_chunk(
            &mut writer,
            driver,
            columns,
            &snapshot_rows,
            schema,
            table,
            fmt,
            &mut written,
        )
        .await?;
    }

    if fmt == ExportFormat::Json {
        writer
            .write_all(b"\n]")
            .await
            .map_err(|e| format!("写入文件失败：{e}"))?;
    }
    writer
        .flush()
        .await
        .map_err(|e| format!("刷新文件缓冲失败：{e}"))?;
    Ok(written)
}

async fn fetch_all_table_rows(
    adapter: Arc<dyn DatabaseAdapter>,
    mut query: TableDataQuery,
    columns: Vec<ColumnDef>,
) -> AdapterResult<Vec<Vec<Option<String>>>> {
    let mut all_rows = Vec::new();
    query.limit = 1000;
    query.offset = 0;
    loop {
        let page = adapter.query_table_page(&query, &columns).await?;
        let fetched = page.rows.len();
        all_rows.extend(page.rows);
        if !page.has_more || fetched == 0 {
            break;
        }
        query.offset += fetched;
    }
    Ok(all_rows)
}

fn export_extension(fmt: ExportFormat) -> &'static str {
    match fmt {
        ExportFormat::Csv => "csv",
        ExportFormat::Tsv => "tsv",
        ExportFormat::Json => "json",
        ExportFormat::Ndjson => "jsonl",
        ExportFormat::Markdown => "md",
        ExportFormat::SqlInsert => "sql",
    }
}

impl VeloDbApp {
    pub fn open_export_modal(&mut self, target: ExportTarget, cx: &mut Context<Self>) {
        let has_hidden = target == ExportTarget::Table
            && self
                .active_tab()
                .and_then(|t| t.table_state.as_ref())
                .is_some_and(|ts| !ts.hidden_cols.is_empty());
        self.data.export_state = ExportModalState {
            target,
            scope: ExportScope::CurrentRows,
            only_visible_cols: has_hidden,
            busy: false,
            status: None,
        };
        self.data.active_modal = ActiveModal::ExportImport { is_import: false };
        cx.notify();
    }

    pub fn open_import_modal(&mut self, cx: &mut Context<Self>) {
        self.data.import_state = ImportModalState::default();
        self.data.active_modal = ActiveModal::ExportImport { is_import: true };
        cx.notify();
    }

    fn export_visible_col_indices(&self) -> Option<Vec<usize>> {
        if self.data.export_state.target != ExportTarget::Table
            || !self.data.export_state.only_visible_cols
        {
            return None;
        }
        let ts = self.active_tab().and_then(|tab| tab.table_state.as_ref())?;
        if ts.hidden_cols.is_empty() {
            return None;
        }
        let idxs: Vec<usize> = ts
            .columns
            .iter()
            .enumerate()
            .filter_map(|(i, c)| (!ts.hidden_cols.contains(&c.name)).then_some(i))
            .collect();
        (!idxs.is_empty()).then_some(idxs)
    }

    fn export_snapshot_data(&self) -> Option<(Vec<String>, Vec<Vec<Option<String>>>, String, String)> {
        match self.data.export_state.target {
            ExportTarget::Table => {
                let ts = self.active_tab().and_then(|tab| tab.table_state.as_ref())?;
                if let Some(idxs) = self.export_visible_col_indices() {
                    let cols = idxs.iter().map(|&i| ts.columns[i].name.clone()).collect();
                    let rows = ts
                        .rows
                        .iter()
                        .map(|r| idxs.iter().map(|&i| r.get(i).cloned().unwrap_or(None)).collect())
                        .collect();
                    Some((cols, rows, ts.schema.clone(), ts.table.clone()))
                } else {
                    let cols: Vec<String> = ts.columns.iter().map(|c| c.name.clone()).collect();
                    Some((cols, ts.rows.clone(), ts.schema.clone(), ts.table.clone()))
                }
            }
            ExportTarget::SqlResult => {
                let ss = self.active_tab().and_then(|tab| tab.sql_state.as_ref())?;
                let res = ss.active_result()?;
                let order = super::sql_workbench::compute_sql_result_row_order(
                    &res.rows,
                    ss.sort_col_idx,
                    ss.sort_asc,
                    &ss.result_search_query,
                );
                let rows: Vec<Vec<Option<String>>> = order
                    .into_iter()
                    .filter_map(|ri| res.rows.get(ri).cloned())
                    .collect();
                Some((
                    res.columns.clone(),
                    rows,
                    String::new(),
                    "query_result".to_string(),
                ))
            }
        }
    }

    fn copy_export_content(&mut self, cx: &mut Context<Self>) {
        let Some((cols, rows, schema, table)) = self.export_snapshot_data() else {
            self.show_toast("当前没有可导出的数据", cx);
            return;
        };
        let fmt = self.data.export_fmt;
        let driver = self.active_driver();
        if self.data.export_state.target == ExportTarget::Table
            && self.data.export_state.scope == ExportScope::FullTable
        {
            let Some(adapter) = self.data.adapter.clone() else {
                self.show_toast("请先连接数据库", cx);
                return;
            };
            let Some(ts) = self.active_tab().and_then(|t| t.table_state.as_ref()) else {
                return;
            };
            let query = TableDataQuery {
                schema: ts.schema.clone(),
                table: ts.table.clone(),
                where_clause: (!ts.applied_where_clause.trim().is_empty())
                    .then(|| ts.applied_where_clause.clone()),
                sort_col: ts.sort_col.clone(),
                sort_asc: ts.sort_asc,
                limit: 1000,
                offset: 0,
            };
            let col_defs = ts.columns.to_vec();
            let col_proj = self.export_visible_col_indices();
            self.data.export_state.busy = true;
            self.data.export_state.status = Some("正在拉取全量表数据…".into());
            cx.notify();

            let rt = self.rt.clone();
            let session = self.session_generation;
            cx.spawn(async move |this, cx| {
                let fetched = rt
                    .spawn(async move { fetch_all_table_rows(adapter, query, col_defs).await })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    app.data.export_state.busy = false;
                    app.data.export_state.status = None;
                    match fetched {
                        Ok(Ok(all_rows)) => {
                            let final_rows: Vec<Vec<Option<String>>> = if let Some(ref idxs) = col_proj {
                                all_rows
                                    .iter()
                                    .map(|r| idxs.iter().map(|&i| r.get(i).cloned().unwrap_or(None)).collect())
                                    .collect()
                            } else {
                                all_rows
                            };
                            let count = final_rows.len();
                            let text = export_rows_for_driver(
                                driver, &cols, &final_rows, &schema, &table, fmt,
                            );
                            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                            app.data.active_modal = ActiveModal::None;
                            app.show_toast(format!("已复制全量 {count} 行导出内容"), cx);
                        }
                        Ok(Err(e)) => {
                            app.data.export_state.status = Some(format!("拉取数据失败：{e}"));
                        }
                        Err(e) => {
                            app.data.export_state.status = Some(format!("拉取数据失败：{e}"));
                        }
                    }
                    cx.notify();
                });
            })
            .detach();
            return;
        }

        let count = rows.len();
        let content = export_rows_for_driver(driver, &cols, &rows, &schema, &table, fmt);
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(content));
        self.data.active_modal = ActiveModal::None;
        self.show_toast(format!("已复制 {count} 行导出内容"), cx);
    }

    pub fn cancel_active_export(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.export_task.take() {
            handle.abort();
        }
        self.data.export_state.busy = false;
        self.data.export_state.status = Some("已取消导出".into());
        cx.notify();
    }

    fn save_export_to_file(&mut self, cx: &mut Context<Self>) {
        let Some((cols, rows, schema, table)) = self.export_snapshot_data() else {
            self.show_toast("当前没有可导出的数据", cx);
            return;
        };
        let fmt = self.data.export_fmt;
        let driver = self.active_driver();
        let scope = self.data.export_state.scope;
        let target = self.data.export_state.target;
        let ext = export_extension(fmt);
        let suggested = format!("{table}.{ext}");
        let start_dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));

        let full_query = if target == ExportTarget::Table && scope == ExportScope::FullTable {
            let Some(adapter) = self.data.adapter.clone() else {
                self.show_toast("请先连接数据库", cx);
                return;
            };
            let Some(ts) = self.active_tab().and_then(|t| t.table_state.as_ref()) else {
                return;
            };
            Some((
                adapter,
                TableDataQuery {
                    schema: ts.schema.clone(),
                    table: ts.table.clone(),
                    where_clause: (!ts.applied_where_clause.trim().is_empty())
                        .then(|| ts.applied_where_clause.clone()),
                    sort_col: ts.sort_col.clone(),
                    sort_asc: ts.sort_asc,
                    limit: 1000,
                    offset: 0,
                },
                ts.columns.to_vec(),
            ))
        } else {
            None
        };

        let col_projection = self.export_visible_col_indices();
        let picker = cx.prompt_for_new_path(&start_dir, Some(&suggested));
        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(dest_path))) = picker.await else {
                return;
            };
            let is_full = full_query.is_some();
            let task = rt.spawn(async move {
                stream_export_to_file(
                    &dest_path,
                    driver,
                    &cols,
                    &schema,
                    &table,
                    fmt,
                    full_query,
                    col_projection,
                    rows,
                )
                .await
            });
            let abort_handle = task.abort_handle();
            let _ = this.update(cx, |app, cx| {
                if let Some(prev) = app.export_task.replace(abort_handle) {
                    prev.abort();
                }
                app.data.export_state.busy = true;
                app.data.export_state.status = Some(if is_full {
                    "正在流式分页导出全量表数据…".into()
                } else {
                    "正在写入文件…".into()
                });
                cx.notify();
            });

            let write_res = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                app.export_task = None;
                app.data.export_state.busy = false;
                match write_res {
                    Ok(Ok(count)) => {
                        app.data.export_state.status = None;
                        app.data.active_modal = ActiveModal::None;
                        app.show_toast(format!("已流式导出 {count} 行到文件"), cx);
                    }
                    Ok(Err(e)) => {
                        app.data.export_state.status = Some(e);
                    }
                    Err(e) if e.is_cancelled() => {}
                    Err(e) => {
                        app.data.export_state.status = Some(e.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn apply_parsed_import(&mut self, source_name: String, raw: String, cx: &mut Context<Self>) {
        let Some(ts) = self.active_tab().and_then(|t| t.table_state.as_ref()) else {
            self.data.import_state.error = Some("请先打开一张目标数据表".into());
            cx.notify();
            return;
        };
        match parse_import_text(&source_name, &raw) {
            Ok(parsed) => {
                let mappings = auto_map_columns(&parsed.headers, &ts.columns);
                self.data.import_state = ImportModalState {
                    source_name,
                    format: parsed.format,
                    source_headers: parsed.headers,
                    rows: parsed.rows,
                    mappings,
                    empty_as_null: self.data.import_state.empty_as_null,
                    on_conflict_ignore: self.data.import_state.on_conflict_ignore,
                    busy: false,
                    error: None,
                };
            }
            Err(err) => {
                self.data.import_state.error = Some(err);
            }
        }
        cx.notify();
    }

    fn load_import_from_path(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("import.csv")
            .to_string();
        self.data.import_state.busy = true;
        self.data.import_state.error = None;
        cx.notify();
        let rt = self.rt.clone();
        cx.spawn(async move |this, cx| {
            let res = rt
                .spawn(async move { tokio::fs::read_to_string(&path).await })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.data.import_state.busy = false;
                match res {
                    Ok(Ok(text)) => app.apply_parsed_import(file_name, text, cx),
                    Ok(Err(e)) => {
                        app.data.import_state.error = Some(format!("读取文件失败（仅支持 UTF-8 文本）：{e}"));
                        cx.notify();
                    }
                    Err(e) => {
                        app.data.import_state.error = Some(format!("读取文件失败：{e}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn load_import_from_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.data.import_state.error = Some("剪贴板中没有文本内容".into());
            cx.notify();
            return;
        };
        self.apply_parsed_import("剪贴板数据".to_string(), text, cx);
    }

    fn execute_import_into_table(&mut self, cx: &mut Context<Self>) {
        if self.data.import_state.busy {
            return;
        }
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.data.import_state.error = Some("当前连接为只读模式，无法导入数据".into());
            cx.notify();
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            self.data.import_state.error = Some("请先连接数据库".into());
            cx.notify();
            return;
        };
        let Some(ts) = self.active_tab().and_then(|t| t.table_state.as_ref()) else {
            self.data.import_state.error = Some("请先打开目标数据表".into());
            cx.notify();
            return;
        };
        let driver = self.active_driver();
        let batches = match build_import_insert_batches(
            driver,
            &ts.schema,
            &ts.table,
            &self.data.import_state,
            200,
        ) {
            Ok(b) => b,
            Err(e) => {
                self.data.import_state.error = Some(e);
                cx.notify();
                return;
            }
        };
        let total_rows = self.data.import_state.rows.len();
        self.data.import_state.busy = true;
        self.data.import_state.error = None;
        cx.notify();

        let rt = self.rt.clone();
        let session = self.session_generation;
        cx.spawn(async move |this, cx| {
            let res: Result<u64, String> = rt
                .spawn(async move {
                    let mut affected = 0_u64;
                    for sql in batches {
                        let q = adapter
                            .execute_sql(&sql, false)
                            .await
                            .map_err(|e| e.to_string())?;
                        affected += q.affected_rows;
                    }
                    Ok(affected)
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r);

            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                app.data.import_state.busy = false;
                match res {
                    Ok(affected) => {
                        app.data.active_modal = ActiveModal::None;
                        app.data.import_state = ImportModalState::default();
                        app.query_active_table(cx);
                        app.show_toast(
                            format!("导入完成：提交 {total_rows} 行（影响 {affected} 行）"),
                            cx,
                        );
                    }
                    Err(e) => {
                        app.data.import_state.error = Some(format!("导入执行失败：{e}"));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn modal_export_import(
        &self,
        is_import: bool,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if is_import {
            return self.render_import_modal(t, cx);
        }
        self.render_export_modal(t, cx)
    }

    fn render_import_modal(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let st = &self.data.import_state;
        let target_cols: Vec<String> = self
            .active_tab()
            .and_then(|tab| tab.table_state.as_ref())
            .map(|ts| ts.columns.iter().map(|c| c.name.clone()).collect())
            .unwrap_or_default();
        let table_label = self
            .active_tab()
            .and_then(|tab| tab.table_state.as_ref())
            .map(|ts| {
                if ts.schema.is_empty() {
                    ts.table.clone()
                } else {
                    format!("{}.{}", ts.schema, ts.table)
                }
            })
            .unwrap_or_else(|| "当前数据表".into());
        let supports_conflict = self.active_driver().supports_grid_edit();

        let drag_accent = t.accent;
        let drag_accent_soft = t.accent_soft;
        let dropzone = div()
            .id("import-dropzone")
            .p(px(20.0))
            .rounded(px(9.0))
            .border_1()
            .border_color(t.border_strong)
            .bg(t.surface_1)
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .drag_over::<ExternalPaths>(move |s, _, _, _| {
                s.border_color(drag_accent).bg(drag_accent_soft)
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                if let Some(path) = paths.paths().first().cloned() {
                    this.load_import_from_path(path, cx);
                }
            }))
            .child(hgi("upload", 22.0, t.accent))
            .child(
                div()
                    .text_size(t.fs_lg())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(if st.rows.is_empty() {
                        "拖拽 CSV / JSON 文件到此处".to_string()
                    } else {
                        format!(
                            "已载入：{}（{} 行 · {} 列）",
                            st.source_name,
                            st.rows.len(),
                            st.source_headers.len()
                        )
                    }),
            )
            .child(
                div()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child("支持 CSV（带表头）、JSON 对象数组及 NDJSON；点击映射标签可切换目标列"),
            )
            .child(
                div()
                    .pt(px(4.0))
                    .flex()
                    .gap(px(8.0))
                    .child(
                        dialog_button("import-pick-file", "选择文件…", true, t).on_click(
                            cx.listener(|_, _, _, cx| {
                                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                                    files: true,
                                    directories: false,
                                    multiple: false,
                                    prompt: Some("选择 CSV / JSON 数据文件".into()),
                                });
                                cx.spawn(async move |this, cx| {
                                    if let Ok(Ok(Some(paths))) = picker.await {
                                        if let Some(path) = paths.first().cloned() {
                                            let _ = this.update(cx, |app, cx| {
                                                app.load_import_from_path(path, cx);
                                            });
                                        }
                                    }
                                })
                                .detach();
                            }),
                        ),
                    )
                    .child(
                        dialog_button("import-paste-clip", "从剪贴板解析", false, t).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.load_import_from_clipboard(cx);
                            }),
                        ),
                    ),
            );

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(dropzone)
            .when(!st.mappings.is_empty(), |d| {
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(t.fs_sm())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_2)
                                        .child("字段映射（点击切换目标列或跳过）"),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(12.0))
                                        .when(st.format == ImportDataFormat::Csv, |row| {
                                            row.child(
                                                checkbox_control(
                                                    "import-empty-null",
                                                    "空串转 NULL",
                                                    st.empty_as_null,
                                                    t,
                                                    cx.listener(|this, &checked, _, cx| {
                                                        this.data.import_state.empty_as_null =
                                                            checked;
                                                        cx.notify();
                                                    }),
                                                )
                                                .text_size(t.fs_xs()),
                                            )
                                        })
                                        .when(supports_conflict, |row| {
                                            row.child(
                                                checkbox_control(
                                                    "import-conflict-ignore",
                                                    "冲突跳过",
                                                    st.on_conflict_ignore,
                                                    t,
                                                    cx.listener(|this, &checked, _, cx| {
                                                        this.data.import_state.on_conflict_ignore =
                                                            checked;
                                                        cx.notify();
                                                    }),
                                                )
                                                .text_size(t.fs_xs()),
                                            )
                                        }),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(6.0))
                                .children(st.mappings.iter().enumerate().map(|(idx, m)| {
                                    let cols_cycle = target_cols.clone();
                                    let mapped = m.target_col.as_deref();
                                    div()
                                        .id(("imp-map", idx))
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(if mapped.is_some() {
                                            t.accent_soft
                                        } else {
                                            t.surface_2
                                        })
                                        .border_1()
                                        .border_color(if mapped.is_some() {
                                            t.accent
                                        } else {
                                            t.border
                                        })
                                        .text_size(t.fs_xs())
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some(mapping) =
                                                this.data.import_state.mappings.get_mut(idx)
                                            {
                                                if cols_cycle.is_empty() {
                                                    mapping.target_col = None;
                                                } else {
                                                    mapping.target_col = match &mapping.target_col
                                                    {
                                                        None => Some(cols_cycle[0].clone()),
                                                        Some(cur) => {
                                                            let pos = cols_cycle
                                                                .iter()
                                                                .position(|c| c == cur);
                                                            pos.and_then(|p| {
                                                                cols_cycle.get(p + 1).cloned()
                                                            })
                                                        }
                                                    };
                                                }
                                            }
                                            cx.notify();
                                        }))
                                        .child(format!(
                                            "{} → {}",
                                            m.source_name,
                                            mapped.unwrap_or("跳过")
                                        ))
                                })),
                        ),
                )
            })
            .when(!st.rows.is_empty(), |d| {
                let preview_rows: Vec<&Vec<Option<String>>> = st.rows.iter().take(5).collect();
                d.child(
                    div()
                        .rounded(px(6.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .max_h(px(150.0))
                        .overflow_y_scrollbar()
                        .p(px(8.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(format!(
                                    "数据预览（前 {} 行，共 {} 行）",
                                    preview_rows.len(),
                                    st.rows.len()
                                )),
                        )
                        .children(preview_rows.into_iter().map(|row| {
                            let line = row
                                .iter()
                                .take(6)
                                .map(|c| c.as_deref().unwrap_or("NULL"))
                                .collect::<Vec<_>>()
                                .join(" | ");
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_2)
                                .truncate()
                                .child(line)
                        })),
                )
            })
            .when_some(st.error.as_ref(), |d, err| {
                d.child(
                    div()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(6.0))
                        .bg(t.red_soft)
                        .text_color(t.red)
                        .text_size(t.fs_sm())
                        .child(err.clone()),
                )
            })
            .into_any_element();

        let mapped_count = st.mappings.iter().filter(|m| m.target_col.is_some()).count();
        let can_import = !st.busy && !st.rows.is_empty() && mapped_count > 0;
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(if st.rows.is_empty() {
                        format!("目标表：{table_label}")
                    } else {
                        format!("目标表：{table_label} · 已映射 {mapped_count} 列")
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        dialog_button("import-cancel-btn", "取消", false, t).on_click(cx.listener(
                            |this, _, _, cx| {
                                this.data.active_modal = ActiveModal::None;
                                cx.notify();
                            },
                        )),
                    )
                    .when(can_import, |d| {
                        d.child(
                            dialog_button(
                                "import-run-btn",
                                if st.busy {
                                    "正在导入…".to_string()
                                } else {
                                    format!("导入 {} 行", st.rows.len())
                                },
                                true,
                                t,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.execute_import_into_table(cx);
                            })),
                        )
                    }),
            )
            .into_any_element();

        self.modal_shell(
            "import-modal",
            620.0,
            format!("导入 CSV / JSON 到 {table_label}").into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn render_export_modal(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let es = &self.data.export_state;
        let is_table = es.target == ExportTarget::Table;
        let snapshot = self.export_snapshot_data();
        let loaded_count = snapshot.as_ref().map(|(_, r, _, _)| r.len()).unwrap_or(0);
        let preview = if let Some((cols, rows, schema, table)) = snapshot {
            let sample_rows: Vec<Vec<Option<String>>> = rows.into_iter().take(20).collect();
            export_rows_for_driver(
                self.active_driver(),
                &cols,
                &sample_rows,
                &schema,
                &table,
                self.data.export_fmt,
            )
        } else {
            String::new()
        };

        let fmt_btn = |id: &'static str, label: &'static str, fmt: ExportFormat| {
            let active = self.data.export_fmt == fmt;
            div()
                .id(id)
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .text_size(t.fs_sm())
                .cursor_pointer()
                .bg(if active {
                    t.panel_bg
                } else {
                    gpui::transparent_black()
                })
                .text_color(if active { t.text_1 } else { t.text_2 })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.data.export_fmt = fmt;
                    cx.notify();
                }))
                .child(label)
        };

        let scope_btn = |id: &'static str, label: String, scope: ExportScope| {
            let active = self.data.export_state.scope == scope;
            div()
                .id(id)
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .text_size(t.fs_sm())
                .cursor_pointer()
                .bg(if active {
                    t.panel_bg
                } else {
                    gpui::transparent_black()
                })
                .text_color(if active { t.text_1 } else { t.text_2 })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.data.export_state.scope = scope;
                    cx.notify();
                }))
                .child(label)
        };

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .p(px(2.0))
                            .rounded(px(6.0))
                            .bg(t.surface_2)
                            .border_1()
                            .border_color(t.border)
                            .child(fmt_btn("exp-csv", "CSV", ExportFormat::Csv))
                            .child(fmt_btn("exp-tsv", "TSV", ExportFormat::Tsv))
                            .child(fmt_btn("exp-json", "JSON", ExportFormat::Json))
                            .child(fmt_btn("exp-ndjson", "JSONL", ExportFormat::Ndjson))
                            .child(fmt_btn("exp-md", "Markdown", ExportFormat::Markdown))
                            .child(fmt_btn("exp-sql", "SQL INSERT", ExportFormat::SqlInsert)),
                    )
                    .when(is_table, |d| {
                        d.child(
                            div()
                                .flex()
                                .p(px(2.0))
                                .rounded(px(6.0))
                                .bg(t.surface_2)
                                .border_1()
                                .border_color(t.border)
                                .child(scope_btn(
                                    "exp-scope-cur",
                                    format!("当前页 ({loaded_count} 行)"),
                                    ExportScope::CurrentRows,
                                ))
                                .child(scope_btn(
                                    "exp-scope-all",
                                    "全量表数据".into(),
                                    ExportScope::FullTable,
                                )),
                        )
                    }),
            )
            .when(
                is_table
                    && self
                        .active_tab()
                        .and_then(|tab| tab.table_state.as_ref())
                        .is_some_and(|ts| !ts.hidden_cols.is_empty()),
                |d| {
                    let only_vis = self.data.export_state.only_visible_cols;
                    let hidden_cnt = self
                        .active_tab()
                        .and_then(|tab| tab.table_state.as_ref())
                        .map(|ts| ts.hidden_cols.len())
                        .unwrap_or(0);
                    d.child(checkbox_control(
                        "exp-only-visible-cols",
                        format!("仅导出当前显示的列（已隐藏 {hidden_cnt} 列）"),
                        only_vis,
                        t,
                        cx.listener(|this, checked: &bool, _, cx| {
                            this.data.export_state.only_visible_cols = *checked;
                            cx.notify();
                        }),
                    ))
                },
            )
            .child(
                div()
                    .p(px(12.0))
                    .rounded(px(6.0))
                    .bg(t.surface_1)
                    .border_1()
                    .border_color(t.border)
                    .max_h(px(240.0))
                    .overflow_y_scrollbar()
                    .text_size(t.fs_sm())
                    .child(preview),
            )
            .child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(if es.scope == ExportScope::FullTable && is_table {
                        "上方仅预览前 20 行；导出时将按当前筛选与排序自动分页拉取全部行"
                    } else {
                        "上方预览最多显示前 20 行；保存或复制将包含当前全部已加载行"
                    }),
            )
            .when_some(es.status.as_ref(), |d, status| {
                d.child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.accent)
                        .child(status.clone()),
                )
            })
            .into_any_element();

        let busy = es.busy;
        let footer = div()
            .flex()
            .gap(px(8.0))
            .when(busy, |d| {
                d.child(
                    dialog_button("cancel-export-btn", "取消导出", false, t).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.cancel_active_export(cx);
                        }),
                    ),
                )
            })
            .child(
                dialog_button("copy-export-btn", "复制到剪贴板", false, t).on_click(cx.listener(
                    move |this, _, _, cx| {
                        if !busy {
                            this.copy_export_content(cx);
                        }
                    },
                )),
            )
            .child(
                dialog_button(
                    "save-export-btn",
                    if busy { "正在导出…" } else { "保存为文件…" },
                    true,
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !busy {
                        this.save_export_to_file(cx);
                    }
                })),
            )
            .into_any_element();

        let title = if is_table {
            "导出表数据"
        } else {
            "导出查询结果"
        };

        self.modal_shell(
            "export-modal",
            600.0,
            title.into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_cols() -> Vec<ColumnDef> {
        vec![
            ColumnDef {
                name: "id".into(),
                data_type: "int4".into(),
                is_pk: true,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
            ColumnDef {
                name: "email".into(),
                data_type: "text".into(),
                is_pk: false,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
        ]
    }

    #[test]
    fn parses_csv_and_maps_columns_case_insensitively() {
        let csv = "\u{feff}ID,Email,extra\n1,a@b.com,ignore\n2,\"\",skip\n";
        let parsed = parse_import_text("users.csv", csv).unwrap();
        assert_eq!(parsed.format, ImportDataFormat::Csv);
        assert_eq!(parsed.headers, vec!["ID", "Email", "extra"]);
        assert_eq!(parsed.rows.len(), 2);

        let mappings = auto_map_columns(&parsed.headers, &sample_cols());
        assert_eq!(mappings[0].target_col.as_deref(), Some("id"));
        assert_eq!(mappings[1].target_col.as_deref(), Some("email"));
        assert_eq!(mappings[2].target_col, None);

        let state = ImportModalState {
            source_name: "users.csv".into(),
            format: parsed.format,
            source_headers: parsed.headers,
            rows: parsed.rows,
            mappings,
            empty_as_null: true,
            on_conflict_ignore: true,
            busy: false,
            error: None,
        };
        let batches =
            build_import_insert_batches(DbDriver::Postgres, "public", "users", &state, 10)
                .unwrap();
        assert_eq!(batches.len(), 1);
        assert_eq!(
            batches[0],
            "INSERT INTO \"public\".\"users\" (\"id\", \"email\") VALUES ('1', 'a@b.com'), ('2', NULL) ON CONFLICT DO NOTHING;"
        );
    }

    #[test]
    fn parses_json_array_and_ndjson_and_builds_mysql_batches() {
        let json = r#"[{"id": 1, "email": "x@y.com"}, {"id": 2, "email": null}]"#;
        let parsed = parse_import_text("data.json", json).unwrap();
        assert_eq!(parsed.format, ImportDataFormat::Json);
        assert_eq!(parsed.rows.len(), 2);

        let ndjson = "{\"id\":10,\"email\":\"a\"}\n{\"id\":11,\"email\":\"b\"}\n";
        let nd_parsed = parse_import_text("rows.ndjson", ndjson).unwrap();
        assert_eq!(nd_parsed.rows.len(), 2);

        let mappings = auto_map_columns(&parsed.headers, &sample_cols());
        let state = ImportModalState {
            source_name: "data.json".into(),
            format: parsed.format,
            source_headers: parsed.headers,
            rows: parsed.rows,
            mappings,
            empty_as_null: false,
            on_conflict_ignore: true,
            busy: false,
            error: None,
        };
        let batches =
            build_import_insert_batches(DbDriver::Mysql, "shop", "users", &state, 1).unwrap();
        assert_eq!(batches.len(), 2);
        assert!(batches[0].contains("INSERT IGNORE INTO `shop`.`users`"));
    }
}
