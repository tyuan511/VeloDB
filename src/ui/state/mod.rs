use crate::i18n::tr;
use crate::adapter::{
    ColumnDef, ConnectionConfig, DatabaseAdapter, DbDriver, ExplainPlan, ExportFormat,
    QueryResult, SchemaObjectType, ServerMetrics, SslMode, StagedChange, TableStructure,
};
use crate::config::sync::SyncConfig;
use crate::config::{
    AppSettings, ExecutionLogEntry, RecentQuickConnection, SqlSnippet,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;


mod enums;
mod modals;
pub use enums::*;
pub use modals::*;

#[derive(Debug)]
pub(in crate::ui) struct TableRead {
    pub task: tokio::task::AbortHandle,
    pub structure: bool,
}

impl Drop for TableRead {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterOp {
    Eq,
    Ne,
    Gt,
    Gte,
    Lt,
    Lte,
    Contains,
    StartsWith,
    InList,
    IsNull,
    IsNotNull,
}

impl FilterOp {
    pub const ALL: &'static [FilterOp] = &[
        FilterOp::Eq,
        FilterOp::Ne,
        FilterOp::Gt,
        FilterOp::Gte,
        FilterOp::Lt,
        FilterOp::Lte,
        FilterOp::Contains,
        FilterOp::StartsWith,
        FilterOp::InList,
        FilterOp::IsNull,
        FilterOp::IsNotNull,
    ];

    pub fn label(self) -> &'static str {
        match self {
            FilterOp::Eq => "=",
            FilterOp::Ne => "!=",
            FilterOp::Gt => ">",
            FilterOp::Gte => ">=",
            FilterOp::Lt => "<",
            FilterOp::Lte => "<=",
            FilterOp::Contains => tr("包含", "Contains"),
            FilterOp::StartsWith => tr("开头为", "Starts with"),
            FilterOp::InList => "IN (…)",
            FilterOp::IsNull => "IS NULL",
            FilterOp::IsNotNull => "IS NOT NULL",
        }
    }

    pub fn needs_value(self) -> bool {
        !matches!(self, FilterOp::IsNull | FilterOp::IsNotNull)
    }
}

#[derive(Clone, Debug)]
pub struct FilterCondition {
    pub column: String,
    pub op: FilterOp,
    pub value_input: gpui::Entity<gpui_component::input::InputState>,
    pub enabled: bool,
}

#[derive(Clone, Debug)]
pub struct TableTabState {
    pub schema: String,
    pub table: String,
    pub subview: TableSubview,
    pub struct_tab: StructTab,
    pub columns: Arc<[ColumnDef]>,
    pub rows: crate::adapter::RowStore,
    pub structure: Option<Arc<TableStructure>>,
    pub ddl_editor: Option<gpui::Entity<gpui_component::input::EditorState>>,
    pub ddl_formatted: bool,
    pub(in crate::ui) ddl_needs_update: bool,
    pub ddl_soft_wrap: bool,
    pub(in crate::ui) pending_read: Option<std::rc::Rc<TableRead>>,
    pub(in crate::ui) page_loaded: bool,
    pub(in crate::ui) structure_error: Option<String>,
    pub total_estimate: i64,
    pub has_next_page: bool,
    pub page_error: Option<String>,
    pub elapsed_ms: f64,
    pub where_clause: String,
    pub applied_where_clause: String,
    pub filter_builder_open: bool,
    pub filter_match_all: bool,
    pub filter_conditions: Vec<FilterCondition>,
    pub filter_dropdown: Option<(usize, bool)>,
    pub sort_col: Option<String>,
    pub sort_asc: bool,
    pub limit: usize,
    pub page: usize,
    pub hidden_cols: HashSet<String>,
    pub frozen_cols: Vec<String>,
    pub selected_row: usize,
    pub selected_col_idx: usize,
    pub selection_anchor: Option<(usize, usize)>,
    pub checked_rows: HashSet<usize>,
    pub added_rows: HashSet<usize>,
    pub cancelled_added_rows: HashSet<usize>,
    pub deleted_rows: HashSet<usize>,
    pub editing_cell: Option<(usize, usize)>,
    pub col_widths: HashMap<String, f32>,
    pub grid_search_open: bool,
    pub grid_search_query: String,
    pub grid_search_filter_rows: bool,
    pub grid_search_match_idx: usize,
    pub page_jump_open: bool,
    pub vertical_scroll: gpui::UniformListScrollHandle,
    pub horizontal_scroll: gpui::ScrollHandle,
    pub data_revision: u64,
    pub render_cache: std::cell::RefCell<TableRenderCache>,
}

impl TableTabState {
    pub fn is_loading(&self) -> bool {
        self.pending_read.is_some()
    }

    pub(in crate::ui) fn invalidate_page(&mut self) {
        self.page_loaded = false;
        self.page_error = None;
        self.pending_read.take_if(|read| !read.structure);
    }

    pub(in crate::ui) fn load_error(&self) -> Option<&String> {
        match self.subview {
            TableSubview::Data => self.structure_error.as_ref().or(self.page_error.as_ref()),
            TableSubview::Structure => self.structure_error.as_ref(),
        }
    }
}

#[derive(Debug)]
pub(in crate::ui) struct SqlExecution {
    pub task: tokio::task::AbortHandle,
    pub generation: u64,
}

impl Drop for SqlExecution {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Clone, Debug)]
pub struct SqlResultTableMeta {
    pub schema: String,
    pub table: String,
    pub table_columns: Arc<[ColumnDef]>,
    pub result_columns: Vec<Option<ColumnDef>>,
    pub pk_result_cols: Vec<(String, usize)>,
}

impl SqlResultTableMeta {
    pub fn is_editable(&self) -> bool {
        !self.pk_result_cols.is_empty()
    }

    pub fn col_def(&self, col_idx: usize) -> Option<&ColumnDef> {
        self.result_columns.get(col_idx).and_then(|c| c.as_ref())
    }

    pub fn is_col_writable(&self, col_idx: usize) -> bool {
        self.is_editable() && self.col_def(col_idx).is_some()
    }

    pub fn extract_row_pks(
        &self,
        row: &[Option<String>],
        tab_id: &str,
        row_idx: usize,
        prior_changes: &[StagedChange],
    ) -> Option<(String, Option<String>, Vec<(String, Option<String>)>)> {
        if self.pk_result_cols.is_empty() {
            return None;
        }
        let resolve_val = |col_name: &str, res_col_idx: usize| -> Option<String> {
            if let Some(orig) = prior_changes.iter().find_map(|ch| {
                if ch.tab_id == tab_id
                    && ch.schema == self.schema
                    && ch.table == self.table
                    && ch.row_idx == row_idx
                {
                    if let crate::adapter::StagedChangeKind::Update { col, old_val, .. } = &ch.kind
                    {
                        if col == col_name {
                            return Some(old_val.clone());
                        }
                    }
                }
                None
            }) {
                return orig;
            }
            row.get(res_col_idx).cloned().flatten()
        };
        let (first_name, first_idx) = &self.pk_result_cols[0];
        let pk_col = first_name.clone();
        let pk_val = resolve_val(first_name, *first_idx);
        let extra_pk = self.pk_result_cols[1..]
            .iter()
            .map(|(name, idx)| (name.clone(), resolve_val(name, *idx)))
            .collect();
        Some((pk_col, pk_val, extra_pk))
    }
}

#[derive(Clone, Debug)]
pub struct SqlQueryError {
    pub message: String,
    pub sql_snippet: String,
    pub full_sql: String,
    pub stmt_index: Option<usize>,
    pub total_stmts: usize,
    pub line_col: Option<(usize, Option<usize>)>,
    pub stmt_start_line: usize,
    pub elapsed_ms: f64,
}

#[derive(Clone)]
pub(in crate::ui) struct SqlSessionHandle(pub Arc<dyn crate::adapter::SqlSession>);

impl std::fmt::Debug for SqlSessionHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SqlSessionHandle")
            .field("in_tx", &self.0.in_transaction())
            .finish()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PendingTxAction {
    CloseTab(String),
    CloseOtherTabs(String),
    CloseTabsToRight(String),
    Disconnect,
}

#[derive(Clone, Debug)]
pub struct PinnedSqlResult {
    pub label: String,
    pub result: QueryResult,
    pub pinned_at: String,
    pub sql_preview: String,
}

#[derive(Clone, Debug, Default)]
pub struct SqlChartConfig {
    pub chart_type: SqlChartType,
    pub x_col: Option<usize>,
    pub y_col: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct SqlTabState {
    pub editor: gpui::Entity<gpui_component::input::EditorState>,
    pub result_tab: SqlResultTab,
    pub results: Vec<QueryResult>,
    pub result_metas: Vec<Option<SqlResultTableMeta>>,
    pub active_result_idx: usize,
    pub pinned_results: Vec<PinnedSqlResult>,
    pub active_pinned_idx: Option<usize>,
    pub chart_config: SqlChartConfig,
    pub file_path: Option<std::path::PathBuf>,
    pub explainable_sql: Option<Arc<str>>,
    pub explain: Option<ExplainPlan>,
    pub messages: Vec<String>,
    pub last_error: Option<SqlQueryError>,
    pub pane_maximize: SqlPaneMaximize,
    pub(in crate::ui) sql_session: Option<SqlSessionHandle>,
    pub manual_tx: bool,
    pub in_tx: bool,
    pub tx_stmt_count: usize,
    pub tx_busy: bool,
    pub show_snippets_menu: bool,
    pub is_loading: bool,
    pub loading_started_at: Option<std::time::Instant>,
    pub(in crate::ui) pending_query: Option<std::rc::Rc<SqlExecution>>,
    pub(in crate::ui) query_generation: u64,
    pub selected_row: Option<usize>,
    pub selected_col_idx: Option<usize>,
    pub selection_anchor: Option<(usize, usize)>,
    pub editing_cell: Option<(usize, usize)>,
    pub col_summary_cache: Option<(usize, usize, Option<String>)>,
    pub col_widths: HashMap<String, f32>,
    pub sort_col_idx: Option<usize>,
    pub sort_asc: bool,
    pub result_search_query: String,
    pub vertical_scroll: gpui::UniformListScrollHandle,
    pub horizontal_scroll: gpui::ScrollHandle,
    pub row_order_cache: std::cell::RefCell<SqlRowOrderCache>,
}

impl SqlTabState {
    pub fn active_result(&self) -> Option<&QueryResult> {
        if let Some(pin_idx) = self.active_pinned_idx {
            if let Some(pinned) = self.pinned_results.get(pin_idx) {
                return Some(&pinned.result);
            }
        }
        self.results
            .get(self.active_result_idx)
            .or_else(|| self.results.first())
    }

    pub fn active_result_mut(&mut self) -> Option<&mut QueryResult> {
        if self.active_pinned_idx.is_some() {
            return None;
        }
        let idx = if self.active_result_idx < self.results.len() {
            self.active_result_idx
        } else {
            0
        };
        self.results.get_mut(idx)
    }

    pub fn active_result_meta(&self) -> Option<&SqlResultTableMeta> {
        if self.active_pinned_idx.is_some() {
            return None;
        }
        let idx = if self.active_result_idx < self.results.len() {
            self.active_result_idx
        } else {
            0
        };
        self.result_metas.get(idx).and_then(|m| m.as_ref())
    }

    pub fn active_result_col_def(&self, col_idx: usize) -> Option<&ColumnDef> {
        self.active_result_meta()?.col_def(col_idx)
    }

    pub fn active_result_col_type(&self, col_idx: usize) -> Option<&str> {
        if let Some(col) = self.active_result_col_def(col_idx) {
            if !col.data_type.is_empty() {
                return Some(col.data_type.as_str());
            }
        }
        self.active_result()?
            .column_types
            .get(col_idx)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    pub fn is_active_col_writable(&self, col_idx: usize) -> bool {
        self.active_result_meta()
            .is_some_and(|meta| meta.is_col_writable(col_idx))
    }
}

#[derive(Clone, Debug)]
pub enum ClosedTabSnapshot {
    Table {
        schema: String,
        table: String,
        where_clause: String,
        subview: TableSubview,
    },
    Sql {
        title: String,
        sql: String,
        file_path: Option<std::path::PathBuf>,
    },
    Monitor,
    ErDiagram,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DmlTemplateKind {
    Insert,
    Update,
}

#[derive(Clone, Debug)]
pub struct TabItem {
    pub id: String,
    pub title: String,
    pub kind: TabKind,
    pub table_state: Option<TableTabState>,
    pub sql_state: Option<SqlTabState>,
}

impl TabItem {
    pub(in crate::ui) fn cell_value(&self, row: usize, column: usize) -> Option<&str> {
        let rows = match self.kind {
            TabKind::Table => &self.table_state.as_ref()?.rows,
            TabKind::Sql => &self.sql_state.as_ref()?.active_result()?.rows,
            TabKind::Monitor | TabKind::ErDiagram => return None,
        };
        rows.cell(row, column)
    }
}

#[derive(Clone, Debug)]
pub struct NewConnForm {
    pub editing_id: Option<String>,
    pub source_recent_dsn: Option<String>,
    pub return_to_manager: bool,
    pub driver: DbDriver,
    pub uri: String,
    pub name: String,
    pub group: String,
    pub pinned: bool,
    pub tag: String,
    pub color: String,
    pub host: String,
    pub port: String,
    pub database: String,
    pub username: String,
    pub password: String,
    pub sqlite_path: String,
    pub ssl_mode: SslMode,
    pub ssh_enabled: bool,
    pub ssh_protocol: String,
    pub ssh_host: String,
    pub ssh_port: String,
    pub ssh_user: String,
    pub ssh_auth: String,
    pub ssh_key_path: String,
    pub ssh_password: String,
    pub ssh_passphrase: String,
    pub ssh_config_hosts: Vec<crate::adapter::ssh_tunnel::SshConfigHostEntry>,
    pub ssh_agent_socket: Option<std::path::PathBuf>,
    pub read_only: bool,
    pub mcp_allowed: bool,
    pub test_status: Option<String>,
}

impl Default for NewConnForm {
    fn default() -> Self {
        Self {
            editing_id: None,
            source_recent_dsn: None,
            return_to_manager: false,
            driver: DbDriver::Postgres,
            uri: String::new(),
            name: "local_postgres".to_string(),
            group: String::new(),
            pinned: false,
            tag: tr("本地", "Local").to_string(),
            color: "#3b82f6".to_string(),
            host: "127.0.0.1".to_string(),
            port: "5432".to_string(),
            database: "postgres".to_string(),
            username: "postgres".to_string(),
            password: String::new(),
            sqlite_path: String::new(),
            ssl_mode: SslMode::Prefer,
            ssh_enabled: false,
            ssh_protocol: "ssh".to_string(),
            ssh_host: "bastion.internal".to_string(),
            ssh_port: "22".to_string(),
            ssh_user: "ops".to_string(),
            ssh_auth: "key".to_string(),
            ssh_key_path: "~/.ssh/id_ed25519".to_string(),
            ssh_password: String::new(),
            ssh_passphrase: String::new(),
            ssh_config_hosts: Vec::new(),
            ssh_agent_socket: None,
            read_only: false,
            mcp_allowed: true,
            test_status: None,
        }
    }
}

#[derive(Clone, Debug)]
pub enum ColResizeTarget {
    Table { col_name: String },
    Sql { col_name: String },
}

#[derive(Clone, Debug)]
pub struct ColResizeState {
    pub target: ColResizeTarget,
    pub start_x: f32,
    pub start_width: f32,
}

#[derive(Clone, Debug)]
pub struct ContextMenuState {
    pub open: bool,
    pub x: f32,
    pub y: f32,
    pub row_idx: usize,
    pub col_idx: usize,
    pub is_sql: bool,
}

#[derive(Clone, Debug, Default)]
pub struct HeaderContextMenu {
    pub open: bool,
    pub x: f32,
    pub y: f32,
    pub col_idx: usize,
    pub col_name: String,
}

#[derive(Clone, Debug)]
pub struct SidebarContextMenu {
    pub open: bool,
    pub x: f32,
    pub y: f32,
    pub schema: String,
    pub name: String,
    pub object_type: SchemaObjectType,
    pub can_open: bool,
}

impl Default for SidebarContextMenu {
    fn default() -> Self {
        Self {
            open: false,
            x: 0.0,
            y: 0.0,
            schema: String::new(),
            name: String::new(),
            object_type: SchemaObjectType::Table,
            can_open: false,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct TabContextMenu {
    pub open: bool,
    pub x: f32,
    pub y: f32,
    pub tab_id: String,
}

#[derive(Clone, Debug)]
pub struct FkPeekState {
    pub request_id: u64,
    pub x: f32,
    pub y: f32,
    pub schema: String,
    pub table: String,
    pub fk_col: String,
    pub fk_val: String,
    pub loading: bool,
    pub error: Option<String>,
    pub fields: Vec<(String, Option<String>)>,
}

pub struct AppData {
    pub is_connected: bool,
    pub connections: Vec<ConnectionConfig>,
    pub recent_quick_connections: Vec<RecentQuickConnection>,
    pub connection_groups: Vec<String>,
    pub launcher_filter: LauncherGroupFilter,
    pub launcher_driver_filter: Option<DbDriver>,
    pub launcher_search: String,
    pub launcher_view: LauncherViewMode,
    pub launcher_collapsed_groups: HashSet<String>,
    pub active_conn: Option<ConnectionConfig>,
    pub adapter: Option<Arc<dyn DatabaseAdapter>>,
    pub server_version: String,
    pub rtt_ms: u64,

    pub sidebar_open: bool,
    pub sidebar_resizing: bool,
    pub inspector_resizing: bool,
    pub sql_split_resizing: Option<(f32, f32)>,
    pub sql_vsplit_resizing: Option<(f32, f32)>,
    pub col_resizing: Option<ColResizeState>,
    pub current_db: String,
    pub databases: Vec<String>,
    pub db_dropdown_open: bool,
    pub current_schema: String,
    pub schemas: Vec<String>,
    pub schema_dropdown_open: bool,
    pub schema_objects: Arc<BTreeMap<String, Vec<crate::adapter::SchemaObject>>>,
    pub collapsed_groups: HashSet<String>,
    pub favorites: HashSet<String>,
    pub sidebar_filter: String,
    pub sidebar_favorites_only: bool,

    pub tabs: Vec<TabItem>,
    pub active_tab_id: String,

    pub staged_changes: Vec<StagedChange>,
    pub staged_nav_idx: usize,
    pub drawer_open: bool,
    pub drawer_tab: DrawerTab,
    pub inspector_view_mode: InspectorViewMode,
    pub inspector_soft_wrap: bool,
    pub inspector_is_null: bool,
    pub row_form_only_modified: bool,
    pub row_form_hide_null: bool,
    pub row_form_editing_col: Option<usize>,

    pub monitor_metrics: Option<ServerMetrics>,
    pub monitor_refresh_secs: Option<u64>,
    pub monitor_hide_idle: bool,
    pub monitor_armed_terminate_pid: Option<i32>,
    pub settings: AppSettings,
    pub settings_cat: SettingsCategory,
    pub sync_config: SyncConfig,
    pub sync_busy: bool,
    pub sync_status_msg: Option<String>,
    pub snippets: Vec<SqlSnippet>,
    pub execution_logs: Vec<ExecutionLogEntry>,
    pub exec_log_conn_filter: ExecutionLogConnFilter,
    pub exec_log_source_filter: ExecutionLogSourceFilter,
    pub exec_log_only_errors: bool,
    pub exec_log_expanded_idx: Option<usize>,

    pub active_modal: ActiveModal,
    pub pending_dangerous_sql: Option<PendingDangerousSql>,
    pub pending_tx_action: Option<PendingTxAction>,
    pub open_dropdown: Option<&'static str>,
    pub cmd_query: String,
    pub cmd_selected_idx: usize,
    pub export_fmt: ExportFormat,
    pub export_state: ExportModalState,
    pub import_state: ImportModalState,
    pub new_conn: NewConnForm,
    pub ctx_menu: ContextMenuState,
    pub header_ctx_menu: HeaderContextMenu,
    pub sidebar_ctx_menu: SidebarContextMenu,
    pub tab_ctx_menu: TabContextMenu,
    pub fk_peek: Option<FkPeekState>,
    pub toast: Option<String>,
}


#[cfg(test)]
mod tests;
