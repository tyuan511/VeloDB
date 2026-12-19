use super::*;

impl VeloDbApp {
    pub fn render_staged_bar(&self, t: &VeloTheme, cx: &mut Context<Self>) -> AnyElement {
        let count = self.data.staged_changes.len();
        if count == 0 {
            return div().into_any_element();
        }
        let in_flight = self.staged_commit_in_flight;
        let (summary_text, detail_text, locate_label) =
            format_staged_bar_labels(&self.data.staged_changes);
        let active_kind = self.active_tab().map(|tab| tab.kind);
        let drawer_open = self.data.drawer_open
            && matches!(active_kind, Some(crate::ui::state::TabKind::Table | crate::ui::state::TabKind::Sql));
        let inspector_w = self.data.settings.inspector_width.clamp(260.0, 900.0);

        div()
            .id("staged-changes-bar")
            .w_full()
            .h(px(40.0))
            .flex_shrink_0()
            .bg(t.panel_bg)
            .border_t_1()
            .border_color(with_alpha(t.amber, 0.45))
            .pl(px(12.0))
            .pr(px(if drawer_open { inspector_w + 12.0 } else { 12.0 }))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .min_w_0()
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.amber)
                            .child(summary_text),
                    )
                    .when(!detail_text.is_empty(), |d| {
                        d.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .px(px(7.0))
                                .py(px(2.0))
                                .rounded(px(4.0))
                                .bg(t.surface_2)
                                .text_size(t.fs_xs())
                                .text_color(t.text_2)
                                .child(detail_text),
                        )
                    })
                    .child(
                        div()
                            .id("locate-staged-btn")
                            .h(t.control_h())
                            .px(px(9.0))
                            .rounded(px(6.0))
                            .bg(t.accent_soft)
                            .border_1()
                            .border_color(with_alpha(t.accent, 0.35))
                            .text_color(t.accent)
                            .text_size(t.fs_sm())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.border_color(t.accent))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.locate_next_staged_change(window, cx);
                            }))
                            .child(hgi("search", 12.0, t.accent))
                            .child(locate_label),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(8.0))
                    .child(if in_flight {
                        self.toolbar_btn_disabled("preview-sql-btn", tr("预览 SQL", "Preview SQL"), t)
                    } else {
                        self.toolbar_btn(
                            "preview-sql-btn",
                            tr("预览 SQL", "Preview SQL"),
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.commit_inline_cell_edit(window, cx);
                                this.data.active_modal = ActiveModal::PreviewSql;
                                cx.notify();
                            }),
                        )
                    })
                    .child(if in_flight {
                        self.toolbar_btn_disabled("discard-staged-btn", tr("丢弃", "Discard"), t)
                    } else {
                        self.toolbar_btn(
                            "discard-staged-btn",
                            tr("丢弃", "Discard"),
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.discard_staged_changes(cx);
                            }),
                        )
                    })
                    .child(
                        div()
                            .id("commit-staged-btn")
                            .h(t.control_h())
                            .px(px(12.0))
                            .rounded(px(6.0))
                            .bg(t.green_solid())
                            .text_color(gpui::white())
                            .text_size(t.fs_md())
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(in_flight, |d| d.opacity(0.75).cursor_default())
                            .when(!in_flight, |d| {
                                d.cursor_pointer().hover(|s| s.opacity(0.9))
                            })
                            .when(in_flight, |d| d.children(self.staged_commit_spinner.clone()))
                            .when(!in_flight, |d| {
                                d.on_click(cx.listener(|this, _, window, cx| {
                                    this.commit_inline_cell_edit(window, cx);
                                    let is_prod = this
                                        .data
                                        .active_conn
                                        .as_ref()
                                        .map(|c| c.env == "prod")
                                        .unwrap_or(false);
                                    if this.data.settings.safe_mode && is_prod {
                                        this.data.active_modal = ActiveModal::PreviewSql;
                                        cx.notify();
                                    } else {
                                        this.commit_staged_changes(cx);
                                    }
                                }))
                            })
                            .child(if in_flight {
                                tr("提交中…", "Committing…")
                            } else {
                                tr("提交修改", "Commit")
                            }),
                    ),
            )
            .into_any_element()
    }

    pub fn render_header_context_menu(
        &self,
        t: &VeloTheme,
        window: &gpui::Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let hm = &self.data.header_ctx_menu;
        let col_idx = hm.col_idx;
        let col_name = hm.col_name.clone();
        let is_sql_driver = !self.active_driver().uses_json();
        let is_sorted = self
            .active_tab()
            .and_then(|tab| tab.table_state.as_ref())
            .is_some_and(|ts| ts.sort_col.as_deref() == Some(col_name.as_str()));
        let vp = window.viewport_size();
        let max_x = (f32::from(vp.width) - 208.0).max(8.0);
        let max_y = (f32::from(vp.height) - 270.0).max(8.0);

        let item = |id: &'static str,
                    label: &'static str,
                    on_click: Box<dyn Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App)>| {
            div()
                .id(id)
                .px(px(10.0))
                .py(px(5.0))
                .rounded(px(5.0))
                .text_size(t.fs_md())
                .text_color(t.text_1)
                .cursor_pointer()
                .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                .on_click(on_click)
                .child(label)
        };

        let col_asc = col_name.clone();
        let col_desc = col_name.clone();
        let col_filter = col_name.clone();
        let col_fit = col_name.clone();
        let col_reset = col_name.clone();
        let col_hide = col_name.clone();
        let col_copy = col_name.clone();

        div()
            .id("header-ctx-menu")
            .absolute()
            .left(px(hm.x.clamp(8.0, max_x)))
            .top(px(hm.y.clamp(8.0, max_y)))
            .w(px(196.0))
            .p(px(5.0))
            .rounded(px(14.0))
            .bg(t.popover_bg())
            .border_1()
            .border_color(t.glass_rim_strong())
            .shadow(t.glass_shadow())
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(item(
                "hctx-sort-asc",
                tr("升序排列 (ASC ↑)", "Sort ASC ↑"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.sort_col = Some(col_asc.clone());
                        ts.sort_asc = true;
                        ts.page = 0;
                    }
                    this.query_active_table(cx);
                })),
            ))
            .child(item(
                "hctx-sort-desc",
                tr("降序排列 (DESC ↓)", "Sort DESC ↓"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.sort_col = Some(col_desc.clone());
                        ts.sort_asc = false;
                        ts.page = 0;
                    }
                    this.query_active_table(cx);
                })),
            ))
            .when(is_sorted, |d| {
                d.child(item(
                    "hctx-sort-clear",
                    tr("清除排序", "Clear Sort"),
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.data.header_ctx_menu.open = false;
                        if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                        {
                            ts.sort_col = None;
                            ts.page = 0;
                        }
                        this.query_active_table(cx);
                    })),
                ))
            })
            .when(is_sql_driver, |d| {
                d.child(div().h(px(1.0)).bg(t.border).my(px(4.0))).child(item(
                    "hctx-filter-col",
                    tr("筛选此列…", "Filter Column…"),
                    Box::new(cx.listener(move |this, _, window, cx| {
                        this.data.header_ctx_menu.open = false;
                        this.add_filter_condition_for_column(col_filter.clone(), window, cx);
                    })),
                ))
            })
            .child(div().h(px(1.0)).bg(t.border).my(px(4.0)))
            .child(item(
                "hctx-autofit",
                tr("自动适配列宽", "Auto-fit Width"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        if let Some(col) = ts.columns.get(col_idx) {
                            let w = compute_auto_fit_col_width(
                                &col.name,
                                &col.data_type,
                                &ts.rows,
                                col_idx,
                            );
                            ts.col_widths.insert(col_fit.clone(), w);
                        }
                    }
                    cx.notify();
                })),
            ))
            .child(item(
                "hctx-reset-width",
                tr("重置列宽", "Reset Width"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        ts.col_widths.remove(&col_reset);
                    }
                    cx.notify();
                })),
            ))
            .child(item(
                "hctx-hide-col",
                tr("隐藏此列", "Hide Column"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    if let Some(ts) = this.active_tab_mut().and_then(|t| t.table_state.as_mut()) {
                        let visible_count = ts
                            .columns
                            .iter()
                            .filter(|c| !ts.hidden_cols.contains(&c.name))
                            .count();
                        if visible_count <= 1 {
                            this.show_toast(
                                tr("至少保留一列显示", "At least one column must stay visible"),
                                cx,
                            );
                            return;
                        }
                        ts.hidden_cols.insert(col_hide.clone());
                        if ts
                            .columns
                            .get(ts.selected_col_idx)
                            .is_some_and(|c| ts.hidden_cols.contains(&c.name))
                        {
                            if let Some(first_vis) = ts
                                .columns
                                .iter()
                                .position(|c| !ts.hidden_cols.contains(&c.name))
                            {
                                ts.selected_col_idx = first_vis;
                            }
                            ts.editing_cell = None;
                        }
                        this.show_toast(
                            tf!(
                                "已隐藏列 {col_hide}（可在「列显示」中恢复）",
                                "Hidden column {col_hide} (restore in Columns)"
                            ),
                            cx,
                        );
                    }
                })),
            ))
            .child(item(
                "hctx-copy-col-name",
                tr("复制列名", "Copy Column Name"),
                Box::new(cx.listener(move |this, _, _, cx| {
                    this.data.header_ctx_menu.open = false;
                    cx.write_to_clipboard(gpui::ClipboardItem::new_string(col_copy.clone()));
                    this.show_toast(
                        tf!("已复制列名 {col_copy}", "Copied column name {col_copy}"),
                        cx,
                    );
                })),
            ))
            .into_any_element()
    }

}
