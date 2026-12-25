use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn modal_export_import(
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
                        let enc = if st.detected_encoding.is_empty() {
                            String::new()
                        } else {
                            format!(" · {}", st.detected_encoding)
                        };
                        tf!(
                            "已载入：{src}（{r_cnt} 行 · {c_cnt} 列{enc}）",
                            "Loaded: {src} ({r_cnt} rows · {c_cnt} cols{enc})"
                        )
                    }),
            )
            .child(
                div()
                    .text_size(t.fs_sm())
                    .text_color(t.text_3)
                    .child(tr(
                        "支持 CSV (UTF-8 / GB18030)、TSV、JSON/NDJSON 及 Excel (.xlsx/.xls)；支持双行表头跳过与自动建表",
                        "Supports CSV (UTF-8 / GB18030), TSV, JSON/NDJSON & Excel (.xlsx/.xls) with header skip & auto table creation",
                    )),
            )
            .when(st.source_path.is_some(), |d| {
                let skip = st.header_skip_rows;
                let reload_path = st.source_path.clone();
                let sheet_idx = st.selected_sheet;
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(t.fs_xs())
                        .text_color(t.text_2)
                        .child(tr("跳过前置标题行：", "Skip leading rows:"))
                        .children([0usize, 1, 2].into_iter().map(|n| {
                            let p = reload_path.clone();
                            let active = skip == n;
                            div()
                                .id(("import-skip-rows", n))
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(if active { t.accent_soft } else { t.surface_2 })
                                .border_1()
                                .border_color(if active { t.accent } else { t.border })
                                .text_color(if active { t.accent } else { t.text_2 })
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.data.import_state.header_skip_rows = n;
                                    if let Some(path) = p.clone() {
                                        this.load_import_from_path(path, sheet_idx, cx);
                                    } else {
                                        cx.notify();
                                    }
                                }))
                                .child(format!("{n}"))
                        })),
                )
            })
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
                d.child(alert_banner(true, err.clone(), t))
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
            ),
            body,
            Some(footer),
            t,
            cx,
        )
    }

}
