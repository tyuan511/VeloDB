use crate::adapter::{
    format_dump_ddl, format_dump_inserts, DatabaseAdapter, DbDriver, SchemaObjectType,
    TableDataQuery,
};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::{checkbox_control, checkbox_row, checkbox_size};
use crate::ui::icons::hgi;
use crate::ui::kit::alert_banner;
use crate::ui::modals::dialog_button;
use crate::ui::sidebar::{matches_search_query, search_match_rank};
use crate::ui::sql_workbench::split_sql_statements_with_escapes;
use crate::ui::state::{ActiveModal, DbDumpMode, DbDumpState};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    div, prelude::*, px, AnyElement, Context, InteractiveElement, ParentElement, Styled, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::scroll::ScrollableElement;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::AsyncWriteExt;

pub(super) const DUMP_PAGE_SIZE: usize = 2000;

pub(super) enum DumpProgressEvent {
    ExportStep {
        done_tables: usize,
        total_rows: usize,
        label: String,
    },
    ExportDone {
        tables: usize,
        rows: usize,
        dest: PathBuf,
    },
    ImportStep {
        done_stmts: usize,
        errors: usize,
        last_error: Option<String>,
    },
    ImportDone {
        executed: usize,
        errors: usize,
    },
    Failed(String),
}


mod actions;
mod modal;
mod task;
use task::run_dump_export_task;

#[cfg(test)]
mod tests;
