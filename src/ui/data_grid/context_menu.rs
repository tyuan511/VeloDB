use super::*;

impl VeloDbApp {
    pub fn render_context_menu(
        &self,
        t: &VeloTheme,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cm = &self.data.ctx_menu;
        let row_idx = cm.row_idx;
        let col_idx = cm.col_idx;
        let is_sql = cm.is_sql;
        let driver = self.active_driver();
        let grid_writable = !is_sql && self.is_grid_writable();
        let sql_cell_writable = is_sql
            && self.is_grid_writable()
            && self
                .active_tab()
                .and_then(|t| t.sql_state.as_ref())
                .is_some_and(|ss| ss.is_active_col_writable(col_idx));
        let cell_writable = grid_writable || sql_cell_writable;
        let sql_has_update_meta = is_sql
            && self
                .active_tab()
                .and_then(|t| t.sql_state.as_ref())
                .and_then(|ss| ss.active_result_meta())
                .is_some_and(|m| m.is_editable() && m.result_columns.iter().all(Option::is_some));
        let is_sql_driver = !driver.uses_json();
        let checked_count = if !is_sql {
            self.active_tab()
                .and_then(|t| t.table_state.as_ref())
                .map(|ts| ts.checked_rows.len())
                .unwrap_or(0)
        } else {
            0
        };
        let active_col_meta: Option<(String, String, Vec<String>, bool)> = if !is_sql {
            self.active_tab()
                .and_then(|t| t.table_state.as_ref())
                .and_then(|ts| ts.columns.get(col_idx))
                .map(|c| {
                    (
                        c.name.clone(),
                        c.data_type.clone(),
                        c.enum_values.clone(),
                        c.nullable,
                    )
                })
        } else {
            self.active_tab()
                .and_then(|t| t.sql_state.as_ref())
                .and_then(|ss| ss.active_result_col_def(col_idx))
                .map(|c| {
                    (
                        c.name.clone(),
                        c.data_type.clone(),
                        c.enum_values.clone(),
                        c.nullable,
                    )
                })
        };
        let active_fk_peek: Option<(String, String, String)> = if !is_sql {
            self.active_tab()
                .and_then(|t| t.table_state.as_ref())
                .and_then(|ts| {
                    let col = ts.columns.get(col_idx)?;
                    let target = col.fk_table.clone()?;
                    let fk_col = col.fk_column.clone().unwrap_or_else(|| "id".to_string());
                    let val = ts.rows.cell(row_idx, col_idx)?.to_string();
                    Some((target, fk_col, val))
                })
        } else {
            self.active_tab()
                .and_then(|t| t.sql_state.as_ref())
                .and_then(|ss| {
                    let col = ss.active_result_col_def(col_idx)?;
                    let target = col.fk_table.clone()?;
                    let fk_col = col.fk_column.clone().unwrap_or_else(|| "id".to_string());
                    let val = ss.active_result()?.rows.cell(row_idx, col_idx)?.to_string();
                    Some((target, fk_col, val))
                })
        };
        let cm_x = cm.x;
        let cm_y = cm.y;
        let incoming_fks: Vec<crate::ui::app::IncomingForeignKey> = if is_sql_driver {
            if !is_sql {
                self.active_tab()
                    .and_then(|t| t.table_state.as_ref())
                    .map(|ts| self.find_incoming_references(&ts.table))
                    .unwrap_or_default()
            } else {
                self.active_tab()
                    .and_then(|t| t.sql_state.as_ref())
                    .and_then(|ss| ss.active_result_meta())
                    .map(|m| self.find_incoming_references(&m.table))
                    .unwrap_or_default()
            }
        } else {
            Vec::new()
        };
        let row_scope_suffix = if checked_count > 1 {
            tf!("（{checked_count} 行）", " ({checked_count} rows)")
        } else {
            String::new()
        };
        let approx_h = if cell_writable {
            620.0
        } else if is_sql_driver {
            360.0
        } else {
            300.0
        };
        let vp = window.viewport_size();
        let max_x = (f32::from(vp.width) - 226.0).max(8.0);
        let max_y = (f32::from(vp.height) - approx_h - 12.0).max(8.0);
        let menu_left = cm.x.clamp(8.0, max_x);
        let menu_top = cm.y.clamp(8.0, max_y);
        let menu_max_h = (f32::from(vp.height) - menu_top - 12.0).max(160.0);

        let item = |id: &'static str,
                    label: String,
                    danger: bool,
                    on_click: Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)>| {
            div()
                .id(id)
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(5.0))
                .text_size(t.fs_md())
                .text_color(if danger { t.red } else { t.text_1 })
                .cursor_pointer()
                .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                .on_click(on_click)
                .child(label)
        };

        let menu_content = div()
            .id("cell-ctx-menu-scroll")
            .w_full()
            .h_auto()
            .min_w_0()
            .max_h(px(menu_max_h))
            .overflow_y_scrollbar()
            .p(px(5.0))
            .flex()
            .flex_col()
            .when(cell_writable, |d| {
                d.child(item(
                    "ctx-inline-edit",
                    tr("编辑单元格 (Enter)", "Edit Cell (Enter)").to_string(),
                    false,
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.data.ctx_menu.open = false;
                        this.start_inline_cell_edit(row_idx, col_idx, window, cx);
                    })),
                ))
            })
            .child(item(
                "ctx-inspect",
                tr("在右侧检视器查看 (Space)", "Inspect in Sidebar (Space)").to_string(),
                false,
                Box::new(cx.listener(move |this, _, window, cx| {
                    this.data.ctx_menu.open = false;
                    this.data.drawer_open = true;
                    this.data.drawer_tab = DrawerTab::Cell;
                    this.sync_inspector_for_active_cell(window, cx);
                    cx.notify();
                })),
            ))
            .when_some(active_fk_peek, |d, (fk_target, fk_col, fk_val)| {
                let label = tf!(
                    "快速预览外键行 ({fk_target}) [⌥点击]",
                    "Peek FK Row ({fk_target}) [⌥Click]"
                );
                d.child(item(
                    "ctx-fk-peek",
                    label,
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.data.ctx_menu.open = false;
                        let sch = this
                            .active_tab()
                            .and_then(|tab| {
                                tab.table_state
                                    .as_ref()
                                    .map(|ts| ts.schema.clone())
                                    .or_else(|| {
                                        tab.sql_state
                                            .as_ref()
                                            .and_then(|ss| ss.active_result_meta())
                                            .map(|m| m.schema.clone())
                                    })
                            })
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| this.data.current_schema.clone());
                        this.trigger_fk_peek(
                            sch,
                            fk_target.clone(),
                            fk_col.clone(),
                            fk_val.clone(),
                            cm_x,
                            cm_y,
                            cx,
                        );
                    })),
                ))
            })
            .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
            .child(item(
                "ctx-copy",
                tr("复制单元格 (⌘C)", "Copy Cell (⌘C)").to_string(),
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.ctx_menu.open = false;
                    let val = if is_sql {
                        this.active_tab()
                            .and_then(|t| t.sql_state.as_ref())
                            .and_then(|ss| ss.active_result())
                            .and_then(|r| r.rows.cell(row_idx, col_idx))
                            .unwrap_or("NULL")
                            .to_string()
                    } else {
                        this.active_tab()
                            .and_then(|t| t.table_state.as_ref())
                            .and_then(|ts| ts.rows.cell(row_idx, col_idx))
                            .unwrap_or("NULL")
                            .to_string()
                    };
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(val));
                    this.show_toast(tr("已复制单元格值", "Cell value copied"), cx);
                })),
            ))
            .child(item(
                "ctx-copy-json",
                tf!("复制为 JSON{row_scope_suffix}", "Copy as JSON{row_scope_suffix}"),
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.copy_ctx_rows_formatted(row_idx, is_sql, "json", cx);
                })),
            ))
            .child(item(
                "ctx-copy-csv",
                tf!("复制为 CSV{row_scope_suffix}", "Copy as CSV{row_scope_suffix}"),
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.copy_ctx_rows_formatted(row_idx, is_sql, "csv", cx);
                })),
            ))
            .child(item(
                "ctx-copy-tsv",
                tf!(
                    "复制为 TSV（表格）{row_scope_suffix}",
                    "Copy as TSV{row_scope_suffix}"
                ),
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.copy_ctx_rows_formatted(row_idx, is_sql, "tsv", cx);
                })),
            ))
            .child(item(
                "ctx-copy-md",
                tf!(
                    "复制为 Markdown{row_scope_suffix}",
                    "Copy as Markdown{row_scope_suffix}"
                ),
                false,
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.copy_ctx_rows_formatted(row_idx, is_sql, "md", cx);
                })),
            ))
            .when(is_sql_driver, |d| {
                d.child(item(
                    "ctx-copy-insert-sql",
                    tf!(
                        "复制为 INSERT SQL{row_scope_suffix}",
                        "Copy as INSERT SQL{row_scope_suffix}"
                    ),
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.copy_ctx_rows_formatted(row_idx, is_sql, "insert", cx);
                    })),
                ))
                .when(!is_sql || sql_has_update_meta, |d2| {
                    d2.child(item(
                        "ctx-copy-update-sql",
                        tf!(
                            "复制为 UPDATE SQL{row_scope_suffix}",
                            "Copy as UPDATE SQL{row_scope_suffix}"
                        ),
                        false,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.copy_ctx_rows_formatted(row_idx, is_sql, "update", cx);
                        })),
                    ))
                })
                .child(item(
                    "ctx-copy-in-clause",
                    tr("复制该列为 IN (…)", "Copy Column as IN (…)").to_string(),
                    false,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.data.ctx_menu.open = false;
                        let driver = this.active_driver();
                        let mut seen = std::collections::HashSet::new();
                        let mut literals = Vec::new();
                        let col_name: String = if is_sql {
                            if let Some(res) = this
                                .active_tab()
                                .and_then(|t| t.sql_state.as_ref())
                                .and_then(|ss| ss.active_result())
                            {
                                let dt = res.column_types.get(col_idx).map(String::as_str);
                                for row in &res.rows {
                                    if let Some(v) = row.cell(col_idx) {
                                        let v_owned = v.to_string();
                                        if seen.insert(v_owned.clone()) {
                                            literals.push(sql_literal_for_col(
                                                driver,
                                                dt,
                                                &Some(v_owned),
                                            ));
                                        }
                                    }
                                }
                                res.columns.get(col_idx).cloned().unwrap_or_default()
                            } else {
                                String::new()
                            }
                        } else if let Some(ts) =
                            this.active_tab().and_then(|t| t.table_state.as_ref())
                        {
                            let dt = ts.columns.get(col_idx).map(|c| c.data_type.as_str());
                            let use_checked = ts.checked_rows.len() > 1
                                || ts.checked_rows.contains(&row_idx);
                            let indices: Vec<usize> = if use_checked {
                                let mut v: Vec<usize> = ts.checked_rows.iter().copied().collect();
                                v.sort_unstable();
                                v
                            } else {
                                compute_displayed_table_rows(ts)
                            };
                            for ri in indices {
                                if let Some(v) = ts.rows.cell(ri, col_idx) {
                                    let v_owned = v.to_string();
                                    if seen.insert(v_owned.clone()) {
                                        literals.push(sql_literal_for_col(
                                            driver,
                                            dt,
                                            &Some(v_owned),
                                        ));
                                    }
                                }
                            }
                            ts.columns
                                .get(col_idx)
                                .map(|c| c.name.clone())
                                .unwrap_or_default()
                        } else {
                            String::new()
                        };
                        if literals.is_empty() {
                            this.show_toast(
                                tr("该列没有非空值可复制", "No non-null values to copy in column"),
                                cx,
                            );
                            return;
                        }
                        let expr = if col_name.is_empty() {
                            format!("IN ({})", literals.join(", "))
                        } else {
                            format!(
                                "{} IN ({})",
                                driver.quote_ident(&col_name),
                                literals.join(", ")
                            )
                        };
                        let count = literals.len();
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(expr));
                        this.show_toast(
                            tf!(
                                "已复制 {count} 个值的 IN 条件",
                                "Copied IN clause ({count} values)"
                            ),
                            cx,
                        );
                    })),
                ))
            })
            .when(!is_sql && is_sql_driver, |d| {
                d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    .child(item(
                        "ctx-filter-eq",
                        tr("筛选：仅看此值", "Filter: Equals Value").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.ctx_menu.open = false;
                            this.apply_cell_quick_filter(row_idx, col_idx, false, window, cx);
                        })),
                    ))
                    .child(item(
                        "ctx-filter-neq",
                        tr("筛选：排除此值", "Filter: Exclude Value").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.ctx_menu.open = false;
                            this.apply_cell_quick_filter(row_idx, col_idx, true, window, cx);
                        })),
                    ))
            })
            .when(
                !is_sql
                    && driver == crate::adapter::DbDriver::Mongodb
                    && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only),
                |d| {
                    d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                        .child(item(
                            "ctx-mongo-edit",
                            tr("编辑 MongoDB 文档", "Edit MongoDB Doc").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.ctx_menu.open = false;
                                if let Some((coll, doc_id)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| {
                                        let id_idx = ts.columns.iter().position(|c| c.name == "_id")?;
                                        let id = ts.rows.cell(row_idx, id_idx)?.to_string();
                                        Some((ts.table.clone(), id))
                                    })
                                {
                                    this.open_mongo_edit_doc_modal(
                                        coll,
                                        doc_id,
                                        "{}".into(),
                                        window,
                                        cx,
                                    );
                                }
                            })),
                        ))
                        .child(item(
                            "ctx-mongo-clone",
                            tr("克隆 MongoDB 文档", "Duplicate MongoDB Doc").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.ctx_menu.open = false;
                                if let Some((coll, doc_id)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| {
                                        let id_idx = ts.columns.iter().position(|c| c.name == "_id")?;
                                        let id = ts.rows.cell(row_idx, id_idx)?.to_string();
                                        Some((ts.table.clone(), id))
                                    })
                                {
                                    this.duplicate_mongo_doc(coll, doc_id, window, cx);
                                }
                            })),
                        ))
                        .child(item(
                            "ctx-mongo-del",
                            tr("删除 MongoDB 文档", "Delete MongoDB Doc").to_string(),
                            true,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                if let Some((coll, doc_id)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| {
                                        let id_idx = ts.columns.iter().position(|c| c.name == "_id")?;
                                        let id = ts.rows.cell(row_idx, id_idx)?.to_string();
                                        Some((ts.table.clone(), id))
                                    })
                                {
                                    this.delete_mongo_doc(coll, doc_id, cx);
                                }
                            })),
                        ))
                },
            )
            .when(
                !is_sql
                    && matches!(
                        driver,
                        crate::adapter::DbDriver::Redis | crate::adapter::DbDriver::Valkey
                    )
                    && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only),
                |d| {
                    d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                        .child(item(
                            "ctx-redis-edit",
                            tr("编辑 Redis 键", "Edit Redis Key").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.ctx_menu.open = false;
                                if let Some((k, ty, ttl)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| extract_redis_row_info(ts, row_idx))
                                {
                                    this.open_redis_edit_key_modal(k, ty, ttl, window, cx);
                                }
                            })),
                        ))
                        .child(item(
                            "ctx-redis-del",
                            tr("删除 Redis 键", "Delete Redis Key").to_string(),
                            true,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                if let Some((k, _, _)) = this
                                    .active_tab()
                                    .and_then(|t| t.table_state.as_ref())
                                    .and_then(|ts| extract_redis_row_info(ts, row_idx))
                                {
                                    this.delete_redis_key(k, cx);
                                }
                            })),
                        ))
                },
            )
            .when(!incoming_fks.is_empty(), |d| {
                d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(3.0))
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(tr("查看关联子表记录 (Referenced By)", "Referenced By")),
                    )
                    .children(incoming_fks.into_iter().take(8).enumerate().map(
                        |(fi, fk)| {
                            let label = format!(
                                "↳ {}.{} = {}",
                                fk.child_table, fk.child_col, fk.parent_col
                            );
                            div()
                                .id(("ctx-rev-fk", fi))
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(5.0))
                                .text_size(t.fs_sm())
                                .text_color(t.cyan)
                                .cursor_pointer()
                                .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.data.ctx_menu.open = false;
                                    this.jump_to_incoming_fk(row_idx, &fk, window, cx);
                                }))
                                .child(label)
                        },
                    ))
            })
            .when(cell_writable, |d| {
                let enum_vals = active_col_meta
                    .as_ref()
                    .map(|m| m.2.clone())
                    .unwrap_or_default();
                let is_bool_col = active_col_meta
                    .as_ref()
                    .is_some_and(|m| is_boolean_col_type(&m.1));
                let col_name_for_batch = active_col_meta
                    .as_ref()
                    .map(|m| m.0.clone())
                    .unwrap_or_else(|| tr("当前列", "current column").into());
                d.child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    .when(!enum_vals.is_empty(), |d2| {
                        d2.child(
                            div()
                                .px(px(10.0))
                                .py(px(3.0))
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(tr("选择枚举值", "Choose Enum Value")),
                        )
                        .children(enum_vals.into_iter().take(12).enumerate().map(
                            |(ei, ev)| {
                                let ev_click = ev.clone();
                                div()
                                    .id(("ctx-enum-val", ei))
                                    .px(px(10.0))
                                    .py(px(4.0))
                                    .rounded(px(5.0))
                                    .text_size(t.fs_sm())
                                    .text_color(t.accent)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.data.ctx_menu.open = false;
                                        this.stage_cell_update(
                                            row_idx,
                                            col_idx,
                                            Some(ev_click.clone()),
                                            cx,
                                        );
                                        this.sync_inspector_for_active_cell(window, cx);
                                    }))
                                    .child(format!("• {ev}"))
                            },
                        ))
                        .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    })
                    .when(is_bool_col, |d2| {
                        d2.child(item(
                            "ctx-bool-true",
                            tr("设为 true", "Set to true").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.ctx_menu.open = false;
                                this.stage_cell_update(
                                    row_idx,
                                    col_idx,
                                    Some("true".to_string()),
                                    cx,
                                );
                                this.sync_inspector_for_active_cell(window, cx);
                            })),
                        ))
                        .child(item(
                            "ctx-bool-false",
                            tr("设为 false", "Set to false").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.ctx_menu.open = false;
                                this.stage_cell_update(
                                    row_idx,
                                    col_idx,
                                    Some("false".to_string()),
                                    cx,
                                );
                                this.sync_inspector_for_active_cell(window, cx);
                            })),
                        ))
                    })
                    .when(checked_count > 1, |d2| {
                        let col_label = col_name_for_batch.clone();
                        d2.child(
                            div()
                                .px(px(10.0))
                                .py(px(3.0))
                                .text_size(t.fs_xs())
                                .text_color(t.amber)
                                .child(tf!(
                                    "批量更新 {checked_count} 行的 {col_label}",
                                    "Batch update {col_label} ({checked_count} rows)"
                                )),
                        )
                        .child(item(
                            "ctx-batch-cur",
                            tr("批量设为当前单元格值", "Batch: Set Current Value").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                let cur_val = this
                                    .active_tab()
                                    .and_then(|tab| tab.table_state.as_ref())
                                    .and_then(|ts| ts.rows.cell(row_idx, col_idx))
                                    .map(str::to_owned);
                                this.batch_update_checked_rows_col(col_idx, cur_val, cx);
                            })),
                        ))
                        .child(item(
                            "ctx-batch-clip",
                            tr("批量设为剪贴板文本", "Batch: Set Clipboard Text").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                let Some(text) =
                                    cx.read_from_clipboard().and_then(|c| c.text())
                                else {
                                    this.show_toast(tr("剪贴板为空", "Clipboard is empty"), cx);
                                    return;
                                };
                                this.batch_update_checked_rows_col(col_idx, Some(text), cx);
                            })),
                        ))
                        .child(item(
                            "ctx-batch-null",
                            tr("批量设为 NULL", "Batch: Set NULL").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                this.batch_update_checked_rows_col(col_idx, None, cx);
                            })),
                        ))
                        .child(item(
                            "ctx-batch-now",
                            tr("批量设为当前时间 (NOW)", "Batch: Set NOW").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                let now =
                                    current_timestamp_for_timezone(&this.data.settings.timezone);
                                this.batch_update_checked_rows_col(col_idx, Some(now), cx);
                            })),
                        ))
                        .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
                    })
                    .when(grid_writable, |d2| {
                        d2.child(item(
                            "ctx-paste-tsv",
                            tr(
                                "从剪贴板粘贴 TSV 新增行 (⌘V)",
                                "Paste TSV as New Rows (⌘V)",
                            )
                            .to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                if !this.paste_tsv_into_staged_rows(cx) {
                                    this.show_toast(
                                        tr(
                                            "剪贴板不是多列/多行 TSV 表格数据",
                                            "Clipboard does not contain multi-column/row TSV data",
                                        ),
                                        cx,
                                    );
                                }
                            })),
                        ))
                    })
                    .child(item(
                        "ctx-set-null",
                        tr("设为 NULL", "Set NULL").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.ctx_menu.open = false;
                            this.stage_cell_update(row_idx, col_idx, None, cx);
                            this.sync_inspector_for_active_cell(window, cx);
                        })),
                    ))
                    .child(item(
                        "ctx-set-empty",
                        tr("设为空字符串 ''", "Set Empty String ''").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.ctx_menu.open = false;
                            this.stage_cell_update(row_idx, col_idx, Some(String::new()), cx);
                            this.sync_inspector_for_active_cell(window, cx);
                        })),
                    ))
                    .child(item(
                        "ctx-set-now",
                        tr("设为当前时间 (NOW)", "Set Current Time (NOW)").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.ctx_menu.open = false;
                            let now = current_timestamp_for_timezone(&this.data.settings.timezone);
                            this.stage_cell_update(row_idx, col_idx, Some(now), cx);
                            this.sync_inspector_for_active_cell(window, cx);
                        })),
                    ))
                    .child(item(
                        "ctx-set-uuid",
                        tr("生成 UUID v4", "Generate UUID v4").to_string(),
                        false,
                        Box::new(cx.listener(move |this, _, window, cx| {
                            this.data.ctx_menu.open = false;
                            let id = uuid::Uuid::new_v4().to_string();
                            this.stage_cell_update(row_idx, col_idx, Some(id), cx);
                            this.sync_inspector_for_active_cell(window, cx);
                        })),
                    ))
                    .when(grid_writable, |d2| {
                        d2.child(item(
                            "ctx-clone-row",
                            tr("克隆该行", "Duplicate Row").to_string(),
                            false,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                this.duplicate_table_row(row_idx, cx);
                            })),
                        ))
                        .child(item(
                            "ctx-del-row",
                            tr("删除该行", "Delete Row").to_string(),
                            true,
                            Box::new(cx.listener(move |this, _, _, cx| {
                                this.data.ctx_menu.open = false;
                                if this.staged_commit_busy(cx) {
                                    return;
                                }
                                let staged_snapshot = this.data.staged_changes.clone();
                                let tab_id = this.data.active_tab_id.clone();
                                if let Some(ts) =
                                    this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                                {
                                    if row_idx < ts.rows.len()
                                        && !ts.deleted_rows.contains(&row_idx)
                                        && !ts.cancelled_added_rows.contains(&row_idx)
                                    {
                                        let schema = ts.schema.clone();
                                        let table = ts.table.clone();
                                        if ts.added_rows.remove(&row_idx) {
                                            ts.cancelled_added_rows.insert(row_idx);
                                            ts.checked_rows.remove(&row_idx);
                                            ts.data_revision = ts.data_revision.wrapping_add(1);
                                            if ts.editing_cell.is_some_and(|(r, _)| r == row_idx) {
                                                ts.editing_cell = None;
                                            }
                                            if ts.selected_row == row_idx {
                                                if let Some(&first_vis) =
                                                    compute_displayed_table_rows(ts).first()
                                                {
                                                    ts.selected_row = first_vis;
                                                }
                                            }
                                            this.staged_redo_stack.clear();
                                            this.data.staged_changes.retain(|c| {
                                                !(c.tab_id == tab_id
                                                    && c.schema == schema
                                                    && c.table == table
                                                    && c.row_idx == row_idx
                                                    && matches!(c.kind, StagedChangeKind::Insert { .. }))
                                            });
                                            this.show_toast(
                                                tr("已取消该新增行", "New row cancelled"),
                                                cx,
                                            );
                                            cx.notify();
                                            return;
                                        }
                                        let row_vec = ts
                                            .rows
                                            .get(row_idx)
                                            .map(|r| r.to_owned_vec())
                                            .unwrap_or_default();
                                        let Some((pk_col, pk_val, extra_pk)) =
                                            StagedChange::extract_row_pks(
                                                &ts.columns,
                                                &row_vec,
                                                &tab_id,
                                                &schema,
                                                &table,
                                                row_idx,
                                                &staged_snapshot,
                                            )
                                        else {
                                            this.show_toast(
                                                tr(
                                                    "当前表没有主键，暂不支持网格删除（请使用 SQL 删除）",
                                                    "Table has no primary key; grid delete is unavailable (use SQL)",
                                                ),
                                                cx,
                                            );
                                            return;
                                        };
                                        ts.deleted_rows.insert(row_idx);
                                        this.staged_redo_stack.clear();
                                        this.data.staged_changes.push(StagedChange {
                                            tab_id,
                                            schema,
                                            table,
                                            row_idx,
                                            pk_col,
                                            pk_val,
                                            extra_pk,
                                            kind: StagedChangeKind::Delete,
                                        });
                                        this.show_toast(
                                            tr("已标记删除该行", "Row marked for deletion"),
                                            cx,
                                        );
                                    }
                                }
                                cx.notify();
                            })),
                        ))
                    })
            });

        div()
            .id("cell-ctx-menu")
            .absolute()
            .left(px(menu_left))
            .top(px(menu_top))
            .w(px(214.0))
            .rounded(px(14.0))
            .bg(t.popover_bg())
            .border_1()
            .border_color(t.glass_rim_strong())
            .shadow(t.glass_shadow())
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(menu_content)
            .into_any_element()
    }

    pub(in crate::ui) fn copy_ctx_rows_formatted(
        &mut self,
        row_idx: usize,
        is_sql: bool,
        fmt: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.data.ctx_menu.open = false;
        let Some((cols, types, rows, table_meta)) = extract_ctx_copy_rows(self, is_sql, row_idx)
        else {
            return;
        };
        let row_refs: Vec<&Vec<Option<String>>> = rows.iter().collect();
        let count = rows.len();
        let driver = self.active_driver();
        let (text, toast) = match fmt {
            "json" => (
                format_rows_as_json(&cols, types.as_deref(), &row_refs),
                if count > 1 {
                    tf!("已复制 {count} 行 JSON", "Copied {count} rows as JSON")
                } else {
                    tr("已复制整行 JSON", "Copied row as JSON").to_string()
                },
            ),
            "csv" => (
                format_rows_as_csv(&cols, &row_refs),
                tf!("已复制 {count} 行 CSV", "Copied {count} rows as CSV"),
            ),
            "tsv" => (
                format_rows_as_tsv(&cols, &row_refs),
                tf!(
                    "已复制 {count} 行 TSV（可直接粘贴到 Excel）",
                    "Copied {count} rows as TSV (ready to paste in Excel)"
                ),
            ),
            "md" => (
                crate::ui::sql_workbench::format_markdown_table(&cols, &rows),
                tf!(
                    "已复制 {count} 行 Markdown 表格",
                    "Copied {count} rows as Markdown"
                ),
            ),
            "insert" => {
                let (schema, table) = table_meta
                    .as_ref()
                    .map(|(s, t, _)| (s.as_str(), t.as_str()))
                    .unwrap_or(("", "query_result"));
                (
                    format_rows_as_insert_sql(
                        driver,
                        schema,
                        table,
                        &cols,
                        types.as_deref(),
                        &row_refs,
                    ),
                    tf!("已复制 {count} 条 INSERT SQL", "Copied {count} INSERT statements"),
                )
            }
            "update" => {
                let Some((schema, table, col_defs)) = table_meta else {
                    return;
                };
                (
                    format_rows_as_update_sql(driver, &schema, &table, &col_defs, &row_refs),
                    tf!("已复制 {count} 条 UPDATE SQL", "Copied {count} UPDATE statements"),
                )
            }
            _ => return,
        };
        if !text.is_empty() {
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
            self.show_toast(toast, cx);
        }
    }
}
