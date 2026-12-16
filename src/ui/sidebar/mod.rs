use crate::adapter::{SchemaObject, SchemaObjectType};
use crate::i18n::{schema_group_label, tr};
use crate::tf;
use crate::ui::app::{ConnectionLoadKind, VeloDbApp};
use crate::ui::icons::hgi;
use crate::ui::state::{TabKind, TableDangerAction, TableSubview};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    deferred, div, prelude::*, px, uniform_list, AnyElement, AnyView, App, Context, Focusable,
    InteractiveElement, MouseButton, ParentElement, Styled, Window,
};
use gpui_component::input::Input;
use gpui_component::scroll::{ScrollableElement, Scrollbar};
use gpui_component::tooltip::Tooltip;
use gpui_component::InteractiveElementExt;
use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

pub(crate) const SIDEBAR_TOOLTIP_DELAY: Duration = Duration::from_millis(250);
pub(crate) const FAVORITES_GROUP_NAME: &str = "收藏";

#[derive(Clone)]
struct DraggedTab {
    tab_id: String,
    from_idx: usize,
    title: String,
    icon: &'static str,
    theme: VeloTheme,
}

struct DraggedTabView {
    title: String,
    icon: &'static str,
    theme: VeloTheme,
}

impl gpui::Render for DraggedTabView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .h(px(28.0))
            .max_w(px(210.0))
            .px(px(12.0))
            .rounded_full()
            .flex()
            .items_center()
            .gap(px(7.0))
            .text_size(t.fs_sm())
            .bg(t.popover_bg())
            .border_1()
            .border_color(t.glass_rim_strong())
            .text_color(t.text_1)
            .font_weight(gpui::FontWeight::MEDIUM)
            .shadow(t.glass_shadow())
            .opacity(0.95)
            .child(
                div()
                    .flex_shrink_0()
                    .opacity(0.85)
                    .child(hgi(self.icon, 13.0, t.text_1)),
            )
            .child(div().min_w_0().truncate().child(self.title.clone()))
    }
}

pub(crate) use velodb_core::{matches_search_query, search_match_rank};

pub(crate) fn build_sidebar_tooltip(
    text: String,
    t: VeloTheme,
    window: &mut Window,
    cx: &mut App,
) -> AnyView {
    Tooltip::new(text)
        .bg(t.popover_bg())
        .text_color(t.text_1)
        .border_color(t.glass_rim_strong())
        .text_size(t.fs_sm())
        .px(px(9.0))
        .py(px(4.5))
        .rounded(px(9.0))
        .whitespace_nowrap()
        .build(window, cx)
}


mod context_menus;
mod panel;
mod popovers;
mod tabbar;
mod tree;
pub(in crate::ui) use tree::*;

#[cfg(test)]
mod tests;
