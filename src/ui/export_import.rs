use crate::adapter::postgres::export_rows_for_driver;
use crate::adapter::{
    AdapterResult, ColumnDef, DatabaseAdapter, DbDriver, ExportFormat, TableDataQuery,
};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::icons::hgi;
use crate::ui::modals::dialog_button;
use crate::ui::state::{
    ActiveModal, ExportModalState, ExportScope, ExportTarget, ImportColumnMapping,
    ImportDataFormat, ImportModalState, InferredImportColumn,
};
use crate::ui::theme::VeloTheme;
use calamine::{Data, Reader};
use gpui::{
    div, prelude::*, px, AnyElement, Context, ExternalPaths, InteractiveElement, ParentElement,
    Styled,
};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) struct ParsedImportData {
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
                    return Err(tr(
                        "JSON 数组为空，没有可导入的数据行",
                        "JSON array is empty; no rows to import",
                    )
                    .into());
                }
                let mut objects = Vec::with_capacity(items.len());
                for (idx, item) in items.into_iter().enumerate() {
                    let serde_json::Value::Object(map) = item else {
                        let item_num = idx + 1;
                        return Err(tf!(
                            "JSON 第 {item_num} 项不是对象（需要对象数组）",
                            "JSON item #{item_num} is not an object (array of objects required)"
                        ));
                    };
                    objects.push(map);
                }
                return Ok(objects_to_table(objects));
            }
            serde_json::Value::Object(map) => {
                return Ok(objects_to_table(vec![map]));
            }
            _ => {
                return Err(tr(
                    "JSON 根元素必须为对象数组或单条对象",
                    "JSON root must be an array of objects or a single object",
                )
                .into());
            }
        }
    }

    // Fallback: NDJSON / JSON Lines
    let mut objects = Vec::new();
    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let line_num = idx + 1;
        let val: serde_json::Value = serde_json::from_str(trimmed).map_err(|e| {
            tf!(
                "JSON 解析失败（第 {line_num} 行）：{e}",
                "Failed to parse JSON (line {line_num}): {e}"
            )
        })?;
        let serde_json::Value::Object(map) = val else {
            return Err(tf!(
                "NDJSON 第 {line_num} 行不是 JSON 对象",
                "NDJSON line {line_num} is not a JSON object"
            ));
        };
        objects.push(map);
    }
    if objects.is_empty() {
        return Err(tr("JSON 内容为空", "JSON content is empty").into());
    }
    Ok(objects_to_table(objects))
}

fn parse_delimited_import(text: &str, delimiter: u8, fmt: ImportDataFormat) -> Result<ParsedImportData, String> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(true)
        .flexible(true)
        .from_reader(text.as_bytes());
    let headers: Vec<String> = reader
        .headers()
        .map_err(|e| tf!("读取表头失败：{e}", "Failed to read header row: {e}"))?
        .iter()
        .map(|h| h.trim().to_string())
        .collect();
    if headers.is_empty() {
        return Err(tr("文件缺少表头行", "File is missing a header row").into());
    }
    let mut rows = Vec::new();
    for record in reader.records() {
        let rec = record.map_err(|e| tf!("解析数据行失败：{e}", "Failed to parse row: {e}"))?;
        let row: Vec<Option<String>> = (0..headers.len())
            .map(|i| rec.get(i).map(|s| s.to_string()))
            .collect();
        rows.push(row);
    }
    if rows.is_empty() {
        return Err(tr(
            "文件只有表头，没有可导入的数据行",
            "File contains only headers and no data rows",
        )
        .into());
    }
    Ok(ParsedImportData {
        format: fmt,
        headers,
        rows,
    })
}

fn calamine_cell_to_option(cell: &Data) -> Option<String> {
    match cell {
        Data::Empty => None,
        Data::String(s) => Some(s.clone()),
        Data::Int(i) => Some(i.to_string()),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                Some(format!("{:.0}", f))
            } else {
                Some(f.to_string())
            }
        }
        Data::Bool(b) => Some(b.to_string()),
        Data::DateTime(dt) => Some(dt.to_string()),
        Data::DateTimeIso(s) | Data::DurationIso(s) => Some(s.clone()),
        Data::Error(e) => Some(format!("#{e:?}")),
    }
}

pub(crate) fn parse_xlsx_file(
    path: &std::path::Path,
    sheet_idx: usize,
) -> Result<(ParsedImportData, Vec<String>), String> {
    let mut workbook = calamine::open_workbook_auto(path)
        .map_err(|e| tf!("打开 Excel 工作簿失败：{e}", "Failed to open Excel workbook: {e}"))?;
    let sheet_names = workbook.sheet_names();
    if sheet_names.is_empty() {
        return Err(tr(
            "Excel 文件不包含任何工作表 (Sheet)",
            "Excel file contains no worksheets",
        )
        .into());
    }
    let idx = sheet_idx.min(sheet_names.len() - 1);
    let sheet_name = &sheet_names[idx];
    let range = workbook.worksheet_range(sheet_name).map_err(|e| {
        tf!(
            "读取工作表「{sheet_name}」失败：{e}",
            "Failed to read sheet \"{sheet_name}\": {e}"
        )
    })?;
    let mut iter = range.rows();
    let Some(header_row) = iter.next() else {
        return Err(tf!(
            "工作表「{sheet_name}」为空",
            "Sheet \"{sheet_name}\" is empty"
        ));
    };
    let headers: Vec<String> = header_row
        .iter()
        .enumerate()
        .map(|(i, c)| {
            calamine_cell_to_option(c)
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| format!("col_{}", i + 1))
        })
        .collect();
    if headers.is_empty() {
        return Err(tf!(
            "工作表「{sheet_name}」缺少表头列",
            "Sheet \"{sheet_name}\" has no header columns"
        ));
    }
    let mut rows = Vec::new();
    for r in iter {
        let cells: Vec<Option<String>> = (0..headers.len())
            .map(|i| r.get(i).and_then(calamine_cell_to_option))
            .collect();
        if cells.iter().any(|c| c.as_deref().is_some_and(|s| !s.is_empty())) {
            rows.push(cells);
        }
    }
    if rows.is_empty() {
        return Err(tf!(
            "工作表「{sheet_name}」只有表头，没有数据行",
            "Sheet \"{sheet_name}\" has only headers and no data rows"
        ));
    }
    Ok((
        ParsedImportData {
            format: ImportDataFormat::Xlsx,
            headers,
            rows,
        },
        sheet_names,
    ))
}

pub(crate) fn write_xlsx_file(
    dest_path: &std::path::Path,
    sheet_name: &str,
    columns: &[String],
    rows: &[Vec<Option<String>>],
) -> Result<usize, String> {
    let mut workbook = rust_xlsxwriter::Workbook::new();
    let worksheet = workbook.add_worksheet();
    let safe_sheet: String = sheet_name
        .chars()
        .filter(|c| !matches!(c, '\\' | '/' | '?' | '*' | '[' | ']' | ':'))
        .take(31)
        .collect();
    if !safe_sheet.is_empty() {
        let _ = worksheet.set_name(&safe_sheet);
    }

    let header_fmt = rust_xlsxwriter::Format::new()
        .set_bold()
        .set_background_color(rust_xlsxwriter::Color::RGB(0xF1F5F9));
    for (ci, col) in columns.iter().enumerate() {
        worksheet
            .write_string_with_format(0, ci as u16, col, &header_fmt)
            .map_err(|e| tf!("写入表头失败：{e}", "Failed to write header: {e}"))?;
    }
    let _ = worksheet.set_freeze_panes(1, 0);

    for (ri, row) in rows.iter().enumerate() {
        let excel_row = (ri + 1) as u32;
        for ci in 0..columns.len() {
            if let Some(Some(val)) = row.get(ci) {
                let trimmed = val.trim();
                // Keep long digit strings (e.g. 11-digit phone numbers, snowflake IDs, leading zeros,
                // or codes containing scientific notation markers) as text to prevent Excel truncation.
                let keep_as_text = trimmed.is_empty()
                    || (trimmed.len() > 1 && trimmed.starts_with('0') && !trimmed.starts_with("0."))
                    || trimmed.len() >= 11
                    || trimmed.contains('e')
                    || trimmed.contains('E');
                if !keep_as_text {
                    if let Ok(num) = trimmed.parse::<f64>() {
                        if num.is_finite() {
                            worksheet
                                .write_number(excel_row, ci as u16, num)
                                .map_err(|e| tf!("写入单元格失败：{e}", "Failed to write cell: {e}"))?;
                            continue;
                        }
                    }
                }
                worksheet
                    .write_string(excel_row, ci as u16, val)
                    .map_err(|e| tf!("写入单元格失败：{e}", "Failed to write cell: {e}"))?;
            }
        }
    }
    worksheet.autofit();
    workbook
        .save(dest_path)
        .map_err(|e| tf!("保存 Excel 文件失败：{e}", "Failed to save Excel file: {e}"))?;
    Ok(rows.len())
}

pub(super) fn derive_table_name_from_source(source_name: &str) -> String {
    let stem = std::path::Path::new(source_name)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("imported_table");
    let mut out = String::new();
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() || trimmed.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("tbl_{}", if trimmed.is_empty() { "imported" } else { &trimmed })
    } else {
        trimmed
    }
}

fn sanitize_inferred_col_name(raw: &str, idx: usize, used: &mut HashSet<String>) -> String {
    let mut clean = String::new();
    for ch in raw.trim().chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            clean.push(ch.to_ascii_lowercase());
        } else if !clean.ends_with('_') {
            clean.push('_');
        }
    }
    let mut base = clean.trim_matches('_').to_string();
    if base.is_empty() || base.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        base = format!("col_{}", idx + 1);
    }
    let mut cand = base.clone();
    let mut n = 2usize;
    while !used.insert(cand.clone()) {
        cand = format!("{base}_{n}");
        n += 1;
    }
    cand
}

fn looks_like_timestamp_value(s: &str) -> bool {
    let t = s.trim();
    if t.len() < 10 {
        return false;
    }
    chrono::DateTime::parse_from_rfc3339(t).is_ok()
        || chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H:%M:%S").is_ok()
        || chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S").is_ok()
        || chrono::NaiveDate::parse_from_str(t, "%Y-%m-%d").is_ok()
}

fn inferred_type_for_driver(driver: DbDriver, kind: &str) -> String {
    match kind {
        "int" => {
            if driver == DbDriver::Sqlite {
                "INTEGER".into()
            } else {
                "BIGINT".into()
            }
        }
        "float" => {
            if driver == DbDriver::Sqlite {
                "REAL".into()
            } else if driver.is_mysql_family() {
                "DOUBLE".into()
            } else {
                "DOUBLE PRECISION".into()
            }
        }
        "bool" => {
            if driver == DbDriver::Sqlite {
                "INTEGER".into()
            } else if driver.is_mysql_family() {
                "TINYINT(1)".into()
            } else {
                "BOOLEAN".into()
            }
        }
        "timestamp" => {
            if driver == DbDriver::Sqlite {
                "TEXT".into()
            } else if driver.is_mysql_family() {
                "DATETIME".into()
            } else {
                "TIMESTAMPTZ".into()
            }
        }
        "json" => {
            if driver.is_postgres() {
                "JSONB".into()
            } else if driver.is_mysql_family() {
                "JSON".into()
            } else {
                "TEXT".into()
            }
        }
        _ => {
            if driver.is_mysql_family() {
                "VARCHAR(255)".into()
            } else {
                "TEXT".into()
            }
        }
    }
}

pub(crate) fn infer_columns_from_rows(
    driver: DbDriver,
    headers: &[String],
    rows: &[Vec<Option<String>>],
) -> Vec<InferredImportColumn> {
    let sample_limit = rows.len().min(500);
    let mut used = HashSet::new();
    let mut cols = Vec::with_capacity(headers.len());

    for (ci, raw_name) in headers.iter().enumerate() {
        let name = sanitize_inferred_col_name(raw_name, ci, &mut used);
        let mut has_null = false;
        let mut non_empty = 0usize;
        let mut all_int = true;
        let mut all_float = true;
        let mut all_bool = true;
        let mut all_ts = true;
        let mut all_json = true;
        let mut max_len = 0usize;
        let mut unique_vals = HashSet::new();
        let mut all_unique = true;

        for row in rows.iter().take(sample_limit) {
            let val = row
                .get(ci)
                .and_then(|v| v.as_deref())
                .map(str::trim)
                .filter(|s| !s.is_empty());
            let Some(s) = val else {
                has_null = true;
                continue;
            };
            non_empty += 1;
            max_len = max_len.max(s.chars().count());
            if !unique_vals.insert(s) {
                all_unique = false;
            }
            let leading_zero_code =
                s.len() > 1 && s.starts_with('0') && !s.starts_with("0.");
            if all_int && (leading_zero_code || s.parse::<i64>().is_err()) {
                all_int = false;
            }
            if all_float
                && (leading_zero_code
                    || s.contains('e')
                    || s.contains('E')
                    || s.parse::<f64>().is_err())
            {
                all_float = false;
            }
            if all_bool
                && !matches!(
                    s.to_ascii_lowercase().as_str(),
                    "true" | "false" | "t" | "f" | "yes" | "no"
                )
            {
                all_bool = false;
            }
            if all_ts && !looks_like_timestamp_value(s) {
                all_ts = false;
            }
            if all_json {
                let starts_json = s.starts_with('{') || s.starts_with('[');
                if !starts_json || serde_json::from_str::<serde_json::Value>(s).is_err() {
                    all_json = false;
                }
            }
        }

        let kind = if non_empty == 0 {
            "text"
        } else if all_int {
            "int"
        } else if all_float {
            "float"
        } else if all_bool {
            "bool"
        } else if all_ts {
            "timestamp"
        } else if all_json {
            "json"
        } else {
            "text"
        };
        let mut data_type = inferred_type_for_driver(driver, kind);
        if kind == "text" && driver.is_mysql_family() && max_len > 200 {
            data_type = "TEXT".into();
        }
        let is_pk = name == "id" && !has_null && non_empty > 0 && all_unique;
        cols.push(InferredImportColumn {
            name,
            data_type,
            nullable: !is_pk && has_null,
            is_pk,
        });
    }
    cols
}

pub(super) fn build_create_table_sql_for_import(
    driver: DbDriver,
    schema: &str,
    table_name: &str,
    cols: &[InferredImportColumn],
) -> Result<String, String> {
    let table_trimmed = table_name.trim();
    if table_trimmed.is_empty() {
        return Err(tr("请输入新表名", "Enter a new table name").into());
    }
    if cols.is_empty() {
        return Err(tr("没有可建表的列定义", "No column definitions to create table").into());
    }
    let fq = if schema.trim().is_empty() || driver == DbDriver::Sqlite {
        driver.quote_ident(table_trimmed)
    } else {
        format!(
            "{}.{}",
            driver.quote_ident(schema),
            driver.quote_ident(table_trimmed)
        )
    };
    let mut lines: Vec<String> = Vec::with_capacity(cols.len() + 1);
    let mut pk_cols = Vec::new();
    for c in cols {
        let null_sql = if c.nullable && !c.is_pk { "" } else { " NOT NULL" };
        lines.push(format!(
            "    {} {}{null_sql}",
            driver.quote_ident(&c.name),
            c.data_type
        ));
        if c.is_pk {
            pk_cols.push(driver.quote_ident(&c.name));
        }
    }
    if !pk_cols.is_empty() {
        lines.push(format!("    PRIMARY KEY ({})", pk_cols.join(", ")));
    }
    Ok(format!("CREATE TABLE {fq} (\n{}\n);", lines.join(",\n")))
}

pub(crate) fn parse_import_text(source_name: &str, raw: &str) -> Result<ParsedImportData, String> {
    let text = raw.strip_prefix('\u{feff}').unwrap_or(raw).trim();
    if text.is_empty() {
        return Err(tr("导入内容为空", "Import content is empty").into());
    }
    let lower_name = source_name.to_ascii_lowercase();
    let looks_json = lower_name.ends_with(".json")
        || lower_name.ends_with(".jsonl")
        || lower_name.ends_with(".ndjson")
        || text.starts_with('[')
        || text.starts_with('{');
    if looks_json {
        parse_json_import(text)
    } else if lower_name.ends_with(".tsv")
        || text
            .lines()
            .next()
            .is_some_and(|first| first.contains('\t') && !first.contains(','))
    {
        parse_delimited_import(text, b'\t', ImportDataFormat::Tsv)
    } else {
        parse_delimited_import(text, b',', ImportDataFormat::Csv)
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

pub(crate) fn build_import_insert_batches(
    driver: DbDriver,
    schema: &str,
    table: &str,
    state: &ImportModalState,
    chunk_size: usize,
) -> Result<Vec<String>, String> {
    if !driver.supports_ddl() {
        let driver_name = driver.display_name();
        return Err(tf!(
            "{driver_name} 暂不支持批量 SQL 导入",
            "{driver_name} does not support batch SQL import"
        ));
    }
    let active_cols: Vec<(usize, &str)> = state
        .mappings
        .iter()
        .enumerate()
        .filter_map(|(idx, m)| m.target_col.as_deref().map(|t| (idx, t)))
        .collect();
    if active_cols.is_empty() {
        return Err(tr("请至少映射一列到目标表字段", "Map at least one source column").into());
    }
    if state.rows.is_empty() {
        return Err(tr("没有可导入的数据行", "No rows to import").into());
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
                                    && matches!(
                                        state.format,
                                        ImportDataFormat::Csv
                                            | ImportDataFormat::Tsv
                                            | ImportDataFormat::Xlsx
                                    )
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

fn push_csv_escaped(buf: &mut String, cell: &str) {
    if cell.contains(',') || cell.contains('"') || cell.contains('\n') || cell.contains('\r') {
        buf.push('"');
        for ch in cell.chars() {
            if ch == '"' {
                buf.push_str("\"\"");
            } else {
                buf.push(ch);
            }
        }
        buf.push('"');
    } else {
        buf.push_str(cell);
    }
}

fn push_json_escaped(buf: &mut String, s: &str) {
    buf.push('"');
    for ch in s.chars() {
        match ch {
            '"' => buf.push_str("\\\""),
            '\\' => buf.push_str("\\\\"),
            '\n' => buf.push_str("\\n"),
            '\r' => buf.push_str("\\r"),
            '\t' => buf.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                use std::fmt::Write;
                let _ = write!(buf, "\\u{:04x}", c as u32);
            }
            c => buf.push(c),
        }
    }
    buf.push('"');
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
    if rows.is_empty() {
        return Ok(());
    }
    let mut buf = String::with_capacity((rows.len() * columns.len().max(1) * 16).min(512 * 1024));
    match fmt {
        ExportFormat::Csv => {
            for r in rows {
                buf.push('\n');
                for (i, cell) in r.iter().enumerate() {
                    if i > 0 {
                        buf.push(',');
                    }
                    if let Some(s) = cell {
                        push_csv_escaped(&mut buf, s);
                    }
                }
                *written_so_far += 1;
            }
        }
        ExportFormat::Xlsx => {
            return Err(tr(
                "Excel 导出请使用专用写入路径",
                "Excel export requires the dedicated writer path",
            )
            .into());
        }
        ExportFormat::Tsv => {
            for r in rows {
                buf.push('\n');
                for idx in 0..columns.len() {
                    if idx > 0 {
                        buf.push('\t');
                    }
                    if let Some(s) = r.get(idx).and_then(|v| v.as_deref()) {
                        if s.bytes().any(|b| matches!(b, b'\t' | b'\r' | b'\n')) {
                            for ch in s.chars() {
                                match ch {
                                    '\t' | '\n' => buf.push(' '),
                                    '\r' => {}
                                    c => buf.push(c),
                                }
                            }
                        } else {
                            buf.push_str(s);
                        }
                    }
                }
                *written_so_far += 1;
            }
        }
        ExportFormat::Json => {
            for r in rows {
                if *written_so_far > 0 {
                    buf.push_str(",\n");
                }
                buf.push_str("{\n");
                for (idx, col) in columns.iter().enumerate() {
                    if idx > 0 {
                        buf.push_str(",\n");
                    }
                    buf.push_str("  ");
                    push_json_escaped(&mut buf, col);
                    buf.push_str(": ");
                    match r.get(idx).and_then(|v| v.as_deref()) {
                        None => buf.push_str("null"),
                        Some(s) => push_json_escaped(&mut buf, s),
                    }
                }
                buf.push_str("\n}");
                *written_so_far += 1;
            }
        }
        ExportFormat::Ndjson => {
            for r in rows {
                if *written_so_far > 0 {
                    buf.push('\n');
                }
                buf.push('{');
                for (idx, col) in columns.iter().enumerate() {
                    if idx > 0 {
                        buf.push(',');
                    }
                    push_json_escaped(&mut buf, col);
                    buf.push(':');
                    match r.get(idx).and_then(|v| v.as_deref()) {
                        None => buf.push_str("null"),
                        Some(s) => push_json_escaped(&mut buf, s),
                    }
                }
                buf.push('}');
                *written_so_far += 1;
            }
        }
        ExportFormat::Markdown => {
            if columns.is_empty() {
                return Ok(());
            }
            let esc = crate::adapter::escape_markdown_cell;
            for r in rows {
                buf.push_str("\n| ");
                for idx in 0..columns.len() {
                    if idx > 0 {
                        buf.push_str(" | ");
                    }
                    match r.get(idx).and_then(|v| v.as_deref()) {
                        Some(s) => buf.push_str(&esc(s)),
                        None => buf.push_str("NULL"),
                    }
                }
                buf.push_str(" |");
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
                    buf.push('\n');
                }
                buf.push_str("INSERT INTO ");
                buf.push_str(&fq);
                buf.push_str(" (");
                buf.push_str(&col_list);
                buf.push_str(") VALUES (");
                for (i, cell) in r.iter().enumerate() {
                    if i > 0 {
                        buf.push_str(", ");
                    }
                    buf.push_str(&driver.sql_literal(cell));
                }
                buf.push_str(");");
                *written_so_far += 1;
            }
        }
    }
    writer
        .write_all(buf.as_bytes())
        .await
        .map_err(|e| tf!("写入文件失败：{e}", "Failed to write file: {e}"))?;
    Ok(())
}

async fn stream_export_to_file(
    dest_path: &std::path::Path,
    driver: DbDriver,
    columns: &[String],
    schema: &str,
    table: &str,
    fmt: ExportFormat,
    csv_utf8_bom: bool,
    full_query: Option<(Arc<dyn DatabaseAdapter>, TableDataQuery, Vec<ColumnDef>)>,
    col_projection: Option<Vec<usize>>,
    snapshot_rows: Vec<Vec<Option<String>>>,
) -> Result<usize, String> {
    if fmt == ExportFormat::Xlsx {
        const MAX_XLSX_ROWS: usize = 100_000;
        let all_rows = if let Some((adapter, mut query, col_defs)) = full_query {
            let mut fetched = Vec::new();
            query.limit = 1000;
            query.offset = 0;
            loop {
                let page = adapter
                    .query_table_page(&query, &col_defs)
                    .await
                    .map_err(|e| e.to_string())?;
                let count = page.rows.len();
                if fetched.len() + count > MAX_XLSX_ROWS {
                    return Err(tf!(
                        "Excel (.xlsx) 全量导出上限为 {MAX_XLSX_ROWS} 行，超大表请改用流式 CSV 导出",
                        "Excel (.xlsx) export is limited to {MAX_XLSX_ROWS} rows; use streaming CSV for larger tables"
                    ));
                }
                fetched.extend(page.rows.iter().map(|r| r.to_owned_vec()));
                if !page.has_more || count == 0 {
                    break;
                }
                query.offset += count;
            }
            if let Some(ref idxs) = col_projection {
                fetched
                    .into_iter()
                    .map(|r| idxs.iter().map(|&i| r.get(i).cloned().unwrap_or(None)).collect())
                    .collect()
            } else {
                fetched
            }
        } else {
            snapshot_rows
        };
        let dest = dest_path.to_path_buf();
        let cols_owned = columns.to_vec();
        let sheet_owned = table.to_string();
        return tokio::task::spawn_blocking(move || {
            write_xlsx_file(&dest, &sheet_owned, &cols_owned, &all_rows)
        })
        .await
        .map_err(|e| tf!("写出 Excel 任务异常：{e}", "Excel export task failed: {e}"))?;
    }

    use tokio::io::AsyncWriteExt;
    let file = tokio::fs::File::create(dest_path)
        .await
        .map_err(|e| tf!("创建文件失败：{e}", "Failed to create file: {e}"))?;
    let mut writer = tokio::io::BufWriter::with_capacity(128 * 1024, file);
    let mut written = 0usize;

    match fmt {
        ExportFormat::Csv => {
            if csv_utf8_bom {
                writer
                    .write_all(b"\xEF\xBB\xBF")
                    .await
                    .map_err(|e| tf!("写入文件失败：{e}", "Failed to write file: {e}"))?;
            }
            let header = columns
                .iter()
                .map(|c| csv_escape_cell(c))
                .collect::<Vec<_>>()
                .join(",");
            writer
                .write_all(header.as_bytes())
                .await
                .map_err(|e| tf!("写入文件失败：{e}", "Failed to write file: {e}"))?;
        }
        ExportFormat::Xlsx => {
            return Err(tr(
                "Excel 导出请使用专用写入路径",
                "Excel export requires the dedicated writer path",
            )
            .into());
        }
        ExportFormat::Tsv => {
            let clean = |s: &str| s.replace('\t', " ").replace('\r', "").replace('\n', " ");
            let header = columns.iter().map(|c| clean(c)).collect::<Vec<_>>().join("\t");
            writer
                .write_all(header.as_bytes())
                .await
                .map_err(|e| tf!("写入文件失败：{e}", "Failed to write file: {e}"))?;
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
                    .map_err(|e| tf!("写入文件失败：{e}", "Failed to write file: {e}"))?;
            }
        }
        ExportFormat::Json => {
            writer
                .write_all(b"[\n")
                .await
                .map_err(|e| tf!("写入文件失败：{e}", "Failed to write file: {e}"))?;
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
                let projected: Vec<Vec<Option<String>>> = if let Some(ref idxs) = col_projection {
                    page.rows
                        .iter()
                        .map(|r| idxs.iter().map(|&i| r.cell(i).map(str::to_owned)).collect())
                        .collect()
                } else {
                    page.rows.to_owned_vecs()
                };
                write_rows_chunk(
                    &mut writer,
                    driver,
                    columns,
                    &projected,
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
            .map_err(|e| tf!("写入文件失败：{e}", "Failed to write file: {e}"))?;
    }
    writer
        .flush()
        .await
        .map_err(|e| tf!("刷新文件缓冲失败：{e}", "Failed to flush file buffer: {e}"))?;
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
        all_rows.extend(page.rows.iter().map(|r| r.to_owned_vec()));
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
        ExportFormat::Xlsx => "xlsx",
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
            csv_utf8_bom: self.data.export_state.csv_utf8_bom,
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

    pub fn open_import_new_table_modal(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.show_toast(
                tr(
                    "当前连接为只读模式，无法建表导入",
                    "Cannot import as new table in read-only mode",
                ),
                cx,
            );
            return;
        }
        if !self.active_driver().supports_ddl() {
            let driver_name = self.active_driver().display_name();
            self.show_toast(
                tf!(
                    "{driver_name} 暂不支持从文件自动建表",
                    "{driver_name} does not support creating tables from files"
                ),
                cx,
            );
            return;
        }
        self.data.import_state = ImportModalState {
            create_new_table: true,
            ..Default::default()
        };
        self.import_new_table_input
            .update(cx, |s, cx| s.set_value("", window, cx));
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

    /// Extract export preview columns, up to `max_rows` sample rows, total loaded row count,
    /// schema, and table without cloning the entire page on every modal render.
    fn export_preview_data(
        &self,
        max_rows: usize,
    ) -> Option<(Vec<String>, Vec<Vec<Option<String>>>, usize, String, String)> {
        match self.data.export_state.target {
            ExportTarget::Table => {
                let ts = self.active_tab().and_then(|tab| tab.table_state.as_ref())?;
                let loaded_count = ts.rows.len();
                if let Some(idxs) = self.export_visible_col_indices() {
                    let cols = idxs.iter().map(|&i| ts.columns[i].name.clone()).collect();
                    let sample = ts
                        .rows
                        .iter()
                        .take(max_rows)
                        .map(|r| idxs.iter().map(|&i| r.cell(i).map(str::to_owned)).collect())
                        .collect();
                    Some((cols, sample, loaded_count, ts.schema.clone(), ts.table.clone()))
                } else {
                    let cols: Vec<String> = ts.columns.iter().map(|c| c.name.clone()).collect();
                    let sample = ts
                        .rows
                        .iter()
                        .take(max_rows)
                        .map(|r| r.to_owned_vec())
                        .collect();
                    Some((cols, sample, loaded_count, ts.schema.clone(), ts.table.clone()))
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
                let loaded_count = order.len();
                let sample: Vec<Vec<Option<String>>> = order
                    .into_iter()
                    .take(max_rows)
                    .filter_map(|ri| res.rows.get(ri).map(|r| r.to_owned_vec()))
                    .collect();
                Some((
                    res.columns.clone(),
                    sample,
                    loaded_count,
                    String::new(),
                    "query_result".to_string(),
                ))
            }
        }
    }

    fn export_snapshot_data(&self) -> Option<(Vec<String>, Vec<Vec<Option<String>>>, String, String)> {
        match self.data.export_state.target {
            ExportTarget::Table => {
                let ts = self.active_tab().and_then(|tab| tab.table_state.as_ref())?;
                let skip_rows = self.data.export_state.scope == ExportScope::FullTable;
                if let Some(idxs) = self.export_visible_col_indices() {
                    let cols = idxs.iter().map(|&i| ts.columns[i].name.clone()).collect();
                    let rows = if skip_rows {
                        Vec::new()
                    } else {
                        ts.rows
                            .iter()
                            .map(|r| idxs.iter().map(|&i| r.cell(i).map(str::to_owned)).collect())
                            .collect()
                    };
                    Some((cols, rows, ts.schema.clone(), ts.table.clone()))
                } else {
                    let cols: Vec<String> = ts.columns.iter().map(|c| c.name.clone()).collect();
                    let rows = if skip_rows {
                        Vec::new()
                    } else {
                        ts.rows.to_owned_vecs()
                    };
                    Some((cols, rows, ts.schema.clone(), ts.table.clone()))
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
                    .filter_map(|ri| res.rows.get(ri).map(|r| r.to_owned_vec()))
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
            self.show_toast(tr("当前没有可导出的数据", "No data available to export"), cx);
            return;
        };
        let fmt = self.data.export_fmt;
        let driver = self.active_driver();
        if self.data.export_state.target == ExportTarget::Table
            && self.data.export_state.scope == ExportScope::FullTable
        {
            let Some(adapter) = self.data.adapter.clone() else {
                self.show_toast(tr("请先连接数据库", "Connect to a database first"), cx);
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
            self.data.export_state.status =
                Some(tr("正在拉取全量表数据…", "Fetching full table data…").into());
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
                            app.show_toast(
                                tf!("已复制全量 {count} 行导出内容", "Copied all {count} rows"),
                                cx,
                            );
                        }
                        Ok(Err(e)) => {
                            app.data.export_state.status =
                                Some(tf!("拉取数据失败：{e}", "Failed to fetch data: {e}"));
                        }
                        Err(e) => {
                            app.data.export_state.status =
                                Some(tf!("拉取数据失败：{e}", "Failed to fetch data: {e}"));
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
        self.show_toast(tf!("已复制 {count} 行导出内容", "Copied {count} rows"), cx);
    }

    pub fn cancel_active_export(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.export_task.take() {
            handle.abort();
        }
        self.data.export_state.busy = false;
        self.data.export_state.status = Some(tr("已取消导出", "Export cancelled").into());
        cx.notify();
    }

    fn save_export_to_file(&mut self, cx: &mut Context<Self>) {
        let Some((cols, rows, schema, table)) = self.export_snapshot_data() else {
            self.show_toast(tr("当前没有可导出的数据", "No data available to export"), cx);
            return;
        };
        let fmt = self.data.export_fmt;
        let csv_utf8_bom = self.data.export_state.csv_utf8_bom;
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
                self.show_toast(tr("请先连接数据库", "Connect to a database first"), cx);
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
                    csv_utf8_bom,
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
                    tr(
                        "正在流式分页导出全量表数据…",
                        "Streaming full table export…",
                    )
                    .into()
                } else {
                    tr("正在写入文件…", "Writing file…").into()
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
                        app.show_toast(
                            tf!("已流式导出 {count} 行到文件", "Exported {count} rows to file"),
                            cx,
                        );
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

    fn apply_parsed_import_data(
        &mut self,
        source_name: String,
        source_path: Option<PathBuf>,
        sheet_names: Vec<String>,
        selected_sheet: usize,
        parsed: ParsedImportData,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let driver = self.active_driver();
        let has_active_table = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .is_some();
        let create_new = self.data.import_state.create_new_table || !has_active_table;
        let inferred_columns = infer_columns_from_rows(driver, &parsed.headers, &parsed.rows);
        let prev_derived = derive_table_name_from_source(&self.data.import_state.source_name);
        let cur_name = self.data.import_state.new_table_name.trim();
        let new_table_name = if cur_name.is_empty() || cur_name == prev_derived {
            derive_table_name_from_source(&source_name)
        } else {
            cur_name.to_string()
        };
        let mappings = if create_new {
            parsed
                .headers
                .iter()
                .zip(inferred_columns.iter())
                .map(|(h, inf)| ImportColumnMapping {
                    source_name: h.clone(),
                    target_col: Some(inf.name.clone()),
                })
                .collect()
        } else {
            let cols = self
                .active_tab()
                .and_then(|t| t.table_state.as_ref())
                .map(|ts| ts.columns.as_ref())
                .unwrap_or(&[]);
            auto_map_columns(&parsed.headers, cols)
        };

        self.import_new_table_input
            .update(cx, |s, cx| s.set_value(new_table_name.clone(), window, cx));
        self.data.import_state = ImportModalState {
            create_new_table: create_new,
            new_table_name,
            source_name,
            source_path,
            sheet_names,
            selected_sheet,
            format: parsed.format,
            source_headers: parsed.headers,
            rows: parsed.rows,
            mappings,
            inferred_columns,
            empty_as_null: self.data.import_state.empty_as_null,
            on_conflict_ignore: self.data.import_state.on_conflict_ignore,
            busy: false,
            error: None,
        };
        cx.notify();
    }

    fn apply_parsed_import(
        &mut self,
        source_name: String,
        raw: String,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        match parse_import_text(&source_name, &raw) {
            Ok(parsed) => {
                self.apply_parsed_import_data(
                    source_name,
                    None,
                    Vec::new(),
                    0,
                    parsed,
                    window,
                    cx,
                );
            }
            Err(err) => {
                self.data.import_state.error = Some(err);
                cx.notify();
            }
        }
    }

    fn load_import_from_path(
        &mut self,
        path: PathBuf,
        sheet_idx: usize,
        cx: &mut Context<Self>,
    ) {
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("import.csv")
            .to_string();
        let lower = file_name.to_ascii_lowercase();
        let is_excel = lower.ends_with(".xlsx")
            || lower.ends_with(".xls")
            || lower.ends_with(".xlsm")
            || lower.ends_with(".ods");
        self.data.import_state.busy = true;
        self.data.import_state.error = None;
        cx.notify();
        let rt = self.rt.clone();
        let path_for_state = path.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                if is_excel {
                    let res = rt
                        .spawn_blocking(move || parse_xlsx_file(&path, sheet_idx))
                        .await;
                    let _ = this.update_in(cx, |app, window, cx| {
                        app.data.import_state.busy = false;
                        match res {
                            Ok(Ok((parsed, sheets))) => app.apply_parsed_import_data(
                                file_name,
                                Some(path_for_state),
                                sheets,
                                sheet_idx,
                                parsed,
                                window,
                                cx,
                            ),
                            Ok(Err(e)) => {
                                app.data.import_state.error = Some(e);
                                cx.notify();
                            }
                            Err(e) => {
                                app.data.import_state.error =
                                    Some(tf!("解析 Excel 失败：{e}", "Failed to parse Excel: {e}"));
                                cx.notify();
                            }
                        }
                    });
                } else {
                    let res = rt
                        .spawn(async move { tokio::fs::read_to_string(&path).await })
                        .await;
                    let _ = this.update_in(cx, |app, window, cx| {
                        app.data.import_state.busy = false;
                        match res {
                            Ok(Ok(text)) => app.apply_parsed_import(file_name, text, window, cx),
                            Ok(Err(e)) => {
                                app.data.import_state.error = Some(tf!(
                                    "读取文件失败（文本文件仅支持 UTF-8，Excel 请使用 .xlsx/.xls）：{e}",
                                    "Failed to read file (UTF-8 required for text; use .xlsx/.xls for Excel): {e}"
                                ));
                                cx.notify();
                            }
                            Err(e) => {
                                app.data.import_state.error =
                                    Some(tf!("读取文件失败：{e}", "Failed to read file: {e}"));
                                cx.notify();
                            }
                        }
                    });
                }
            })
            .detach();
    }

    fn load_import_from_clipboard(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            self.data.import_state.error =
                Some(tr("剪贴板中没有文本内容", "Clipboard does not contain text").into());
            cx.notify();
            return;
        };
        self.apply_parsed_import(
            tr("剪贴板数据", "Clipboard Data").to_string(),
            text,
            window,
            cx,
        );
    }

    fn execute_import_into_table(&mut self, cx: &mut Context<Self>) {
        if self.data.import_state.busy {
            return;
        }
        if self.data.active_conn.as_ref().is_some_and(|c| c.read_only) {
            self.data.import_state.error = Some(
                tr(
                    "当前连接为只读模式，无法导入数据",
                    "Cannot import data in read-only mode",
                )
                .into(),
            );
            cx.notify();
            return;
        }
        let Some(adapter) = self.data.adapter.clone() else {
            self.data.import_state.error =
                Some(tr("请先连接数据库", "Connect to a database first").into());
            cx.notify();
            return;
        };
        let driver = self.active_driver();
        let create_new = self.data.import_state.create_new_table;
        let (schema, target_table, create_ddl) = if create_new {
            let sch = self.data.current_schema.clone();
            let tbl = self.data.import_state.new_table_name.trim().to_string();
            let ddl = match build_create_table_sql_for_import(
                driver,
                &sch,
                &tbl,
                &self.data.import_state.inferred_columns,
            ) {
                Ok(sql) => sql,
                Err(e) => {
                    self.data.import_state.error = Some(e);
                    cx.notify();
                    return;
                }
            };
            // Sync mappings to inferred column names for INSERT generation
            let synced_mappings: Vec<ImportColumnMapping> = self
                .data
                .import_state
                .source_headers
                .iter()
                .zip(self.data.import_state.inferred_columns.iter())
                .map(|(h, inf)| ImportColumnMapping {
                    source_name: h.clone(),
                    target_col: Some(inf.name.clone()),
                })
                .collect();
            self.data.import_state.mappings = synced_mappings;
            (sch, tbl, Some(ddl))
        } else {
            let Some(ts) = self.active_tab().and_then(|t| t.table_state.as_ref()) else {
                self.data.import_state.error = Some(
                    tr(
                        "请先打开目标数据表，或切换到「导入为新表」",
                        "Open a target table first, or switch to \"Create New Table\"",
                    )
                    .into(),
                );
                cx.notify();
                return;
            };
            (ts.schema.clone(), ts.table.clone(), None)
        };

        let batches = match build_import_insert_batches(
            driver,
            &schema,
            &target_table,
            &self.data.import_state,
            500,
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

        let log_ctx = self.execution_log_context();
        let rt = self.rt.clone();
        let session = self.session_generation;
        let open_sch = schema.clone();
        let open_tbl = target_table.clone();
        let this = cx.weak_entity();
        self.window_cx
            .spawn(async move |cx| {
                let res: Result<u64, String> = rt
                    .spawn(async move {
                        const MAX_LOG_STMTS: usize = 100;
                        let mut logs: Vec<crate::config::ExecutionLogEntry> = Vec::new();
                        let mut omitted_stmts = 0usize;
                        let mut push_log = |sql: String,
                                            elapsed_ms: f64,
                                            affected: Option<u64>,
                                            err: Option<String>| {
                            if logs.len() < MAX_LOG_STMTS || err.is_some() {
                                logs.push(log_ctx.build_entry(
                                    crate::config::ExecutionLogSource::Import,
                                    sql,
                                    elapsed_ms,
                                    None,
                                    affected,
                                    err,
                                ));
                            } else {
                                omitted_stmts += 1;
                            }
                        };

                        if let Some(ddl) = create_ddl {
                            let t0 = std::time::Instant::now();
                            match adapter.execute_sql(&ddl, false).await {
                                Ok(q) => push_log(
                                    ddl,
                                    t0.elapsed().as_secs_f64() * 1000.0,
                                    Some(q.affected_rows),
                                    None,
                                ),
                                Err(e) => {
                                    let msg = e.to_string();
                                    push_log(
                                        ddl,
                                        t0.elapsed().as_secs_f64() * 1000.0,
                                        None,
                                        Some(msg.clone()),
                                    );
                                    crate::config::append_execution_logs(logs);
                                    return Err(tf!("建表失败：{msg}", "Failed to create table: {msg}"));
                                }
                            }
                        }
                        // Use a SAVEPOINT for SQLite so multi-batch imports are atomic and fast
                        // whether or not the shared connection already has an active transaction.
                        let use_sp = batches.len() > 1
                            && matches!(driver, DbDriver::Sqlite)
                            && adapter
                                .execute_sql("SAVEPOINT velodb_import", false)
                                .await
                                .is_ok();
                        let mut affected = 0_u64;
                        for sql in batches {
                            let t0 = std::time::Instant::now();
                            match adapter.execute_sql(&sql, false).await {
                                Ok(q) => {
                                    affected += q.affected_rows;
                                    push_log(
                                        sql,
                                        t0.elapsed().as_secs_f64() * 1000.0,
                                        Some(q.affected_rows),
                                        None,
                                    );
                                }
                                Err(e) => {
                                    let msg = e.to_string();
                                    push_log(
                                        sql,
                                        t0.elapsed().as_secs_f64() * 1000.0,
                                        None,
                                        Some(msg.clone()),
                                    );
                                    if use_sp {
                                        let _ = adapter
                                            .execute_sql("ROLLBACK TO SAVEPOINT velodb_import", false)
                                            .await;
                                        let _ = adapter
                                            .execute_sql("RELEASE SAVEPOINT velodb_import", false)
                                            .await;
                                    }
                                    crate::config::append_execution_logs(logs);
                                    return Err(msg);
                                }
                            }
                        }
                        if use_sp {
                            if let Err(e) = adapter
                                .execute_sql("RELEASE SAVEPOINT velodb_import", false)
                                .await
                            {
                                crate::config::append_execution_logs(logs);
                                return Err(tf!(
                                    "提交导入事务失败：{e}",
                                    "Failed to commit import transaction: {e}"
                                ));
                            }
                        }
                        if omitted_stmts > 0 {
                            logs.push(log_ctx.build_entry(
                                crate::config::ExecutionLogSource::Import,
                                format!("-- [+{omitted_stmts} more import batch statements omitted]"),
                                0.0,
                                None,
                                Some(affected),
                                None,
                            ));
                        }
                        crate::config::append_execution_logs(logs);
                        Ok(affected)
                    })
                    .await
                    .map_err(|e| e.to_string())
                    .and_then(|r| r);

                let _ = this.update_in(cx, |app, window, cx| {
                    if app.session_generation != session {
                        return;
                    }
                    app.data.execution_logs = crate::config::load_execution_logs();
                    app.data.import_state.busy = false;
                    match res {
                        Ok(affected) => {
                            app.data.active_modal = ActiveModal::None;
                            app.data.import_state = ImportModalState::default();
                            if create_new {
                                let sch_refresh = app.data.current_schema.clone();
                                app.refresh_schema(sch_refresh, cx);
                                app.open_table_tab(&open_sch, &open_tbl, None, window, cx);
                                app.show_toast(
                                    tf!(
                                        "已创建表 {open_tbl} 并导入 {total_rows} 行",
                                        "Created table {open_tbl} and imported {total_rows} rows"
                                    ),
                                    cx,
                                );
                            } else {
                                app.query_active_table(cx);
                                app.show_toast(
                                    tf!(
                                        "导入完成：提交 {total_rows} 行（影响 {affected} 行）",
                                        "Import complete: submitted {total_rows} rows ({affected} affected)"
                                    ),
                                    cx,
                                );
                            }
                        }
                        Err(e) => {
                            app.data.import_state.error =
                                Some(tf!("导入执行失败：{e}", "Import failed: {e}"));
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
            .unwrap_or_else(|| tr("当前数据表", "Current Table").into());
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
                    this.load_import_from_path(path, 0, cx);
                }
            }))
            .child(hgi("upload", 22.0, t.accent))
            .child(
                div()
                    .text_size(t.fs_lg())
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(if st.rows.is_empty() {
                        tr(
                            "拖拽 CSV / TSV / JSON / Excel (.xlsx) 文件到此处",
                            "Drop a CSV / TSV / JSON / Excel (.xlsx) file here",
                        )
                        .to_string()
                    } else {
                        let src = &st.source_name;
                        let r_cnt = st.rows.len();
                        let c_cnt = st.source_headers.len();
                        tf!(
                            "已载入：{src}（{r_cnt} 行 · {c_cnt} 列）",
                            "Loaded: {src} ({r_cnt} rows · {c_cnt} cols)"
                        )
                    }),
            )
            .child(
                div()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(tr(
                        "支持 CSV、TSV、JSON/NDJSON 及 Excel (.xlsx/.xls)；自动推断类型并支持导入为新表",
                        "Supports CSV, TSV, JSON/NDJSON & Excel (.xlsx/.xls) with auto type inference",
                    )),
            )
            .child(
                div()
                    .pt(px(4.0))
                    .flex()
                    .gap(px(8.0))
                    .child(
                        dialog_button("import-pick-file", tr("选择文件…", "Choose File…"), true, t)
                            .on_click(cx.listener(|_, _, _, cx| {
                                let picker = cx.prompt_for_paths(gpui::PathPromptOptions {
                                    files: true,
                                    directories: false,
                                    multiple: false,
                                    prompt: Some(
                                        tr(
                                            "选择 CSV / TSV / JSON / Excel (.xlsx) 文件",
                                            "Select a CSV / TSV / JSON / Excel (.xlsx) file",
                                        )
                                        .into(),
                                    ),
                                });
                                cx.spawn(async move |this, cx| {
                                    if let Ok(Ok(Some(paths))) = picker.await {
                                        if let Some(path) = paths.first().cloned() {
                                            let _ = this.update(cx, |app, cx| {
                                                app.load_import_from_path(path, 0, cx);
                                            });
                                        }
                                    }
                                })
                                .detach();
                            })),
                    )
                    .child(
                        dialog_button(
                            "import-paste-clip",
                            tr("从剪贴板解析", "Paste from Clipboard"),
                            false,
                            t,
                        ).on_click(
                            cx.listener(|this, _, window, cx| {
                                this.load_import_from_clipboard(window, cx);
                            }),
                        ),
                    ),
            );

        let has_active_table = !target_cols.is_empty();
        let create_new = st.create_new_table || !has_active_table;
        let driver = self.active_driver();
        let type_cycle: Vec<String> = vec![
            inferred_type_for_driver(driver, "text"),
            inferred_type_for_driver(driver, "int"),
            inferred_type_for_driver(driver, "float"),
            inferred_type_for_driver(driver, "bool"),
            inferred_type_for_driver(driver, "timestamp"),
            inferred_type_for_driver(driver, "json"),
        ];

        let body = div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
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
                            .when(has_active_table, |d| {
                                d.child(
                                    div()
                                        .id("imp-mode-existing")
                                        .px(px(10.0))
                                        .py(px(3.0))
                                        .rounded(px(4.0))
                                        .text_size(t.fs_xs())
                                        .cursor_pointer()
                                        .bg(if !create_new {
                                            t.panel_bg
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .text_color(if !create_new { t.text_1 } else { t.text_3 })
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.data.import_state.create_new_table = false;
                                            let cols = this
                                                .active_tab()
                                                .and_then(|t| t.table_state.as_ref())
                                                .map(|ts| ts.columns.as_ref())
                                                .unwrap_or(&[]);
                                            this.data.import_state.mappings = auto_map_columns(
                                                &this.data.import_state.source_headers,
                                                cols,
                                            );
                                            cx.notify();
                                        }))
                                        .child(tf!(
                                            "导入到当前表 ({table_label})",
                                            "Import to Table ({table_label})"
                                        )),
                                )
                            })
                            .child(
                                div()
                                    .id("imp-mode-new-tbl")
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(4.0))
                                    .text_size(t.fs_xs())
                                    .cursor_pointer()
                                    .bg(if create_new {
                                        t.panel_bg
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .text_color(if create_new { t.text_1 } else { t.text_3 })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.import_state.create_new_table = true;
                                        if this.data.import_state.inferred_columns.is_empty()
                                            && !this.data.import_state.source_headers.is_empty()
                                        {
                                            this.data.import_state.inferred_columns =
                                                infer_columns_from_rows(
                                                    this.active_driver(),
                                                    &this.data.import_state.source_headers,
                                                    &this.data.import_state.rows,
                                                );
                                        }
                                        cx.notify();
                                    }))
                                    .child(tr(
                                        "从文件新建表 (自动推断类型)",
                                        "Create New Table (Auto-Infer Types)",
                                    )),
                            ),
                    ),
            )
            .child(dropzone)
            .when(st.sheet_names.len() > 1, |d| {
                let sheets = st.sheet_names.clone();
                let active_sheet = st.selected_sheet;
                let src_path = st.source_path.clone();
                d.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(tr("工作表 (Sheet):", "Sheet:")),
                        )
                        .children(sheets.into_iter().enumerate().map(|(si, sname)| {
                            let is_sel = si == active_sheet;
                            let p = src_path.clone();
                            div()
                                .id(("imp-sheet", si))
                                .px(px(8.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(if is_sel { t.accent_soft } else { t.surface_2 })
                                .border_1()
                                .border_color(if is_sel { t.accent } else { t.border })
                                .text_size(t.fs_xs())
                                .text_color(if is_sel { t.accent } else { t.text_2 })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(ref path) = p {
                                        this.load_import_from_path(path.clone(), si, cx);
                                    }
                                }))
                                .child(sname)
                        })),
                )
            })
            .when(create_new && !st.inferred_columns.is_empty(), |d| {
                let cols_inf = st.inferred_columns.clone();
                d.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(t.fs_sm())
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text_2)
                                        .child(tr("新表名称", "Table Name")),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .h(px(28.0))
                                        .px(px(8.0))
                                        .rounded(px(6.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.border)
                                        .flex()
                                        .items_center()
                                        .child(
                                            Input::new(&self.import_new_table_input)
                                                .appearance(false)
                                                .px_0()
                                                .py_0()
                                                .h(px(22.0))
                                                .text_size(t.fs_sm()),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(tr(
                                    "自动推断列定义（点击类型切换类型，点击 PK 切换主键）",
                                    "Inferred columns (click type to cycle, click PK to toggle primary key)",
                                )),
                        )
                        .child(
                            div()
                                .max_h(px(140.0))
                                .overflow_y_scrollbar()
                                .flex()
                                .flex_wrap()
                                .gap(px(6.0))
                                .children(cols_inf.into_iter().enumerate().map(|(ci, col)| {
                                    let tc = type_cycle.clone();
                                    div()
                                        .px(px(8.0))
                                        .py(px(4.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_1)
                                        .border_1()
                                        .border_color(if col.is_pk { t.amber } else { t.border })
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .text_size(t.fs_xs())
                                        .child(
                                            div()
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(t.text_1)
                                                .child(col.name),
                                        )
                                        .child(
                                            div()
                                                .id(("imp-inf-type", ci))
                                                .px(px(5.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(t.accent_soft)
                                                .text_color(t.accent)
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if let Some(c) = this
                                                        .data
                                                        .import_state
                                                        .inferred_columns
                                                        .get_mut(ci)
                                                    {
                                                        let pos = tc
                                                            .iter()
                                                            .position(|x| {
                                                                x.eq_ignore_ascii_case(&c.data_type)
                                                            })
                                                            .unwrap_or(0);
                                                        c.data_type =
                                                            tc[(pos + 1) % tc.len()].clone();
                                                    }
                                                    cx.notify();
                                                }))
                                                .child(col.data_type),
                                        )
                                        .child(
                                            div()
                                                .id(("imp-inf-pk", ci))
                                                .px(px(4.0))
                                                .py(px(1.0))
                                                .rounded(px(4.0))
                                                .bg(if col.is_pk {
                                                    t.amber_soft
                                                } else {
                                                    t.surface_2
                                                })
                                                .text_color(if col.is_pk {
                                                    t.amber
                                                } else {
                                                    t.text_3
                                                })
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if let Some(c) = this
                                                        .data
                                                        .import_state
                                                        .inferred_columns
                                                        .get_mut(ci)
                                                    {
                                                        c.is_pk = !c.is_pk;
                                                        if c.is_pk {
                                                            c.nullable = false;
                                                        }
                                                    }
                                                    cx.notify();
                                                }))
                                                .child("PK"),
                                        )
                                })),
                        ),
                )
            })
            .when(!create_new && !st.mappings.is_empty(), |d| {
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
                                        .child(tr(
                                            "字段映射（点击切换目标列或跳过）",
                                            "Column Mapping (click to cycle target or skip)",
                                        )),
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
                                                    tr("空串转 NULL", "Empty as NULL"),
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
                                                    tr("冲突跳过", "Skip Conflicts"),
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
                                            mapped.unwrap_or_else(|| tr("跳过", "Skip"))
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
                                .child({
                                    let shown = preview_rows.len();
                                    let total = st.rows.len();
                                    tf!(
                                        "数据预览（前 {shown} 行，共 {total} 行）",
                                        "Data Preview (first {shown} of {total} rows)"
                                    )
                                }),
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

        let mapped_count = if create_new {
            st.inferred_columns.len()
        } else {
            st.mappings.iter().filter(|m| m.target_col.is_some()).count()
        };
        let can_import = !st.busy
            && !st.rows.is_empty()
            && mapped_count > 0
            && (!create_new || !st.new_table_name.trim().is_empty());
        let footer = div()
            .flex()
            .items_center()
            .justify_between()
            .w_full()
            .child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(if create_new {
                        let tbl_n = st.new_table_name.trim();
                        if tbl_n.is_empty() {
                            tr("目标：新建数据表", "Target: New Table").to_string()
                        } else {
                            tf!(
                                "目标新表：{tbl_n} · {mapped_count} 列",
                                "New Table: {tbl_n} · {mapped_count} cols"
                            )
                        }
                    } else if st.rows.is_empty() {
                        tf!("目标表：{table_label}", "Target: {table_label}")
                    } else {
                        tf!(
                            "目标表：{table_label} · 已映射 {mapped_count} 列",
                            "Target: {table_label} · {mapped_count} cols mapped"
                        )
                    }),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.0))
                    .child(
                        dialog_button("import-cancel-btn", tr("取消", "Cancel"), false, t)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.data.active_modal = ActiveModal::None;
                                cx.notify();
                            })),
                    )
                    .when(can_import, |d| {
                        let row_cnt = st.rows.len();
                        d.child(
                            dialog_button(
                                "import-run-btn",
                                if st.busy {
                                    tr("正在导入…", "Importing…").to_string()
                                } else if create_new {
                                    tf!(
                                        "建表并导入 {row_cnt} 行",
                                        "Create & Import {row_cnt} Rows"
                                    )
                                } else {
                                    tf!("导入 {row_cnt} 行", "Import {row_cnt} Rows")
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
            tf!(
                "导入 CSV / JSON 到 {table_label}",
                "Import CSV / JSON to {table_label}"
            )
            .into(),
            body,
            Some(footer),
            t,
            cx,
        )
    }

    fn render_export_modal(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let es = &self.data.export_state;
        let is_table = es.target == ExportTarget::Table;
        let preview_data = self.export_preview_data(20);
        let loaded_count = preview_data.as_ref().map(|(_, _, n, _, _)| *n).unwrap_or(0);
        let preview = if let Some((cols, sample_rows, _, schema, table)) = preview_data {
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
                            .child(fmt_btn("exp-xlsx", "Excel (.xlsx)", ExportFormat::Xlsx))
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
                                    tf!(
                                        "当前页 ({loaded_count} 行)",
                                        "Current Page ({loaded_count} rows)"
                                    ),
                                    ExportScope::CurrentRows,
                                ))
                                .child(scope_btn(
                                    "exp-scope-all",
                                    tr("全量表数据", "Full Table").into(),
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
                        tf!(
                            "仅导出当前显示的列（已隐藏 {hidden_cnt} 列）",
                            "Export visible columns only ({hidden_cnt} hidden)"
                        ),
                        only_vis,
                        t,
                        cx.listener(|this, checked: &bool, _, cx| {
                            this.data.export_state.only_visible_cols = *checked;
                            cx.notify();
                        }),
                    ))
                },
            )
            .when(self.data.export_fmt == ExportFormat::Csv, |d| {
                let bom = self.data.export_state.csv_utf8_bom;
                d.child(checkbox_control(
                    "exp-csv-utf8-bom",
                    tr(
                        "附带 UTF-8 BOM（兼容 Excel 直接打开中文不乱码）",
                        "Include UTF-8 BOM (prevents encoding issues in Excel)",
                    ),
                    bom,
                    t,
                    cx.listener(|this, checked: &bool, _, cx| {
                        this.data.export_state.csv_utf8_bom = *checked;
                        cx.notify();
                    }),
                ))
            })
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
                        tr(
                            "上方仅预览前 20 行；导出时将按当前筛选与排序自动分页拉取全部行",
                            "Showing first 20 rows above; export will stream all rows with current filter & sort",
                        )
                    } else {
                        tr(
                            "上方预览最多显示前 20 行；保存或复制将包含当前全部已加载行",
                            "Showing up to 20 rows above; save or copy includes all currently loaded rows",
                        )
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
                    dialog_button("cancel-export-btn", tr("取消导出", "Cancel Export"), false, t)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.cancel_active_export(cx);
                        })),
                )
            })
            .when(self.data.export_fmt != ExportFormat::Xlsx, |d| {
                d.child(
                    dialog_button(
                        "copy-export-btn",
                        tr("复制到剪贴板", "Copy to Clipboard"),
                        false,
                        t,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !busy {
                            this.copy_export_content(cx);
                        }
                    })),
                )
            })
            .child(
                dialog_button(
                    "save-export-btn",
                    if busy {
                        tr("正在导出…", "Exporting…")
                    } else {
                        tr("保存为文件…", "Save to File…")
                    },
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
            tr("导出表数据", "Export Table Data")
        } else {
            tr("导出查询结果", "Export Query Results")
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
            ..Default::default()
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
            ..Default::default()
        };
        let batches =
            build_import_insert_batches(DbDriver::Mysql, "shop", "users", &state, 1).unwrap();
        assert_eq!(batches.len(), 2);
        assert!(batches[0].contains("INSERT IGNORE INTO `shop`.`users`"));
    }

    #[test]
    fn xlsx_roundtrip_and_auto_type_inference_for_new_table() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sales_2026.xlsx");
        let cols = vec![
            "id".to_string(),
            "amount".to_string(),
            "active".to_string(),
            "created_at".to_string(),
            "phone".to_string(),
            "zip_code".to_string(),
            "meta".to_string(),
        ];
        let rows = vec![
            vec![
                Some("1".into()),
                Some("99.5".into()),
                Some("true".into()),
                Some("2026-12-04T10:00:00Z".into()),
                Some("13812345678".into()),
                Some("01001".into()),
                Some(r#"{"vip":true}"#.into()),
            ],
            vec![
                Some("2".into()),
                Some("120.0".into()),
                Some("false".into()),
                Some("2026-12-04T11:30:00Z".into()),
                None,
                Some("00700".into()),
                Some(r#"{"vip":false}"#.into()),
            ],
        ];
        let written = write_xlsx_file(&path, "Sales", &cols, &rows).unwrap();
        assert_eq!(written, 2);

        let (parsed, sheets) = parse_xlsx_file(&path, 0).unwrap();
        assert_eq!(sheets, vec!["Sales"]);
        assert_eq!(parsed.format, ImportDataFormat::Xlsx);
        assert_eq!(parsed.headers, cols);
        assert_eq!(parsed.rows.len(), 2);
        // 11-digit mobile and leading-zero zip must roundtrip verbatim as text
        assert_eq!(parsed.rows[0][4].as_deref(), Some("13812345678"));
        assert_eq!(parsed.rows[0][5].as_deref(), Some("01001"));

        let inferred = infer_columns_from_rows(DbDriver::Postgres, &parsed.headers, &parsed.rows);
        assert_eq!(inferred[0].data_type, "BIGINT");
        assert!(inferred[0].is_pk);
        assert_eq!(inferred[1].data_type, "DOUBLE PRECISION");
        assert_eq!(inferred[2].data_type, "BOOLEAN");
        assert_eq!(inferred[3].data_type, "TIMESTAMPTZ");
        assert!(inferred[4].nullable);
        assert_eq!(inferred[5].data_type, "TEXT");
        assert_eq!(inferred[6].data_type, "JSONB");

        let tbl_name = derive_table_name_from_source("Sales 2026.xlsx");
        assert_eq!(tbl_name, "sales_2026");
        let ddl =
            build_create_table_sql_for_import(DbDriver::Postgres, "public", &tbl_name, &inferred)
                .unwrap();
        assert!(ddl.contains("CREATE TABLE \"public\".\"sales_2026\""));
        assert!(ddl.contains("PRIMARY KEY (\"id\")"));
    }
}
