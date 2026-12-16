use super::*;

impl VeloDbApp {
    pub(super) fn render_settings_general(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.data.settings;
        let lang_pref = LanguagePreference::from_setting(&s.language);
        let theme_mode = match s.theme.as_str() {
            "light" => "light",
            "dark" => "dark",
            _ => "system",
        };

        // 3 Visual Theme Preview Cards
        let theme_cards = div()
            .px(px(18.0))
            .py(px(16.0))
            .border_b_1()
            .border_color(p.card_divider)
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(t.fs_md())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_1)
                            .child(tr("界面主题", "Appearance")),
                    )
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child(tr(
                                "选择浅色、深色或自动跟随系统外观",
                                "Choose Light, Dark, or match your system appearance automatically",
                            )),
                    ),
            )
            .child(
                div()
                    .grid()
                    .grid_cols(3)
                    .gap(px(12.0))
                    .children(
                        [
                            ("system", tr("跟随系统", "System")),
                            ("light", tr("浅色模式", "Light")),
                            ("dark", tr("深色模式", "Dark")),
                        ]
                        .into_iter()
                        .enumerate()
                        .map(|(idx, (mode, title))| {
                            let active = theme_mode == mode;
                            let preview: AnyElement = match mode {
                                "light" => mini_theme_window(false, t.accent).into_any_element(),
                                "dark" => mini_theme_window(true, t.accent).into_any_element(),
                                _ => div()
                                    .size_full()
                                    .flex()
                                    .child(
                                        div()
                                            .flex_1()
                                            .h_full()
                                            .overflow_hidden()
                                            .child(mini_theme_window(false, t.accent)),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.0))
                                            .h_full()
                                            .bg(with_alpha(t.accent, 0.45)),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .h_full()
                                            .overflow_hidden()
                                            .child(mini_theme_window(true, t.accent)),
                                    )
                                    .into_any_element(),
                            };

                            div()
                                .id(("theme-card", idx))
                                .rounded(px(11.0))
                                .p(px(5.0))
                                .bg(if active { t.accent_soft } else { p.track_bg })
                                .border_1()
                                .border_color(if active { t.accent } else { p.card_border })
                                .flex()
                                .flex_col()
                                .gap(px(7.0))
                                .cursor_pointer()
                                .when(!active, |d| d.hover(|s| s.border_color(t.border_strong)))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.data.settings.theme = mode.into();
                                    this.data.open_dropdown = None;
                                    this.sync_component_theme(window, cx);
                                    save_settings(&this.data.settings);
                                    this.maybe_auto_push_sync(cx);
                                    this.notify_all_views(cx);
                                }))
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(78.0))
                                        .rounded(px(7.0))
                                        .border_1()
                                        .border_color(p.card_border)
                                        .overflow_hidden()
                                        .child(preview),
                                )
                                .child(
                                    div()
                                        .px(px(6.0))
                                        .pb(px(3.0))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(t.fs_sm())
                                                .font_weight(if active {
                                                    FontWeight::SEMIBOLD
                                                } else {
                                                    FontWeight::MEDIUM
                                                })
                                                .text_color(if active { t.accent } else { t.text_2 })
                                                .child(title),
                                        )
                                        .child(
                                            div()
                                                .size(px(15.0))
                                                .rounded_full()
                                                .border_1()
                                                .border_color(if active {
                                                    t.accent
                                                } else {
                                                    t.border_strong
                                                })
                                                .bg(if active {
                                                    t.accent
                                                } else {
                                                    gpui::transparent_black()
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .when(active, |d| {
                                                    d.child(hgi("check", 9.0, gpui::white()))
                                                }),
                                        ),
                                )
                        }),
                    ),
            );

        let eff_opacity = s.effective_window_opacity();
        let opacity_row = div()
            .px(px(18.0))
            .py(px(14.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(t.fs_md())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_1)
                                    .child(tr("窗口不透明度", "Window Opacity")),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_3)
                                    .child(tr(
                                        "滑动调节主窗口与玻璃面板不透明度，低于 100% 时自动启用原生高斯模糊（50%–100%）",
                                        "Slide to adjust window & glass opacity; values below 100% enable native Gaussian blur (50%–100%)",
                                    )),
                            ),
                    )
                    .child(settings_pill_badge(
                        format!("{eff_opacity}%"),
                        t.accent_soft,
                        t.accent,
                        t,
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .w(px(34.0))
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child("50%"),
                    )
                    .child(div().flex_1().child(Slider::new(&self.opacity_slider)))
                    .child(
                        div()
                            .w(px(34.0))
                            .text_right()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child("100%"),
                    ),
            );

        let appearance_section = settings_section(
            tr("外观与材质", "APPEARANCE & MATERIAL"),
            settings_card(p, t)
                .child(theme_cards)
                .child(settings_row(
                    tr("macOS 液态玻璃效果", "macOS Liquid Glass"),
                    tr(
                        "使用原生 WindowServer 高斯模糊与半透明玻璃材质",
                        "Enable native macOS behind-window Gaussian blur and Liquid Glass surfaces",
                    ),
                    self.toggle_pill(
                        "set-vibrancy",
                        s.vibrancy,
                        t,
                        cx.listener(|this, _, window, cx| {
                            this.data.settings.vibrancy = !this.data.settings.vibrancy;
                            if this.data.settings.vibrancy
                                && this.data.settings.window_opacity >= 100
                            {
                                this.data.settings.window_opacity =
                                    crate::config::DEFAULT_WINDOW_OPACITY;
                            }
                            let eff = this.data.settings.effective_window_opacity();
                            this.opacity_slider.update(cx, |slider, cx| {
                                slider.set_value(f32::from(eff), window, cx);
                            });
                            this.sync_component_theme(window, cx);
                            save_settings(&this.data.settings);
                            this.maybe_auto_push_sync(cx);
                            this.notify_all_views(cx);
                        }),
                    ),
                    false,
                    p,
                    t,
                ))
                .child(opacity_row),
            t,
        );

        let lang_ctrl = settings_segmented(
            vec![
                (
                    tr("跟随系统", "System").into(),
                    lang_pref == LanguagePreference::System,
                    Box::new(cx.listener(|this, _, window, cx| {
                        this.apply_language_preference("system", window, cx);
                    })),
                ),
                (
                    "简体中文".into(),
                    lang_pref == LanguagePreference::ZhCn,
                    Box::new(cx.listener(|this, _, window, cx| {
                        this.apply_language_preference("zh-CN", window, cx);
                    })),
                ),
                (
                    "English".into(),
                    lang_pref == LanguagePreference::En,
                    Box::new(cx.listener(|this, _, window, cx| {
                        this.apply_language_preference("en", window, cx);
                    })),
                ),
            ],
            "set-lang-seg",
            false,
            None,
            p,
            t,
        );

        let density_ctrl = settings_segmented(
            vec![
                (
                    tr("紧凑", "Compact").into(),
                    s.row_density == "compact",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.row_density = "compact".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
                (
                    tr("舒适", "Comfortable").into(),
                    s.row_density != "compact" && s.row_density != "spacious",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.row_density = "comfortable".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
                (
                    tr("宽松", "Spacious").into(),
                    s.row_density == "spacious",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.row_density = "spacious".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
            ],
            "set-density-seg",
            false,
            None,
            p,
            t,
        );

        let installed = installed_font_names(cx);
        let default_mono_name = AppSettings::platform_default_mono_font(installed);
        let resolved_ui_font = s.resolve_ui_font_family(installed);
        let resolved_mono_font = s.resolve_mono_font_family(installed);

        let ui_font_label = if s.is_system_ui_font() {
            tr("跟随系统默认", "System Default").to_string()
        } else if resolved_ui_font == s.ui_font_family.trim() {
            s.ui_font_family.clone()
        } else {
            tf!(
                "{} (回退系统默认)",
                "{} (fallback to System)",
                s.ui_font_family.trim()
            )
        };
        let mono_font_label = if s.is_system_mono_font() {
            tf!("系统默认 ({default_mono_name})", "System ({default_mono_name})")
        } else if resolved_mono_font == s.font_family.trim() {
            s.font_family.clone()
        } else {
            format!("{} → {}", s.font_family.trim(), resolved_mono_font)
        };

        let ui_font_ctrl = self.render_font_picker(
            UI_FONT_PICKER_ID,
            false,
            ui_font_label.clone(),
            resolved_ui_font.clone(),
            s.is_system_ui_font(),
            &default_mono_name,
            installed,
            p,
            t,
            cx,
        );
        let mono_font_ctrl = self.render_font_picker(
            MONO_FONT_PICKER_ID,
            true,
            mono_font_label.clone(),
            resolved_mono_font.clone(),
            s.is_system_mono_font(),
            &default_mono_name,
            installed,
            p,
            t,
            cx,
        );

        let font_size_ctrl = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .px(px(7.0))
                    .py(px(3.0))
                    .rounded(px(6.0))
                    .bg(t.accent_soft)
                    .text_size(t.fs_xs())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.accent)
                    .child(format!("{}px", s.font_size)),
            )
            .child(settings_segmented(
                [11u16, 12, 13, 14, 15, 16]
                    .into_iter()
                    .map(|sz| {
                        (
                            SharedString::from(sz.to_string()),
                            s.font_size == sz,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.settings.set_global_font_size(sz);
                                this.sync_component_theme(window, cx);
                                save_settings(&this.data.settings);
                                this.maybe_auto_push_sync(cx);
                                this.notify_all_views(cx);
                            }))
                                as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                        )
                    })
                    .collect(),
                "set-fs-seg",
                false,
                None,
                p,
                t,
            ))
            .into_any_element();

        let typography_preview = div()
            .px(px(18.0))
            .py(px(13.0))
            .bg(p.code_bg)
            .border_t_1()
            .border_color(p.card_divider)
            .flex()
            .flex_col()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(t.text_3)
                            .child(tr("字体实时预览", "LIVE PREVIEW")),
                    )
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .truncate()
                            .child(format!(
                                "{ui_font_label} · {mono_font_label} {}px",
                                s.editor_font_size
                            )),
                    ),
            )
            .child(
                div()
                    .font_family(cx.theme().font_family.clone())
                    .text_size(t.fs_md())
                    .text_color(t.text_1)
                    .truncate()
                    .child(tr(
                        "连接管理 · 数据表 orders · 共 1,280 行 · 耗时 12 ms",
                        "Connections · Table orders · 1,280 rows · 12 ms",
                    )),
            )
            .child(
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .text_size(px(s.effective_editor_font_size()))
                    .text_color(t.accent)
                    .truncate()
                    .child("SELECT id, email, created_at FROM public.users WHERE active = true LIMIT 100;"),
            );

        let typography_section = settings_section(
            tr("语言与排版", "LANGUAGE & TYPOGRAPHY"),
            settings_card(p, t)
                .child(settings_row(
                    tr("界面语言", "Language"),
                    tr(
                        "即时切换简体中文、English 或跟随系统",
                        "Switch immediately between Chinese, English, or System default",
                    ),
                    lang_ctrl,
                    false,
                    p,
                    t,
                ))
                .child(settings_row(
                    tr("界面字体", "Interface Font"),
                    tr(
                        "控制侧边栏、表格、菜单与弹窗等界面文字字体",
                        "Font used for sidebars, data grids, menus, and dialogs",
                    ),
                    ui_font_ctrl,
                    false,
                    p,
                    t,
                ))
                .child(settings_row(
                    tr("代码与等宽字体", "Code & Monospace Font"),
                    tr(
                        "用于 SQL 编辑器、JSON 检视器、DDL 与快捷键提示",
                        "Font used in SQL editors, JSON inspector, DDL previews, and keycaps",
                    ),
                    mono_font_ctrl,
                    false,
                    p,
                    t,
                ))
                .child(settings_row(
                    tr("全局字号", "Global Font Size"),
                    tr(
                        "统一缩放侧边栏、数据网格、检视器与编辑器字号",
                        "Scale sidebar, data grid, inspector, and editor typography together",
                    ),
                    font_size_ctrl,
                    false,
                    p,
                    t,
                ))
                .child(settings_row(
                    tr("表格行高密度", "Row Density"),
                    tr(
                        "控制数据网格每行的垂直呼吸空间",
                        "Adjust vertical breathing room for rows in the data grid",
                    ),
                    density_ctrl,
                    true,
                    p,
                    t,
                ))
                .child(typography_preview),
            t,
        );

        div()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(appearance_section)
            .child(typography_section)
            .into_any_element()
    }
}
