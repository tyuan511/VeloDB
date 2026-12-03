use crate::ui::{icons::hgi, theme::VeloTheme};
use gpui::{div, prelude::*, px, App, Div, ElementId, SharedString, Window};
use gpui_base::{Checkbox, CheckboxState};

pub(super) fn checkbox_size(t: &VeloTheme) -> f32 {
    (t.font_size + 2.0).clamp(14.0, 16.0)
}

pub(super) fn checkbox_indicator(checked: bool, size: f32, t: &VeloTheme) -> Div {
    let radius = (size * 0.25).clamp(3.5, 4.5);
    div()
        .size(px(size))
        .flex_none()
        .rounded(px(radius))
        .border_1()
        .flex()
        .items_center()
        .justify_center()
        .border_color(if checked { t.accent } else { t.text_3 })
        .bg(if checked { t.accent } else { t.panel_bg })
        .when(checked, |d| {
            d.child(hgi("check", (size - 2.0).max(10.0), gpui::white()))
        })
}

pub(super) fn checkbox_only(
    id: impl Into<ElementId>,
    accessibility_label: impl Into<SharedString>,
    checked: bool,
    t: &VeloTheme,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Checkbox {
    let size = checkbox_size(t);
    Checkbox::new(id)
        .checked(checked)
        .accessibility_label(accessibility_label)
        .on_change(move |next, _, window, cx| {
            let is_checked = next == CheckboxState::Checked;
            on_change(&is_checked, window, cx);
        })
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(5.0))
        .border_1()
        .border_color(gpui::transparent_black())
        .cursor_pointer()
        .focus_visible(|s| s.border_color(t.accent))
        .child(checkbox_indicator(checked, size, t))
}

pub(super) fn checkbox_control(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    t: &VeloTheme,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Checkbox {
    let label = label.into();
    let size = checkbox_size(t);
    Checkbox::new(id)
        .checked(checked)
        .accessibility_label(label.clone())
        .on_change(move |next, _, window, cx| {
            let is_checked = next == CheckboxState::Checked;
            on_change(&is_checked, window, cx);
        })
        .flex()
        .items_center()
        .gap(px(6.0))
        .px(px(4.0))
        .py(px(2.0))
        .rounded(px(5.0))
        .border_1()
        .border_color(gpui::transparent_black())
        .text_size(t.fs_sm())
        .text_color(if checked { t.text_1 } else { t.text_2 })
        .cursor_pointer()
        .hover(|s| s.bg(t.surface_1))
        .focus_visible(|s| s.border_color(t.accent))
        .child(checkbox_indicator(checked, size, t))
        .child(div().whitespace_nowrap().child(label))
}

pub(super) fn checkbox_row(
    id: impl Into<ElementId>,
    accessibility_label: impl Into<SharedString>,
    checked: bool,
    indicator_size: f32,
    t: &VeloTheme,
    on_change: impl Fn(&bool, &mut Window, &mut App) + 'static,
) -> Checkbox {
    Checkbox::new(id)
        .checked(checked)
        .accessibility_label(accessibility_label)
        .on_change(move |next, _, window, cx| {
            let is_checked = next == CheckboxState::Checked;
            on_change(&is_checked, window, cx);
        })
        .w_full()
        .flex()
        .items_center()
        .border_1()
        .border_color(gpui::transparent_black())
        .cursor_pointer()
        .focus_visible(|s| s.border_color(t.accent))
        .child(checkbox_indicator(checked, indicator_size, t))
}
