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
use gpui_component::input::{Input, InputState};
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
        SettingsCategory::Terminal => ("terminal", t.green),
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


mod editor_safety_keys;
mod font_picker;
mod general_tab;
mod layout_shell;
mod sync_advanced;
mod terminal_tab;
