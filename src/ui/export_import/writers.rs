use super::*;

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

pub(super) async fn stream_export_to_file(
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

pub(super) async fn fetch_all_table_rows(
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

