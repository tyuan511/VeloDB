use super::*;

impl VeloDbApp {
    pub(in crate::ui) fn modal_settings(
        &self,
        t: &VeloTheme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let cat = self.data.settings_cat;
        let s = &self.data.settings;
        let p = SettingsPalette::from_theme(t);
        let mono_font = cx.theme().mono_font_family.to_string();

        // Responsive dimensions that feel expansive on desktop while fitting the 900x620 min window.
        let vp = window.viewport_size();
        let modal_w = (f32::from(vp.width) - 48.0).clamp(780.0, 960.0);
        let modal_h = (f32::from(vp.height) - 56.0).clamp(540.0, 690.0);

        let pane_body: AnyElement = match cat {
            SettingsCategory::General => self.render_settings_general(&p, t, cx),
            SettingsCategory::Grid => self.render_settings_grid(&p, t, cx),
            SettingsCategory::Editor => self.render_settings_editor(&p, t, cx),
            SettingsCategory::Terminal => self.render_settings_terminal(&p, t, window, cx),
            SettingsCategory::Safety => self.render_settings_safety(&p, t, cx),
            SettingsCategory::Keys => self.render_settings_keys(&p, t, cx),
            SettingsCategory::Mcp => self.render_mcp_settings(t, cx),
            SettingsCategory::Sync => self.render_settings_sync(&p, t, cx),
            SettingsCategory::Updates => div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(self.render_update_status(t, cx))
                .child(settings_section(
                    tr("更新偏好", "UPDATE PREFERENCES"),
                    settings_card(&p, t).child(settings_row(
                        tr("启动时自动检查更新", "Check for Updates on Launch"),
                        tr(
                            "发现新版本时在标题栏柔和提示，不打断当前工作",
                            "Show a subtle notice in the title bar when a new version is available",
                        ),
                        self.toggle_pill(
                            "set-auto-check-updates",
                            s.auto_check_updates,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.settings.auto_check_updates =
                                    !this.data.settings.auto_check_updates;
                                save_settings(&this.data.settings);
                                this.maybe_auto_push_sync(cx);
                                cx.notify();
                            }),
                        ),
                        true,
                        &p,
                        t,
                    )),
                    t,
                ))
                .into_any_element(),
            SettingsCategory::Advanced => self.render_settings_advanced(&p, t, cx),
        };

        let (cat_icon, cat_color) = category_meta(cat, t);

        // Grouped navigation specification
        let nav_groups: [(&'static str, &[(SettingsCategory, &'static str, &'static str)]); 3] = [
            (
                tr("工作台", "WORKSPACE"),
                &[
                    (
                        SettingsCategory::General,
                        "paint",
                        tr("常规与外观", "General & Appearance"),
                    ),
                    (
                        SettingsCategory::Grid,
                        "table",
                        tr("数据网格与格式", "Data Grid & Format"),
                    ),
                    (
                        SettingsCategory::Editor,
                        "code",
                        tr("SQL 编辑器", "SQL Editor"),
                    ),
                    (
                        SettingsCategory::Terminal,
                        "terminal",
                        tr("终端与 SSH", "Terminal & SSH"),
                    ),
                    (SettingsCategory::Keys, "keyboard", tr("快捷键", "Shortcuts")),
                ],
            ),
            (
                tr("安全与集成", "SAFETY & INTEGRATIONS"),
                &[
                    (
                        SettingsCategory::Safety,
                        "shield-check",
                        tr("安全与查询", "Safety & Queries"),
                    ),
                    (SettingsCategory::Mcp, "plug", tr("MCP 服务", "MCP Server")),
                    (SettingsCategory::Sync, "cloud", tr("云端同步", "Cloud Sync")),
                ],
            ),
            (
                tr("系统", "SYSTEM"),
                &[
                    (
                        SettingsCategory::Updates,
                        "download",
                        tr("软件更新", "Software Updates"),
                    ),
                    (
                        SettingsCategory::Advanced,
                        "sliders",
                        tr("高级与配置", "Advanced"),
                    ),
                ],
            ),
        ];

        let mcp_enabled = self.data.settings.mcp_enabled;
        let sync_enabled = self.data.sync_config.enabled;
        let has_update_badge = self.update_state.badge().is_some();

        let sidebar = div()
            .w(px(238.0))
            .flex_shrink_0()
            .bg(p.nav_bg)
            .border_r_1()
            .border_color(p.card_border)
            .flex()
            .flex_col()
            .justify_between()
            // Top Brand + Title
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .px(px(18.0))
                            .pt(px(20.0))
                            .pb(px(14.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(9.0))
                                    .child(
                                        img(app_icon())
                                            .size(px(22.0))
                                            .rounded(px(5.5))
                                            .flex_shrink_0(),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.fs_lg())
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text_1)
                                            .child(tr("偏好设置", "Settings")),
                                    ),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(2.0))
                                    .rounded(px(5.0))
                                    .bg(p.kbd_bg)
                                    .border_1()
                                    .border_color(p.kbd_border)
                                    .font_family(mono_font.clone())
                                    .text_size(t.fs_xs())
                                    .text_color(t.text_3)
                                    .child("⌘,"),
                            ),
                    )
                    // Grouped Navigation List
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scrollbar()
                            .px(px(12.0))
                            .pb(px(12.0))
                            .flex()
                            .flex_col()
                            .gap(px(16.0))
                            .children(nav_groups.into_iter().enumerate().map(
                                |(gi, (group_title, items))| {
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.5))
                                        .child(
                                            div()
                                                .px(px(10.0))
                                                .pb(px(4.0))
                                                .text_size(px((t.font_size - 2.5).max(9.5)))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(t.text_3)
                                                .child(group_title),
                                        )
                                        .children(items.iter().enumerate().map(
                                            |(ii, &(c, ico, label))| {
                                                let active = cat == c;
                                                let (_, item_accent) = category_meta(c, t);
                                                let dot_color: Option<Hsla> = match c {
                                                    SettingsCategory::Mcp if mcp_enabled => {
                                                        Some(t.green)
                                                    }
                                                    SettingsCategory::Sync if sync_enabled => {
                                                        Some(t.green)
                                                    }
                                                    SettingsCategory::Updates
                                                        if has_update_badge =>
                                                    {
                                                        Some(t.accent)
                                                    }
                                                    _ => None,
                                                };
                                                div()
                                                    .id(("snav", gi * 16 + ii))
                                                    .relative()
                                                    .h(px(34.0))
                                                    .px(px(10.0))
                                                    .rounded(px(8.0))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(10.0))
                                                    .cursor_pointer()
                                                    .when(active, |d| {
                                                        d.bg(p.nav_active_bg)
                                                            .border_1()
                                                            .border_color(p.nav_active_border)
                                                            .text_color(t.text_1)
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .when(!t.is_dark, |d| {
                                                                d.shadow(vec![BoxShadow {
                                                                    color: hsla(
                                                                        222.0 / 360.0,
                                                                        0.47,
                                                                        0.11,
                                                                        0.05,
                                                                    ),
                                                                    offset: point(
                                                                        px(0.0),
                                                                        px(1.0),
                                                                    ),
                                                                    blur_radius: px(2.0),
                                                                    spread_radius: px(0.0),
                                                                    inset: false,
                                                                }])
                                                            })
                                                    })
                                                    .when(!active, |d| {
                                                        d.border_1()
                                                            .border_color(gpui::transparent_black())
                                                            .text_color(t.text_2)
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .hover(|s| {
                                                                s.bg(p.nav_hover_bg)
                                                                    .text_color(t.text_1)
                                                            })
                                                    })
                                                    .on_click(cx.listener(move |this, _, _, cx| {
                                                        if c == SettingsCategory::Mcp {
                                                            this.open_mcp_settings(cx);
                                                            return;
                                                        }
                                                        this.data.open_dropdown = None;
                                                        this.data.settings_cat = c;
                                                        cx.notify();
                                                    }))
                                                    // Active subtle left indicator pill
                                                    .when(active, |d| {
                                                        d.child(
                                                            div()
                                                                .absolute()
                                                                .left(px(2.0))
                                                                .top(px(8.0))
                                                                .bottom(px(8.0))
                                                                .w(px(3.0))
                                                                .rounded_full()
                                                                .bg(t.accent),
                                                        )
                                                    })
                                                    .child(hgi(
                                                        ico,
                                                        15.0,
                                                        if active {
                                                            item_accent
                                                        } else {
                                                            t.text_3
                                                        },
                                                    ))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w_0()
                                                            .truncate()
                                                            .text_size(t.fs_md())
                                                            .child(label),
                                                    )
                                                    .when_some(dot_color, |d, color| {
                                                        d.child(
                                                            div()
                                                                .size(px(6.5))
                                                                .rounded_full()
                                                                .bg(color)
                                                                .flex_shrink_0(),
                                                        )
                                                    })
                                            },
                                        ))
                                },
                            )),
                    ),
            )
            // Quiet sidebar footer
            .child(
                div()
                    .px(px(18.0))
                    .py(px(12.0))
                    .border_t_1()
                    .border_color(p.card_divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(t.text_3)
                            .child(format!("VeloDeck v{}", updater::CURRENT)),
                    )
                    .child(
                        div()
                            .text_size(t.fs_xs())
                            .text_color(t.text_3)
                            .child(tr("自动保存", "Auto-saved")),
                    ),
            );

        // Right Content Pane
        let content_pane = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(p.canvas_bg)
            .flex()
            .flex_col()
            // Editorial Category Header
            .child(
                div()
                    .px(px(30.0))
                    .pt(px(22.0))
                    .pb(px(18.0))
                    .border_b_1()
                    .border_color(p.card_divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(16.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(px(14.0))
                            .child(
                                div()
                                    .size(px(36.0))
                                    .rounded(px(10.0))
                                    .bg(with_alpha(
                                        cat_color,
                                        if t.is_dark { 0.14 } else { 0.10 },
                                    ))
                                    .border_1()
                                    .border_color(with_alpha(
                                        cat_color,
                                        if t.is_dark { 0.24 } else { 0.18 },
                                    ))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .flex_shrink_0()
                                    .child(hgi(cat_icon, 17.0, cat_color)),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .text_size(t.fs_xl())
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(t.text_1)
                                            .child(cat.title()),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.text_2)
                                            .child(cat.desc()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("settings-close-x")
                            .size(px(30.0))
                            .rounded(px(8.0))
                            .border_1()
                            .border_color(gpui::transparent_black())
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .cursor_pointer()
                            .hover(|s| {
                                s.bg(p.nav_hover_bg)
                                    .border_color(p.card_border)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.dismiss_active_modal(cx);
                            }))
                            .child(hgi("cancel", 15.0, t.text_2)),
                    ),
            )
            // Generous Scrollable Canvas
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .px(px(30.0))
                    .py(px(22.0))
                    .child(pane_body),
            );

        div()
            .id("settings-modal-card")
            .w(px(modal_w))
            .h(px(modal_h))
            .bg(p.canvas_bg)
            .border_1()
            .border_color(p.outer_border)
            .rounded(px(18.0))
            .shadow(vec![
                BoxShadow {
                    color: hsla(0.0, 0.0, 0.0, if t.is_dark { 0.62 } else { 0.22 }),
                    offset: point(px(0.0), px(24.0)),
                    blur_radius: px(64.0),
                    spread_radius: px(-8.0),
                    inset: false,
                },
                BoxShadow {
                    color: hsla(0.0, 0.0, 0.0, if t.is_dark { 0.36 } else { 0.09 }),
                    offset: point(px(0.0), px(6.0)),
                    blur_radius: px(18.0),
                    spread_radius: px(-2.0),
                    inset: false,
                },
            ])
            .overflow_hidden()
            .flex()
            .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()))
            .child(sidebar)
            .child(content_pane)
            .into_any_element()
    }

}
