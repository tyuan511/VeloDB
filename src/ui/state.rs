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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKind {
    Table,
    Sql,
    Monitor,
    ErDiagram,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableSubview {
    Data,
    Structure,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StructTab {
    Columns,
    Indexes,
    Constraints,
    Ddl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SqlResultTab {
    Result,
    Explain,
    Messages,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DrawerTab {
    Cell,
    Row,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InspectorViewMode {
    Editor,
    Tree,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsCategory {
    General,
    Grid,
    Editor,
    Safety,
    Keys,
    Mcp,
    Sync,
    Updates,
    Advanced,
}

impl SettingsCategory {
    pub fn title(&self) -> &'static str {
        match self {
            Self::General => tr("常规与外观", "General & Appearance"),
            Self::Grid => tr("数据网格与格式", "Data Grid & Formatting"),
            Self::Editor => tr("SQL 编辑器", "SQL Editor"),
            Self::Safety => tr("安全与查询", "Safety & Queries"),
            Self::Keys => tr("快捷键", "Keybindings"),
            Self::Mcp => tr("MCP 服务", "MCP Server"),
            Self::Sync => tr("云端配置同步", "Cloud Sync"),
            Self::Updates => tr("软件更新", "Updates"),
            Self::Advanced => tr("高级与配置", "Advanced"),
        }
    }

    pub fn desc(&self) -> &'static str {
        match self {
            Self::General => tr(
                "语言、主题、字体、毛玻璃与界面密度（调整后实时生效）",
                "Language, theme, fonts, vibrancy, and density (applied live)",
            ),
            Self::Grid => tr(
                "表格默认分页、NULL 展示、时区与数值格式化",
                "Default page size, NULL display, timezone, and number formatting",
            ),
            Self::Editor => tr(
                "代码字号、行号、缩进与执行行为",
                "Editor font size, line numbers, indentation, and run behavior",
            ),
            Self::Safety => tr(
                "安全模式策略、生产库保护与超时控制",
                "Safe mode rules, production safeguards, and query timeouts",
            ),
            Self::Keys => tr(
                "工作台常用键盘快捷键一览",
                "Keyboard shortcuts for navigating and editing",
            ),
            Self::Mcp => tr(
                "通过本机 stdio MCP 协议安全访问已保存的数据库连接",
                "Access saved connections locally via stdio MCP",
            ),
            Self::Sync => tr(
                "基于 S3 兼容存储或 WebDAV 同步全部主机连接与偏好设置",
                "Sync saved connections and preferences via S3 or WebDAV",
            ),
            Self::Updates => tr(
                "检查 VeloDB 的最新稳定版本并安装更新",
                "Check for and install the latest stable VeloDB release",
            ),
            Self::Advanced => tr(
                "导出 settings.toml、重置偏好与清理本地缓存",
                "Export settings.toml, reset preferences, and clear local cache",
            ),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TableDangerAction {
    Truncate,
    Drop,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum LauncherGroupFilter {
    #[default]
    All,
    Pinned,
    RecentQuick,
    Ungrouped,
    Group(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum LauncherViewMode {
    #[default]
    Grid,
    List,
}

impl LauncherViewMode {
    pub fn from_setting(value: &str) -> Self {
        if value.eq_ignore_ascii_case("list") {
            Self::List
        } else {
            Self::Grid
        }
    }

    pub fn as_setting(self) -> &'static str {
        match self {
            Self::Grid => "grid",
            Self::List => "list",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportTarget {
    Table,
    SqlResult,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportScope {
    CurrentRows,
    FullTable,
}

#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub enum ExecutionLogConnFilter {
    #[default]
    All,
    Connection {
        id: Option<String>,
        name: String,
    },
}

impl ExecutionLogConnFilter {
    pub fn matches(&self, entry: &ExecutionLogEntry) -> bool {
        match self {
            Self::All => true,
            Self::Connection { id, name } => {
                if let Some(target_id) = id {
                    entry.conn_id.as_deref() == Some(target_id.as_str())
                } else {
                    entry.conn_id.is_none() && entry.conn_name.as_deref() == Some(name.as_str())
                }
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ExecutionLogSourceFilter {
    #[default]
    All,
    SqlWorkbench,
    GridCommit,
    DdlAndAdmin,
    ImportAndRestore,
    NoSql,
    Mcp,
}

impl ExecutionLogSourceFilter {
    pub fn matches(&self, source: crate::config::ExecutionLogSource) -> bool {
        use crate::config::ExecutionLogSource;
        match self {
            Self::All => true,
            Self::SqlWorkbench => source == ExecutionLogSource::SqlWorkbench,
            Self::GridCommit => source == ExecutionLogSource::GridCommit,
            Self::DdlAndAdmin => source.is_ddl_or_admin(),
            Self::ImportAndRestore => source.is_import_or_restore(),
            Self::NoSql => source.is_nosql(),
            Self::Mcp => source == ExecutionLogSource::Mcp,
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExportModalState {
    pub target: ExportTarget,
    pub scope: ExportScope,
    pub only_visible_cols: bool,
    pub csv_utf8_bom: bool,
    pub busy: bool,
    pub status: Option<String>,
}

impl Default for ExportModalState {
    fn default() -> Self {
        Self {
            target: ExportTarget::Table,
            scope: ExportScope::CurrentRows,
            only_visible_cols: false,
            csv_utf8_bom: false,
            busy: false,
            status: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImportDataFormat {
    Csv,
    Tsv,
    Json,
    Xlsx,
}

#[derive(Clone, Debug)]
pub struct ImportColumnMapping {
    pub source_name: String,
    pub target_col: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InferredImportColumn {
    pub name: String,
    pub data_type: String,
    pub nullable: bool,
    pub is_pk: bool,
}

#[derive(Clone, Debug)]
pub struct ImportModalState {
    pub create_new_table: bool,
    pub new_table_name: String,
    pub source_name: String,
    pub source_path: Option<std::path::PathBuf>,
    pub sheet_names: Vec<String>,
    pub selected_sheet: usize,
    pub format: ImportDataFormat,
    pub source_headers: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
    pub mappings: Vec<ImportColumnMapping>,
    pub inferred_columns: Vec<InferredImportColumn>,
    pub empty_as_null: bool,
    pub on_conflict_ignore: bool,
    pub busy: bool,
    pub error: Option<String>,
}

impl Default for ImportModalState {
    fn default() -> Self {
        Self {
            create_new_table: false,
            new_table_name: String::new(),
            source_name: String::new(),
            source_path: None,
            sheet_names: Vec::new(),
            selected_sheet: 0,
            format: ImportDataFormat::Csv,
            source_headers: Vec::new(),
            rows: Vec::new(),
            mappings: Vec::new(),
            inferred_columns: Vec::new(),
            empty_as_null: true,
            on_conflict_ignore: true,
            busy: false,
            error: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CreateTableColRow {
    pub name_input: gpui::Entity<gpui_component::input::InputState>,
    pub type_input: gpui::Entity<gpui_component::input::InputState>,
    pub default_input: gpui::Entity<gpui_component::input::InputState>,
    pub is_pk: bool,
    pub nullable: bool,
    pub auto_increment: bool,
}

#[derive(Clone, Debug)]
pub struct CreateTableModalState {
    pub schema: String,
    pub table_input: gpui::Entity<gpui_component::input::InputState>,
    pub columns: Vec<CreateTableColRow>,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AlterStructureMode {
    AddColumn,
    ModifyColumn { original_name: String },
    DropColumn { column_name: String },
    CreateIndex,
    DropIndex { index_name: String },
}

#[derive(Clone, Debug)]
pub struct AlterStructureModalState {
    pub schema: String,
    pub table: String,
    pub mode: AlterStructureMode,
    pub orig_type: String,
    pub orig_nullable: bool,
    pub orig_default: String,
    pub col_name_input: gpui::Entity<gpui_component::input::InputState>,
    pub col_type_input: gpui::Entity<gpui_component::input::InputState>,
    pub col_default_input: gpui::Entity<gpui_component::input::InputState>,
    pub nullable: bool,
    pub idx_name_input: gpui::Entity<gpui_component::input::InputState>,
    pub idx_cols_input: gpui::Entity<gpui_component::input::InputState>,
    pub idx_unique: bool,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct GlobalSearchHit {
    pub schema: String,
    pub table: String,
    pub column: String,
    pub value: String,
    pub where_clause: String,
}

pub struct GlobalSearchState {
    pub query_input: gpui::Entity<gpui_component::input::InputState>,
    pub table_filter_input: gpui::Entity<gpui_component::input::InputState>,
    pub exact_match: bool,
    pub hits: Vec<GlobalSearchHit>,
    pub searched_tables: usize,
    pub total_tables: usize,
    pub cancelled: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub req_id: u64,
    pub cancel_flag: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub task_abort: Option<tokio::task::AbortHandle>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SchemaDiffKind {
    Added,
    Removed,
    Changed,
}

#[derive(Clone, Debug)]
pub struct SchemaDiffItem {
    pub kind: SchemaDiffKind,
    pub category: &'static str,
    pub name: String,
    pub detail: String,
}

#[derive(Clone)]
pub struct SchemaDiffSide {
    pub conn_id: String,
    pub conn_name: String,
    pub driver: crate::adapter::DbDriver,
    pub database: String,
    pub databases: Vec<String>,
    pub tables: Vec<(String, String)>,
    pub selected_table: Option<(String, String)>,
    pub adapter: Option<std::sync::Arc<dyn crate::adapter::DatabaseAdapter>>,
    pub loading_meta: bool,
    pub meta_error: Option<String>,
    pub meta_req_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbTableDiffStatus {
    Added,
    Removed,
    Changed,
    Unchanged,
}

#[derive(Clone, Debug)]
pub struct DatabaseDiffTableEntry {
    pub schema: String,
    pub table: String,
    pub status: DbTableDiffStatus,
    pub items: Vec<SchemaDiffItem>,
    pub migration_sql: String,
    pub checked: bool,
}

pub struct SchemaDiffState {
    pub connections: Vec<crate::adapter::ConnectionConfig>,
    pub source: SchemaDiffSide,
    pub target: SchemaDiffSide,
    pub search_input: gpui::Entity<gpui_component::input::InputState>,
    pub picker_highlight: usize,
    pub full_db_mode: bool,
    pub db_tables: Vec<DatabaseDiffTableEntry>,
    pub selected_db_table: Option<usize>,
    pub show_unchanged_tables: bool,
    pub items: Vec<SchemaDiffItem>,
    pub migration_sql: String,
    pub busy: bool,
    pub compared: bool,
    pub error: Option<String>,
    pub req_id: u64,
}

pub struct MongoDocModalState {
    pub collection: String,
    pub doc_id: Option<String>,
    pub editor: gpui::Entity<gpui_component::input::EditorState>,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
}

pub struct RedisKeyModalState {
    pub is_new: bool,
    pub key_type: String,
    pub key_input: gpui::Entity<gpui_component::input::InputState>,
    pub ttl_input: gpui::Entity<gpui_component::input::InputState>,
    pub value_input: gpui::Entity<gpui_component::input::EditorState>,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RedisKeyItem {
    pub key: String,
    pub key_type: String,
    pub preview: String,
    pub ttl: String,
}

#[derive(Clone, Debug, Default)]
pub struct TableRenderCache {
    // Column summary cache keys (tracked independently from search cache so
    // running search cache first never suppresses summary recomputation)
    pub summary_data_revision: u64,
    pub summary_rows_ptr: usize,
    pub summary_rows_len: usize,
    pub summary_col_idx: Option<usize>,
    pub summary_text: Option<String>,
    // Grid search & displayed rows cache keys
    pub search_valid: bool,
    pub search_data_revision: u64,
    pub search_rows_ptr: usize,
    pub search_rows_len: usize,
    pub search_added_len: usize,
    pub search_cancelled_len: usize,
    pub search_open: bool,
    pub search_query: String,
    pub search_filter_rows: bool,
    pub hidden_cols_hash: u64,
    pub search_matches: std::rc::Rc<Vec<(usize, usize)>>,
    pub displayed_rows: std::rc::Rc<Vec<usize>>,
}

#[derive(Clone, Debug, Default)]
pub struct SqlRowOrderCache {
    pub valid: bool,
    pub active_result_idx: usize,
    pub rows_ptr: usize,
    pub rows_len: usize,
    pub sort_col_idx: Option<usize>,
    pub sort_asc: bool,
    pub search_query: String,
    pub order: std::rc::Rc<Vec<usize>>,
}

pub struct RedisBrowserState {
    pub keys: Vec<RedisKeyItem>,
    pub loading_keys: bool,
    pub keys_elapsed_ms: f64,
    pub keys_error: Option<String>,
    pub keys_req_id: u64,
    pub scan_pattern: String,
    pub scan_limit: usize,
    pub has_more_keys: bool,
    pub renaming_key: bool,
    pub rename_input: Option<gpui::Entity<gpui_component::input::InputState>>,
    pub tree_mode: bool,
    pub collapsed_prefixes: std::collections::HashSet<String>,
    pub type_filter: Option<String>,
    pub type_dropdown_open: bool,
    pub selected_key: Option<String>,
    pub selected_type: String,
    pub selected_ttl: String,
    pub raw_value: String,
    pub parsed_hash: Vec<(String, String)>,
    pub parsed_list: Vec<String>,
    pub parsed_zset: Vec<(String, String)>,
    pub string_pretty_json: bool,
    pub edit_mode: bool,
    pub loading_detail: bool,
    pub saving_detail: bool,
    pub detail_error: Option<String>,
    pub detail_req_id: u64,
    pub ttl_input: Option<gpui::Entity<gpui_component::input::InputState>>,
    pub value_editor: Option<gpui::Entity<gpui_component::input::EditorState>>,
    pub key_list_scroll: gpui::UniformListScrollHandle,
    pub kv_list_scroll: gpui::UniformListScrollHandle,
    pub list_scroll: gpui::UniformListScrollHandle,
}

impl Default for RedisBrowserState {
    fn default() -> Self {
        Self {
            keys: Vec::new(),
            loading_keys: false,
            keys_elapsed_ms: 0.0,
            keys_error: None,
            keys_req_id: 0,
            scan_pattern: String::new(),
            scan_limit: 500,
            has_more_keys: false,
            renaming_key: false,
            rename_input: None,
            tree_mode: false,
            collapsed_prefixes: std::collections::HashSet::new(),
            type_filter: None,
            type_dropdown_open: false,
            selected_key: None,
            selected_type: String::new(),
            selected_ttl: String::new(),
            raw_value: String::new(),
            parsed_hash: Vec::new(),
            parsed_list: Vec::new(),
            parsed_zset: Vec::new(),
            string_pretty_json: false,
            edit_mode: false,
            loading_detail: false,
            saving_detail: false,
            detail_error: None,
            detail_req_id: 0,
            ttl_input: None,
            value_editor: None,
            key_list_scroll: gpui::UniformListScrollHandle::new(),
            kv_list_scroll: gpui::UniformListScrollHandle::new(),
            list_scroll: gpui::UniformListScrollHandle::new(),
        }
    }
}

impl RedisBrowserState {
    /// Release all loaded keys, parsed collections, raw buffers, and editor entities.
    pub fn reset_all(&mut self) {
        self.keys.clear();
        self.keys.shrink_to_fit();
        self.loading_keys = false;
        self.keys_error = None;
        self.scan_pattern.clear();
        self.scan_limit = 500;
        self.has_more_keys = false;
        self.renaming_key = false;
        self.rename_input = None;
        self.collapsed_prefixes.clear();
        self.type_filter = None;
        self.type_dropdown_open = false;
        self.selected_key = None;
        self.selected_type.clear();
        self.selected_ttl.clear();
        self.raw_value.clear();
        self.raw_value.shrink_to_fit();
        self.parsed_hash.clear();
        self.parsed_hash.shrink_to_fit();
        self.parsed_list.clear();
        self.parsed_list.shrink_to_fit();
        self.parsed_zset.clear();
        self.parsed_zset.shrink_to_fit();
        self.edit_mode = false;
        self.loading_detail = false;
        self.saving_detail = false;
        self.detail_error = None;
        self.ttl_input = None;
        self.value_editor = None;
    }
}

#[derive(Clone, Debug)]
pub struct ErNode {
    pub schema: String,
    pub table: String,
    pub columns: Arc<[ColumnDef]>,
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Debug)]
pub struct ErEdge {
    pub from_idx: usize,
    pub from_col: String,
    pub from_col_idx: usize,
    pub to_idx: usize,
    pub to_col: String,
    pub to_col_idx: usize,
    pub inferred: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum ErDragMode {
    Pan { orig_pan_x: f32, orig_pan_y: f32 },
    Node { node_idx: usize, orig_x: f32, orig_y: f32 },
}

#[derive(Clone, Copy, Debug)]
pub struct ErDragState {
    pub start_mouse_x: f32,
    pub start_mouse_y: f32,
    pub mode: ErDragMode,
}

#[derive(Clone, Debug)]
pub struct ErRoutedEdge {
    pub edge_idx: usize,
    pub points: Vec<(f32, f32)>,
    pub from_out_dir: f32,
    pub to_out_dir: f32,
    pub inferred: bool,
}

#[derive(Default)]
pub struct ErRouteCache {
    pub rev: u64,
    pub compact: bool,
    pub only_related: bool,
    pub routes: std::rc::Rc<Vec<ErRoutedEdge>>,
}

pub struct ErDiagramState {
    pub nodes: Vec<ErNode>,
    pub edges: Vec<ErEdge>,
    pub search_input: gpui::Entity<gpui_component::input::InputState>,
    pub picker_highlight: usize,
    pub selected_node: Option<usize>,
    pub hovered_node: Option<usize>,
    pub has_custom_layout: bool,
    pub only_related: bool,
    pub infer_logical_fks: bool,
    pub pan_x: f32,
    pub pan_y: f32,
    pub zoom: f32,
    pub viewport_bounds: std::rc::Rc<std::cell::Cell<(f32, f32, f32, f32)>>,
    pub route_rev: u64,
    pub route_cache: std::cell::RefCell<ErRouteCache>,
    pub drag: Option<ErDragState>,
    pub loading: bool,
    pub loaded_count: usize,
    pub total_count: usize,
    pub error: Option<String>,
    pub req_id: u64,
    pub load_abort: Option<tokio::task::AbortHandle>,
}

impl Drop for ErDiagramState {
    fn drop(&mut self) {
        if let Some(handle) = self.load_abort.take() {
            handle.abort();
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DbDumpMode {
    Export,
    ImportScript,
}

pub struct DbDumpState {
    pub mode: DbDumpMode,
    pub tables: Vec<(String, String)>,
    pub selected_tables: HashSet<(String, String)>,
    pub table_search_input: gpui::Entity<gpui_component::input::InputState>,
    pub include_schema: bool,
    pub include_data: bool,
    pub include_drop: bool,
    pub script_path: Option<std::path::PathBuf>,
    pub script_statements: Vec<String>,
    pub script_preview: String,
    pub continue_on_error: bool,
    pub busy: bool,
    pub progress_done: usize,
    pub progress_total: usize,
    pub progress_label: String,
    pub status_message: Option<String>,
    pub error: Option<String>,
    pub cancel_flag: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    pub task_abort: Option<tokio::task::AbortHandle>,
    pub req_id: u64,
}

#[derive(Clone, Debug)]
pub struct PendingDangerousSql {
    pub tab_id: String,
    pub statements: Vec<String>,
    pub reasons: Vec<String>,
    pub is_prod: bool,
    pub conn_name: String,
    pub database: String,
}

#[derive(Clone, Debug)]
pub struct SqlParamField {
    pub token: String,
    pub name: String,
    pub input: gpui::Entity<gpui_component::input::InputState>,
    pub as_raw: bool,
}

pub struct SqlParamModalState {
    pub tab_id: String,
    pub statements: Vec<String>,
    pub fields: Vec<SqlParamField>,
    pub is_explain: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ActiveModal {
    None,
    CommandPalette,
    ConnectionManager,
    ImportConnections,
    QuickUriConnect,
    ManageGroup { renaming: Option<String> },
    NewConnection { step: u8 },
    ColumnsPicker,
    PreviewSql,
    ExportImport { is_import: bool },
    SnippetsManager,
    Settings,
    RenameTable { schema: String, table: String },
    ConfirmTableAction {
        action: TableDangerAction,
        schema: String,
        table: String,
    },
    ConfirmDangerousSql,
    SqlParameters,
    CreateTable,
    AlterStructure,
    RedisKeyEditor,
    MongoDocEditor,
    SchemaDiff,
    GlobalSearch,
    CreateDatabase,
    CreateMongoCollection,
    ConfirmDropMongoCollection {
        collection: String,
    },
    DatabaseDump,
    ExecutionLog,
}

#[derive(Debug)]
pub(super) struct TableRead {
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
    pub(super) ddl_needs_update: bool,
    pub ddl_soft_wrap: bool,
    pub(super) pending_read: Option<std::rc::Rc<TableRead>>,
    pub(super) page_loaded: bool,
    pub(super) structure_error: Option<String>,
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
    pub selected_row: usize,
    pub selected_col_idx: usize,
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

    pub(super) fn invalidate_page(&mut self) {
        self.page_loaded = false;
        self.page_error = None;
        self.pending_read.take_if(|read| !read.structure);
    }

    pub(super) fn load_error(&self) -> Option<&String> {
        match self.subview {
            TableSubview::Data => self.structure_error.as_ref().or(self.page_error.as_ref()),
            TableSubview::Structure => self.structure_error.as_ref(),
        }
    }
}

#[derive(Debug)]
pub(super) struct SqlExecution {
    pub task: tokio::task::AbortHandle,
    pub generation: u64,
}

impl Drop for SqlExecution {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[derive(Clone, Debug)]
pub struct SqlTabState {
    pub editor: gpui::Entity<gpui_component::input::EditorState>,
    pub result_tab: SqlResultTab,
    pub results: Vec<QueryResult>,
    pub active_result_idx: usize,
    pub file_path: Option<std::path::PathBuf>,
    pub explainable_sql: Option<Arc<str>>,
    pub explain: Option<ExplainPlan>,
    pub messages: Vec<String>,
    pub show_snippets_menu: bool,
    pub is_loading: bool,
    pub(super) pending_query: Option<std::rc::Rc<SqlExecution>>,
    pub(super) query_generation: u64,
    pub selected_row: Option<usize>,
    pub selected_col_idx: Option<usize>,
    pub col_summary_cache: Option<(usize, usize, Option<String>)>,
    pub col_widths: HashMap<usize, f32>,
    pub sort_col_idx: Option<usize>,
    pub sort_asc: bool,
    pub result_search_query: String,
    pub vertical_scroll: gpui::UniformListScrollHandle,
    pub horizontal_scroll: gpui::ScrollHandle,
    pub row_order_cache: std::cell::RefCell<SqlRowOrderCache>,
}

impl SqlTabState {
    pub fn active_result(&self) -> Option<&QueryResult> {
        self.results
            .get(self.active_result_idx)
            .or_else(|| self.results.first())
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
    pub(super) fn cell_value(&self, row: usize, column: usize) -> Option<&str> {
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
    Sql { col_idx: usize },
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
    pub toast: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ExecutionLogSource;

    fn sample_log(
        conn_id: Option<&str>,
        conn_name: Option<&str>,
        source: ExecutionLogSource,
    ) -> ExecutionLogEntry {
        ExecutionLogEntry {
            timestamp: "2026-12-04 23:30:00".into(),
            elapsed_ms: "1.5 ms".into(),
            sql: Arc::from("SELECT 1;"),
            source,
            conn_id: conn_id.map(str::to_string),
            conn_name: conn_name.map(str::to_string),
            driver: Some("PostgreSQL".into()),
            database: Some("app".into()),
            affected_rows: None,
            row_count: Some(1),
            is_error: false,
            error_message: None,
        }
    }

    #[test]
    fn execution_log_filters_match_connections_and_sources() {
        let pg = sample_log(Some("c-pg"), Some("Prod PG"), ExecutionLogSource::SqlWorkbench);
        let my = sample_log(Some("c-my"), Some("Dev MySQL"), ExecutionLogSource::AlterStructure);
        let quick = sample_log(None, Some("Quick"), ExecutionLogSource::Mcp);

        assert!(ExecutionLogConnFilter::All.matches(&pg));
        assert!(ExecutionLogConnFilter::All.matches(&quick));

        let pg_filter = ExecutionLogConnFilter::Connection {
            id: Some("c-pg".into()),
            name: "Prod PG".into(),
        };
        assert!(pg_filter.matches(&pg));
        assert!(!pg_filter.matches(&my));
        assert!(!pg_filter.matches(&quick));

        let quick_filter = ExecutionLogConnFilter::Connection {
            id: None,
            name: "Quick".into(),
        };
        assert!(quick_filter.matches(&quick));
        assert!(!quick_filter.matches(&pg));

        assert!(ExecutionLogSourceFilter::All.matches(ExecutionLogSource::Mcp));
        assert!(ExecutionLogSourceFilter::DdlAndAdmin.matches(ExecutionLogSource::AlterStructure));
        assert!(ExecutionLogSourceFilter::DdlAndAdmin.matches(ExecutionLogSource::CreateTable));
        assert!(ExecutionLogSourceFilter::DdlAndAdmin.matches(ExecutionLogSource::DatabaseAdmin));
        assert!(!ExecutionLogSourceFilter::DdlAndAdmin.matches(ExecutionLogSource::GridCommit));
        assert!(ExecutionLogSourceFilter::ImportAndRestore.matches(ExecutionLogSource::Import));
        assert!(ExecutionLogSourceFilter::ImportAndRestore.matches(ExecutionLogSource::DumpRestore));
        assert!(ExecutionLogSourceFilter::NoSql.matches(ExecutionLogSource::RedisEditor));
        assert!(ExecutionLogSourceFilter::NoSql.matches(ExecutionLogSource::MongoEditor));
        assert!(ExecutionLogSourceFilter::Mcp.matches(ExecutionLogSource::Mcp));
    }
}
