use crate::adapter::{
    category_display_name,
    mysql::generate_mysql_staged_sql,
    postgres::generate_staged_sql,
    SchemaObjectType, SslMode,
};
use crate::config::{save_settings, save_snippets, ExecutionLogSource, SqlSnippet};
use crate::i18n::{display_env_label, tr};
use crate::tf;
use crate::ui::app::{build_danger_table_sql, build_rename_table_sql, VeloDbApp};
use crate::ui::checkbox::{checkbox_row, checkbox_size};
use crate::ui::icons::{db_driver_icon, hgi};
use crate::ui::kit::{
    alert_banner, badge_pill, danger_soft_btn, danger_solid_btn, field_label, icon_tooltip_btn,
    input_frame, labeled_input, muted_badge, small_action_btn, sql_preview_box,
};
use crate::ui::sidebar::{matches_search_query, search_match_rank};
use crate::ui::sql_workbench::sql_preview;
use crate::ui::state::{
    ActiveModal, ExecutionLogConnFilter, ExecutionLogSourceFilter, SettingsCategory,
    TableDangerAction,
};
use crate::ui::syntax_highlighter::highlight_sql_styled_text;
use crate::ui::theme::{parse_hex, with_alpha, VeloTheme};
use gpui::{
    deferred, div, prelude::*, px, AnyElement, Context, InteractiveElement, MouseButton,
    Focusable, ParentElement, Styled,
};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement;
use gpui_component::ActiveTheme as _;

pub(super) type SelectDropdownOption<L> = (
    L,
    bool,
    Box<dyn Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App)>,
);

pub(super) fn dialog_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<gpui::SharedString>,
    primary: bool,
    t: &VeloTheme,
) -> gpui_base::Button {
    let label = label.into();
    gpui_base::Button::new(id)
        .accessibility_label(label.clone())
        .min_w(px(78.0))
        .h(px(t.font_size + 22.0))
        .px(px(16.0))
        .rounded_full()
        .border_1()
        .border_color(if primary { t.accent } else { t.glass_rim_strong() })
        .bg(if primary {
            t.accent
        } else {
            t.glass_capsule_bg()
        })
        .text_color(if primary { gpui::white() } else { t.text_1 })
        .text_size(t.fs_lg())
        .font_weight(gpui::FontWeight::MEDIUM)
        .flex().items_center().justify_center()
        .cursor_pointer()
        .hover(|s| if primary { s.opacity(0.88) } else { s.bg(t.surface_2) })
        .focus_visible(|s| s.border_2().border_color(t.accent))
        .styles(|s| s.disabled(|s| s.opacity(0.45)))
        .child(label)
}


mod cmd_and_table;
mod conn_modals;
mod exec_log;
mod new_conn;
mod new_conn_ssh;
mod snippets_controls;
mod sql_modals;
