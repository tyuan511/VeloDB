use crate::adapter::{create_adapter_async, ConnectionConfig, DatabaseAdapter};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::icons::hgi;
use crate::ui::kit::alert_banner;
use crate::ui::modals::dialog_button;
use crate::ui::sidebar::{
    build_sidebar_tooltip, matches_search_query, search_match_rank, SIDEBAR_TOOLTIP_DELAY,
};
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

pub(super) use velodeck_sql::schema_diff::*;

pub(super) fn filter_diff_connections(
    connections: &[ConnectionConfig],
    query: &str,
) -> Vec<ConnectionConfig> {
    let q = query.trim();
    let mut hits: Vec<(u8, &ConnectionConfig)> = connections
        .iter()
        .filter(|c| {
            matches_search_query("", &c.name, q)
                || matches_search_query("", c.driver.display_name(), q)
                || matches_search_query("", &c.database, q)
        })
        .map(|c| (search_match_rank("", &c.name, q), c))
        .collect();
    if !q.is_empty() {
        hits.sort_by_key(|(rank, _)| *rank);
    }
    hits.into_iter().map(|(_, c)| c.clone()).collect()
}

pub(super) fn filter_diff_databases(databases: &[String], query: &str) -> Vec<String> {
    let q = query.trim();
    let mut hits: Vec<(u8, &String)> = databases
        .iter()
        .filter(|db| matches_search_query("", db, q))
        .map(|db| (search_match_rank("", db, q), db))
        .collect();
    if !q.is_empty() {
        hits.sort_by_key(|(rank, _)| *rank);
    }
    hits.into_iter().map(|(_, db)| db.clone()).collect()
}


mod actions;
mod modal;
mod picker_side;
