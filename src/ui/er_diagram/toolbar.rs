use super::*;

impl VeloDbApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_er_toolbar(
        &self,
        st: &ErDiagramState,
        query: &str,
        selected: Option<usize>,
        picker_open: bool,
        picker_options: &[usize],
        picker_hi: usize,
        edge_count_by_node: &[usize],
        multi_schema: bool,
        only_related: bool,
        visible_tbl_count: usize,
        visible_edge_count: usize,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let toolbar_btn = |id: &'static str, label: String, active: bool| er_toolbar_btn(id, label, active, t);
        let selected_trigger_label = selected
            .and_then(|idx| st.nodes.get(idx))
            .map(|n| {
                if multi_schema && !n.schema.is_empty() {
                    format!("{}.{}", n.schema, n.table)
                } else {
                    n.table.clone()
                }
            });
        let has_selected_trigger = selected_trigger_label.is_some();

        let table_picker = div()
            .relative()
            .w(px(230.0))
            .child(
                div()
                    .id("er-table-picker-trigger")
                    .h(px(26.0))
                    .px(px(8.0))
                    .rounded(px(5.0))
                    .bg(t.panel_bg)
                    .border_1()
                    .border_color(if picker_open { t.accent } else { t.border })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.border_strong))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            if this.data.open_dropdown == Some(ER_TABLE_PICKER_ID) {
                                this.data.open_dropdown = None;
                                this.focus_handle.focus(window, cx);
                            } else {
                                this.data.open_dropdown = Some(ER_TABLE_PICKER_ID);
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    st.picker_highlight = 0;
                                    let search_inp = st.search_input.clone();
                                    search_inp.update(cx, |s, cx| s.set_value("", window, cx));
                                    search_inp.focus_handle(cx).focus(window, cx);
                                }
                            }
                            cx.notify();
                        }),
                    )
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(hgi(
                                "search",
                                12.0,
                                if picker_open || has_selected_trigger {
                                    t.accent
                                } else {
                                    t.text_3
                                },
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(t.fs_xs())
                                    .text_color(if has_selected_trigger {
                                        t.text_1
                                    } else {
                                        t.text_3
                                    })
                                    .child(selected_trigger_label.unwrap_or_else(|| {
                                        tr("定位数据表…", "Jump to table…").to_string()
                                    })),
                            ),
                    )
                    .child(hgi("arrow-down", 11.0, t.text_3)),
            )
            .when(picker_open, |d| {
                let query_empty = query.trim().is_empty();
                d.child(
                    deferred(
                        div()
                            .id("er-table-picker-menu")
                            .absolute()
                            .top(px(30.0))
                            .left_0()
                            .w(px(280.0))
                            .occlude()
                            .rounded(px(8.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .px(px(8.0))
                                    .py(px(6.0))
                                    .border_b_1()
                                    .border_color(t.border)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(hgi("search", 12.0, t.text_3))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            Input::new(&st.search_input)
                                                .appearance(false)
                                                .cleanable(true)
                                                .px_0()
                                                .py_0()
                                                .h(px(22.0))
                                                .text_size(t.fs_sm()),
                                        ),
                                    )
                                    .when(!query_empty, |d| {
                                        let opt_count = picker_options.len();
                                        d.child(
                                            div()
                                                .flex_shrink_0()
                                                .text_size(px(10.5))
                                                .text_color(t.text_3)
                                                .child(tf!("{opt_count} 项", "{opt_count} items")),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .id("er-table-picker-scroll")
                                    .max_h(px(280.0))
                                    .overflow_y_scrollbar()
                                    .p(px(4.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .when(picker_options.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .px(px(8.0))
                                                .py(px(14.0))
                                                .text_center()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(tr("没有匹配的数据表", "No matching tables")),
                                        )
                                    })
                                    .children(picker_options.iter().enumerate().map(
                                        |(opt_idx, &node_idx)| {
                                            let node = &st.nodes[node_idx];
                                            let is_sel = selected == Some(node_idx);
                                            let is_hi = opt_idx == picker_hi;
                                            let label = if multi_schema && !node.schema.is_empty() {
                                                format!("{}.{}", node.schema, node.table)
                                            } else {
                                                node.table.clone()
                                            };
                                            let rel_cnt = edge_count_by_node
                                                .get(node_idx)
                                                .copied()
                                                .unwrap_or(0);
                                            let col_cnt = node.columns.len();
                                            let meta = if rel_cnt > 0 {
                                                tf!(
                                                    "{col_cnt} 列 · {rel_cnt} 关联",
                                                    "{col_cnt} cols · {rel_cnt} rels"
                                                )
                                            } else {
                                                tf!("{col_cnt} 列", "{col_cnt} cols")
                                            };
                                            div()
                                                .id(("er-picker-opt", opt_idx))
                                                .px(px(8.0))
                                                .py(px(5.0))
                                                .rounded(px(5.0))
                                                .bg(if is_hi {
                                                    t.surface_2
                                                } else if is_sel {
                                                    t.accent_soft
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap(px(8.0))
                                                .cursor_pointer()
                                                .hover(|s| s.bg(t.surface_2))
                                                .on_click(cx.listener(
                                                    move |this, _, window, cx| {
                                                        cx.stop_propagation();
                                                        this.select_er_picker_node(
                                                            node_idx, window, cx,
                                                        );
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .child(hgi(
                                                            "table",
                                                            12.0,
                                                            if is_sel {
                                                                t.accent
                                                            } else {
                                                                t.text_3
                                                            },
                                                        ))
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(t.fs_xs())
                                                                .font_weight(if is_sel {
                                                                    gpui::FontWeight::SEMIBOLD
                                                                } else {
                                                                    gpui::FontWeight::NORMAL
                                                                })
                                                                .text_color(if is_sel {
                                                                    t.accent
                                                                } else {
                                                                    t.text_1
                                                                })
                                                                .child(label),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_size(px(10.5))
                                                        .text_color(t.text_3)
                                                        .child(meta),
                                                )
                                        },
                                    )),
                            ),
                    )
                    .with_priority(1),
                )
            });

        let toolbar = div()
            .px(px(12.0))
            .py(px(8.0))
            .border_b_1()
            .border_color(t.border)
            .bg(t.surface_1)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(table_picker)
                    .child(
                        checkbox_control(
                            "er-only-related",
                            tr("仅看有关联的表", "Related Only"),
                            only_related,
                            t,
                            cx.listener(|this, &checked, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    st.only_related = checked;
                                }
                                this.frame_er_diagram_readable(cx);
                            }),
                        )
                        .h(px(26.0))
                        .px(px(6.0))
                        .text_size(t.fs_xs()),
                    )
                    .child(
                        checkbox_control(
                            "er-infer-logical-fk",
                            tr("推断同名逻辑外键", "Infer Logical FKs"),
                            st.infer_logical_fks,
                            t,
                            cx.listener(|this, &checked, _, cx| {
                                let should_relayout = if let Some(st) =
                                    this.er_diagram_state.as_mut()
                                {
                                    st.infer_logical_fks = checked;
                                    st.edges.retain(|e| !e.inferred);
                                    if checked {
                                        let extra = infer_logical_edges(&st.nodes, &st.edges);
                                        st.edges.extend(extra);
                                    }
                                    st.route_rev = st.route_rev.wrapping_add(1);
                                    if !st.has_custom_layout {
                                        let edges = st.edges.clone();
                                        layout_er_graph(&mut st.nodes, &edges);
                                        true
                                    } else {
                                        false
                                    }
                                } else {
                                    false
                                };
                                if should_relayout {
                                    this.frame_er_diagram_readable(cx);
                                } else {
                                    cx.notify();
                                }
                            }),
                        )
                        .h(px(26.0))
                        .px(px(6.0))
                        .text_size(t.fs_xs()),
                    )
                    .child(
                        div()
                            .px(px(7.0))
                            .py(px(2.0))
                            .rounded(px(4.0))
                            .bg(t.surface_2)
                            .text_size(t.fs_xs())
                            .text_color(t.text_2)
                            .child(if st.loading {
                                let loaded = st.loaded_count;
                                let total = st.total_count;
                                tf!(
                                    "正在加载表结构 {loaded} / {total}…",
                                    "Loading schemas {loaded} / {total}…"
                                )
                            } else {
                                let tbl_cnt = visible_tbl_count;
                                tf!(
                                    "{tbl_cnt} 张表 · {visible_edge_count} 条关系",
                                    "{tbl_cnt} tables · {visible_edge_count} relations"
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .child(
                        toolbar_btn("er-relayout", tr("自动排版", "Auto Layout").into(), false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(st) = this.er_diagram_state.as_mut() {
                                    let edges = st.edges.clone();
                                    layout_er_graph(&mut st.nodes, &edges);
                                    st.has_custom_layout = false;
                                    st.route_rev = st.route_rev.wrapping_add(1);
                                }
                                this.persist_er_layout();
                                let fit_whole = this.frame_er_diagram_readable(cx);
                                if !fit_whole {
                                    this.show_toast(
                                        tr(
                                            "已按拓扑关系重新排版并保持可读比例（按 0 或「适应画布」查看全局）",
                                            "Re-laid out by topology at readable zoom (press 0 or click Fit View to see all)",
                                        ),
                                        cx,
                                    );
                                }
                            })),
                    )
                    .child(
                        toolbar_btn("er-export-svg", tr("导出 SVG", "Export SVG").into(), false)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let Some(st) = this.er_diagram_state.as_ref() else {
                                    return;
                                };
                                let svg = export_svg_er(&st.nodes, &st.edges);
                                let db_name = if this.data.current_db.is_empty() {
                                    "er_diagram".to_string()
                                } else {
                                    format!("{}_er.svg", this.data.current_db)
                                };
                                let start_dir = dirs::download_dir()
                                    .or_else(dirs::home_dir)
                                    .unwrap_or_else(|| std::path::PathBuf::from("."));
                                let picker = cx.prompt_for_new_path(&start_dir, Some(&db_name));
                                cx.spawn(async move |this, cx| {
                                    if let Ok(Ok(Some(path))) = picker.await {
                                        let write_res = std::fs::write(&path, svg.as_bytes());
                                        let _ = this.update(cx, |app, cx| match write_res {
                                            Ok(_) => {
                                                let p = path.display();
                                                app.show_toast(
                                                    tf!(
                                                        "已导出 ER 矢量图到 {p}",
                                                        "Exported ER SVG to {p}"
                                                    ),
                                                    cx,
                                                );
                                            }
                                            Err(e) => app.show_toast(
                                                tf!("导出 SVG 失败：{e}", "Failed to export SVG: {e}"),
                                                cx,
                                            ),
                                        });
                                    }
                                })
                                .detach();
                            })),
                    )
                    .child(
                        toolbar_btn(
                            "er-copy-mermaid",
                            tr("复制 Mermaid", "Copy Mermaid").into(),
                            false,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(st) = this.er_diagram_state.as_ref() {
                                let md = export_mermaid_er(&st.nodes, &st.edges);
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(md));
                                this.show_toast(
                                    tr("已复制 Mermaid ER 图代码", "Mermaid ER diagram copied"),
                                    cx,
                                );
                            }
                        })),
                    )
                    .child(
                        toolbar_btn("er-refresh", tr("刷新", "Refresh").into(), false).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.refresh_er_diagram(cx);
                            }),
                        ),
                    ),
            );
        toolbar.into_any_element()
    }
}
