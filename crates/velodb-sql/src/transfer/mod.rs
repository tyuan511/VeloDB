use crate::types::{ImportColumnMapping, ImportDataFormat, InferredImportColumn, ParsedImportData};
use calamine::{Data, Reader};
use std::collections::HashSet;
use velodb_core::i18n::tr;
use velodb_core::{tf, ColumnDef, DbDriver};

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

fn parse_delimited_import_with_skip(
    text: &str,
    delimiter: u8,
    fmt: ImportDataFormat,
    skip_rows: usize,
) -> Result<ParsedImportData, String> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_reader(text.as_bytes());
    let mut records = reader.records();
    for _ in 0..skip_rows {
        if records.next().is_none() {
            return Err(tr(
                "跳过指定行数后没有剩余内容",
                "No remaining content after skipping header rows",
            )
            .into());
        }
    }
    let header_rec = records
        .next()
        .ok_or_else(|| tr("文件缺少表头行", "File is missing a header row").to_string())?
        .map_err(|e| tf!("读取表头失败：{e}", "Failed to read header row: {e}"))?;
    let headers: Vec<String> = header_rec
        .iter()
        .map(|h| h.trim().to_string())
        .collect();
    if headers.is_empty() || headers.iter().all(|h| h.is_empty()) {
        return Err(tr("文件缺少表头行", "File is missing a header row").into());
    }
    let mut rows = Vec::new();
    for record in records {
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

/// Decodes raw file bytes into UTF-8 text, supporting UTF-8 (with or without BOM),
/// UTF-16LE/BE (BOM), and automatic GB18030 fallback for Chinese Excel CSV exports.
pub fn decode_import_text_bytes(bytes: &[u8]) -> (String, &'static str) {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        if let Ok(s) = std::str::from_utf8(rest) {
            return (s.to_string(), "UTF-8 BOM");
        }
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        let (cow, _) = encoding_rs::UTF_16LE.decode_without_bom_handling(&bytes[2..]);
        return (cow.into_owned(), "UTF-16LE");
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        let (cow, _) = encoding_rs::UTF_16BE.decode_without_bom_handling(&bytes[2..]);
        return (cow.into_owned(), "UTF-16BE");
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_string(), "UTF-8");
    }
    let (cow, _, _) = encoding_rs::GB18030.decode(bytes);
    (cow.into_owned(), "GB18030")
}

pub fn parse_xlsx_file(
    path: &std::path::Path,
    sheet_idx: usize,
) -> Result<(ParsedImportData, Vec<String>), String> {
    parse_xlsx_file_with_skip(path, sheet_idx, 0)
}

pub fn parse_xlsx_file_with_skip(
    path: &std::path::Path,
    sheet_idx: usize,
    skip_rows: usize,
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
    let mut iter = range.rows().skip(skip_rows);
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

pub fn write_xlsx_file(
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

pub fn derive_table_name_from_source(source_name: &str) -> String {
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

pub fn inferred_type_for_driver(driver: DbDriver, kind: &str) -> String {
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

pub fn infer_columns_from_rows(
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

pub fn build_create_table_sql_for_import(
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

pub fn parse_import_text(source_name: &str, raw: &str) -> Result<ParsedImportData, String> {
    parse_import_text_with_skip(source_name, raw, 0)
}

pub fn parse_import_text_with_skip(
    source_name: &str,
    raw: &str,
    skip_rows: usize,
) -> Result<ParsedImportData, String> {
    let no_bom = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    let trimmed = no_bom.trim();
    if trimmed.is_empty() {
        return Err(tr("导入内容为空", "Import content is empty").into());
    }
    let lower_name = source_name.to_ascii_lowercase();
    let looks_json = lower_name.ends_with(".json")
        || lower_name.ends_with(".jsonl")
        || lower_name.ends_with(".ndjson")
        || trimmed.starts_with('[')
        || trimmed.starts_with('{');
    if looks_json {
        return parse_json_import(trimmed);
    }
    // Preserve leading newlines when `skip_rows > 0` so leading blank lines are counted accurately.
    let delimited_input = if skip_rows > 0 { no_bom } else { trimmed };
    let sample_header_line = delimited_input
        .lines()
        .nth(skip_rows)
        .unwrap_or(trimmed.lines().next().unwrap_or(""));
    if lower_name.ends_with(".tsv")
        || (sample_header_line.contains('\t') && !sample_header_line.contains(','))
    {
        parse_delimited_import_with_skip(delimited_input, b'\t', ImportDataFormat::Tsv, skip_rows)
    } else {
        parse_delimited_import_with_skip(delimited_input, b',', ImportDataFormat::Csv, skip_rows)
    }
}

pub fn auto_map_columns(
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

// Batch builder takes the table, column plan and dialect knobs positionally; a struct would
// only move the same nine values one hop further away from its two callers.
#[allow(clippy::too_many_arguments)]
pub fn build_import_insert_batches(
    driver: DbDriver,
    schema: &str,
    table: &str,
    format: ImportDataFormat,
    rows: &[Vec<Option<String>>],
    mappings: &[ImportColumnMapping],
    empty_as_null: bool,
    on_conflict_ignore: bool,
    chunk_size: usize,
) -> Result<Vec<String>, String> {
    if !driver.supports_ddl() {
        let driver_name = driver.display_name();
        return Err(tf!(
            "{driver_name} 暂不支持批量 SQL 导入",
            "{driver_name} does not support batch SQL import"
        ));
    }
    let active_cols: Vec<(usize, &str)> = mappings
        .iter()
        .enumerate()
        .filter_map(|(idx, m)| m.target_col.as_deref().map(|t| (idx, t)))
        .collect();
    if active_cols.is_empty() {
        return Err(tr("请至少映射一列到目标表字段", "Map at least one source column").into());
    }
    if rows.is_empty() {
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

    let (insert_kw, suffix) = if on_conflict_ignore {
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
    for chunk in rows.chunks(chunk_size) {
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
                                if empty_as_null
                                    && matches!(
                                        format,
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

pub use velodb_core::csv_escape_cell;

pub fn push_csv_escaped(buf: &mut String, cell: &str) {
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

pub fn push_json_escaped(buf: &mut String, s: &str) {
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



#[cfg(test)]
mod tests;
