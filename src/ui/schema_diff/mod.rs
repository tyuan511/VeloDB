use crate::adapter::{create_adapter_async, ConnectionConfig, DatabaseAdapter};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::icons::hgi;
use crate::ui::kit::alert_banner;
use crate::ui::modals::dialog_button;
use crate::ui::sidebar::{build_sidebar_tooltip, matches_search_query, SIDEBAR_TOOLTIP_DELAY};
use crate::ui::state::{ActiveModal, DbTableDiffStatus, SchemaDiffKind, SchemaDiffSide, SchemaDiffState};
use crate::ui::syntax_highlighter::highlight_sql_styled_text;
use crate::ui::theme::VeloTheme;
use gpui::{
    deferred, div, prelude::*, px, AnyElement, Context, Focusable, InteractiveElement,
    MouseButton, ParentElement, Styled,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use gpui_component::ActiveTheme as _;
use std::sync::Arc;

pub(super) const SD_SRC_CONN: &str = "sd-src-conn";
pub(super) const SD_DST_CONN: &str = "sd-dst-conn";
pub(super) const SD_SRC_DB: &str = "sd-src-db";
pub(super) const SD_DST_DB: &str = "sd-dst-db";
pub(super) const SD_SRC_TABLE: &str = "sd-source";
pub(super) const SD_DST_TABLE: &str = "sd-target";

pub(super) type DiffPickerCallback = Box<dyn Fn(&mut VeloDbApp, &mut Context<VeloDbApp>)>;
pub(super) type DiffPickerOption = (String, Option<String>, bool, DiffPickerCallback);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SchemaDiffPickerKind {
    Connection { is_source: bool },
    Database { is_source: bool },
    Table { is_source: bool },
}

pub(super) use velodb_sql::schema_diff::*;


mod actions;
mod modal;
mod picker_side;
