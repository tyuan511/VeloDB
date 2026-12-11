use super::*;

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
            remote_target_key: None,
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

    pub(super) fn export_visible_col_indices(&self) -> Option<Vec<usize>> {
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
    pub(super) fn export_preview_data(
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
                let order = crate::ui::sql_workbench::compute_sql_result_row_order(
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

    pub(super) fn export_snapshot_data(&self) -> Option<(Vec<String>, Vec<Vec<Option<String>>>, String, String)> {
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
                let order = crate::ui::sql_workbench::compute_sql_result_row_order(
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

    pub(super) fn copy_export_content(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn prepare_export_payload(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(
        Vec<String>,
        Vec<Vec<Option<String>>>,
        String,
        String,
        ExportFormat,
        bool,
        DbDriver,
        Option<(Arc<dyn DatabaseAdapter>, TableDataQuery, Vec<ColumnDef>)>,
        Option<Vec<usize>>,
    )> {
        let Some((cols, rows, schema, table)) = self.export_snapshot_data() else {
            self.show_toast(tr("当前没有可导出的数据", "No data available to export"), cx);
            return None;
        };
        let fmt = self.data.export_fmt;
        let csv_utf8_bom = self.data.export_state.csv_utf8_bom;
        let driver = self.active_driver();
        let scope = self.data.export_state.scope;
        let target = self.data.export_state.target;

        let full_query = if target == ExportTarget::Table && scope == ExportScope::FullTable {
            let Some(adapter) = self.data.adapter.clone() else {
                self.show_toast(tr("请先连接数据库", "Connect to a database first"), cx);
                return None;
            };
            let Some(ts) = self.active_tab().and_then(|t| t.table_state.as_ref()) else {
                return None;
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
        Some((
            cols,
            rows,
            schema,
            table,
            fmt,
            csv_utf8_bom,
            driver,
            full_query,
            col_projection,
        ))
    }

    pub(super) fn save_export_to_file(&mut self, cx: &mut Context<Self>) {
        let Some((cols, rows, schema, table, fmt, csv_utf8_bom, driver, full_query, col_projection)) =
            self.prepare_export_payload(cx)
        else {
            return;
        };
        let ext = export_extension(fmt);
        let suggested = format!("{table}.{ext}");
        let start_dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_else(|| PathBuf::from("."));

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

    pub(super) fn export_and_upload_to_remote(&mut self, cx: &mut Context<Self>) {
        let Some((proto, target_id)) = self.data.export_state.remote_target_key.clone() else {
            return;
        };
        let remote_path = self
            .export_remote_path_input
            .read(cx)
            .value()
            .trim()
            .to_string();
        if remote_path.is_empty() {
            self.data.export_state.status =
                Some(tr("请输入远端目标路径", "Enter a remote destination path").into());
            cx.notify();
            return;
        }
        let (dst_target, dst_ssh) = match proto {
            FileProtocol::S3 => {
                let Some(store) = self
                    .data
                    .object_storage_resources
                    .iter()
                    .find(|s| s.id == target_id)
                    .cloned()
                else {
                    self.data.export_state.status =
                        Some(tr("找不到目标 S3 存储配置", "Target S3 resource not found").into());
                    cx.notify();
                    return;
                };
                (
                    velodeck_files::FileSessionTarget::S3 {
                        store: Box::new(store),
                    },
                    None,
                )
            }
            FileProtocol::Sftp => {
                let Some(host) = self
                    .data
                    .ssh_resources
                    .iter()
                    .find(|h| h.id == target_id)
                    .cloned()
                else {
                    self.data.export_state.status =
                        Some(tr("找不到目标 SSH 主机配置", "Target SSH host not found").into());
                    cx.notify();
                    return;
                };
                let reusable = self.find_reusable_ssh_control(&host.id, cx);
                (
                    velodeck_files::FileSessionTarget::Sftp {
                        host: Box::new(host),
                        all_hosts: self.data.ssh_resources.clone(),
                    },
                    reusable,
                )
            }
            FileProtocol::Local => return,
        };
        if dst_target.read_only() {
            self.data.export_state.status = Some(
                tr(
                    "目标存储处于只读模式，无法上传",
                    "Target storage is read-only",
                )
                .into(),
            );
            cx.notify();
            return;
        }

        let Some((cols, rows, schema, table, fmt, csv_utf8_bom, driver, full_query, col_projection)) =
            self.prepare_export_payload(cx)
        else {
            return;
        };
        let ext = export_extension(fmt);
        let tmp_path = std::env::temp_dir().join(format!(
            "velodeck-export-{}.{ext}",
            uuid::Uuid::new_v4().simple()
        ));

        self.data.export_state.busy = true;
        self.data.export_state.status = Some(
            tr(
                "正在导出并上传到远端存储…",
                "Exporting and uploading to remote storage…",
            )
            .into(),
        );
        cx.notify();

        let rt = self.rt.clone();
        let session = self.session_generation;
        let remote_for_task = remote_path.clone();
        let task = rt.spawn(async move {
            let exported = stream_export_to_file(
                &tmp_path,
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
            .await;
            let result = match exported {
                Ok(count) => velodeck_files::upload_local_file_to_target(
                    &tmp_path,
                    dst_target,
                    dst_ssh,
                    &remote_for_task,
                )
                .await
                .map(|_| count)
                .map_err(|e| e.to_string()),
                Err(err) => Err(err),
            };
            let _ = tokio::fs::remove_file(&tmp_path).await;
            result
        });
        let abort_handle = task.abort_handle();
        if let Some(prev) = self.export_task.replace(abort_handle) {
            prev.abort();
        }
        cx.spawn(async move |this, cx| {
            let res = task.await;
            let _ = this.update(cx, |app, cx| {
                if app.session_generation != session {
                    return;
                }
                app.export_task = None;
                app.data.export_state.busy = false;
                match res {
                    Ok(Ok(count)) => {
                        app.data.export_state.status = None;
                        app.data.active_modal = ActiveModal::None;
                        for fm in app.file_manager_tabs.values() {
                            if fm.read(cx).target_matches_id(proto, &target_id) {
                                fm.update(cx, |view, cx| view.refresh(cx));
                            }
                        }
                        app.show_toast(
                            tf!(
                                "已导出 {count} 行并上传至 {remote_path}",
                                "Exported {count} rows and uploaded to {remote_path}"
                            ),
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

    pub(super) fn apply_parsed_import_data(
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

    pub(super) fn apply_parsed_import(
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

    pub(in crate::ui) fn load_import_from_path(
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

    pub(super) fn load_import_from_clipboard(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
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

    pub(super) fn execute_import_into_table(&mut self, cx: &mut Context<Self>) {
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

}
