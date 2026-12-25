use crate::adapter::{ColumnDef, DbDriver, StagedChange, StagedChangeKind};
use crate::i18n::tr;
use crate::tf;
use crate::ui::app::VeloDbApp;
use crate::ui::checkbox::checkbox_only;
use crate::ui::icons::hgi;
use crate::ui::sidebar::{
    build_sidebar_tooltip, matches_search_query, search_match_rank, SIDEBAR_TOOLTIP_DELAY,
};
use crate::ui::state::{
    ActiveModal, ColResizeState, ColResizeTarget, DrawerTab, FilterCondition, FilterOp,
    TableSubview, TableTabState,
};
use crate::ui::theme::{with_alpha, VeloTheme};
use gpui::{
    deferred, div, prelude::*, px, uniform_list, AnyElement, Context, Focusable,
    InteractiveElement, KeyDownEvent, MouseButton, ParentElement, Pixels, ScrollHandle, Styled,
    UniformListScrollHandle,
};
use gpui_component::input::{
    Enter, Escape, IndentInline, Input, InputEvent, InputState, MoveDown, MoveEnd, MoveHome,
    MoveLeft, MoveRight, MoveUp,
};
use gpui_component::scroll::{ScrollableElement, Scrollbar};
use gpui_component::InteractiveElementExt;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::rc::Rc;


mod cards_grid;
mod cells;
mod context_menu;
mod format;
mod layout;
mod rows_render;
mod staged_and_hdr;
mod table_view;
mod filter_builder;
mod grid_search;
#[cfg(test)]
mod tests;

#[allow(unused_imports)]
use cells::*;
#[allow(unused_imports)]
use format::*;
#[allow(unused_imports)]
use layout::*;

pub use cells::{is_boolean_col_type, next_boolean_value, parse_tsv_clipboard_rows};
pub(in crate::ui) use cells::{extract_redis_row_info, render_typed_cell_content};
pub use format::{
    build_duplicated_row, build_filter_builder_where, collect_grid_search_matches,
    compute_auto_fit_col_width, current_timestamp_for_timezone, format_rows_as_csv,
    format_rows_as_insert_sql, format_rows_as_json, format_rows_as_tsv, format_rows_as_update_sql,
    next_limit_step, next_sort_state,
};
pub(in crate::ui) use format::{
    compute_displayed_table_rows, format_staged_bar_labels, is_inline_editable_col, pick_initial_insert_col,
    rebind_preserved_inserts, reveal_table_cell, sql_literal_for_col,
};
pub use layout::{
    build_displayed_table_rows, compact_cell_preview, compact_type_badge_label,
    compute_selection_summary, format_cell_range_as_tsv, reveal_grid_cell_with_sticky, GridColumn,
    GridColumns, SelectionSummary, VisibleColumns,
};
pub(in crate::ui) use layout::{
    all_ordered_table_visible_cols, build_mongo_doc_json, cached_grid_search_and_rows,
    cached_table_col_summary, column_width, default_column_width_for, grid_rows, grid_viewport,
    header_badge_layout, ordered_table_visible_cols, reveal_grid_cell, sql_selection_bounds,
    table_selection_bounds, TableRowLayout, ROW_NUMBER_WIDTH,
};
