use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn render_redis_sidebar_body(
        &self,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rb = &self.redis_browser;
        let query = self.data.sidebar_filter.trim().to_ascii_lowercase();
        let rank_query = self.data.sidebar_filter.trim().to_string();

        let mut type_counts: BTreeMap<String, usize> = BTreeMap::new();
        for item in &rb.keys {
            *type_counts.entry(item.key_type.clone()).or_insert(0) += 1;
        }
        let total_loaded = rb.keys.len();
        let mut filtered_keys: Vec<RedisKeyItem> = rb
            .keys
            .iter()
            .filter(|k| {
                let type_ok = rb
                    .type_filter
                    .as_deref()
                    .is_none_or(|tf| k.key_type == tf);
                let text_ok = query.is_empty()
                    || k.key.to_ascii_lowercase().contains(&query)
                    || k.key_type.contains(&query);
                type_ok && text_ok
            })
            .cloned()
            .collect();
        // Keys matching the name exactly / by prefix surface first.
        if !rank_query.is_empty() {
            filtered_keys.sort_by_key(|k| search_match_rank("", &k.key, &rank_query));
        }

        let current_type_label = match rb.type_filter.as_deref() {
            None => tf!("全部类型 ({total_loaded})", "All Types ({total_loaded})"),
            Some(ty) => {
                let cnt = type_counts.get(ty).copied().unwrap_or(0);
                format!("{} ({cnt})", ty.to_ascii_uppercase())
            }
        };
        let mut type_options: Vec<(Option<String>, String, usize)> = vec![(
            None,
            tr("全部类型", "All Types").to_string(),
            total_loaded,
        )];
        for (ty, cnt) in &type_counts {
            type_options.push((Some(ty.clone()), ty.to_ascii_uppercase(), *cnt));
        }

        let filtered_count = filtered_keys.len();
        let tree_nodes = Rc::new(if rb.tree_mode {
            build_redis_key_tree(&filtered_keys, &rb.collapsed_prefixes)
        } else {
            filtered_keys
                .into_iter()
                .map(|item| RedisTreeRow::Leaf {
                    depth: 0,
                    label: item.key.clone(),
                    item,
                })
                .collect()
        });
        let row_count = tree_nodes.len();
        let theme = *t;
        let nodes_for_list = Rc::clone(&tree_nodes);
        let key_list = div()
            .flex_1()
            .min_h_0()
            .p(px(6.0))
            .child(
                uniform_list(
                    "redis-key-list",
                    row_count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let sel_key = this.redis_browser.selected_key.as_deref();
                        range
                            .filter_map(|idx| {
                                let node = nodes_for_list.get(idx)?;
                                Some(match node {
                                    RedisTreeRow::Folder {
                                        depth,
                                        prefix,
                                        label,
                                        count,
                                        collapsed,
                                    } => {
                                        let prefix_click = prefix.clone();
                                        div()
                                            .h(px(30.0))
                                            .pb(px(2.0))
                                            .child(
                                                div()
                                                    .id(("rd-folder", idx))
                                                    .h(px(28.0))
                                                    .pl(px(6.0 + *depth as f32 * 13.0))
                                                    .pr(px(6.0))
                                                    .rounded(px(6.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(theme.row_hover))
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if !this
                                                            .redis_browser
                                                            .collapsed_prefixes
                                                            .remove(&prefix_click)
                                                        {
                                                            this.redis_browser
                                                                .collapsed_prefixes
                                                                .insert(prefix_click.clone());
                                                        }
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .child(
                                                                div()
                                                                    .text_size(theme.fs_xs())
                                                                    .text_color(theme.text_3)
                                                                    .child(if *collapsed {
                                                                        "▸"
                                                                    } else {
                                                                        "▾"
                                                                    }),
                                                            )
                                                            .child(hgi("folder", 13.0, theme.amber))
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .text_size(theme.fs_sm())
                                                                    .font_weight(
                                                                        gpui::FontWeight::MEDIUM,
                                                                    )
                                                                    .text_color(theme.text_1)
                                                                    .child(label.clone()),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(99.0))
                                                            .bg(theme.surface_2)
                                                            .text_size(theme.fs_xs())
                                                            .text_color(theme.text_3)
                                                            .child(count.to_string()),
                                                    ),
                                            )
                                            .into_any_element()
                                    }
                                    RedisTreeRow::Leaf { depth, label, item } => {
                                        let is_sel = sel_key == Some(item.key.as_str());
                                        let (short_ty, bg, fg) =
                                            redis_type_badge(&item.key_type, &theme);
                                        let ttl_badge = format_short_ttl(&item.ttl);
                                        let k_click = item.key.clone();
                                        let ty_click = item.key_type.clone();
                                        let ttl_click = item.ttl.clone();
                                        div()
                                            .h(px(30.0))
                                            .pb(px(2.0))
                                            .child(
                                                div()
                                                    .id(("rd-leaf", idx))
                                                    .h(px(28.0))
                                                    .pl(px(6.0 + *depth as f32 * 13.0))
                                                    .pr(px(6.0))
                                                    .rounded(px(6.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .gap(px(5.0))
                                                    .cursor_pointer()
                                                    .bg(if is_sel {
                                                        theme.row_selected
                                                    } else {
                                                        gpui::transparent_black()
                                                    })
                                                    .hover(move |s| {
                                                        s.bg(if is_sel {
                                                            theme.row_selected
                                                        } else {
                                                            theme.row_hover
                                                        })
                                                    })
                                                    .on_click(cx.listener(
                                                        move |this, _, window, cx| {
                                                            this.select_redis_key(
                                                                k_click.clone(),
                                                                ty_click.clone(),
                                                                ttl_click.clone(),
                                                                window,
                                                                cx,
                                                            );
                                                        },
                                                    ))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .child(
                                                                div()
                                                                    .flex_shrink_0()
                                                                    .w(px(32.0))
                                                                    .py(px(1.0))
                                                                    .rounded(px(4.0))
                                                                    .bg(bg)
                                                                    .text_color(fg)
                                                                    .text_size(px(9.0))
                                                                    .font_weight(
                                                                        gpui::FontWeight::SEMIBOLD,
                                                                    )
                                                                    .flex()
                                                                    .justify_center()
                                                                    .child(short_ty),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .text_size(theme.fs_sm())
                                                                    .text_color(if is_sel {
                                                                        theme.text_1
                                                                    } else {
                                                                        theme.text_2
                                                                    })
                                                                    .font_weight(if is_sel {
                                                                        gpui::FontWeight::MEDIUM
                                                                    } else {
                                                                        gpui::FontWeight::NORMAL
                                                                    })
                                                                    .child(label.clone()),
                                                            ),
                                                    )
                                                    .when_some(ttl_badge, |d, tb| {
                                                        d.child(
                                                            div()
                                                                .flex_shrink_0()
                                                                .text_size(theme.fs_xs())
                                                                .text_color(theme.amber)
                                                                .child(tb),
                                                        )
                                                    }),
                                            )
                                            .into_any_element()
                                    }
                                })
                            })
                            .collect()
                    }),
                )
                .size_full()
                .track_scroll(&rb.key_list_scroll),
            );

        div()
            .flex_1()
            .w_full()
            .min_w_0()
            .min_h_0()
            .relative()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(10.0))
                    .py(px(8.0))
                    .border_b_1()
                    .border_color(t.border)
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w_full()
                            .h(t.control_h())
                            .px(px(8.0))
                            .rounded(px(6.0))
                            .bg(t.surface_1)
                            .border_1()
                            .border_color(if !query.is_empty() { t.accent } else { t.border })
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(hgi("search", 13.0, t.text_3))
                            .child(
                                div().flex_1().min_w_0().h_full().flex().items_center().child(
                                    Input::new(&self.sidebar_filter_input)
                                        .appearance(false)
                                        .cleanable(true)
                                        .px_0()
                                        .py_0()
                                        .h_full()
                                        .text_size(t.fs_sm()),
                                ),
                            )
                            .when(!query.is_empty(), |d| {
                                // Preserve exact case for Redis SCAN MATCH (which is case-sensitive).
                                let scan_q = self.data.sidebar_filter.trim().to_string();
                                d.child(
                                    div()
                                        .id("rd-server-scan-btn")
                                        .flex_shrink_0()
                                        .px(px(6.0))
                                        .py(px(2.0))
                                        .rounded(px(4.0))
                                        .bg(t.accent_soft)
                                        .text_color(t.accent)
                                        .text_size(t.fs_xs())
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.apply_redis_scan_pattern(&scan_q, window, cx);
                                        }))
                                        .child("SCAN"),
                                )
                            }),
                    )
                    .when(!rb.scan_pattern.is_empty(), |d| {
                        let pat = rb.scan_pattern.clone();
                        d.child(
                            div()
                                .px(px(7.0))
                                .py(px(3.0))
                                .rounded(px(5.0))
                                .bg(t.accent_soft)
                                .border_1()
                                .border_color(with_alpha(t.accent, 0.35))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .text_size(t.fs_xs())
                                .text_color(t.accent)
                                .child(div().truncate().child(format!("SCAN MATCH {pat}")))
                                .child(
                                    div()
                                        .id("rd-clear-scan-pat")
                                        .cursor_pointer()
                                        .hover(|s| s.text_color(t.red))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.apply_redis_scan_pattern("", window, cx);
                                        }))
                                        .child("×"),
                                ),
                        )
                    })
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("rd-type-select-btn")
                                    .flex_1()
                                    .min_w_0()
                                    .h(t.control_h())
                                    .px(px(8.0))
                                    .rounded(px(6.0))
                                    .bg(t.surface_1)
                                    .border_1()
                                    .border_color(if rb.type_dropdown_open || rb.type_filter.is_some() {
                                        t.accent
                                    } else {
                                        t.border
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(6.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_2))
                                    .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.redis_browser.type_dropdown_open =
                                            !this.redis_browser.type_dropdown_open;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .text_size(t.fs_xs())
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(if rb.type_filter.is_some() {
                                                t.accent
                                            } else {
                                                t.text_2
                                            })
                                            .child(current_type_label),
                                    )
                                    .child(hgi("arrow-down", 11.0, t.text_3)),
                            )
                            .child({
                                let tree_tip_theme = *t;
                                let is_tree = rb.tree_mode;
                                div()
                                    .id("rd-tree-toggle")
                                    .flex_shrink_0()
                                    .h(t.control_h())
                                    .w(t.control_h())
                                    .rounded(px(6.0))
                                    .bg(if is_tree { t.surface_2 } else { t.accent_soft })
                                    .border_1()
                                    .border_color(if is_tree { t.border } else { t.accent })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(t.surface_3))
                                    .tooltip_show_delay(crate::ui::sidebar::SIDEBAR_TOOLTIP_DELAY)
                                    .tooltip(move |window, cx| {
                                        crate::ui::sidebar::build_sidebar_tooltip(
                                            if is_tree {
                                                tr("切换为扁平列表", "Switch to Flat List")
                                                    .to_string()
                                            } else {
                                                tr("切换为命名空间树", "Switch to Namespace Tree")
                                                    .to_string()
                                            },
                                            tree_tip_theme,
                                            window,
                                            cx,
                                        )
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.redis_browser.tree_mode = !this.redis_browser.tree_mode;
                                        cx.notify();
                                    }))
                                    .child(hgi(
                                        if is_tree { "folder" } else { "table" },
                                        13.0,
                                        if is_tree { t.text_2 } else { t.accent },
                                    ))
                            }),
                    ),
            )
            .when(rb.type_dropdown_open, |d| {
                d.child(
                    gpui::deferred(
                        div()
                            .id("rd-type-select-popover")
                            .absolute()
                            .top(t.control_h() * 2.0 + px(22.0))
                            .left(px(10.0))
                            .right(px(10.0))
                            .occlude()
                            .p(px(4.0))
                            .rounded(px(8.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .on_mouse_down(gpui::MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .children(type_options.into_iter().enumerate().map(
                                |(idx, (opt_val, opt_label, opt_cnt))| {
                                    let is_cur = rb.type_filter == opt_val;
                                    let opt_click = opt_val.clone();
                                    let badge = opt_val.as_deref().map(|ty| redis_type_badge(ty, t));
                                    div()
                                        .id(("rd-type-opt", idx))
                                        .px(px(8.0))
                                        .py(px(5.0))
                                        .rounded(px(5.0))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .cursor_pointer()
                                        .bg(if is_cur {
                                            t.accent_soft
                                        } else {
                                            gpui::transparent_black()
                                        })
                                        .hover(|s| {
                                            s.bg(if is_cur {
                                                t.accent_soft
                                            } else {
                                                t.row_hover
                                            })
                                        })
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.redis_browser.type_filter = opt_click.clone();
                                            this.redis_browser.type_dropdown_open = false;
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .when_some(badge, |b, (short, bg, fg)| {
                                                    b.child(
                                                        div()
                                                            .px(px(5.0))
                                                            .py(px(1.0))
                                                            .rounded(px(4.0))
                                                            .bg(bg)
                                                            .text_color(fg)
                                                            .text_size(px(9.5))
                                                            .font_weight(
                                                                gpui::FontWeight::SEMIBOLD,
                                                            )
                                                            .child(short),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .text_size(t.fs_sm())
                                                        .text_color(if is_cur {
                                                            t.accent
                                                        } else {
                                                            t.text_1
                                                        })
                                                        .child(opt_label),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(t.fs_xs())
                                                .text_color(t.text_3)
                                                .child(opt_cnt.to_string()),
                                        )
                                },
                            )),
                    )
                    .with_priority(10),
                )
            })
            .when(rb.loading_keys, |d| {
                d.child(
                    div()
                        .w_full()
                        .h(px(2.0))
                        .bg(t.accent_soft)
                        .child(div().w(px(90.0)).h_full().bg(t.accent)),
                )
            })
            .when_some(rb.keys_error.as_ref(), |d, err| {
                d.child(
                    div()
                        .px(px(8.0))
                        .py(px(6.0))
                        .bg(t.red_soft)
                        .text_color(t.red)
                        .text_size(t.fs_xs())
                        .child(err.clone()),
                )
            })
            .child(key_list)
            .child(
                div()
                    .h(px(28.0))
                    .px(px(10.0))
                    .border_t_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child(tf!(
                        "{filtered_count} / {total_loaded} 键",
                        "{filtered_count} / {total_loaded} keys"
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when(rb.has_more_keys, |d| {
                                let cur_lim = rb.scan_limit.max(500);
                                let next_lim = match cur_lim {
                                    0..=999 => 1000,
                                    1000..=1999 => 2000,
                                    2000..=4999 => 5000,
                                    _ => cur_lim + 2000,
                                };
                                d.child(
                                    div()
                                        .id("rd-load-more-keys")
                                        .px(px(6.0))
                                        .py(px(1.0))
                                        .rounded(px(4.0))
                                        .bg(t.accent_soft)
                                        .text_color(t.accent)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(t.accent).text_color(gpui::white()))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.redis_browser.scan_limit = next_lim;
                                            this.load_redis_keys(cx);
                                        }))
                                        .child(tf!("加载至 {next_lim}", "Load {next_lim}")),
                                )
                            })
                            .child(format!("{:.0} ms", rb.keys_elapsed_ms)),
                    ),
            )
            .into_any_element()
    }

}
