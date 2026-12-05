use super::*;

impl VeloDbApp {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_font_picker(
        &self,
        id: &'static str,
        is_mono: bool,
        current_label: String,
        resolved_font: String,
        is_system: bool,
        default_mono_name: &str,
        installed: &[String],
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let is_open = self.data.open_dropdown == Some(id);
        let search_query = if is_open {
            self.font_search_input.read(cx).value().trim().to_ascii_lowercase()
        } else {
            String::new()
        };

        let system_option_label = if is_mono {
            tf!("系统默认 ({default_mono_name})", "System ({default_mono_name})")
        } else {
            tr("跟随系统默认", "System Default").to_string()
        };

        let current_setting = if is_mono {
            self.data.settings.font_family.trim()
        } else {
            self.data.settings.ui_font_family.trim()
        };

        let mut recommended: Vec<String> = Vec::new();
        let mut others: Vec<String> = Vec::new();
        let mut seen_rec = std::collections::HashSet::<String>::new();

        if is_open {
            let curated = if is_mono {
                RECOMMENDED_MONO_FONTS
            } else {
                RECOMMENDED_UI_FONTS
            };
            for &name in curated {
                if installed.iter().any(|f| f == name) && seen_rec.insert(name.to_string()) {
                    recommended.push(name.to_string());
                }
            }
            for name in installed {
                if name.starts_with('.') || seen_rec.contains(name) {
                    continue;
                }
                if is_mono && looks_like_mono_font(name) {
                    seen_rec.insert(name.clone());
                    recommended.push(name.clone());
                } else {
                    others.push(name.clone());
                }
            }
        }

        let matches_query = |text: &str| -> bool {
            search_query.is_empty() || text.to_ascii_lowercase().contains(&search_query)
        };
        let show_system = search_query.is_empty()
            || matches_query("system")
            || matches_query("default")
            || matches_query("系统")
            || matches_query("默认")
            || matches_query(&system_option_label);

        let filtered_rec: Vec<String> = recommended
            .into_iter()
            .filter(|name| matches_query(name))
            .collect();
        let filtered_others: Vec<String> = others
            .into_iter()
            .filter(|name| matches_query(name))
            .collect();
        let total_filtered = filtered_rec.len() + filtered_others.len();
        let preview_all_filtered = !search_query.is_empty() && total_filtered <= 24;

        let menu_id = SharedString::from(format!("{id}-menu"));
        let scroll_id = SharedString::from(format!("{id}-scroll"));
        let search_input = self.font_search_input.clone();

        let make_font_row = |idx_key: (&'static str, usize),
                             label: String,
                             stored_val: String,
                             preview_font: Option<String>,
                             active: bool,
                             cx: &mut Context<Self>|
         -> AnyElement {
            let stored_val_click = stored_val.clone();
            div()
                .id(idx_key)
                .w_full()
                .min_w_0()
                .px(px(9.0))
                .py(px(6.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .bg(if active {
                    t.accent_soft
                } else {
                    gpui::transparent_black()
                })
                .hover(|s| s.bg(if active { t.accent_soft } else { p.nav_hover_bg }))
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if is_mono {
                        this.data.settings.font_family = stored_val_click.clone();
                    } else {
                        this.data.settings.ui_font_family = stored_val_click.clone();
                    }
                    this.data.open_dropdown = None;
                    this.sync_component_theme(window, cx);
                    save_settings(&this.data.settings);
                    this.maybe_auto_push_sync(cx);
                    this.notify_all_views(cx);
                }))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(t.fs_sm())
                        .when_some(preview_font.clone(), |d, fam| d.font_family(fam))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(if active { t.accent } else { t.text_1 })
                        .child(label),
                )
                .when(preview_font.is_some(), |d| {
                    let fam = preview_font.unwrap_or_default();
                    d.child(
                        div()
                            .flex_shrink_0()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded(px(4.0))
                            .bg(p.track_bg)
                            .font_family(fam)
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child("Aa 12"),
                    )
                })
                .when(active, |d| d.child(hgi("check", 13.0, t.accent)))
                .into_any_element()
        };

        div()
            .relative()
            .child(
                div()
                    .id(id)
                    .w(px(236.0))
                    .h(px(30.0))
                    .px(px(10.0))
                    .rounded(px(8.0))
                    .bg(p.track_bg)
                    .border_1()
                    .border_color(if is_open { t.accent } else { p.card_border })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(|s| s.border_color(t.border_strong))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if this.data.open_dropdown == Some(id) {
                                this.data.open_dropdown = None;
                            } else {
                                this.data.open_dropdown = Some(id);
                                search_input.update(cx, |inp, cx| inp.set_value("", window, cx));
                                search_input.focus_handle(cx).focus(window, cx);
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
                            .gap(px(7.0))
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .px(px(5.0))
                                    .py(px(1.0))
                                    .rounded(px(4.0))
                                    .bg(p.thumb_bg)
                                    .border_1()
                                    .border_color(p.card_divider)
                                    .font_family(resolved_font.clone())
                                    .text_size(t.fs_xs())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_2)
                                    .child("Aa"),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .font_family(resolved_font.clone())
                                    .text_size(t.fs_sm())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_1)
                                    .child(current_label),
                            ),
                    )
                    .child(hgi("arrow-down", 12.0, t.text_3)),
            )
            .when(is_open, |d| {
                let mut rows: Vec<AnyElement> = Vec::new();
                if show_system {
                    let sys_preview = if is_mono {
                        default_mono_name.to_string()
                    } else {
                        crate::config::SYSTEM_UI_FONT.to_string()
                    };
                    rows.push(make_font_row(
                        ("font-sys", if is_mono { 1 } else { 0 }),
                        system_option_label,
                        "system".to_string(),
                        Some(sys_preview),
                        is_system,
                        cx,
                    ));
                }
                if !filtered_rec.is_empty() {
                    rows.push(
                        div()
                            .px(px(9.0))
                            .pt(px(8.0))
                            .pb(px(3.0))
                            .text_size(px((t.font_size - 2.5).max(9.5)))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_3)
                            .child(if is_mono {
                                tr("推荐代码字体", "RECOMMENDED MONOSPACE")
                            } else {
                                tr("推荐界面字体", "RECOMMENDED UI FONTS")
                            })
                            .into_any_element(),
                    );
                    for (i, name) in filtered_rec.iter().enumerate() {
                        let active = !is_system && current_setting == name;
                        rows.push(make_font_row(
                            ("font-rec", i),
                            name.clone(),
                            name.clone(),
                            Some(name.clone()),
                            active,
                            cx,
                        ));
                    }
                }
                if !filtered_others.is_empty() {
                    rows.push(
                        div()
                            .px(px(9.0))
                            .pt(px(8.0))
                            .pb(px(3.0))
                            .text_size(px((t.font_size - 2.5).max(9.5)))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_3)
                            .child(tr("全部已安装字体", "ALL INSTALLED FONTS"))
                            .into_any_element(),
                    );
                    for (i, name) in filtered_others.iter().enumerate() {
                        let active = !is_system && current_setting == name;
                        let preview = if preview_all_filtered || active {
                            Some(name.clone())
                        } else {
                            None
                        };
                        rows.push(make_font_row(
                            ("font-all", i),
                            name.clone(),
                            name.clone(),
                            preview,
                            active,
                            cx,
                        ));
                    }
                }
                if rows.is_empty() {
                    rows.push(
                        div()
                            .px(px(12.0))
                            .py(px(18.0))
                            .text_center()
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child(tr("未找到匹配的字体", "No matching fonts found"))
                            .into_any_element(),
                    );
                }

                d.child(
                    deferred(
                        div()
                            .id(menu_id)
                            .absolute()
                            .bottom(px(34.0))
                            .right_0()
                            .w(px(292.0))
                            .occlude()
                            .rounded(px(10.0))
                            .bg(t.panel_bg)
                            .border_1()
                            .border_color(t.border_strong)
                            .shadow_lg()
                            .flex()
                            .flex_col()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(|_, _, cx| cx.stop_propagation())
                            .child(
                                div()
                                    .px(px(10.0))
                                    .py(px(7.0))
                                    .border_b_1()
                                    .border_color(p.card_divider)
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(hgi("search", 13.0, t.text_3))
                                    .child(
                                        div().flex_1().min_w_0().child(
                                            Input::new(&self.font_search_input)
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
                                    .id(scroll_id)
                                    .w_full()
                                    .max_h(px(250.0))
                                    .overflow_y_scrollbar()
                                    .p(px(4.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .children(rows),
                            ),
                    ),
                )
            })
            .into_any_element()
    }

}
