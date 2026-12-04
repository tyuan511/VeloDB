use crate::config::sync::{save_sync_config, SyncProvider, SyncPullStrategy};
use crate::config::{save_settings, AppSettings, MAX_EDITOR_FONT_SIZE, MIN_FONT_SIZE};
use crate::i18n::{tr, LanguagePreference};
use crate::tf;
use crate::ui::app::{installed_font_names, VeloDbApp};
use crate::ui::icons::{app_icon, hgi};
use crate::ui::state::SettingsCategory;
use crate::ui::theme::{with_alpha, VeloTheme};
use crate::updater;
use gpui::{
    deferred, div, hsla, img, point, prelude::*, px, rgb, AnyElement, BoxShadow, Context, Div,
    Focusable, FontWeight, Hsla, InteractiveElement, MouseButton, ParentElement, SharedString,
    Styled, Window,
};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement;
use gpui_component::ActiveTheme as _;

const UI_FONT_PICKER_ID: &str = "set-ui-font";
const MONO_FONT_PICKER_ID: &str = "set-mono-font";

const RECOMMENDED_UI_FONTS: &[&str] = &[
    "PingFang SC",
    "SF Pro",
    "SF Pro Text",
    "SF Pro Display",
    "Inter",
    "Helvetica Neue",
    "Hiragino Sans",
    "MiSans",
    "HarmonyOS Sans SC",
    "Noto Sans SC",
    "Noto Sans",
    "Source Han Sans SC",
    "LXGW WenKai",
    "Geist",
    "Segoe UI",
    "Microsoft YaHei",
    "Roboto",
    "Arial",
];

const RECOMMENDED_MONO_FONTS: &[&str] = &[
    "SF Mono",
    "Menlo",
    "Monaco",
    "JetBrains Mono",
    "JetBrains Mono NL",
    "Fira Code",
    "Cascadia Code",
    "Cascadia Mono",
    "Maple Mono",
    "Maple Mono NF",
    "Maple Mono CN",
    "Source Code Pro",
    "IBM Plex Mono",
    "Hack",
    "Iosevka",
    "Geist Mono",
    "Commit Mono",
    "Monaspace Neon",
    "Roboto Mono",
    "Inconsolata",
    "Consolas",
    "Courier New",
    "DejaVu Sans Mono",
    "Noto Sans Mono",
    "Sarasa Mono SC",
];

fn looks_like_mono_font(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    [
        "mono",
        "code",
        "console",
        "courier",
        "menlo",
        "monaco",
        "consolas",
        "hack",
        "inconsolata",
        "iosevka",
        "meslo",
        "monaspace",
        "fantasque",
        "terminus",
    ]
    .iter()
    .any(|kw| lower.contains(kw))
}

/// Dedicated layered surface palette for the Settings modal so both dark and light
/// modes exhibit crisp architectural depth (recessed rail, quiet canvas, elevated cards).
#[derive(Clone, Copy, Debug)]
pub(super) struct SettingsPalette {
    pub nav_bg: Hsla,
    pub canvas_bg: Hsla,
    pub card_bg: Hsla,
    pub card_border: Hsla,
    pub card_divider: Hsla,
    pub track_bg: Hsla,
    pub thumb_bg: Hsla,
    pub thumb_border: Hsla,
    pub nav_active_bg: Hsla,
    pub nav_active_border: Hsla,
    pub nav_hover_bg: Hsla,
    pub input_bg: Hsla,
    pub kbd_bg: Hsla,
    pub kbd_border: Hsla,
    pub code_bg: Hsla,
    pub code_header_bg: Hsla,
    pub outer_border: Hsla,
}

impl SettingsPalette {
    pub(super) fn from_theme(t: &VeloTheme) -> Self {
        if t.is_dark {
            Self {
                nav_bg: rgb(0x10131a).into(),
                canvas_bg: rgb(0x141821).into(),
                card_bg: rgb(0x1a1f2b).into(),
                card_border: hsla(0.0, 0.0, 1.0, 0.08),
                card_divider: hsla(0.0, 0.0, 1.0, 0.06),
                track_bg: rgb(0x11151d).into(),
                thumb_bg: rgb(0x272e3e).into(),
                thumb_border: hsla(0.0, 0.0, 1.0, 0.14),
                nav_active_bg: hsla(0.0, 0.0, 1.0, 0.075),
                nav_active_border: hsla(0.0, 0.0, 1.0, 0.10),
                nav_hover_bg: hsla(0.0, 0.0, 1.0, 0.04),
                input_bg: rgb(0x11151d).into(),
                kbd_bg: rgb(0x212735).into(),
                kbd_border: hsla(0.0, 0.0, 1.0, 0.14),
                code_bg: rgb(0x0f1219).into(),
                code_header_bg: rgb(0x171b26).into(),
                outer_border: hsla(0.0, 0.0, 1.0, 0.13),
            }
        } else {
            Self {
                nav_bg: rgb(0xf1f4f9).into(),
                canvas_bg: rgb(0xf8fafc).into(),
                card_bg: rgb(0xffffff).into(),
                card_border: hsla(222.0 / 360.0, 0.47, 0.11, 0.09),
                card_divider: hsla(222.0 / 360.0, 0.47, 0.11, 0.065),
                track_bg: rgb(0xeef2f7).into(),
                thumb_bg: rgb(0xffffff).into(),
                thumb_border: hsla(222.0 / 360.0, 0.47, 0.11, 0.12),
                nav_active_bg: rgb(0xffffff).into(),
                nav_active_border: hsla(222.0 / 360.0, 0.47, 0.11, 0.09),
                nav_hover_bg: hsla(222.0 / 360.0, 0.47, 0.11, 0.045),
                input_bg: rgb(0xffffff).into(),
                kbd_bg: rgb(0xffffff).into(),
                kbd_border: hsla(222.0 / 360.0, 0.47, 0.11, 0.14),
                code_bg: rgb(0xf4f6fa).into(),
                code_header_bg: rgb(0xedf1f7).into(),
                outer_border: hsla(222.0 / 360.0, 0.47, 0.11, 0.15),
            }
        }
    }
}

pub(super) fn settings_section(
    title: impl Into<SharedString>,
    content: impl IntoElement,
    t: &VeloTheme,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(
            div()
                .px(px(4.0))
                .text_size(t.fs_xs())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(t.text_3)
                .child(title.into()),
        )
        .child(content)
}

pub(super) fn settings_card(p: &SettingsPalette, t: &VeloTheme) -> Div {
    div()
        .w_full()
        .min_w_0()
        .rounded(px(12.0))
        .bg(p.card_bg)
        .border_1()
        .border_color(p.card_border)
        .when(!t.is_dark, |d| {
            d.shadow(vec![BoxShadow {
                color: hsla(222.0 / 360.0, 0.47, 0.11, 0.04),
                offset: point(px(0.0), px(1.0)),
                blur_radius: px(3.0),
                spread_radius: px(0.0),
                inset: false,
            }])
        })
}

pub(super) fn settings_row(
    label: &'static str,
    desc: &'static str,
    ctrl: AnyElement,
    is_last: bool,
    p: &SettingsPalette,
    t: &VeloTheme,
) -> Div {
    div()
        .px(px(18.0))
        .py(px(14.0))
        .when(!is_last, |d| d.border_b_1().border_color(p.card_divider))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(20.0))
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
                        .child(label),
                )
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .text_color(t.text_3)
                        .child(desc),
                ),
        )
        .child(div().flex_shrink_0().child(ctrl))
}

pub(super) fn settings_segmented(
    items: Vec<(
        SharedString,
        bool,
        Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
    )>,
    id_prefix: &'static str,
    mono: bool,
    font_family: Option<&str>,
    p: &SettingsPalette,
    t: &VeloTheme,
) -> AnyElement {
    let is_dark = t.is_dark;
    let thumb_bg = p.thumb_bg;
    let thumb_border = p.thumb_border;
    let text_1 = t.text_1;
    let text_2 = t.text_2;
    let fs = t.fs_sm();
    let ff = font_family.map(str::to_string);

    div()
        .p(px(3.0))
        .rounded(px(8.0))
        .bg(p.track_bg)
        .border_1()
        .border_color(p.card_border)
        .flex()
        .items_center()
        .gap(px(2.0))
        .children(items.into_iter().enumerate().map(|(i, (label, active, on_click))| {
            let ff = ff.clone();
            div()
                .id(SharedString::from(format!("{id_prefix}-{i}")))
                .h(px(25.0))
                .px(px(11.0))
                .rounded(px(6.0))
                .flex()
                .items_center()
                .justify_center()
                .whitespace_nowrap()
                .text_size(fs)
                .when(mono, |d| {
                    if let Some(ref fam) = ff {
                        d.font_family(fam.clone())
                    } else {
                        d
                    }
                })
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(thumb_bg)
                        .border_1()
                        .border_color(thumb_border)
                        .text_color(text_1)
                        .font_weight(FontWeight::SEMIBOLD)
                        .when(!is_dark, |d| {
                            d.shadow(vec![BoxShadow {
                                color: hsla(222.0 / 360.0, 0.47, 0.11, 0.08),
                                offset: point(px(0.0), px(1.0)),
                                blur_radius: px(2.0),
                                spread_radius: px(0.0),
                                inset: false,
                            }])
                        })
                })
                .when(!active, |d| {
                    d.border_1()
                        .border_color(gpui::transparent_black())
                        .text_color(text_2)
                        .font_weight(FontWeight::MEDIUM)
                        .hover(|s| s.text_color(text_1))
                })
                .on_click(move |ev, window, cx| on_click(ev, window, cx))
                .child(label)
        }))
        .into_any_element()
}

pub(super) fn settings_pill_badge(
    text: impl Into<SharedString>,
    bg: Hsla,
    fg: Hsla,
    t: &VeloTheme,
) -> Div {
    div()
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(99.0))
        .bg(bg)
        .text_size(t.fs_xs())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(fg)
        .flex()
        .items_center()
        .gap(px(5.0))
        .child(text.into())
}

fn category_meta(cat: SettingsCategory, t: &VeloTheme) -> (&'static str, Hsla) {
    match cat {
        SettingsCategory::General => ("paint", t.accent),
        SettingsCategory::Grid => ("table", t.purple),
        SettingsCategory::Editor => ("code", t.cyan),
        SettingsCategory::Safety => ("shield-check", t.green),
        SettingsCategory::Keys => ("keyboard", t.amber),
        SettingsCategory::Mcp => ("plug", t.cyan),
        SettingsCategory::Sync => ("cloud", t.accent),
        SettingsCategory::Updates => ("download", t.accent),
        SettingsCategory::Advanced => ("sliders", t.text_2),
    }
}

/// Miniature app preview tile rendered inside the Appearance theme picker.
fn mini_theme_window(dark: bool, accent: Hsla) -> Div {
    let chrome_bg = if dark { rgb(0x161a24) } else { rgb(0xf1f4f9) };
    let side_bg = if dark { rgb(0x11151e) } else { rgb(0xe8edf5) };
    let body_bg = if dark { rgb(0x1b202d) } else { rgb(0xffffff) };
    let line_1 = if dark {
        hsla(0.0, 0.0, 1.0, 0.16)
    } else {
        hsla(222.0 / 360.0, 0.47, 0.11, 0.14)
    };
    let line_2 = if dark {
        hsla(0.0, 0.0, 1.0, 0.08)
    } else {
        hsla(222.0 / 360.0, 0.47, 0.11, 0.07)
    };
    let border = if dark {
        hsla(0.0, 0.0, 1.0, 0.07)
    } else {
        hsla(222.0 / 360.0, 0.47, 0.11, 0.08)
    };

    div()
        .size_full()
        .bg(body_bg)
        .flex()
        .flex_col()
        // Tiny titlebar with traffic lights
        .child(
            div()
                .h(px(15.0))
                .px(px(7.0))
                .bg(chrome_bg)
                .border_b_1()
                .border_color(border)
                .flex()
                .items_center()
                .gap(px(3.5))
                .child(div().size(px(4.5)).rounded_full().bg(rgb(0xff5f57)))
                .child(div().size(px(4.5)).rounded_full().bg(rgb(0xfebc2e)))
                .child(div().size(px(4.5)).rounded_full().bg(rgb(0x28c840))),
        )
        // Body: tiny sidebar + content rows
        .child(
            div()
                .flex_1()
                .flex()
                .child(
                    div()
                        .w(px(36.0))
                        .h_full()
                        .bg(side_bg)
                        .border_r_1()
                        .border_color(border)
                        .p(px(5.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .h(px(5.0))
                                .w(px(24.0))
                                .rounded(px(2.0))
                                .bg(with_alpha(accent, 0.85)),
                        )
                        .child(div().h(px(4.0)).w(px(20.0)).rounded(px(2.0)).bg(line_1))
                        .child(div().h(px(4.0)).w(px(22.0)).rounded(px(2.0)).bg(line_2))
                        .child(div().h(px(4.0)).w(px(16.0)).rounded(px(2.0)).bg(line_2)),
                )
                .child(
                    div()
                        .flex_1()
                        .p(px(6.0))
                        .flex()
                        .flex_col()
                        .gap(px(5.0))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().h(px(5.0)).w(px(36.0)).rounded(px(2.0)).bg(line_1))
                                .child(
                                    div()
                                        .h(px(7.0))
                                        .w(px(18.0))
                                        .rounded(px(3.0))
                                        .bg(accent),
                                ),
                        )
                        .child(
                            div()
                                .flex_1()
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(border)
                                .p(px(4.5))
                                .flex()
                                .flex_col()
                                .justify_between()
                                .child(div().h(px(3.5)).w_full().rounded(px(2.0)).bg(line_1))
                                .child(div().h(px(3.5)).w(px(52.0)).rounded(px(2.0)).bg(line_2))
                                .child(div().h(px(3.5)).w(px(62.0)).rounded(px(2.0)).bg(line_2)),
                        ),
                ),
        )
}

fn render_keycaps(combo: &str, font_family: &str, p: &SettingsPalette, t: &VeloTheme) -> Div {
    let groups: Vec<&str> = combo.split(" / ").collect();
    let mut row = div().flex().items_center().gap(px(6.0));

    for (gi, group) in groups.into_iter().enumerate() {
        if gi > 0 {
            row = row.child(
                div()
                    .text_size(t.fs_xs())
                    .text_color(t.text_3)
                    .child("/"),
            );
        }
        let mut chord = div().flex().items_center().gap(px(3.5));
        for token in group.split_whitespace() {
            chord = chord.child(
                div()
                    .min_w(px(23.0))
                    .h(px(22.0))
                    .px(px(6.0))
                    .rounded(px(5.0))
                    .bg(p.kbd_bg)
                    .border_1()
                    .border_b_2()
                    .border_color(p.kbd_border)
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family(font_family.to_string())
                    .text_size(t.fs_xs())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.text_1)
                    .child(token.to_string()),
            );
        }
        row = row.child(chord);
    }
    row
}

impl VeloDbApp {
    pub(super) fn modal_settings(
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
                            .child(format!("VeloDB v{}", updater::CURRENT)),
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

    fn render_settings_general(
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
                                    cx.notify();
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

        let appearance_section = settings_section(
            tr("外观与材质", "APPEARANCE & MATERIAL"),
            settings_card(p, t).child(theme_cards).child(settings_row(
                tr("macOS 毛玻璃透明效果", "macOS Vibrancy"),
                tr(
                    "为主窗口与侧边栏启用半透明磨砂质感",
                    "Enable translucent vibrancy for windows and sidebars",
                ),
                self.toggle_pill(
                    "set-vibrancy",
                    s.vibrancy,
                    t,
                    cx.listener(|this, _, _, cx| {
                        this.data.settings.vibrancy = !this.data.settings.vibrancy;
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    }),
                ),
                true,
                p,
                t,
            )),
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

    #[allow(clippy::too_many_arguments)]
    fn render_font_picker(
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

    fn render_settings_grid(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.data.settings;

        let mono_font = cx.theme().mono_font_family.to_string();

        let limit_ctrl = settings_segmented(
            [50usize, 100, 500, 1000]
                .into_iter()
                .map(|lim| {
                    (
                        SharedString::from(lim.to_string()),
                        s.default_limit == lim,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.settings.default_limit = lim;
                            save_settings(&this.data.settings);
                            this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }))
                            as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                    )
                })
                .collect(),
            "set-limit-seg",
            true,
            Some(&mono_font),
            p,
            t,
        );

        let null_ctrl = settings_segmented(
            ["NULL", "∅", "(null)"]
                .into_iter()
                .map(|lbl| {
                    (
                        SharedString::from(lbl),
                        s.null_label == lbl,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.settings.null_label = lbl.into();
                            save_settings(&this.data.settings);
                            this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }))
                            as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                    )
                })
                .collect(),
            "set-null-seg",
            true,
            Some(&mono_font),
            p,
            t,
        );

        let tz_ctrl = settings_segmented(
            vec![
                (
                    "UTC".into(),
                    s.timezone != "Local",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.timezone = "UTC".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
                (
                    tr("本地时区", "Local").into(),
                    s.timezone == "Local",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.timezone = "Local".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
            ],
            "set-tz-seg",
            false,
            None,
            p,
            t,
        );

        div()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(settings_section(
                tr("数据加载与导航", "LOADING & NAVIGATION"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("默认分页 LIMIT", "Default Page LIMIT"),
                        tr(
                            "打开数据表时默认单页拉取的行数上限",
                            "Number of rows fetched per page when opening a table",
                        ),
                        limit_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("外键快捷跳转", "Foreign Key Jump"),
                        tr(
                            "在外键单元格展示跳转指示，一键定位关联表记录",
                            "Show jump icons on foreign key cells to inspect referenced rows",
                        ),
                        self.toggle_pill(
                            "set-fk-jump",
                            s.show_fk_jump,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.settings.show_fk_jump =
                                    !this.data.settings.show_fk_jump;
                                save_settings(&this.data.settings);
                                this.maybe_auto_push_sync(cx);
                                cx.notify();
                            }),
                        ),
                        true,
                        p,
                        t,
                    )),
                t,
            ))
            .child(settings_section(
                tr("值格式化", "VALUE FORMATTING"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("NULL 空值占位符", "NULL Placeholder"),
                        tr(
                            "空值单元格中显示的视觉占位文案",
                            "Visual placeholder rendered for NULL cell values",
                        ),
                        null_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("时间戳时区", "Timestamp Timezone"),
                        tr(
                            "快速填充当前时间（NOW）时使用的基准时区",
                            "Timezone used when inserting current timestamps",
                        ),
                        tz_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("数值千分位分隔符", "Thousands Separator"),
                        tr(
                            "为 int4 / int8 整数列启用千分位逗号（如 1,234,567）",
                            "Format int4 / int8 numeric columns with commas (e.g. 1,234,567)",
                        ),
                        self.toggle_pill(
                            "set-thousand",
                            s.thousand_sep,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.settings.thousand_sep =
                                    !this.data.settings.thousand_sep;
                                save_settings(&this.data.settings);
                                this.maybe_auto_push_sync(cx);
                                cx.notify();
                            }),
                        ),
                        true,
                        p,
                        t,
                    )),
                t,
            ))
            .into_any_element()
    }

    fn render_settings_editor(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.data.settings;

        let tab_ctrl = settings_segmented(
            vec![
                (
                    tr("2 空格", "2 Spaces").into(),
                    s.tab_size <= 2,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.tab_size = 2;
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
                (
                    tr("4 空格", "4 Spaces").into(),
                    s.tab_size > 2,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.tab_size = 4;
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
            ],
            "set-tab-seg",
            false,
            None,
            p,
            t,
        );

        let run_ctrl = settings_segmented(
            vec![
                (
                    tr("光标所在语句", "At Cursor").into(),
                    s.run_behavior != "all",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.run_behavior = "statement".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
                (
                    tr("全部语句", "All Statements").into(),
                    s.run_behavior == "all",
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.settings.run_behavior = "all".into();
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    })),
                ),
            ],
            "set-run-seg",
            false,
            None,
            p,
            t,
        );

        let editor_font_size = s.editor_font_size.clamp(MIN_FONT_SIZE, MAX_EDITOR_FONT_SIZE);
        let editor_fs_ctrl = div()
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
                    .child(format!("{}px", editor_font_size)),
            )
            .child(settings_segmented(
                [11u16, 12, 13, 14, 15, 16, 18]
                    .into_iter()
                    .map(|sz| {
                        (
                            SharedString::from(sz.to_string()),
                            editor_font_size == sz,
                            Box::new(cx.listener(move |this, _, window, cx| {
                                this.data.settings.editor_font_size = sz;
                                this.sync_component_theme(window, cx);
                                save_settings(&this.data.settings);
                                this.maybe_auto_push_sync(cx);
                                this.notify_all_views(cx);
                            }))
                                as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                        )
                    })
                    .collect(),
                "set-ed-fs-seg",
                false,
                None,
                p,
                t,
            ))
            .into_any_element();

        div()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(settings_section(
                tr("显示与格式化", "DISPLAY & FORMATTING"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("编辑器字号", "Editor Font Size"),
                        tr(
                            "单独调整 SQL、JSON 与文档编辑器的代码字号",
                            "Adjust code font size for SQL, JSON, and document editors",
                        ),
                        editor_fs_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("显示行号", "Show Line Numbers"),
                        tr(
                            "在 SQL、JSON 与文档编辑器左侧显示行号槽",
                            "Display line numbers in SQL, JSON, and document editors",
                        ),
                        self.toggle_pill(
                            "set-line-nums",
                            s.show_line_numbers,
                            t,
                            cx.listener(|this, _, window, cx| {
                                this.data.settings.show_line_numbers =
                                    !this.data.settings.show_line_numbers;
                                this.sync_all_editor_line_numbers(window, cx);
                                save_settings(&this.data.settings);
                                this.maybe_auto_push_sync(cx);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("缩进宽度", "Indent Width"),
                        tr(
                            "格式化 SQL 与建表 DDL 时使用的空格缩进数",
                            "Number of spaces used when formatting SQL and DDL",
                        ),
                        tab_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("关键字自动大写", "Uppercase Keywords"),
                        tr(
                            "格式化 SQL 时自动将 SELECT / WHERE 等关键字转为大写",
                            "Automatically uppercase SQL keywords when formatting",
                        ),
                        self.toggle_pill(
                            "set-upper",
                            s.auto_uppercase,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.settings.auto_uppercase =
                                    !this.data.settings.auto_uppercase;
                                save_settings(&this.data.settings);
                                this.maybe_auto_push_sync(cx);
                                cx.notify();
                            }),
                        ),
                        true,
                        p,
                        t,
                    )),
                t,
            ))
            .child(settings_section(
                tr("执行行为", "EXECUTION"),
                settings_card(p, t).child(settings_row(
                    tr("默认执行范围", "Default Run Scope"),
                    tr(
                        "无选中文本时按 ⌘⏎ 执行光标所在语句还是整个脚本",
                        "When nothing is selected, whether ⌘⏎ runs the statement at cursor or the full script",
                    ),
                    run_ctrl,
                    true,
                    p,
                    t,
                )),
                t,
            ))
            .into_any_element()
    }

    fn render_settings_safety(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.data.settings;

        let timeout_ctrl = settings_segmented(
            [
                (10_u64, tr("10s", "10s")),
                (30_u64, tr("30s", "30s")),
                (60_u64, tr("60s", "60s")),
                (120_u64, tr("120s", "120s")),
                (0_u64, tr("不限时", "Off")),
            ]
            .into_iter()
            .map(|(secs, label)| {
                (
                    SharedString::from(label),
                    s.query_timeout_secs == secs,
                    Box::new(cx.listener(move |this, _, _, cx| {
                        this.data.settings.query_timeout_secs = secs;
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        cx.notify();
                    }))
                        as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                )
            })
            .collect(),
            "set-timeout-seg",
            false,
            None,
            p,
            t,
        );

        let safe_banner = div()
            .px(px(16.0))
            .py(px(12.0))
            .rounded(px(11.0))
            .bg(if s.safe_mode {
                t.green_soft
            } else {
                t.amber_soft
            })
            .border_1()
            .border_color(with_alpha(
                if s.safe_mode { t.green } else { t.amber },
                0.28,
            ))
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(hgi(
                if s.safe_mode { "shield-check" } else { "alert" },
                16.0,
                if s.safe_mode { t.green } else { t.amber },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(t.fs_sm())
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if s.safe_mode { t.green } else { t.amber })
                    .child(if s.safe_mode {
                        tr(
                            "写操作保护已启用：表格增删改均进入暂存区，预览 SQL 确认后再提交。",
                            "Write protection is active: table edits are staged for review before committing.",
                        )
                    } else {
                        tr(
                            "安全模式已关闭：请留意生产环境表数据的变更操作。",
                            "Safe mode is disabled: exercise caution when editing production tables.",
                        )
                    }),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(safe_banner)
            .child(settings_section(
                tr("写操作保护", "WRITE PROTECTION"),
                settings_card(p, t).child(settings_row(
                    tr("安全模式（暂存修改）", "Safe Mode (Stage Edits)"),
                    tr(
                        "默认将表格增删改写入暂存区，手动提交后才执行写入",
                        "Stage table edits by default and execute only when explicitly committed",
                    ),
                    self.toggle_pill(
                        "set-safe-mode",
                        s.safe_mode,
                        t,
                        cx.listener(|this, _, _, cx| {
                            this.data.settings.safe_mode = !this.data.settings.safe_mode;
                            save_settings(&this.data.settings);
                            this.maybe_auto_push_sync(cx);
                            cx.notify();
                        }),
                    ),
                    true,
                    p,
                    t,
                )),
                t,
            ))
            .child(settings_section(
                tr("查询超时控制", "QUERY TIMEOUT"),
                settings_card(p, t).child(settings_row(
                    tr("SQL 查询超时", "SQL Query Timeout"),
                    tr(
                        "超过指定时间后自动中止 SQL 工作台查询，避免长查询拖慢连接",
                        "Automatically cancel SQL workbench queries after this duration",
                    ),
                    timeout_ctrl,
                    true,
                    p,
                    t,
                )),
                t,
            ))
            .into_any_element()
    }

    fn render_settings_keys(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &Context<Self>,
    ) -> AnyElement {
        let font_family = cx.theme().mono_font_family.to_string();

        let groups: [(&'static str, &[(&'static str, &'static str)]); 3] = [
            (
                tr("导航与搜索", "NAVIGATION & SEARCH"),
                &[
                    (
                        tr(
                            "全局命令面板（搜表 / 切库 / 切连接 / 命令）",
                            "Command Palette (Tables / DBs / Connections / Commands)",
                        ),
                        "⌘ K",
                    ),
                    (
                        tr("全局跨表数据搜索", "Global Cross-Table Data Search"),
                        "⌘ ⇧ F",
                    ),
                    (
                        tr("全局执行日志", "Global Execution Log"),
                        "⌘ ⇧ H",
                    ),
                    (
                        tr("在当前数据表结果中查找", "Find in Current Table / Results"),
                        "⌘ F",
                    ),
                    (
                        tr("切换侧栏 / 切换右侧检视器", "Toggle Sidebar / Toggle Inspector"),
                        "⌘ B / ⌘ J",
                    ),
                    (tr("打开偏好设置", "Open Preferences"), "⌘ ,"),
                ],
            ),
            (
                tr("标签页与窗口", "TABS & WINDOWS"),
                &[
                    (tr("新建 SQL 标签页", "New SQL Tab"), "⌘ T"),
                    (
                        tr(
                            "关闭当前标签页 / 重新打开关闭的标签页",
                            "Close Tab / Reopen Closed Tab",
                        ),
                        "⌘ W / ⌘ ⇧ T",
                    ),
                    (
                        tr(
                            "切换第 1–9 个标签页 / 前后切换",
                            "Switch to Tab 1–9 / Prev & Next Tab",
                        ),
                        "⌘ 1–9 / ⌘ ⇧ [ ]",
                    ),
                    (
                        tr("新建独立窗口 / 新建连接", "New Window / New Connection"),
                        "⌘ N / ⌘ ⇧ N",
                    ),
                    (
                        tr("关闭弹窗或取消编辑", "Dismiss Modal or Cancel Edit"),
                        "Esc",
                    ),
                ],
            ),
            (
                tr("SQL 与数据操作", "SQL & DATA ACTIONS"),
                &[
                    (
                        tr("运行 SQL 查询 / 停止运行", "Run SQL Query / Stop Query"),
                        "⌘ ⏎ / ⌘ .",
                    ),
                    (
                        tr(
                            "查看执行计划 (EXPLAIN) / 格式化 SQL",
                            "Run EXPLAIN / Format SQL",
                        ),
                        "⌘ ⇧ E / ⌘ ⇧ L",
                    ),
                    (
                        tr("打开 / 保存 SQL 文件", "Open / Save SQL File"),
                        "⌘ O / ⌘ S",
                    ),
                    (
                        tr(
                            "刷新当前数据 / 监控 / ER 图",
                            "Refresh Data / Monitor / ER Diagram",
                        ),
                        "⌘ R",
                    ),
                    (
                        tr(
                            "网格内联编辑单元格 / 快速预览检视器",
                            "Edit Cell Inline / Quick Inspector Preview",
                        ),
                        "Enter / Space",
                    ),
                ],
            ),
        ];

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .children(groups.into_iter().map(|(title, items)| {
                let len = items.len();
                settings_section(
                    title,
                    settings_card(p, t).children(items.iter().enumerate().map(|(i, &(name, k))| {
                        let is_last = i + 1 == len;
                        div()
                            .px(px(18.0))
                            .py(px(11.0))
                            .when(!is_last, |d| d.border_b_1().border_color(p.card_divider))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_size(t.fs_md())
                                    .text_color(t.text_1)
                                    .child(name),
                            )
                            .child(div().flex_shrink_0().child(render_keycaps(k, &font_family, p, t)))
                    })),
                    t,
                )
            }))
            .into_any_element()
    }

    fn render_settings_sync(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sync = &self.data.sync_config;
        let busy = self.data.sync_busy;
        let conn_count = self.data.connections.len();
        let Some(si) = self.sync_inputs.as_ref() else {
            return div().into_any_element();
        };

        let field_box = |label: &'static str, input_el: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap(px(5.0))
                .child(
                    div()
                        .text_size(t.fs_sm())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.text_2)
                        .child(label),
                )
                .child(
                    div()
                        .rounded(px(8.0))
                        .bg(p.input_bg)
                        .border_1()
                        .border_color(p.card_border)
                        .px(px(10.0))
                        .py(px(2.0))
                        .child(input_el),
                )
        };

        let provider_ctrl = settings_segmented(
            [SyncProvider::S3, SyncProvider::WebDav]
                .into_iter()
                .map(|prov| {
                    (
                        SharedString::from(prov.display_name()),
                        sync.provider == prov,
                        Box::new(cx.listener(move |this, _, _, cx| {
                            this.data.sync_config.provider = prov;
                            save_sync_config(&this.data.sync_config);
                            cx.notify();
                        }))
                            as Box<dyn Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App)>,
                    )
                })
                .collect(),
            "sync-prov-seg",
            false,
            None,
            p,
            t,
        );

        let provider_form: AnyElement = match sync.provider {
            SyncProvider::S3 => settings_section(
                tr(
                    "S3 兼容存储配置 · AWS S3 / R2 / MinIO / OSS / COS",
                    "S3-COMPATIBLE STORAGE · AWS S3 / R2 / MINIO / OSS / COS",
                ),
                settings_card(p, t)
                    .p(px(18.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(12.0))
                            .child(field_box(
                                tr("Endpoint 地址", "Endpoint URL"),
                                Input::new(&si.s3_endpoint)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md())
                                    .into_any_element(),
                            ))
                            .child(field_box(
                                tr("Region 区域", "Region"),
                                Input::new(&si.s3_region)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md())
                                    .into_any_element(),
                            ))
                            .child(field_box(
                                tr("Bucket 存储桶", "Bucket"),
                                Input::new(&si.s3_bucket)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md())
                                    .into_any_element(),
                            ))
                            .child(field_box(
                                tr("远端对象路径 (Object Key)", "Object Key"),
                                Input::new(&si.s3_key)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md())
                                    .into_any_element(),
                            ))
                            .child(field_box(
                                "Access Key ID",
                                Input::new(&si.s3_ak)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md())
                                    .into_any_element(),
                            ))
                            .child(field_box(
                                "Secret Access Key",
                                Input::new(&si.s3_sk)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md())
                                    .into_any_element(),
                            )),
                    )
                    .child(field_box(
                        tr(
                            "Session Token（可选，临时凭证使用）",
                            "Session Token (Optional, for temporary credentials)",
                        ),
                        Input::new(&si.s3_token)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(t.control_h())
                            .text_size(t.fs_md())
                            .into_any_element(),
                    ))
                    .child(
                        div()
                            .pt(px(10.0))
                            .border_t_1()
                            .border_color(p.card_divider)
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.0))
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
                                            .child(tr("Path-Style 路径风格访问", "Path-Style Access")),
                                    )
                                    .child(
                                        div()
                                            .text_size(t.fs_sm())
                                            .text_color(t.text_3)
                                            .child(tr(
                                                "MinIO / R2 / 自建 S3 推荐开启；OSS 等可按需关闭",
                                                "Recommended for MinIO / R2 / self-hosted S3; disable if required by OSS",
                                            )),
                                    ),
                            )
                            .child(self.toggle_pill(
                                "set-sync-path-style",
                                sync.s3.path_style,
                                t,
                                cx.listener(|this, _, _, cx| {
                                    this.data.sync_config.s3.path_style =
                                        !this.data.sync_config.s3.path_style;
                                    save_sync_config(&this.data.sync_config);
                                    cx.notify();
                                }),
                            )),
                    ),
                t,
            )
            .into_any_element(),

            SyncProvider::WebDav => settings_section(
                tr(
                    "WebDAV 配置 · 坚果云 / Nextcloud / Synology / Alist",
                    "WEBDAV SETTINGS · NEXTCLOUD / OWNCLOUD / SYNOLOGY / ALIST",
                ),
                settings_card(p, t)
                    .p(px(18.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(field_box(
                        tr("WebDAV 服务地址 (Endpoint URL)", "WebDAV Endpoint URL"),
                        Input::new(&si.dav_endpoint)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(t.control_h())
                            .text_size(t.fs_md())
                            .into_any_element(),
                    ))
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(12.0))
                            .child(field_box(
                                tr("用户名", "Username"),
                                Input::new(&si.dav_user)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md())
                                    .into_any_element(),
                            ))
                            .child(field_box(
                                tr("密码 / 应用专用密码", "Password / App Password"),
                                Input::new(&si.dav_pass)
                                    .appearance(false)
                                    .px_0()
                                    .py_0()
                                    .h(t.control_h())
                                    .text_size(t.fs_md())
                                    .into_any_element(),
                            )),
                    )
                    .child(field_box(
                        tr(
                            "远端文件路径（自动创建父目录）",
                            "Remote File Path (parent folders auto-created)",
                        ),
                        Input::new(&si.dav_path)
                            .appearance(false)
                            .px_0()
                            .py_0()
                            .h(t.control_h())
                            .text_size(t.fs_md())
                            .into_any_element(),
                    )),
                t,
            )
            .into_any_element(),
        };

        let strategy_ctrl = settings_segmented(
            vec![
                (
                    tr("合并保留本地", "Merge").into(),
                    sync.pull_strategy == SyncPullStrategy::Merge,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.sync_config.pull_strategy = SyncPullStrategy::Merge;
                        save_sync_config(&this.data.sync_config);
                        cx.notify();
                    })),
                ),
                (
                    tr("完全覆盖本地", "Overwrite").into(),
                    sync.pull_strategy == SyncPullStrategy::Overwrite,
                    Box::new(cx.listener(|this, _, _, cx| {
                        this.data.sync_config.pull_strategy = SyncPullStrategy::Overwrite;
                        save_sync_config(&this.data.sync_config);
                        cx.notify();
                    })),
                ),
            ],
            "set-sync-strat-seg",
            false,
            None,
            p,
            t,
        );

        let status_text = self
            .data
            .sync_status_msg
            .clone()
            .unwrap_or_else(|| {
                tf!(
                    "当前本地共 {conn_count} 个主机连接 · 同步文件保存于远端配置快照",
                    "{conn_count} local connections · synced to remote snapshot"
                )
            });

        div()
            .flex()
            .flex_col()
            .gap(px(20.0))
            .child(settings_section(
                tr("同步服务", "SYNC SERVICE"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("启用云端配置同步", "Enable Cloud Sync"),
                        tr(
                            "跨设备同步全部主机连接（含凭证与 SSH 配置）及应用偏好",
                            "Sync all connection profiles (including credentials & SSH) and preferences across devices",
                        ),
                        self.toggle_pill(
                            "set-sync-enabled",
                            sync.enabled,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.sync_config.enabled = !this.data.sync_config.enabled;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("存储后端协议", "Storage Provider"),
                        tr(
                            "选择 S3 对象存储或 WebDAV 网盘作为远端快照后端",
                            "Choose S3 object storage or WebDAV as your remote snapshot backend",
                        ),
                        provider_ctrl,
                        true,
                        p,
                        t,
                    )),
                t,
            ))
            .child(provider_form)
            .child(settings_section(
                tr("同步策略与自动化", "STRATEGY & AUTOMATION"),
                settings_card(p, t)
                    .child(settings_row(
                        tr("拉取冲突策略", "Pull Conflict Strategy"),
                        tr(
                            "从云端拉取时对本地连接列表的合并或覆盖策略",
                            "How to reconcile connections when pulling from cloud",
                        ),
                        strategy_ctrl,
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("同步 SQL 片段与收藏表", "Sync Snippets & Favorites"),
                        tr(
                            "除连接与偏好外，同时同步已保存的 SQL 片段与收藏表",
                            "Also sync saved SQL snippets and favorited tables",
                        ),
                        self.toggle_pill(
                            "set-sync-extras",
                            sync.sync_snippets && sync.sync_favorites,
                            t,
                            cx.listener(|this, _, _, cx| {
                                let next = !(this.data.sync_config.sync_snippets
                                    && this.data.sync_config.sync_favorites);
                                this.data.sync_config.sync_snippets = next;
                                this.data.sync_config.sync_favorites = next;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("启动时自动拉取配置", "Auto-Pull on Launch"),
                        tr(
                            "打开 VeloDB 时自动从云端同步最新连接与设置",
                            "Automatically pull latest connections and settings on launch",
                        ),
                        self.toggle_pill(
                            "set-sync-auto-startup",
                            sync.auto_sync_on_startup,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.sync_config.auto_sync_on_startup =
                                    !this.data.sync_config.auto_sync_on_startup;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        false,
                        p,
                        t,
                    ))
                    .child(settings_row(
                        tr("变更时自动上传", "Auto-Push on Change"),
                        tr(
                            "编辑连接或调整设置后自动静默上传至云端",
                            "Silently push changes after editing connections or preferences",
                        ),
                        self.toggle_pill(
                            "set-sync-auto-push",
                            sync.auto_push_on_change,
                            t,
                            cx.listener(|this, _, _, cx| {
                                this.data.sync_config.auto_push_on_change =
                                    !this.data.sync_config.auto_push_on_change;
                                save_sync_config(&this.data.sync_config);
                                cx.notify();
                            }),
                        ),
                        true,
                        p,
                        t,
                    )),
                t,
            ))
            // Status strip + Action Bar Card
            .child(
                settings_card(p, t)
                    .p(px(16.0))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .size(px(7.0))
                                    .rounded_full()
                                    .bg(if sync.enabled { t.green } else { t.text_3 })
                                    .flex_shrink_0(),
                            )
                            .child(
                                div()
                                    .text_size(t.fs_sm())
                                    .text_color(t.text_2)
                                    .child(status_text),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("sync-save-btn")
                                            .h(px(32.0))
                                            .px(px(13.0))
                                            .rounded(px(8.0))
                                            .bg(p.track_bg)
                                            .border_1()
                                            .border_color(p.card_border)
                                            .text_size(t.fs_md())
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(t.border_strong))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.save_sync_settings_from_inputs(cx);
                                            }))
                                            .child(tr("保存配置", "Save Settings")),
                                    )
                                    .child(
                                        div()
                                            .id("sync-test-btn")
                                            .h(px(32.0))
                                            .px(px(13.0))
                                            .rounded(px(8.0))
                                            .bg(p.track_bg)
                                            .border_1()
                                            .border_color(p.card_border)
                                            .text_size(t.fs_md())
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .cursor_pointer()
                                            .hover(|s| s.border_color(t.border_strong))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.test_sync_connection_action(cx);
                                            }))
                                            .child(if busy {
                                                tr("处理中…", "Working…")
                                            } else {
                                                tr("测试连接", "Test Connection")
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .id("sync-pull-btn")
                                            .h(px(32.0))
                                            .px(px(13.0))
                                            .rounded(px(8.0))
                                            .bg(p.track_bg)
                                            .border_1()
                                            .border_color(t.border_strong)
                                            .text_size(t.fs_md())
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(t.text_1)
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.bg(p.nav_hover_bg))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.pull_sync_now(false, cx);
                                            }))
                                            .child(hgi("download", 13.5, t.text_1))
                                            .child(tr("从云端拉取", "Pull")),
                                    )
                                    .child(
                                        div()
                                            .id("sync-push-btn")
                                            .h(px(32.0))
                                            .px(px(14.0))
                                            .rounded(px(8.0))
                                            .bg(t.accent)
                                            .text_color(gpui::white())
                                            .text_size(t.fs_md())
                                            .font_weight(FontWeight::MEDIUM)
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .cursor_pointer()
                                            .hover(|s| s.opacity(0.90))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.push_sync_now(false, cx);
                                            }))
                                            .child(hgi("upload", 13.5, gpui::white()))
                                            .child(tr("上传到云端", "Push")),
                                    ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_settings_advanced(
        &self,
        p: &SettingsPalette,
        t: &VeloTheme,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let s = &self.data.settings;
        let toml_preview = s.to_toml_string();
        let toml_copy = toml_preview.clone();
        let font_family = cx.theme().mono_font_family.to_string();

        let config_card = settings_card(p, t)
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .px(px(16.0))
                    .py(px(11.0))
                    .bg(p.code_header_bg)
                    .border_b_1()
                    .border_color(p.card_divider)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(hgi("file-code", 14.0, t.text_3))
                            .child(
                                div()
                                    .font_family(font_family.clone())
                                    .text_size(t.fs_sm())
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(t.text_2)
                                    .child("~/.config/velodb/settings.toml"),
                            )
                            .child(settings_pill_badge("TOML", t.surface_2, t.text_3, t)),
                    )
                    .child(
                        div()
                            .id("copy-toml-btn")
                            .h(px(27.0))
                            .px(px(11.0))
                            .rounded(px(7.0))
                            .bg(t.accent_soft)
                            .border_1()
                            .border_color(with_alpha(t.accent, 0.25))
                            .text_color(t.accent)
                            .text_size(t.fs_sm())
                            .font_weight(FontWeight::MEDIUM)
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(with_alpha(t.accent, 0.22)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    toml_copy.clone(),
                                ));
                                this.show_toast(
                                    tr("已复制 settings.toml", "Copied settings.toml"),
                                    cx,
                                );
                            }))
                            .child(hgi("copy", 12.5, t.accent))
                            .child(tr("复制配置", "Copy")),
                    ),
            )
            .child(
                div()
                    .bg(p.code_bg)
                    .px(px(16.0))
                    .py(px(14.0))
                    .max_h(px(290.0))
                    .overflow_y_scrollbar()
                    .font_family(font_family)
                    .text_size(t.fs_sm())
                    .text_color(t.text_2)
                    .child(toml_preview),
            );

        let reset_card = div()
            .w_full()
            .rounded(px(12.0))
            .bg(p.card_bg)
            .border_1()
            .border_color(with_alpha(t.red, if t.is_dark { 0.26 } else { 0.22 }))
            .px(px(18.0))
            .py(px(15.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(18.0))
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
                            .child(tr("恢复默认偏好设置", "Reset All Preferences")),
                    )
                    .child(
                        div()
                            .text_size(t.fs_sm())
                            .text_color(t.text_3)
                            .child(tr(
                                "将外观、网格、编辑器与安全选项重置为出厂默认值（不影响已保存的数据库连接）",
                                "Restore appearance, grid, editor, and safety preferences to defaults without affecting saved connections",
                            )),
                    ),
            )
            .child(
                div()
                    .id("reset-settings-btn")
                    .h(px(32.0))
                    .px(px(14.0))
                    .rounded(px(8.0))
                    .bg(t.red_soft)
                    .border_1()
                    .border_color(with_alpha(t.red, 0.30))
                    .text_color(t.red)
                    .text_size(t.fs_md())
                    .font_weight(FontWeight::MEDIUM)
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_shrink_0()
                    .cursor_pointer()
                    .hover(|s| s.bg(with_alpha(t.red, 0.22)))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.data.settings = AppSettings::default();
                        this.sync_component_theme(window, cx);
                        this.sync_all_editor_line_numbers(window, cx);
                        save_settings(&this.data.settings);
                        this.maybe_auto_push_sync(cx);
                        this.show_toast(
                            tr("已恢复默认设置", "Preferences reset to defaults"),
                            cx,
                        );
                        this.notify_all_views(cx);
                    }))
                    .child(hgi("refresh", 13.0, t.red))
                    .child(tr("恢复默认", "Reset")),
            );

        div()
            .flex()
            .flex_col()
            .gap(px(22.0))
            .child(settings_section(
                tr("配置文件实时预览", "LIVE CONFIGURATION FILE"),
                config_card,
                t,
            ))
            .child(settings_section(
                tr("重置", "DANGER ZONE"),
                reset_card,
                t,
            ))
            .into_any_element()
    }
}
