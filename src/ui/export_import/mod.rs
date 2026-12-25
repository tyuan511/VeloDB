use crate::adapter::postgres::export_rows_for_driver;
use crate::adapter::{
    AdapterResult, ColumnDef, DatabaseAdapter, DbDriver, ExportFormat, TableDataQuery,
};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_control;
use crate::ui::icons::hgi;
use crate::ui::kit::alert_banner;
use crate::ui::modals::dialog_button;
use crate::ui::state::{
    ActiveModal, ExportModalState, ExportScope, ExportTarget, ImportColumnMapping,
    ImportDataFormat, ImportModalState,
};
use crate::ui::theme::VeloTheme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, ExternalPaths, InteractiveElement, ParentElement,
    Styled,
};
use gpui_component::input::Input;
use gpui_component::scroll::ScrollableElement;
use std::path::PathBuf;
use std::sync::Arc;
pub(crate) use velodb_sql::transfer::{
    auto_map_columns, build_create_table_sql_for_import, csv_escape_cell,
    decode_import_text_bytes, derive_table_name_from_source, infer_columns_from_rows,
    inferred_type_for_driver, parse_import_text, parse_import_text_with_skip, parse_xlsx_file,
    parse_xlsx_file_with_skip, push_csv_escaped, push_json_escaped, write_xlsx_file,
};
pub(crate) use velodb_sql::ParsedImportData;

pub(crate) fn build_import_insert_batches(
    driver: DbDriver,
    schema: &str,
    table: &str,
    state: &ImportModalState,
    chunk_size: usize,
) -> Result<Vec<String>, String> {
    velodb_sql::transfer::build_import_insert_batches(
        driver,
        schema,
        table,
        state.format,
        &state.rows,
        &state.mappings,
        state.empty_as_null,
        state.on_conflict_ignore,
        chunk_size,
    )
}

pub(in crate::ui) fn export_extension(fmt: ExportFormat) -> &'static str {
    match fmt {
        ExportFormat::Csv => "csv",
        ExportFormat::Tsv => "tsv",
        ExportFormat::Xlsx => "xlsx",
        ExportFormat::Json => "json",
        ExportFormat::Ndjson => "jsonl",
        ExportFormat::Markdown => "md",
        ExportFormat::SqlInsert => "sql",
    }
}


mod actions;
mod export_modal;
mod import_modal;
mod writers;
#[allow(unused_imports)]
use writers::{fetch_all_table_rows, stream_export_to_file};
