use super::*;

impl VeloDbApp {
    pub fn is_grid_writable(&self) -> bool {
        self.active_driver().supports_grid_edit()
            && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only)
    }

    pub(in crate::ui) fn is_unedited_insert_cell(
        &self,
        tab_id: &str,
        schema: &str,
        table: &str,
        row_idx: usize,
        col_name: &str,
    ) -> bool {
        self.data.staged_changes.iter().any(|c| {
            c.tab_id == tab_id
                && c.schema == schema
                && c.table == table
                && c.row_idx == row_idx
                && matches!(&c.kind, StagedChangeKind::Insert { values } if !values.contains_key(col_name))
        })
    }

    pub fn add_new_table_row(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        if !self.is_grid_writable() {
            return;
        }
        self.commit_inline_cell_edit(window, cx);
        let Some(tab) = self.active_tab_mut() else {
            return;
        };
        let tab_id = tab.id.clone();
        let Some(ts) = tab.table_state.as_mut() else {
            return;
        };
        ts.subview = TableSubview::Data;
        let new_row: Vec<Option<String>> = ts
            .columns
            .iter()
            .map(|c| c.default_expr.clone())
            .collect();
        let row_idx = ts.rows.len();
        let schema = ts.schema.clone();
        let table = ts.table.clone();
        let pk_col = ts
            .columns
            .iter()
            .find(|c| c.is_pk)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "id".into());
        let target_col =
            crate::ui::data_grid::pick_initial_insert_col(&ts.columns, &ts.hidden_cols, None);
        let can_inline_edit = ts
            .columns
            .get(target_col)
            .is_some_and(crate::ui::data_grid::is_inline_editable_col);
        ts.rows.push(new_row);
        ts.data_revision = ts.data_revision.wrapping_add(1);
        ts.added_rows.insert(row_idx);
        ts.selected_row = row_idx;
        ts.selected_col_idx = target_col;
        crate::ui::data_grid::reveal_table_cell(ts, row_idx, target_col, true);
        self.data.staged_changes.push(StagedChange {
            tab_id,
            schema,
            table,
            row_idx,
            pk_col,
            pk_val: None,
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Insert {
                values: std::collections::BTreeMap::new(),
            },
        });
        self.sync_inspector_for_active_cell(window, cx);
        if can_inline_edit {
            self.start_inline_cell_edit(row_idx, target_col, window, cx);
        } else {
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub fn locate_next_staged_change(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        self.commit_inline_cell_edit(window, cx);
        let total = self.data.staged_changes.len();
        if total == 0 {
            return;
        }
        let idx = self.data.staged_nav_idx % total;
        self.data.staged_nav_idx = (idx + 1) % total;
        let change = self.data.staged_changes[idx].clone();

        if self.data.active_tab_id != change.tab_id
            && self.data.tabs.iter().any(|t| t.id == change.tab_id)
        {
            self.data.active_tab_id = change.tab_id.clone();
            self.sync_inputs_for_active_tab(window, cx);
        }

        let located = if let Some(ts) = self
            .active_tab_mut()
            .and_then(|t| t.table_state.as_mut())
            .filter(|ts| ts.schema == change.schema && ts.table == change.table)
        {
            if change.row_idx >= ts.rows.len()
                || ts.cancelled_added_rows.contains(&change.row_idx)
            {
                None
            } else {
                ts.subview = TableSubview::Data;
                let (col_idx, label, pin_top) = match &change.kind {
                    StagedChangeKind::Insert { values } => {
                        let c = crate::ui::data_grid::pick_initial_insert_col(
                            &ts.columns,
                            &ts.hidden_cols,
                            Some(values),
                        );
                        (c, tr("新增行", "Inserted row").to_string(), true)
                    }
                    StagedChangeKind::Update { col, .. } => {
                        let c = ts
                            .columns
                            .iter()
                            .position(|def| def.name == *col)
                            .unwrap_or(0);
                        (c, tf!("修改 · {col}", "Edit · {col}"), false)
                    }
                    StagedChangeKind::Delete => {
                        let c = ts
                            .columns
                            .iter()
                            .enumerate()
                            .find(|(_, def)| !ts.hidden_cols.contains(&def.name))
                            .map(|(i, _)| i)
                            .unwrap_or(0);
                        (c, tr("待删除行", "Pending delete").to_string(), false)
                    }
                };
                ts.selected_row = change.row_idx;
                ts.selected_col_idx = col_idx;
                crate::ui::data_grid::reveal_table_cell(ts, change.row_idx, col_idx, pin_top);
                Some(label)
            }
        } else if let Some(ss) = self.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
            let target_res = ss.result_metas.iter().enumerate().find_map(|(r_idx, meta_opt)| {
                let meta = meta_opt.as_ref()?;
                if meta.schema != change.schema || meta.table != change.table {
                    return None;
                }
                let res = ss.results.get(r_idx)?;
                if change.row_idx >= res.rows.len() {
                    return None;
                }
                let StagedChangeKind::Update { col, .. } = &change.kind else {
                    return None;
                };
                let col_idx = meta
                    .result_columns
                    .iter()
                    .position(|c| c.as_ref().is_some_and(|def| def.name == *col))?;
                Some((r_idx, col_idx, col.clone()))
            });
            if let Some((r_idx, col_idx, col_name)) = target_res {
                ss.active_result_idx = r_idx;
                ss.result_tab = SqlResultTab::Result;
                ss.selected_row = Some(change.row_idx);
                ss.selected_col_idx = Some(col_idx);
                ss.col_summary_cache = None;
                ss.refresh_col_summary();
                if let Some(res) = ss.results.get(r_idx) {
                    crate::ui::sql_workbench::reveal_sql_cell(ss, res, change.row_idx, col_idx);
                }
                Some(tf!("修改 · {col_name}", "Edit · {col_name}"))
            } else {
                None
            }
        } else {
            None
        };

        self.sync_inspector_for_active_cell(window, cx);
        self.focus_handle.focus(window, cx);
        if let Some(label) = located {
            let pos = idx + 1;
            self.show_toast(
                tf!("已定位到{label} ({pos}/{total})", "Located {label} ({pos}/{total})"),
                cx,
            );
        }
        cx.notify();
    }

    pub fn start_inline_cell_edit(
        &mut self,
        row_idx: usize,
        col_idx: usize,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if !self.is_grid_writable() {
            self.data.drawer_open = true;
            self.data.drawer_tab = DrawerTab::Cell;
            self.sync_inspector_for_active_cell(window, cx);
            cx.notify();
            return;
        }
        let tab_id = self.data.active_tab_id.clone();
        enum InlineEditPrep {
            Ready {
                is_sql: bool,
                schema: String,
                table: String,
                col_name: String,
                default_expr: Option<String>,
                nullable: bool,
                val: Option<String>,
                is_added: bool,
                has_pk: bool,
                is_complex: bool,
            },
            ReadOnlyInspector {
                toast: Option<&'static str>,
            },
        }
        let prep = self.active_tab().and_then(|tab| match tab.kind {
            TabKind::Table => tab.table_state.as_ref().and_then(|ts| {
                if ts.deleted_rows.contains(&row_idx) || ts.cancelled_added_rows.contains(&row_idx)
                {
                    return None;
                }
                let col = ts.columns.get(col_idx)?;
                if ts.hidden_cols.contains(&col.name) {
                    return None;
                }
                let val = ts.rows.cell(row_idx, col_idx).map(str::to_owned);
                let is_added = ts.added_rows.contains(&row_idx);
                let has_pk = ts.columns.iter().any(|c| c.is_pk) || is_added;
                let dt = col.data_type.trim().to_ascii_lowercase();
                let is_complex = matches!(dt.as_str(), "json" | "jsonb" | "array")
                    || val.as_deref().is_some_and(|s| {
                        s.contains('\n') || s.contains('\r') || s.chars().count() > 120
                    });
                Some(InlineEditPrep::Ready {
                    is_sql: false,
                    schema: ts.schema.clone(),
                    table: ts.table.clone(),
                    col_name: col.name.clone(),
                    default_expr: col.default_expr.clone(),
                    nullable: col.nullable,
                    val,
                    is_added,
                    has_pk,
                    is_complex,
                })
            }),
            TabKind::Sql => tab.sql_state.as_ref().and_then(|ss| {
                let res = ss.active_result()?;
                if row_idx >= res.rows.len() || col_idx >= res.columns.len() {
                    return None;
                }
                let Some(meta) = ss.active_result_meta() else {
                    return Some(InlineEditPrep::ReadOnlyInspector { toast: None });
                };
                if !meta.is_editable() {
                    return Some(InlineEditPrep::ReadOnlyInspector {
                        toast: Some(tr(
                            "查询结果缺少主键列，暂不支持直接编辑（请包含主键列）",
                            "Result lacks primary key columns for editing (include PK columns)",
                        )),
                    });
                }
                let Some(col) = meta.col_def(col_idx) else {
                    return Some(InlineEditPrep::ReadOnlyInspector {
                        toast: Some(tr(
                            "该列为计算列或只读列，无法修改",
                            "Computed or read-only column cannot be edited",
                        )),
                    });
                };
                let val = res.rows.cell(row_idx, col_idx).map(str::to_owned);
                let dt = col.data_type.trim().to_ascii_lowercase();
                let is_complex = matches!(dt.as_str(), "json" | "jsonb" | "array")
                    || val.as_deref().is_some_and(|s| {
                        s.contains('\n') || s.contains('\r') || s.chars().count() > 120
                    });
                Some(InlineEditPrep::Ready {
                    is_sql: true,
                    schema: meta.schema.clone(),
                    table: meta.table.clone(),
                    col_name: col.name.clone(),
                    default_expr: col.default_expr.clone(),
                    nullable: col.nullable,
                    val,
                    is_added: false,
                    has_pk: true,
                    is_complex,
                })
            }),
            TabKind::Monitor | TabKind::ErDiagram | TabKind::SshTerminal | TabKind::LocalTerminal | TabKind::FileManager => None,
        });
        let Some(prep) = prep else {
            return;
        };
        let (is_sql, schema, table, col_name, default_expr, nullable, val, is_added, has_pk, is_complex) =
            match prep {
                InlineEditPrep::Ready {
                    is_sql,
                    schema,
                    table,
                    col_name,
                    default_expr,
                    nullable,
                    val,
                    is_added,
                    has_pk,
                    is_complex,
                } => (
                    is_sql,
                    schema,
                    table,
                    col_name,
                    default_expr,
                    nullable,
                    val,
                    is_added,
                    has_pk,
                    is_complex,
                ),
                InlineEditPrep::ReadOnlyInspector { toast } => {
                    if let Some(msg) = toast {
                        self.show_toast(msg, cx);
                    }
                    self.data.drawer_open = true;
                    self.data.drawer_tab = DrawerTab::Cell;
                    self.sync_inspector_for_active_cell(window, cx);
                    cx.notify();
                    return;
                }
            };
        if !has_pk {
            self.show_toast(
                tr(
                    "当前表没有主键，暂不支持网格编辑（请使用 SQL 修改）",
                    "Table has no primary key; grid editing is disabled (use SQL instead)",
                ),
                cx,
            );
            return;
        }
        if is_complex {
            self.data.drawer_open = true;
            self.data.drawer_tab = DrawerTab::Cell;
            self.sync_inspector_for_active_cell(window, cx);
            cx.notify();
            return;
        }
        let unedited_insert =
            is_added && self.is_unedited_insert_cell(&tab_id, &schema, &table, row_idx, &col_name);
        let initial_value = if unedited_insert {
            String::new()
        } else {
            val.unwrap_or_default()
        };
        let placeholder = if unedited_insert {
            if let Some(def) = default_expr.as_deref() {
                tf!("默认: {def}", "Default: {def}")
            } else if !nullable {
                tr("必填，输入值…", "Required, enter value…").to_string()
            } else {
                tr("NULL，输入值…", "NULL, enter value…").to_string()
            }
        } else {
            tr("输入值…", "Enter value…").to_string()
        };
        if is_sql {
            if let Some(ss) = self.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
                ss.selected_row = Some(row_idx);
                ss.selected_col_idx = Some(col_idx);
                ss.editing_cell = Some((row_idx, col_idx));
                ss.refresh_col_summary();
                if let Some(res) = ss.active_result() {
                    crate::ui::sql_workbench::reveal_sql_cell(ss, res, row_idx, col_idx);
                }
            }
        } else if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            ts.selected_row = row_idx;
            ts.selected_col_idx = col_idx;
            ts.editing_cell = Some((row_idx, col_idx));
            crate::ui::data_grid::reveal_table_cell(ts, row_idx, col_idx, false);
        }
        self.inline_cell_input.update(cx, |s, cx| {
            s.set_placeholder(placeholder, window, cx);
            s.set_value(initial_value, window, cx);
        });
        self.inline_cell_input.focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    pub fn commit_inline_cell_edit(&mut self, window: &mut gpui::Window, cx: &mut Context<Self>) {
        self.commit_inline_cell_edit_inner(true, window, cx);
    }

    pub(in crate::ui) fn commit_inline_cell_edit_inner(
        &mut self,
        refocus_grid: bool,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let tab_id = self.data.active_tab_id.clone();
        let target = self.active_tab_mut().and_then(|t| match t.kind {
            TabKind::Table => t.table_state.as_mut().and_then(|ts| {
                let (r, c) = ts.editing_cell.take()?;
                let cur = ts.rows.cell(r, c).map(str::to_owned);
                let col_name = ts.columns.get(c)?.name.clone();
                let is_added = ts.added_rows.contains(&r);
                Some((r, c, cur, ts.schema.clone(), ts.table.clone(), col_name, is_added))
            }),
            TabKind::Sql => t.sql_state.as_mut().and_then(|ss| {
                let (r, c) = ss.editing_cell.take()?;
                let cur = ss.active_result()?.rows.cell(r, c).map(str::to_owned);
                let meta = ss.active_result_meta()?;
                let col_name = meta.col_def(c)?.name.clone();
                Some((r, c, cur, meta.schema.clone(), meta.table.clone(), col_name, false))
            }),
            TabKind::Monitor | TabKind::ErDiagram | TabKind::SshTerminal | TabKind::LocalTerminal | TabKind::FileManager => None,
        });
        let Some((row_idx, col_idx, cur_val, schema, table, col_name, is_added)) = target else {
            return;
        };
        let value = self.inline_cell_input.read(cx).value().to_string();
        let unedited_insert =
            is_added && self.is_unedited_insert_cell(&tab_id, &schema, &table, row_idx, &col_name);
        // Preserve NULL or DB default when the user opens inline edit without typing.
        if (cur_val.is_none() || unedited_insert) && value.is_empty() {
            if refocus_grid {
                self.focus_handle.focus(window, cx);
            }
            cx.notify();
            return;
        }
        self.stage_cell_update(row_idx, col_idx, Some(value), cx);
        if refocus_grid {
            self.focus_handle.focus(window, cx);
        }
        self.sync_inspector_for_active_cell(window, cx);
        cx.notify();
    }

    pub fn commit_inline_cell_edit_and_step(
        &mut self,
        delta: isize,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.active_tab().and_then(|t| match t.kind {
            TabKind::Table => t.table_state.as_ref().and_then(|ts| ts.editing_cell),
            TabKind::Sql => t.sql_state.as_ref().and_then(|ss| ss.editing_cell),
            TabKind::Monitor | TabKind::ErDiagram | TabKind::SshTerminal | TabKind::LocalTerminal | TabKind::FileManager => None,
        });
        let Some((row_idx, col_idx)) = current else {
            return;
        };
        self.commit_inline_cell_edit_inner(false, window, cx);
        let next_col = self.active_tab().and_then(|t| match t.kind {
            TabKind::Table => t.table_state.as_ref().and_then(|ts| {
                let visible: Vec<usize> = ts
                    .columns
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
                    .map(|(i, _)| i)
                    .collect();
                let cur_pos = visible.iter().position(|&i| i == col_idx)?;
                let next_pos = cur_pos as isize + delta;
                if next_pos < 0 || next_pos >= visible.len() as isize {
                    return None;
                }
                let nc = visible[next_pos as usize];
                let can_edit = ts
                    .columns
                    .get(nc)
                    .is_some_and(crate::ui::data_grid::is_inline_editable_col);
                Some((false, nc, can_edit))
            }),
            TabKind::Sql => t.sql_state.as_ref().and_then(|ss| {
                let res = ss.active_result()?;
                let next_pos = col_idx as isize + delta;
                if next_pos < 0 || next_pos >= res.columns.len() as isize {
                    return None;
                }
                let nc = next_pos as usize;
                let can_edit = ss.active_result_meta().is_some_and(|meta| {
                    meta.is_col_writable(nc)
                        && meta
                            .col_def(nc)
                            .is_some_and(crate::ui::data_grid::is_inline_editable_col)
                });
                Some((true, nc, can_edit))
            }),
            TabKind::Monitor | TabKind::ErDiagram | TabKind::SshTerminal | TabKind::LocalTerminal | TabKind::FileManager => None,
        });
        if let Some((is_sql, next_c, can_edit)) = next_col {
            if is_sql {
                if let Some(ss) = self.active_tab_mut().and_then(|t| t.sql_state.as_mut()) {
                    ss.selected_row = Some(row_idx);
                    ss.selected_col_idx = Some(next_c);
                    ss.refresh_col_summary();
                    if let Some(res) = ss.active_result() {
                        crate::ui::sql_workbench::reveal_sql_cell(ss, res, row_idx, next_c);
                    }
                }
            } else if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                ts.selected_row = row_idx;
                ts.selected_col_idx = next_c;
                crate::ui::data_grid::reveal_table_cell(ts, row_idx, next_c, false);
            }
            self.sync_inspector_for_active_cell(window, cx);
            if can_edit {
                self.start_inline_cell_edit(row_idx, next_c, window, cx);
            } else {
                self.focus_handle.focus(window, cx);
                cx.notify();
            }
        } else {
            self.focus_handle.focus(window, cx);
        }
    }

    pub fn cancel_inline_cell_edit(
        &mut self,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let had_edit = self
            .active_tab_mut()
            .and_then(|t| match t.kind {
                TabKind::Table => t.table_state.as_mut().and_then(|ts| ts.editing_cell.take()),
                TabKind::Sql => t.sql_state.as_mut().and_then(|ss| ss.editing_cell.take()),
                TabKind::Monitor | TabKind::ErDiagram | TabKind::SshTerminal | TabKind::LocalTerminal | TabKind::FileManager => None,
            })
            .is_some();
        if had_edit {
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
        had_edit
    }

    pub fn find_incoming_references(&self, target_table: &str) -> Vec<IncomingForeignKey> {
        let target_lower = target_table.trim().to_ascii_lowercase();
        if target_lower.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        if let Ok(cat) = self.sql_lsp_catalog.read() {
            for ((sch, tbl), cols) in &cat.columns_by_schema_table {
                for col in cols.iter() {
                    if let Some(ref ft) = col.fk_table {
                        let ft_clean = ft
                            .rsplit('.')
                            .next()
                            .unwrap_or(ft)
                            .trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']')
                            .to_ascii_lowercase();
                        if ft_clean == target_lower {
                            let parent_col = col
                                .fk_column
                                .clone()
                                .unwrap_or_else(|| "id".to_string());
                            let key = (
                                sch.clone(),
                                tbl.clone(),
                                col.name.to_ascii_lowercase(),
                            );
                            if seen.insert(key) {
                                out.push(IncomingForeignKey {
                                    child_schema: if sch.is_empty() {
                                        self.data.current_schema.clone()
                                    } else {
                                        sch.clone()
                                    },
                                    child_table: tbl.clone(),
                                    child_col: col.name.clone(),
                                    parent_col,
                                });
                            }
                        }
                    }
                }
            }
            for (tbl, cols) in &cat.columns_by_table {
                for col in cols.iter() {
                    if let Some(ref ft) = col.fk_table {
                        let ft_clean = ft
                            .rsplit('.')
                            .next()
                            .unwrap_or(ft)
                            .trim_matches(|c| c == '"' || c == '`' || c == '[' || c == ']')
                            .to_ascii_lowercase();
                        if ft_clean == target_lower {
                            let parent_col = col
                                .fk_column
                                .clone()
                                .unwrap_or_else(|| "id".to_string());
                            let key = (
                                self.data.current_schema.to_ascii_lowercase(),
                                tbl.clone(),
                                col.name.to_ascii_lowercase(),
                            );
                            if seen.insert(key) {
                                out.push(IncomingForeignKey {
                                    child_schema: self.data.current_schema.clone(),
                                    child_table: tbl.clone(),
                                    child_col: col.name.clone(),
                                    parent_col,
                                });
                            }
                        }
                    }
                }
            }
        }
        out.sort_by(|a, b| {
            a.child_table
                .cmp(&b.child_table)
                .then_with(|| a.child_col.cmp(&b.child_col))
        });
        out
    }

    pub fn jump_to_incoming_fk(
        &mut self,
        row_idx: usize,
        fk: &IncomingForeignKey,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        let parent_val = self.active_tab().and_then(|t| match t.kind {
            TabKind::Table => t.table_state.as_ref().and_then(|ts| {
                let p_idx = ts
                    .columns
                    .iter()
                    .position(|c| c.name.eq_ignore_ascii_case(&fk.parent_col))?;
                ts.rows.cell(row_idx, p_idx).map(str::to_owned)
            }),
            TabKind::Sql => t.sql_state.as_ref().and_then(|ss| {
                let meta = ss.active_result_meta()?;
                let p_idx = meta
                    .result_columns
                    .iter()
                    .position(|c| {
                        c.as_ref()
                            .is_some_and(|def| def.name.eq_ignore_ascii_case(&fk.parent_col))
                    })?;
                ss.active_result()?
                    .rows
                    .cell(row_idx, p_idx)
                    .map(str::to_owned)
            }),
            TabKind::Monitor | TabKind::ErDiagram | TabKind::SshTerminal | TabKind::LocalTerminal | TabKind::FileManager => None,
        });
        let Some(val) = parent_val else {
            self.show_toast(
                tf!(
                    "当前行的 {} 为 NULL，无法定位关联子表记录",
                    "{} is NULL on this row; cannot locate related child records",
                    fk.parent_col
                ),
                cx,
            );
            return;
        };
        let driver = self.active_driver();
        let where_expr = format!(
            "{} = {}",
            driver.quote_ident(&fk.child_col),
            driver.sql_literal(&Some(val.clone()))
        );
        self.open_table_tab(&fk.child_schema, &fk.child_table, Some(where_expr), window, cx);
        self.show_toast(
            tf!(
                "查看子表 {} ({} = {})",
                "Viewing child table {} ({} = {})",
                fk.child_table,
                fk.child_col,
                val
            ),
            cx,
        );
    }

    pub fn batch_update_checked_rows_col(
        &mut self,
        col_idx: usize,
        value: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !self.is_grid_writable() {
            self.show_toast(
                tr("当前表或连接为只读，无法批量修改", "Table or connection is read-only; cannot batch edit"),
                cx,
            );
            return;
        }
        let target_rows: Vec<usize> = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .map(|ts| {
                let mut rows: Vec<usize> = ts
                    .checked_rows
                    .iter()
                    .copied()
                    .filter(|r| !ts.deleted_rows.contains(r))
                    .collect();
                rows.sort_unstable();
                rows
            })
            .unwrap_or_default();
        if target_rows.is_empty() {
            return;
        }
        let count = target_rows.len();
        for ri in target_rows {
            self.stage_cell_update(ri, col_idx, value.clone(), cx);
        }
        self.show_toast(
            tf!("已批量暂存更新 {count} 行", "Staged batch update for {count} rows"),
            cx,
        );
        cx.notify();
    }

    pub fn paste_tsv_into_staged_rows(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.is_grid_writable() {
            return false;
        }
        let Some(raw) = cx.read_from_clipboard().and_then(|c| c.text()) else {
            return false;
        };
        let meta = self
            .active_tab()
            .and_then(|t| t.table_state.as_ref())
            .filter(|ts| ts.subview == TableSubview::Data)
            .map(|ts| {
                let visible_indices: Vec<usize> = ts
                    .columns
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| !ts.hidden_cols.contains(&c.name))
                    .map(|(i, _)| i)
                    .collect();
                (
                    ts.schema.clone(),
                    ts.table.clone(),
                    ts.columns.clone(),
                    visible_indices,
                )
            });
        let Some((schema, table, columns, visible_indices)) = meta else {
            return false;
        };
        if visible_indices.is_empty() {
            return false;
        }
        let parsed = crate::ui::data_grid::parse_tsv_clipboard_rows(&raw, visible_indices.len());
        if parsed.is_empty() {
            return false;
        }
        let pk_col = columns
            .iter()
            .find(|c| c.is_pk)
            .map(|c| c.name.clone())
            .unwrap_or_else(|| "id".into());
        let tab_id = self.data.active_tab_id.clone();
        let inserted_count = parsed.len();
        let mut new_staged = Vec::with_capacity(inserted_count);
        if let Some(ts) = self.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
            let mut first_new_idx = None;
            for pasted_row in parsed {
                let mut full_row = vec![None; columns.len()];
                let mut insert_values = std::collections::BTreeMap::new();
                for (vis_pos, &col_idx) in visible_indices.iter().enumerate() {
                    let val = pasted_row.get(vis_pos).cloned().flatten();
                    full_row[col_idx] = val.clone();
                    if let Some(col) = columns.get(col_idx) {
                        if !(col.is_auto_increment && val.is_none()) {
                            insert_values.insert(col.name.clone(), val);
                        }
                    }
                }
                let new_idx = ts.rows.len();
                if first_new_idx.is_none() {
                    first_new_idx = Some(new_idx);
                }
                ts.rows.push(full_row);
                ts.data_revision = ts.data_revision.wrapping_add(1);
                ts.added_rows.insert(new_idx);
                ts.selected_row = new_idx;
                new_staged.push(StagedChange {
                    tab_id: tab_id.clone(),
                    schema: schema.clone(),
                    table: table.clone(),
                    row_idx: new_idx,
                    pk_col: pk_col.clone(),
                    pk_val: None,
                    extra_pk: Vec::new(),
                    kind: StagedChangeKind::Insert {
                        values: insert_values,
                    },
                });
            }
            if let Some(first_idx) = first_new_idx {
                let target_col = visible_indices.first().copied().unwrap_or(0);
                ts.selected_row = first_idx;
                ts.selected_col_idx = target_col;
                crate::ui::data_grid::reveal_table_cell(ts, first_idx, target_col, true);
            }
        }
        self.data.staged_changes.extend(new_staged);
        self.show_toast(
            tf!(
                "已从剪贴板粘贴 {inserted_count} 行到暂存区，审核后点击「提交修改」写入",
                "Pasted {inserted_count} rows to staged changes — review and click Commit to write"
            ),
            cx,
        );
        cx.notify();
        true
    }

}
