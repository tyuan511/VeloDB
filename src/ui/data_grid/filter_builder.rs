use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn render_filter_builder(
        &self,
        ts: &TableTabState,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let col_search = self.columns_search_input.read(cx).value();
        let all_cols = ts.columns.clone();
        let cond_count = ts.filter_conditions.len();
        let match_all = ts.filter_match_all;

        div()
            .px(px(12.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(ts.filter_conditions.iter().enumerate().map(|(idx, cond)| {
                let col_open = ts.filter_dropdown == Some((idx, true));
                let op_open = ts.filter_dropdown == Some((idx, false));
                let needs_val = cond.op.needs_value();
                let current_col = cond.column.clone();
                let filtered_cols: Vec<String> = if col_open {
                    let mut cols: Vec<(u8, String)> = all_cols
                        .iter()
                        .filter(|c| {
                            matches_search_query("", &c.name, &col_search)
                                || matches_search_query("", &c.data_type, &col_search)
                        })
                        .map(|c| (search_match_rank("", &c.name, &col_search), c.name.clone()))
                        .collect();
                    // Exact column matches first; stable sort keeps grid order otherwise.
                    if !col_search.trim().is_empty() {
                        cols.sort_by_key(|(rank, _)| *rank);
                    }
                    cols.into_iter().map(|(_, name)| name).collect()
                } else {
                    Vec::new()
                };

                div()
                    .id(("fb-row", idx))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        checkbox_only(
                            ("fb-en", idx),
                            {
                                let n = idx + 1;
                                tf!("启用第 {n} 条筛选条件", "Enable filter condition {n}")
                            },
                            cond.enabled,
                            t,
                            cx.listener(move |this, &checked, _, cx| {
                                if let Some(ts) =
                                    this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                                {
                                    if let Some(c) = ts.filter_conditions.get_mut(idx) {
                                        c.enabled = checked;
                                    }
                                }
                                cx.notify();
                            }),
                        )
                        .w(px(22.0))
                        .h(px(26.0)),
                    )
                    // Column searchable picker
                    .child(
                        div()
                            .relative()
                            .w(px(180.0))
                            .child(
                                div()
                                    .id(("fb-col-btn", idx))
                                    .w_full()
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(px(5.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(if col_open { t.accent } else { t.border })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.0))
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_1)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.border_strong))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            let opening = this
                                                .active_tab()
                                                .and_then(|t| t.table_state.as_ref())
                                                .and_then(|ts| ts.filter_dropdown)
                                                != Some((idx, true));
                                            if let Some(ts) = this
                                                .active_tab_mut()
                                                .and_then(|t| t.table_state.as_mut())
                                            {
                                                ts.filter_dropdown =
                                                    opening.then_some((idx, true));
                                            }
                                            if opening {
                                                this.columns_search_input.update(cx, |s, cx| {
                                                    s.set_value("", window, cx)
                                                });
                                                this.columns_search_input
                                                    .focus_handle(cx)
                                                    .focus(window, cx);
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .child(if current_col.is_empty() {
                                                tr("选择列", "Select column").to_string()
                                            } else {
                                                current_col.clone()
                                            }),
                                    )
                                    .child(hgi("arrow-down", 11.0, t.text_3)),
                            )
                            .when(col_open, |d| {
                                d.child(
                                    deferred(
                                        div()
                                            .id(("fb-col-menu", idx))
                                            .absolute()
                                            .top(px(30.0))
                                            .left_0()
                                            .w(px(220.0))
                                            .occlude()
                                            .rounded(px(8.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .shadow_lg()
                                            .flex()
                                            .flex_col()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                div()
                                                    .px(px(8.0))
                                                    .py(px(5.0))
                                                    .border_b_1()
                                                    .border_color(t.border)
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(5.0))
                                                    .child(hgi("search", 12.0, t.text_3))
                                                    .child(
                                                        div().flex_1().min_w_0().child(
                                                            Input::new(&self.columns_search_input)
                                                                .appearance(false)
                                                                .cleanable(true)
                                                                .px_0()
                                                                .py_0()
                                                                .h(px(22.0))
                                                                .text_size(t.fs_sm()),
                                                        ),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(("fb-col-scroll", idx))
                                                    .max_h(px(220.0))
                                                    .overflow_y_scrollbar()
                                                    .p(px(4.0))
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .when(filtered_cols.is_empty(), |d| {
                                                        d.child(
                                                            div()
                                                                .py(px(10.0))
                                                                .text_center()
                                                                .text_size(t.fs_xs())
                                                                .text_color(t.text_3)
                                                                .child(tr("没有匹配的列", "No matching columns")),
                                                        )
                                                    })
                                                    .children(
                                                        filtered_cols.into_iter().enumerate().map(
                                                            |(ci, col_name)| {
                                                                let active =
                                                                    col_name == current_col;
                                                                let picked = col_name.clone();
                                                                div()
                                                                    .id((
                                                                        "fb-col-opt",
                                                                        idx * 1000 + ci,
                                                                    ))
                                                                    .px(px(8.0))
                                                                    .py(px(5.0))
                                                                    .rounded(px(5.0))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_between()
                                                                    .text_size(t.fs_sm())
                                                                    .cursor_pointer()
                                                                    .bg(if active {
                                                                        t.accent_soft
                                                                    } else {
                                                                        gpui::transparent_black()
                                                                    })
                                                                    .text_color(if active {
                                                                        t.accent
                                                                    } else {
                                                                        t.text_1
                                                                    })
                                                                    .hover(|s| s.bg(t.surface_2))
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                cx.stop_propagation(
                                                                                );
                                                                                if let Some(ts) = this
                                                                                    .active_tab_mut(
                                                                                    )
                                                                                    .and_then(|t| {
                                                                                        t.table_state
                                                                                            .as_mut()
                                                                                    })
                                                                                {
                                                                                    if let Some(c) =
                                                                                        ts.filter_conditions
                                                                                            .get_mut(idx)
                                                                                    {
                                                                                        c.column = picked.clone();
                                                                                    }
                                                                                    ts.filter_dropdown = None;
                                                                                }
                                                                                cx.notify();
                                                                            },
                                                                        ),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .min_w_0()
                                                                            .truncate()
                                                                            .child(col_name),
                                                                    )
                                                                    .when(active, |d| {
                                                                        d.child(
                                                                            div()
                                                                                .text_size(t.fs_xs())
                                                                                .child("✓"),
                                                                        )
                                                                    })
                                                            },
                                                        ),
                                                    ),
                                            ),
                                    )
                                    .with_priority(20),
                                )
                            }),
                    )
                    // Operator dropdown
                    .child(
                        div()
                            .relative()
                            .w(px(110.0))
                            .child(
                                div()
                                    .id(("fb-op-btn", idx))
                                    .w_full()
                                    .h(px(26.0))
                                    .px(px(8.0))
                                    .rounded(px(5.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(if op_open { t.accent } else { t.border })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(4.0))
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_1)
                                    .cursor_pointer()
                                    .hover(|s| s.border_color(t.border_strong))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            cx.stop_propagation();
                                            if let Some(ts) = this
                                                .active_tab_mut()
                                                .and_then(|t| t.table_state.as_mut())
                                            {
                                                ts.filter_dropdown =
                                                    if ts.filter_dropdown == Some((idx, false)) {
                                                        None
                                                    } else {
                                                        Some((idx, false))
                                                    };
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(cond.op.label())
                                    .child(hgi("arrow-down", 11.0, t.text_3)),
                            )
                            .when(op_open, |d| {
                                d.child(
                                    deferred(
                                        div()
                                            .id(("fb-op-menu", idx))
                                            .absolute()
                                            .top(px(30.0))
                                            .left_0()
                                            .w(px(136.0))
                                            .occlude()
                                            .rounded(px(8.0))
                                            .bg(t.panel_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .shadow_lg()
                                            .p(px(4.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(2.0))
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .children(FilterOp::ALL.iter().enumerate().map(
                                                |(oi, &op)| {
                                                    let active = cond.op == op;
                                                    div()
                                                        .id(("fb-op-opt", idx * 100 + oi))
                                                        .px(px(8.0))
                                                        .py(px(5.0))
                                                        .rounded(px(5.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .text_size(t.fs_sm())
                                                        .cursor_pointer()
                                                        .bg(if active {
                                                            t.accent_soft
                                                        } else {
                                                            gpui::transparent_black()
                                                        })
                                                        .text_color(if active {
                                                            t.accent
                                                        } else {
                                                            t.text_1
                                                        })
                                                        .hover(|s| s.bg(t.surface_2))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |this, _, _, cx| {
                                                                cx.stop_propagation();
                                                                if let Some(ts) = this
                                                                    .active_tab_mut()
                                                                    .and_then(|t| {
                                                                        t.table_state.as_mut()
                                                                    })
                                                                {
                                                                    if let Some(c) = ts
                                                                        .filter_conditions
                                                                        .get_mut(idx)
                                                                    {
                                                                        c.op = op;
                                                                    }
                                                                    ts.filter_dropdown = None;
                                                                }
                                                                cx.notify();
                                                            }),
                                                        )
                                                        .child(op.label())
                                                        .when(active, |d| {
                                                            d.child(
                                                                div()
                                                                    .text_size(t.fs_xs())
                                                                    .child("✓"),
                                                            )
                                                        })
                                                },
                                            )),
                                    )
                                    .with_priority(20),
                                )
                            }),
                    )
                    // Value input
                    .when(needs_val, |row| {
                        row.child(
                            div()
                                .flex_1()
                                .h(px(26.0))
                                .px(px(8.0))
                                .rounded(px(5.0))
                                .bg(t.panel_bg)
                                .border_1()
                                .border_color(t.border)
                                .flex()
                                .items_center()
                                .child(
                                    div().flex_1().min_w_0().child(
                                        Input::new(&cond.value_input)
                                            .appearance(false)
                                            .cleanable(true)
                                            .px_0()
                                            .py_0()
                                            .h(px(22.0))
                                            .text_size(t.fs_sm()),
                                    ),
                                ),
                        )
                    })
                    .when(!needs_val, |row| {
                        row.child(
                            div()
                                .flex_1()
                                .text_size(t.fs_xs())
                                .text_color(t.text_3)
                                .child(tr("无需输入值", "No value needed")),
                        )
                    })
                    // Remove row
                    .child(
                        div()
                            .id(("fb-del", idx))
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(5.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|s| s.bg(t.red_soft))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let Some(ts) =
                                    this.active_tab_mut().and_then(|t| t.table_state.as_mut())
                                {
                                    if idx < ts.filter_conditions.len() {
                                        ts.filter_conditions.remove(idx);
                                    }
                                    ts.filter_dropdown = None;
                                }
                                cx.notify();
                            }))
                            .child(hgi("cancel", 11.0, t.text_3)),
                    )
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("fb-add-row")
                                    .px(px(8.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(t.panel_bg)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_1)
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.add_filter_condition(window, cx);
                                    }))
                                    .child(tr("+ 添加条件", "+ Add Rule")),
                            )
                            .when(cond_count >= 2, |d| {
                                d.child(
                                    div()
                                        .id("fb-logic-toggle")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_2)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            if let Some(ts) = this
                                                .active_tab_mut()
                                                .and_then(|t| t.table_state.as_mut())
                                            {
                                                ts.filter_match_all = !ts.filter_match_all;
                                            }
                                            cx.notify();
                                        }))
                                        .child(if match_all {
                                            tr("逻辑：AND（全部满足）", "Match: ALL (AND)")
                                        } else {
                                            tr("逻辑：OR（满足任一）", "Match: ANY (OR)")
                                        }),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(cond_count > 0, |d| {
                                d.child(
                                    div()
                                        .id("fb-clear")
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(5.0))
                                        .bg(t.panel_bg)
                                        .border_1()
                                        .border_color(t.border)
                                        .text_size(t.fs_xs())
                                        .text_color(t.text_2)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.surface_2).text_color(t.text_1))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            if let Some(ts) = this
                                                .active_tab_mut()
                                                .and_then(|t| t.table_state.as_mut())
                                            {
                                                ts.filter_conditions.clear();
                                                ts.filter_dropdown = None;
                                            }
                                            this.where_input
                                                .update(cx, |s, cx| s.set_value("", window, cx));
                                            this.apply_table_filter(String::new(), cx);
                                        }))
                                        .child(tr("清空", "Clear")),
                                )
                            })
                            .child(
                                div()
                                    .id("fb-apply")
                                    .px(px(10.0))
                                    .py(px(3.0))
                                    .rounded(px(5.0))
                                    .bg(t.accent)
                                    .text_size(t.fs_xs())
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(gpui::white())
                                    .cursor_pointer()
                                    .hover(|s| s.opacity(0.88))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.apply_filter_builder(window, cx);
                                    }))
                                    .child(tr("应用条件", "Apply")),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub(in crate::ui) fn toolbar_btn(
        &self,
        id: &'static str,
        label: &'static str,
        t: &VeloTheme,
        on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
    ) -> AnyElement {
        self.toolbar_btn_base(id, label, t)
            .cursor_pointer()
            .hover(|s| s.bg(t.surface_3).border_color(t.border_strong))
            .on_click(on_click)
            .into_any_element()
    }

    /// Same look as [`Self::toolbar_btn`] but inert, for actions that must wait on a running task.
    pub(in crate::ui) fn toolbar_btn_disabled(
        &self,
        id: &'static str,
        label: &'static str,
        t: &VeloTheme,
    ) -> AnyElement {
        self.toolbar_btn_base(id, label, t)
            .cursor_default()
            .opacity(0.45)
            .into_any_element()
    }

    fn toolbar_btn_base(
        &self,
        id: &'static str,
        label: &'static str,
        t: &VeloTheme,
    ) -> gpui::Stateful<gpui::Div> {
        div()
            .id(id)
            .h(t.control_h())
            .px(px(10.0))
            .rounded(px(6.0))
            .bg(t.surface_2)
            .border_1()
            .border_color(t.border)
            .text_color(t.text_1)
            .text_size(t.fs_md())
            .font_weight(gpui::FontWeight::MEDIUM)
            .flex()
            .items_center()
            .child(label)
    }

}
