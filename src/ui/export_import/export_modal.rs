use super::*;

impl VeloDbApp {
    pub(super) fn render_export_modal(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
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

        let default_stem = if is_table {
            self.active_tab()
                .and_then(|tab| tab.table_state.as_ref())
                .map(|ts| ts.table.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("table")
                .to_owned()
        } else {
            "query_result".to_owned()
        };
        let export_ext = export_extension(self.data.export_fmt);
        let mut remote_targets: Vec<(FileProtocol, String, String, String)> = Vec::new();
        for store in &self.data.object_storage_resources {
            if store.read_only {
                continue;
            }
            let prefix = store.prefix.trim().trim_matches('/');
            let def_path = if prefix.is_empty() {
                format!("/{default_stem}.{export_ext}")
            } else {
                format!("/{prefix}/{default_stem}.{export_ext}")
            };
            remote_targets.push((
                FileProtocol::S3,
                store.id.clone(),
                format!("S3 · {}", store.display_title()),
                def_path,
            ));
        }
        for host in &self.data.ssh_resources {
            if host.read_only {
                continue;
            }
            let dir = host
                .default_dir
                .as_deref()
                .unwrap_or("")
                .trim()
                .trim_end_matches('/');
            let def_path = if dir.is_empty() {
                format!("/{default_stem}.{export_ext}")
            } else if dir.starts_with('/') {
                format!("{dir}/{default_stem}.{export_ext}")
            } else {
                format!("/{dir}/{default_stem}.{export_ext}")
            };
            remote_targets.push((
                FileProtocol::Sftp,
                host.id.clone(),
                format!("SFTP · {}", host.display_title()),
                def_path,
            ));
        }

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
            .when(!remote_targets.is_empty(), |d| {
                let selected_key = es.remote_target_key.clone();
                let show_path_input = selected_key.is_some();
                d.child(
                    div()
                        .p(px(10.0))
                        .rounded(px(8.0))
                        .bg(t.surface_1)
                        .border_1()
                        .border_color(t.border)
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(t.fs_xs())
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(t.text_2)
                                .child(tr(
                                    "直接上传至远端存储（可选：S3 / SFTP）",
                                    "Upload Directly to Remote Storage (Optional: S3 / SFTP)",
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(6.0))
                                .children(remote_targets.into_iter().enumerate().map(
                                    |(idx, (proto, id, label, def_path))| {
                                        let active = selected_key
                                            .as_ref()
                                            .is_some_and(|(p, k)| *p == proto && k == &id);
                                        div()
                                            .id(("exp-remote-tgt", idx))
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(6.0))
                                            .border_1()
                                            .border_color(if active { t.accent } else { t.border })
                                            .bg(if active { t.accent_soft } else { t.surface_2 })
                                            .text_size(t.fs_xs())
                                            .font_weight(if active {
                                                gpui::FontWeight::SEMIBOLD
                                            } else {
                                                gpui::FontWeight::MEDIUM
                                            })
                                            .text_color(if active { t.accent } else { t.text_2 })
                                            .cursor_pointer()
                                            .on_click(cx.listener(move |this, _, window, cx| {
                                                let next = if this
                                                    .data
                                                    .export_state
                                                    .remote_target_key
                                                    .as_ref()
                                                    .is_some_and(|(p, k)| *p == proto && k == &id)
                                                {
                                                    None
                                                } else {
                                                    Some((proto, id.clone()))
                                                };
                                                if next.is_some() {
                                                    let def = def_path.clone();
                                                    this.export_remote_path_input.update(
                                                        cx,
                                                        |s, cx| s.set_value(def, window, cx),
                                                    );
                                                }
                                                this.data.export_state.remote_target_key = next;
                                                cx.notify();
                                            }))
                                            .child(label)
                                    },
                                )),
                        )
                        .when(show_path_input, |box_d| {
                            box_d.child(
                                div()
                                    .px(px(8.0))
                                    .py(px(2.0))
                                    .rounded(px(6.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .child(
                                        Input::new(&self.export_remote_path_input)
                                            .appearance(false)
                                            .px_0()
                                            .py_0()
                                            .h(t.control_h())
                                            .text_size(t.fs_sm()),
                                    ),
                            )
                        }),
                )
            })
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
        let has_remote_target = es.remote_target_key.is_some();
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
                    if busy && !has_remote_target {
                        tr("正在导出…", "Exporting…")
                    } else {
                        tr("保存为文件…", "Save to File…")
                    },
                    !has_remote_target,
                    t,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    if !busy {
                        this.save_export_to_file(cx);
                    }
                })),
            )
            .when(has_remote_target, |d| {
                d.child(
                    dialog_button(
                        "upload-export-btn",
                        if busy {
                            tr("正在上传…", "Uploading…")
                        } else {
                            tr("导出并上传", "Export & Upload")
                        },
                        true,
                        t,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !busy {
                            this.export_and_upload_to_remote(cx);
                        }
                    })),
                )
            })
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

