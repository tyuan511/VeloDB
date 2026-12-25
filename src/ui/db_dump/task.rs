use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_dump_export_task(
    adapter: Arc<dyn DatabaseAdapter>,
    driver: DbDriver,
    db_name: &str,
    targets: Vec<(String, String)>,
    include_schema: bool,
    include_data: bool,
    include_drop: bool,
    export_vbak: bool,
    dest: PathBuf,
    cancel: Arc<AtomicBool>,
    tx: tokio::sync::mpsc::UnboundedSender<DumpProgressEvent>,
) -> Result<(), String> {
    let as_vbak = export_vbak
        || dest
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("vbak"));

    let mut writer = if !as_vbak {
        let file = tokio::fs::File::create(&dest)
            .await
            .map_err(|e| tf!("无法创建导出文件：{e}", "Failed to create export file: {e}"))?;
        let mut w = tokio::io::BufWriter::with_capacity(128 * 1024, file);
        let header = format!(
            "-- VeloDB SQL Dump\n-- Driver: {}\n-- Database: {db_name}\n-- Generated: {}\n\n",
            driver.display_name(),
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        );
        w.write_all(header.as_bytes())
            .await
            .map_err(|e| tf!("写入失败：{e}", "Write failed: {e}"))?;
        Some(w)
    } else {
        None
    };

    let mut vbak_payloads: Vec<velodb_sql::vbak::VbakTablePayload> = Vec::new();
    let mut total_rows = 0usize;
    for (idx, (sch, tbl)) in targets.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            drop(writer);
            if !as_vbak {
                let _ = tokio::fs::remove_file(&dest).await;
            }
            return Ok(());
        }
        let _ = tx.send(DumpProgressEvent::ExportStep {
            done_tables: idx,
            total_rows,
            label: tbl.clone(),
        });

        let structure = if include_data {
            Some(
                adapter
                    .get_table_structure(sch, tbl)
                    .await
                    .map_err(|e| {
                        tf!(
                            "读取表 {tbl} 结构失败：{e}",
                            "Failed to read structure of table {tbl}: {e}"
                        )
                    })?,
            )
        } else if include_schema {
            adapter.get_table_structure(sch, tbl).await.ok()
        } else {
            None
        };

        let mut table_sql_buf = String::new();
        let mut table_rows = 0usize;

        if include_schema || include_drop {
            let ddl = if include_schema {
                structure.as_ref().map(|s| s.ddl.clone()).unwrap_or_default()
            } else {
                String::new()
            };
            let block = format_dump_ddl(driver, sch, tbl, &ddl, include_drop);
            if let Some(w) = writer.as_mut() {
                w.write_all(block.as_bytes())
                    .await
                    .map_err(|e| tf!("写入 DDL 失败：{e}", "Failed to write DDL: {e}"))?;
            } else {
                table_sql_buf.push_str(&block);
            }
        }

        if include_data {
            let cols = structure
                .as_ref()
                .map(|s| s.columns.clone())
                .unwrap_or_default();
            let mut offset = 0usize;
            loop {
                if cancel.load(Ordering::Relaxed) {
                    drop(writer);
                    if !as_vbak {
                        let _ = tokio::fs::remove_file(&dest).await;
                    }
                    return Ok(());
                }
                let page = adapter
                    .query_table_page(
                        &TableDataQuery {
                            schema: sch.clone(),
                            table: tbl.clone(),
                            limit: DUMP_PAGE_SIZE,
                            offset,
                            where_clause: None,
                            sort_col: None,
                            sort_asc: true,
                        },
                        &cols,
                    )
                    .await
                    .map_err(|e| {
                        tf!(
                            "读取表 {tbl} 数据失败：{e}",
                            "Failed to read data of table {tbl}: {e}"
                        )
                    })?;

                if page.rows.is_empty() {
                    break;
                }
                let inserts = format_dump_inserts(driver, sch, tbl, &cols, &page.rows);
                if let Some(w) = writer.as_mut() {
                    w.write_all(inserts.as_bytes())
                        .await
                        .map_err(|e| tf!("写入数据失败：{e}", "Failed to write data: {e}"))?;
                } else {
                    table_sql_buf.push_str(&inserts);
                }
                table_rows += page.rows.len();
                total_rows += page.rows.len();
                offset += page.rows.len();
                if !page.has_more || page.rows.len() < DUMP_PAGE_SIZE {
                    break;
                }
            }
        }

        if let Some(w) = writer.as_mut() {
            w.write_all(b"\n")
                .await
                .map_err(|e| tf!("写入失败：{e}", "Write failed: {e}"))?;
        } else {
            vbak_payloads.push(velodb_sql::vbak::VbakTablePayload {
                schema: sch.clone(),
                table: tbl.clone(),
                row_count: table_rows,
                sql: table_sql_buf,
            });
        }
    }

    if let Some(mut w) = writer {
        w.flush()
            .await
            .map_err(|e| tf!("刷新导出文件失败：{e}", "Failed to flush export file: {e}"))?;
    } else {
        let dest_clone = dest.clone();
        let drv_name = driver.display_name().to_string();
        let db_owned = db_name.to_string();
        tokio::task::spawn_blocking(move || {
            velodb_sql::vbak::write_vbak_archive(&dest_clone, &drv_name, &db_owned, &vbak_payloads)
        })
        .await
        .map_err(|e| e.to_string())??;
    }

    let _ = tx.send(DumpProgressEvent::ExportDone {
        tables: targets.len(),
        rows: total_rows,
        dest,
    });
    Ok(())
}

