use super::*;

impl VeloDbApp {
    pub fn render_sql_workbench(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let Some(ss) = self.active_tab().and_then(|tab| tab.sql_state.as_ref()) else {
            return div().into_any_element();
        };

        let active_res = ss.active_result();
        let res_count = active_res.map(|r| r.rows.len()).unwrap_or(0);
        let has_result = active_res.is_some();
        let has_tabular_result = active_res.is_some_and(|r| !r.columns.is_empty());
        let col_summary = ss
            .col_summary_cache
            .as_ref()
            .and_then(|(_, _, summary)| summary.clone());
        let is_loading = ss.is_loading;
        let maximize = ss.pane_maximize;
        let timing_text = if is_loading {
            let live = ss
                .loading_started_at
                .map(|st| format_elapsed_live(st.elapsed().as_secs_f64()))
                .unwrap_or_default();
            if live.is_empty() {
                tr("正在执行...", "Running...").to_string()
            } else {
                tf!("执行中 {live}", "Running {live}")
            }
        } else {
            active_res
                .map(|r| {
                    let elapsed = r.elapsed_ms;
                    let count = r.rows.len();
                    if r.columns.is_empty() {
                        let aff = r.affected_rows;
                        tf!("{elapsed:.1} ms · 影响 {aff} 行", "{elapsed:.1} ms · {aff} affected")
                    } else {
                        tf!("{elapsed:.1} ms · {count} 行", "{elapsed:.1} ms · {count} rows")
                    }
                })
                .unwrap_or_else(|| tr("未执行", "Not run").into())
        };
        let error_banner = ss.last_error.as_ref().map(|err| {
            let ai_sql = if err.full_sql.is_empty() {
                err.sql_snippet.as_str()
            } else {
                err.full_sql.as_str()
            };
            let ai_prompt_text = format!(
                "Database: {} ({})\n\nSQL:\n```sql\n{}\n```\n\nError:\n```\n{}\n```\n\nPlease diagnose this SQL error and suggest a corrected query.",
                self.active_driver().display_name(),
                self.data.current_db,
                ai_sql,
                err.message
            );
            let copy_text = if err.sql_snippet.is_empty() {
                err.message.clone()
            } else {
                format!("{}\n\nSQL: {}", err.message, err.sql_snippet)
            };
            let total = err.total_stmts;
            let err_loc = err.line_col;
            let stmt_start_line = err.stmt_start_line;
            let meta_badge = match (err.stmt_index, err.total_stmts > 1, err.line_col) {
                (Some(i), true, Some((ln, Some(col)))) => {
                    Some(tf!("语句 {i}/{total} · L{ln}:C{col} ↗", "Stmt {i}/{total} · L{ln}:C{col} ↗"))
                }
                (Some(i), true, Some((ln, None))) => {
                    Some(tf!("语句 {i}/{total} · L{ln} ↗", "Stmt {i}/{total} · L{ln} ↗"))
                }
                (Some(i), true, None) => {
                    Some(tf!("语句 {i}/{total}", "Stmt {i}/{total}"))
                }
                (_, false, Some((ln, Some(col)))) => Some(format!("L{ln}:C{col} ↗")),
                (_, false, Some((ln, None))) => Some(format!("L{ln} ↗")),
                _ => None,
            };
            div()
                .px(px(12.0))
                .py(px(8.0))
                .border_b_1()
                .border_color(t.red)
                .bg(t.red_soft)
                .flex()
                .items_start()
                .justify_between()
                .gap(px(10.0))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(px(3.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(hgi("close", 13.0, t.red))
                                .when_some(meta_badge, |d, badge| {
                                    d.child(
                                        div()
                                            .id("sql-err-jump-loc")
                                            .flex_shrink_0()
                                            .px(px(6.0))
                                            .py(px(1.0))
                                            .rounded(px(4.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.red)
                                            .text_size(t.fs_xs())
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.red)
                                            .when(err_loc.is_some(), |b| {
                                                b.cursor_pointer()
                                                    .hover(|s| s.bg(t.red).text_color(gpui::white()))
                                                    .on_click(cx.listener(move |this, _, window, cx| {
                                                        if let Some((ln, col_opt)) = err_loc {
                                                            if let Some(ed) = this.active_sql_editor() {
                                                                let abs_line = stmt_start_line
                                                                    .saturating_add(ln.saturating_sub(1))
                                                                    as u32;
                                                                let pos = gpui_component::input::Position::new(
                                                                    abs_line,
                                                                    col_opt.unwrap_or(1).saturating_sub(1) as u32,
                                                                );
                                                                ed.update(cx, |state, cx| {
                                                                    state.set_cursor_position(pos, window, cx);
                                                                });
                                                                ed.focus_handle(cx).focus(window, cx);
                                                            }
                                                        }
                                                    }))
                                            })
                                            .child(badge),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .text_size(t.fs_sm())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(t.red)
                                        .child(err.message.clone()),
                                ),
                        )
                        .when(!err.sql_snippet.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_2)
                                    .truncate()
                                    .child(err.sql_snippet.clone()),
                            )
                        }),
                )
                .child(
                    div()
                        .flex()
                        .flex_shrink_0()
                        .items_center()
                        .gap(px(5.0))
                        .child(
                            div()
                                .id("sql-err-copy-ai-btn")
                                .px(px(7.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(t.accent_soft)
                                .border_1()
                                .border_color(with_alpha(t.accent, 0.35))
                                .text_size(t.fs_xs())
                                .text_color(t.accent)
                                .cursor_pointer()
                                .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        ai_prompt_text.clone(),
                                    ));
                                    this.show_toast(
                                        tr("已复制报错上下文（可直接粘贴给 AI Agent）", "Copied error context for AI Agent"),
                                        cx,
                                    );
                                }))
                                .child(tr("发给 AI", "Copy for AI")),
                        )
                        .child(
                            div()
                                .id("sql-err-copy-btn")
                                .px(px(7.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .text_size(t.fs_xs())
                                .text_color(t.text_2)
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                        copy_text.clone(),
                                    ));
                                    this.show_toast(tr("已复制错误信息", "Error copied"), cx);
                                }))
                                .child(tr("复制", "Copy")),
                        )
                        .child(
                            div()
                                .id("sql-err-dismiss-btn")
                                .px(px(6.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .cursor_pointer()
                                .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    if let Some(ss) =
                                        this.active_tab_mut().and_then(|t| t.sql_state.as_mut())
                                    {
                                        ss.last_error = None;
                                    }
                                    cx.notify();
                                }))
                                .child("×"),
                        ),
                )
        });

        let result_body: AnyElement = self.render_sql_result_body(ss, t, cx);

        let res_tab_btn = |id: &'static str, label: String, target: SqlResultTab| {
            let active = ss.result_tab == target;
            div()
                .id(id)
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(4.0))
                .text_size(t.fs_sm())
                .font_weight(gpui::FontWeight::MEDIUM)
                .cursor_pointer()
                .bg(if active {
                    t.panel_bg
                } else {
                    gpui::transparent_black()
                })
                .text_color(if active { t.text_1 } else { t.text_2 })
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.select_sql_result_tab(target, cx);
                }))
                .child(label)
        };

        div()
            .flex_1()
            .flex()
            .flex_col()
            .min_h_0()
            .relative()
            .when(is_loading, |d| {
                d.child(if let Some(bar) = &self.sql_progress_bar {
                    bar.clone().into_any_element()
                } else {
                    div()
                        .w_full()
                        .h(px(2.0))
                        .bg(t.accent_soft)
                        .child(div().w(px(160.0)).h_full().bg(t.accent))
                        .into_any_element()
                })
            })
            // SQL Toolbar
            .child(
                div()
                    .px(px(12.0))
                    .py(px(7.0))
                    .border_b_1()
                    .border_color(t.border)
                    .bg(t.surface_1)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("run-sql-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.accent)
                                    .text_color(gpui::white())
                                    .text_size(t.fs_md())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.run_active_sql(window, cx);
                                    }))
                                    .child(hgi("play", 13.0, gpui::white()))
                                    .child(if is_loading {
                                        tr("执行中...", "Running...")
                                    } else {
                                        tr("运行 (⌘⏎)", "Run (⌘⏎)")
                                    }),
                            )
                            .when(is_loading, |d| {
                                d.child(
                                    div()
                                        .id("cancel-sql-btn")
                                        .h(px(28.0))
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(t.red_soft)
                                        .border_1()
                                        .border_color(t.red)
                                        .text_color(t.red)
                                        .text_size(t.fs_md())
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .flex()
                                        .items_center()
                                        .gap(px(5.0))
                                        .cursor_pointer()
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.cancel_active_sql(cx);
                                        }))
                                        .child(tr("停止", "Stop")),
                                )
                            })
                            .when(self.active_driver().supports_explain(), |d| d.child(
                                div()
                                    .id("explain-sql-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.explain_active_sql(window, cx);
                                    }))
                                    .child(hgi("flash", 13.0, t.text_2))
                                    .child("EXPLAIN"),
                            ))
                            .child(
                                div()
                                    .id("format-sql-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.format_active_sql(window, cx);
                                    }))
                                    .child(hgi("magic", 13.0, t.text_2))
                                    .child(tr("格式化", "Format")),
                            )
                            .when(!self.active_driver().uses_json(), |d| {
                                let is_stmt = self.data.settings.run_behavior == "statement";
                                let stmt_pos = {
                                    let ed = ss.editor.read(cx);
                                    let rope = ed.text();
                                    let text_len = rope.len();
                                    let cursor = ed.cursor();
                                    let bs_esc = self.active_driver().uses_backslash_escapes();
                                    // Lightweight cache so hover/scroll frames don't re-clone and re-lex large SQL scripts.
                                    thread_local! {
                                        static STMT_POS_CACHE: std::cell::RefCell<
                                            Option<(usize, usize, bool, u64, Option<(usize, usize)>)>,
                                        > = const { std::cell::RefCell::new(None) };
                                    }
                                    let sample_hash = {
                                        use std::hash::{Hash as _, Hasher as _};
                                        let mut h = std::collections::hash_map::DefaultHasher::new();
                                        if let Some(first) = rope.chunks().next() {
                                            first.as_bytes()[..first.len().min(64)].hash(&mut h);
                                        }
                                        if let Some(last) = rope.chunks().last() {
                                            let start = last.len().saturating_sub(64);
                                            last.as_bytes()[start..].hash(&mut h);
                                        }
                                        h.finish()
                                    };
                                    STMT_POS_CACHE.with(|cache| {
                                        let mut slot = cache.borrow_mut();
                                        if let Some((clen, ccur, cbs, chash, cpos)) = *slot {
                                            if clen == text_len
                                                && ccur == cursor
                                                && cbs == bs_esc
                                                && chash == sample_hash
                                            {
                                                return cpos;
                                            }
                                        }
                                        let computed = cursor_statement_index(
                                            &rope.to_string(),
                                            cursor,
                                            bs_esc,
                                        );
                                        *slot = Some((text_len, cursor, bs_esc, sample_hash, computed));
                                        computed
                                    })
                                };
                                let mode_label = match (is_stmt, stmt_pos) {
                                    (true, Some((idx, total))) if total > 1 => {
                                        tf!("当前语句 ({idx}/{total})", "Current ({idx}/{total})")
                                    }
                                    (true, _) => tr("范围：当前语句", "Scope: Current").to_string(),
                                    (false, Some((_, total))) if total > 1 => {
                                        tf!("全部语句 ({total})", "All ({total})")
                                    }
                                    (false, _) => tr("范围：全部语句", "Scope: All").to_string(),
                                };
                                d.child(
                                    div()
                                        .id("sql-run-mode-pill")
                                        .h(px(28.0))
                                        .px(px(9.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_2)
                                        .border_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_sm())
                                        .text_color(t.text_2)
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.data.settings.run_behavior =
                                                if this.data.settings.run_behavior == "statement" {
                                                    "all".to_string()
                                                } else {
                                                    "statement".to_string()
                                                };
                                            save_settings(&this.data.settings);
                                            this.maybe_auto_push_sync(cx);
                                            cx.notify();
                                        }))
                                        .child(mode_label),
                                )
                            })
                            .when(
                                self.active_driver().supports_manual_tx()
                                    && !self.data.active_conn.as_ref().is_some_and(|c| c.read_only),
                                |d| {
                                    let manual_tx = ss.manual_tx;
                                    let in_tx = ss.in_tx;
                                    let tx_cnt = ss.tx_stmt_count;
                                    let tab_id_commit = self.data.active_tab_id.clone();
                                    let tab_id_rollback = self.data.active_tab_id.clone();
                                    d.child(
                                        div()
                                            .id("sql-tx-mode-pill")
                                            .h(px(28.0))
                                            .px(px(9.0))
                                            .rounded(px(6.0))
                                            .bg(if in_tx {
                                                t.amber_soft
                                            } else if manual_tx {
                                                t.accent_soft
                                            } else {
                                                t.surface_2
                                            })
                                            .border_1()
                                            .border_color(if in_tx {
                                                t.amber
                                            } else if manual_tx {
                                                t.accent
                                            } else {
                                                t.border
                                            })
                                            .text_size(t.fs_sm())
                                            .text_color(if in_tx {
                                                t.amber
                                            } else if manual_tx {
                                                t.accent
                                            } else {
                                                t.text_2
                                            })
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.toggle_manual_tx(cx);
                                            }))
                                            .child(if in_tx {
                                                tf!("事务中 ({tx_cnt})", "In Tx ({tx_cnt})")
                                            } else if manual_tx {
                                                tr("手动事务", "Manual Tx").to_string()
                                            } else {
                                                tr("自动提交", "Auto-commit").to_string()
                                            }),
                                    )
                                    .when(in_tx, |d| {
                                        d.child(
                                            div()
                                                .id("sql-tx-commit-btn")
                                                .h(px(28.0))
                                                .px(px(9.0))
                                                .rounded(px(6.0))
                                                .bg(t.green_soft)
                                                .border_1()
                                                .border_color(t.green)
                                                .text_size(t.fs_sm())
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(t.green)
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.commit_tab_tx(tab_id_commit.clone(), cx);
                                                }))
                                                .child("COMMIT"),
                                        )
                                        .child(
                                            div()
                                                .id("sql-tx-rollback-btn")
                                                .h(px(28.0))
                                                .px(px(9.0))
                                                .rounded(px(6.0))
                                                .bg(t.red_soft)
                                                .border_1()
                                                .border_color(t.red)
                                                .text_size(t.fs_sm())
                                                .font_weight(gpui::FontWeight::MEDIUM)
                                                .text_color(t.red)
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.rollback_tab_tx(tab_id_rollback.clone(), cx);
                                                }))
                                                .child("ROLLBACK"),
                                        )
                                    })
                                },
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("open-sql-file-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_sql_file(cx);
                                    }))
                                    .child(hgi("folder", 13.0, t.text_2))
                                    .child(tr("打开", "Open")),
                            )
                            .child(
                                div()
                                    .id("save-sql-file-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_sql_file(cx);
                                    }))
                                    .child(hgi("save", 13.0, t.text_2))
                                    .child(tr("保存", "Save")),
                            )
                            .child(
                                div()
                                    .id("sql-history-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_sql_history_modal(window, cx);
                                    }))
                                    .child(hgi("clock", 13.0, t.text_2))
                                    .child(tr("历史", "History")),
                            )
                            .child(
                                div()
                                    .id("sql-split-layout-btn")
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(if self.data.settings.sql_split_layout == "horizontal" {
                                        t.accent_soft
                                    } else {
                                        t.surface_2
                                    })
                                    .border_1()
                                    .border_color(if self.data.settings.sql_split_layout == "horizontal" {
                                        t.accent
                                    } else {
                                        t.border
                                    })
                                    .text_size(t.fs_xs())
                                    .text_color(if self.data.settings.sql_split_layout == "horizontal" {
                                        t.accent
                                    } else {
                                        t.text_2
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.data.settings.sql_split_layout =
                                            if this.data.settings.sql_split_layout == "horizontal" {
                                                "vertical".to_string()
                                            } else {
                                                "horizontal".to_string()
                                            };
                                        save_settings(&this.data.settings);
                                        this.notify_workspace(cx);
                                    }))
                                    .child(if self.data.settings.sql_split_layout == "horizontal" {
                                        tr("左右分栏", "Side Split")
                                    } else {
                                        tr("上下分栏", "Top Split")
                                    }),
                            )
                            .child(
                                div()
                                    .id("sql-max-editor-btn")
                                    .h(px(28.0))
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(if maximize == SqlPaneMaximize::Editor {
                                        t.accent_soft
                                    } else {
                                        t.surface_2
                                    })
                                    .border_1()
                                    .border_color(if maximize == SqlPaneMaximize::Editor {
                                        t.accent
                                    } else {
                                        t.border
                                    })
                                    .text_size(t.fs_xs())
                                    .text_color(if maximize == SqlPaneMaximize::Editor {
                                        t.accent
                                    } else {
                                        t.text_2
                                    })
                                    .flex()
                                    .items_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_sql_pane_maximize(SqlPaneMaximize::Editor, cx);
                                    }))
                                    .child(if maximize == SqlPaneMaximize::Editor {
                                        tr("还原编辑器", "Restore")
                                    } else {
                                        tr("放大编辑", "Max SQL")
                                    }),
                            )
                            .child(
                                div()
                                    .id("snippets-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_snippets_modal(window, cx);
                                    }))
                                    .child(hgi("code", 13.0, t.text_2))
                                    .child(tr("代码片段", "Snippets"))
                                    .child(hgi("arrow-down", 11.0, t.text_3)),
                            )
                            .child(
                                div()
                                    .id("save-snippet-btn")
                                    .h(px(28.0))
                                    .px(px(10.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_2)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_md())
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_snippets_modal(window, cx);
                                        this.snippet_name_input
                                            .focus_handle(cx)
                                            .focus(window, cx);
                                        cx.notify();
                                    }))
                                    .child(hgi("plus", 13.0, t.text_2))
                                    .child(tr("保存片段", "Save Snippet")),
                            ),
                    ),
            )
            // Editor + Results container (supports top/bottom & side-by-side split)
            .child({
                let is_horiz = self.data.settings.sql_split_layout == "horizontal";
                let editor_pane = (maximize != SqlPaneMaximize::Results).then(|| {
                    use crate::ui::menus::{
                        DeleteLine, DuplicateLine, MoveLineDown, MoveLineUp, SelectLine,
                        ToggleBlockComment, ToggleCase, ToggleLineComment,
                    };
                    let editor_maxed = maximize == SqlPaneMaximize::Editor;
                    let editor_h = self.data.settings.sql_editor_height.max(100.0);
                    let editor_w = self.data.settings.sql_editor_width.max(240.0);
                    let split_resizing = self.data.sql_split_resizing.is_some();
                    let vsplit_resizing = self.data.sql_vsplit_resizing.is_some();
                    div()
                        .id("sql-editor-pane")
                        .when(editor_maxed, |d| d.flex_1().min_h_0().min_w_0().size_full())
                        .when(!editor_maxed && !is_horiz, |d| {
                            d.h(px(editor_h)).w_full().flex_shrink_0().border_b_1()
                        })
                        .when(!editor_maxed && is_horiz, |d| {
                            d.w(px(editor_w)).h_full().flex_shrink_0().border_r_1()
                        })
                        .flex()
                        .flex_col()
                        .relative()
                        .border_color(t.border)
                        .bg(t.panel_bg)
                        .on_action(cx.listener(|this, _: &ToggleLineComment, window, cx| {
                            this.toggle_sql_line_comment(window, cx);
                        }))
                        .on_action(cx.listener(|this, _: &ToggleBlockComment, window, cx| {
                            this.toggle_sql_block_comment(window, cx);
                        }))
                        .on_action(cx.listener(|this, _: &DuplicateLine, window, cx| {
                            this.duplicate_sql_line_or_selection(window, cx);
                        }))
                        .on_action(cx.listener(|this, _: &DeleteLine, window, cx| {
                            this.delete_sql_lines(window, cx);
                        }))
                        .on_action(cx.listener(|this, _: &MoveLineUp, window, cx| {
                            this.move_sql_lines(true, window, cx);
                        }))
                        .on_action(cx.listener(|this, _: &MoveLineDown, window, cx| {
                            this.move_sql_lines(false, window, cx);
                        }))
                        .on_action(cx.listener(|this, _: &SelectLine, window, cx| {
                            this.select_sql_line(window, cx);
                        }))
                        .on_action(cx.listener(|this, _: &ToggleCase, window, cx| {
                            this.toggle_sql_case(window, cx);
                        }))
                        .child(
                            Editor::new(&ss.editor)
                                .when(editor_maxed || is_horiz, |e| e.flex_1().min_h_0())
                                .when(!editor_maxed && !is_horiz, |e| e.h(px(editor_h)))
                                .appearance(false)
                                .bordered(false)
                                .text_size(px(self.data.settings.effective_editor_font_size())),
                        )
                        // Draggable split handle (double-click to reset)
                        .when(!editor_maxed && !is_horiz, |d| {
                            d.child(
                                div()
                                    .id("sql-split-handle")
                                    .absolute()
                                    .left_0()
                                    .right_0()
                                    .bottom(px(-3.0))
                                    .h(px(6.0))
                                    .cursor_row_resize()
                                    .flex()
                                    .items_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            if ev.click_count >= 2 {
                                                this.data.sql_split_resizing = None;
                                                this.data.settings.sql_editor_height = 260.0;
                                                save_settings(&this.data.settings);
                                            } else {
                                                this.data.sql_split_resizing =
                                                    Some((f32::from(ev.position.y), editor_h));
                                            }
                                            this.notify_workspace(cx);
                                        }),
                                    )
                                    .child(
                                        div()
                                            .h(px(2.0))
                                            .w_full()
                                            .bg(if split_resizing {
                                                t.accent
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(|s| s.bg(t.accent)),
                                    ),
                            )
                        })
                        .when(!editor_maxed && is_horiz, |d| {
                            d.child(
                                div()
                                    .id("sql-vsplit-handle")
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .right(px(-3.0))
                                    .w(px(6.0))
                                    .cursor_col_resize()
                                    .flex()
                                    .justify_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, ev: &gpui::MouseDownEvent, _, cx| {
                                            cx.stop_propagation();
                                            if ev.click_count >= 2 {
                                                this.data.sql_vsplit_resizing = None;
                                                this.data.settings.sql_editor_width = 520.0;
                                                save_settings(&this.data.settings);
                                            } else {
                                                this.data.sql_vsplit_resizing =
                                                    Some((f32::from(ev.position.x), editor_w));
                                            }
                                            this.notify_workspace(cx);
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w(px(2.0))
                                            .h_full()
                                            .bg(if vsplit_resizing {
                                                t.accent
                                            } else {
                                                gpui::transparent_black()
                                            })
                                            .hover(|s| s.bg(t.accent)),
                                    ),
                            )
                        })
                });
                let results_pane = (maximize != SqlPaneMaximize::Editor).then(|| {
                    div()
                        .flex_1()
                        .flex()
                        .flex_col()
                        .min_h_0()
                        .min_w_0()
                        .bg(t.surface_1)
                        .children(error_banner)
                        .child(
                            div()
                                .px(px(12.0))
                                .py(px(6.0))
                                .border_b_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .flex()
                                        .p(px(2.0))
                                        .rounded(px(6.0))
                                        .bg(t.surface_2)
                                        .border_1()
                                        .border_color(t.border)
                                        .child(res_tab_btn(
                                            "sqlres-res",
                                            tf!("查询结果 ({res_count})", "Results ({res_count})"),
                                            SqlResultTab::Result,
                                        ))
                                        .when(has_tabular_result, |d| {
                                            d.child(res_tab_btn(
                                                "sqlres-chart",
                                                tr("图表", "Chart").into(),
                                                SqlResultTab::Chart,
                                            ))
                                        })
                                        .when(self.active_driver().supports_explain(), |d| d.child(res_tab_btn(
                                            "sqlres-exp",
                                            tr("执行计划", "Explain").into(),
                                            SqlResultTab::Explain,
                                        )))
                                        .child(res_tab_btn(
                                            "sqlres-msg",
                                            tr("消息日志", "Messages").into(),
                                            SqlResultTab::Messages,
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .when_some(col_summary, |d, summary| {
                                            d.child(
                                                div()
                                                    .px(px(7.0))
                                                    .py(px(2.0))
                                                    .rounded(px(4.0))
                                                    .bg(t.surface_2)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .child(summary),
                                            )
                                        })
                                        .when(has_tabular_result && ss.result_tab == SqlResultTab::Result, |d| {
                                            d.child(
                                                div()
                                                    .w(px(160.0))
                                                    .h(px(24.0))
                                                    .px(px(7.0))
                                                    .rounded(px(5.0))
                                                    .bg(t.panel_bg)
                                                    .border_1()
                                                    .border_color(if ss.result_search_query.is_empty() {
                                                        t.border
                                                    } else {
                                                        t.accent
                                                    })
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .child(hgi("search", 11.0, t.text_3))
                                                    .child(
                                                        div().flex_1().min_w_0().h_full().flex().items_center().child(
                                                            gpui_component::input::Input::new(
                                                                &self.sql_result_search_input,
                                                            )
                                                            .appearance(false)
                                                            .cleanable(true)
                                                            .px_0()
                                                            .py_0()
                                                            .h_full()
                                                            .text_size(t.fs_xs()),
                                                        ),
                                                    ),
                                            )
                                        })
                                        .when(has_tabular_result && ss.active_pinned_idx.is_none(), |d| {
                                            d.child(
                                                div()
                                                    .id("sql-pin-result-btn")
                                                    .h(px(24.0))
                                                    .px(px(8.0))
                                                    .rounded(px(5.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if let Some(ss) = this
                                                            .active_tab_mut()
                                                            .and_then(|t| t.sql_state.as_mut())
                                                        {
                                                            let sql_prev = sql_preview(
                                                                &ss.editor.read(cx).text().to_string(),
                                                            );
                                                            if let Some(res) = ss
                                                                .results
                                                                .get(ss.active_result_idx)
                                                                .or_else(|| ss.results.first())
                                                                .cloned()
                                                            {
                                                                let num = ss.pinned_results.len() + 1;
                                                                let ts = chrono::Local::now()
                                                                    .format("%H:%M:%S")
                                                                    .to_string();
                                                                ss.pinned_results.push(
                                                                    crate::ui::state::PinnedSqlResult {
                                                                        label: tf!("快照 {num}", "Pin {num}"),
                                                                        result: res,
                                                                        pinned_at: ts,
                                                                        sql_preview: sql_prev,
                                                                    },
                                                                );
                                                                if ss.pinned_results.len() > 5 {
                                                                    ss.pinned_results.remove(0);
                                                                }
                                                                this.show_toast(
                                                                    tr(
                                                                        "已固定结果快照（重跑 SQL 可对比）",
                                                                        "Result snapshot pinned",
                                                                    ),
                                                                    cx,
                                                                );
                                                                cx.notify();
                                                            }
                                                        }
                                                    }))
                                                    .child(tr("固定", "Pin")),
                                            )
                                        })
                                        .when(has_tabular_result, |d| {
                                            d.child(
                                                div()
                                                    .id("sql-copy-md-btn")
                                                    .h(px(24.0))
                                                    .px(px(8.0))
                                                    .rounded(px(5.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        if let Some(ss) = this
                                                            .active_tab()
                                                            .and_then(|t| t.sql_state.as_ref())
                                                        {
                                                            if let Some(res) = ss.active_result() {
                                                                let order = compute_sql_result_row_order(
                                                                    &res.rows,
                                                                    ss.sort_col_idx,
                                                                    ss.sort_asc,
                                                                    &ss.result_search_query,
                                                                );
                                                                let ordered_rows: Vec<Vec<Option<String>>> =
                                                                    order
                                                                        .into_iter()
                                                                        .filter_map(|ri| {
                                                                            res.rows.get(ri).map(|r| r.to_owned_vec())
                                                                        })
                                                                        .collect();
                                                                let md = format_markdown_table(
                                                                    &res.columns,
                                                                    &ordered_rows,
                                                                );
                                                                cx.write_to_clipboard(
                                                                    gpui::ClipboardItem::new_string(md),
                                                                );
                                                                let row_count = ordered_rows.len();
                                                                this.show_toast(
                                                                    tf!(
                                                                        "已复制 Markdown 表格（{row_count} 行）",
                                                                        "Copied Markdown table ({row_count} rows)"
                                                                    ),
                                                                    cx,
                                                                );
                                                            }
                                                        }
                                                    }))
                                                    .child(hgi("copy", 11.0, t.text_2))
                                                    .child("Markdown"),
                                            )
                                        })
                                        .when(has_result, |d| {
                                            d.child(
                                                div()
                                                    .id("sql-export-result-btn")
                                                    .h(px(24.0))
                                                    .px(px(8.0))
                                                    .rounded(px(5.0))
                                                    .bg(t.surface_2)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_size(t.fs_xs())
                                                    .text_color(t.text_2)
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(4.0))
                                                    .cursor_pointer()
                                                    .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                    .on_click(cx.listener(|this, _, _, cx| {
                                                        this.open_export_modal(
                                                            crate::ui::state::ExportTarget::SqlResult,
                                                            cx,
                                                        );
                                                    }))
                                                    .child(hgi("download", 11.0, t.text_2))
                                                    .child(tr("导出结果", "Export")),
                                            )
                                        })
                                        .child(
                                            div()
                                                .id("sql-max-results-btn")
                                                .h(px(24.0))
                                                .px(px(7.0))
                                                .rounded(px(5.0))
                                                .bg(if maximize == SqlPaneMaximize::Results {
                                                    t.accent_soft
                                                } else {
                                                    t.surface_2
                                                })
                                                .border_1()
                                                .border_color(if maximize == SqlPaneMaximize::Results {
                                                    t.accent
                                                } else {
                                                    t.border
                                                })
                                                .text_size(t.fs_xs())
                                                .text_color(if maximize == SqlPaneMaximize::Results {
                                                    t.accent
                                                } else {
                                                    t.text_2
                                                })
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_3).text_color(t.text_1))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toggle_sql_pane_maximize(
                                                        SqlPaneMaximize::Results,
                                                        cx,
                                                    );
                                                }))
                                                .child(if maximize == SqlPaneMaximize::Results {
                                                    tr("还原", "Restore")
                                                } else {
                                                    tr("放大结果", "Max")
                                                }),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .text_color(if is_loading { t.accent } else { t.green })
                                                .child(timing_text),
                                        ),
                                ),
                        )
                        .child(result_body)
                });
                div()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .when(is_horiz, |d| d.flex_row())
                    .when(!is_horiz, |d| d.flex_col())
                    .children(editor_pane)
                    .children(results_pane)
            })
            .into_any_element()
    }
}

