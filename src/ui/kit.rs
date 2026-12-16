use crate::ui::icons::hgi;
use crate::ui::sidebar::{build_sidebar_tooltip, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::syntax_highlighter::highlight_sql_styled_text;
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    div, prelude::*, px, App, Div, ElementId, Entity, FontWeight, Hsla, SharedString, Stateful,
    Styled,
};
use gpui_component::input::{Input, InputState};
use gpui_component::ActiveTheme as _;

/// Standard modal/dialog text input wrapper matching VeloDB's Liquid Glass style.
pub(super) fn input_frame(input: &Entity<InputState>, t: &VeloTheme) -> Div {
    div()
        .rounded(px(9.0))
        .bg(t.glass_capsule_bg())
        .border_1()
        .border_color(t.glass_rim())
        .px(px(10.0))
        .py(px(2.0))
        .child(
            Input::new(input)
                .appearance(false)
                .px_0()
                .py_0()
                .h(t.control_h())
                .text_size(t.fs_md()),
        )
}

/// Compact inline input box for table/column editor rows (`26px` height, `panel_bg` fill).
pub(super) fn compact_input(input: &Entity<InputState>, t: &VeloTheme) -> Div {
    div()
        .px(px(8.0))
        .rounded(px(4.0))
        .bg(t.panel_bg)
        .border_1()
        .border_color(t.border)
        .child(
            Input::new(input)
                .appearance(false)
                .px_0()
                .py_0()
                .h(px(26.0))
                .text_size(t.fs_sm()),
        )
}

pub(super) fn field_label(label: impl Into<SharedString>, t: &VeloTheme) -> Div {
    div()
        .text_size(t.fs_sm())
        .font_weight(FontWeight::MEDIUM)
        .text_color(t.text_2)
        .child(label.into())
}

pub(super) fn labeled_input(
    label: impl Into<SharedString>,
    input: &Entity<InputState>,
    t: &VeloTheme,
) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(5.0))
        .child(field_label(label, t))
        .child(input_frame(input, t))
}

pub(super) fn badge_pill(
    text: impl Into<SharedString>,
    bg: Hsla,
    fg: Hsla,
    t: &VeloTheme,
) -> Div {
    div()
        .px(px(7.0))
        .py(px(1.5))
        .rounded_full()
        .bg(bg)
        .text_size(t.fs_xs())
        .text_color(fg)
        .child(text.into())
}

pub(super) fn muted_badge(text: impl Into<SharedString>, t: &VeloTheme) -> Div {
    badge_pill(text, t.surface_2, t.text_3, t)
}

pub(super) fn small_action_btn(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    t: &VeloTheme,
) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(9.0))
        .py(px(3.0))
        .rounded_full()
        .bg(t.glass_capsule_bg())
        .border_1()
        .border_color(t.glass_rim())
        .text_size(t.fs_xs())
        .text_color(t.text_2)
        .cursor_pointer()
        .hover(|s| s.bg(t.glass_hover_pill()).text_color(t.text_1))
        .child(label.into())
}

pub(super) fn toggle_chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
    t: &VeloTheme,
) -> Stateful<Div> {
    div()
        .id(id)
        .px(px(8.0))
        .py(px(3.0))
        .rounded_full()
        .text_size(t.fs_xs())
        .cursor_pointer()
        .bg(if active {
            t.accent_soft
        } else {
            t.glass_capsule_bg()
        })
        .border_1()
        .border_color(if active { t.accent } else { t.glass_rim() })
        .text_color(if active { t.accent } else { t.text_3 })
        .child(label.into())
}

pub(super) fn danger_soft_btn(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    t: &VeloTheme,
) -> Stateful<Div> {
    div()
        .id(id)
        .h(px(t.font_size + 21.0))
        .px(px(12.0))
        .rounded(px(8.0))
        .border_1()
        .border_color(with_alpha(t.red, 0.4))
        .bg(t.red_soft)
        .text_color(t.red)
        .text_size(t.fs_md())
        .font_weight(FontWeight::MEDIUM)
        .flex()
        .items_center()
        .cursor_pointer()
        .hover(|s| s.opacity(0.88))
        .child(label.into())
}

pub(super) fn danger_solid_btn(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    t: &VeloTheme,
) -> Stateful<Div> {
    div()
        .id(id)
        .min_w(px(76.0))
        .h(px(t.font_size + 23.0))
        .px(px(16.0))
        .rounded(px(8.0))
        .bg(t.red)
        .text_size(t.fs_lg())
        .font_weight(FontWeight::MEDIUM)
        .text_color(gpui::white())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(|s| s.opacity(0.9))
        .child(label.into())
}

pub(super) fn alert_banner(is_error: bool, text: impl Into<SharedString>, t: &VeloTheme) -> Div {
    let color = if is_error { t.red } else { t.amber };
    let bg = if is_error { t.red_soft } else { t.amber_soft };
    div()
        .p(px(10.0))
        .rounded(px(7.0))
        .bg(bg)
        .border_1()
        .border_color(with_alpha(color, 0.35))
        .flex()
        .items_center()
        .gap(px(8.0))
        .child(hgi("alert", 16.0, color))
        .child(
            div()
                .flex_1()
                .text_size(t.fs_md())
                .text_color(t.text_1)
                .child(text.into()),
        )
}

pub(super) fn sql_preview_box(
    title: impl Into<SharedString>,
    sql: String,
    is_danger: bool,
    t: &VeloTheme,
    cx: &App,
) -> Div {
    let preview = div()
        .px(px(10.0))
        .py(px(8.0))
        .rounded(px(6.0))
        .bg(t.surface_2)
        .border_1()
        .border_color(t.border)
        .font_family(cx.theme().mono_font_family.clone())
        .text_size(t.fs_sm());
    let preview = if is_danger {
        preview.text_color(t.red).child(sql)
    } else {
        preview.text_color(t.text_1).child(highlight_sql_styled_text(
            sql,
            cx.theme().highlight_theme.as_ref(),
        ))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(4.0))
        .child(div().text_size(t.fs_sm()).text_color(t.text_3).child(title.into()))
        .child(preview)
}

pub(super) fn icon_tooltip_btn(
    id: impl Into<ElementId>,
    size: f32,
    icon: &'static str,
    icon_size: f32,
    icon_color: Hsla,
    hover_bg: Hsla,
    tip: impl Into<String>,
    t: &VeloTheme,
) -> Stateful<Div> {
    let tip_str = tip.into();
    let tip_theme = *t;
    div()
        .id(id)
        .w(px(size))
        .h(px(size))
        .rounded_full()
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .tooltip_show_delay(SIDEBAR_TOOLTIP_DELAY)
        .tooltip(move |window, cx| build_sidebar_tooltip(tip_str.clone(), tip_theme, window, cx))
        .child(hgi(icon, icon_size, icon_color))
}
