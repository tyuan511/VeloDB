use super::*;

#[derive(Clone, Debug)]
pub struct ExportModalState {
    pub target: ExportTarget,
    pub scope: ExportScope,
    pub only_visible_cols: bool,
    pub csv_utf8_bom: bool,
    pub remote_target_key: Option<(velodeck_core::storage::FileProtocol, String)>,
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
            remote_target_key: None,
            busy: false,
            status: None,
        }
    }
}

pub use velodeck_sql::{
    DatabaseDiffTableEntry, DbTableDiffStatus, ImportColumnMapping, ImportDataFormat,
    InferredImportColumn, SchemaDiffItem, SchemaDiffKind,
};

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

pub use velodeck_sql::{ErEdge, ErNode, ErRoutedEdge};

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
    NewSshHost,
    NewObjectStorage,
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

#[derive(Clone, Debug)]
pub struct NewSshForm {
    pub editing_id: Option<String>,
    pub name: String,
    pub address: String,
    pub port: u16,
    pub username: String,
    pub auth_mode: velodeck_core::resource::SshAuthMode,
    pub identity_file: String,
    pub password: String,
    pub passphrase: String,
    pub jump_host: String,
    pub jump_host_id: Option<String>,
    pub jump_relay_command: String,
    pub jump_relay_password: String,
    pub default_dir: String,
    pub env: String,
    pub group: String,
    pub color: String,
    pub read_only: bool,
    pub mcp_allowed: bool,
    pub show_advanced: bool,
    pub error: Option<String>,
}

impl Default for NewSshForm {
    fn default() -> Self {
        Self {
            editing_id: None,
            name: String::new(),
            address: String::new(),
            port: 22,
            username: String::from("root"),
            auth_mode: velodeck_core::resource::SshAuthMode::Key,
            identity_file: String::new(),
            password: String::new(),
            passphrase: String::new(),
            jump_host: String::new(),
            jump_host_id: None,
            jump_relay_command: String::new(),
            jump_relay_password: String::new(),
            default_dir: String::new(),
            env: String::from("custom"),
            group: String::new(),
            color: String::from("#06b6d4"),
            read_only: false,
            mcp_allowed: true,
            show_advanced: false,
            error: None,
        }
    }
}

impl NewSshForm {
    pub fn from_resource(host: &velodeck_core::resource::SshResourceConfig) -> Self {
        Self {
            editing_id: Some(host.id.clone()),
            name: host.name.clone(),
            address: host.address.clone(),
            port: if host.port == 0 { 22 } else { host.port },
            username: host.username.clone(),
            auth_mode: host.auth_mode,
            identity_file: host.identity_file.clone(),
            password: host.password.clone(),
            passphrase: host.passphrase.clone(),
            jump_host: host.jump_host.clone(),
            jump_host_id: host.jump_host_id.clone(),
            jump_relay_command: host.jump_relay_command.clone(),
            jump_relay_password: host.jump_relay_password.clone(),
            default_dir: host.default_dir.clone().unwrap_or_default(),
            env: host.env.clone(),
            group: host.group.clone().unwrap_or_default(),
            color: host.color.clone(),
            read_only: host.read_only,
            mcp_allowed: host.mcp_allowed,
            show_advanced: !host.jump_host.trim().is_empty()
                || host.jump_host_id.is_some()
                || !host.jump_relay_command.trim().is_empty()
                || host.default_dir.as_deref().is_some_and(|s| !s.trim().is_empty()),
            error: None,
        }
    }
}

pub struct NewSshInputs {
    pub name: gpui::Entity<gpui_component::input::InputState>,
    pub address: gpui::Entity<gpui_component::input::InputState>,
    pub port: gpui::Entity<gpui_component::input::InputState>,
    pub username: gpui::Entity<gpui_component::input::InputState>,
    pub identity_file: gpui::Entity<gpui_component::input::InputState>,
    pub password: gpui::Entity<gpui_component::input::InputState>,
    pub passphrase: gpui::Entity<gpui_component::input::InputState>,
    pub jump_host: gpui::Entity<gpui_component::input::InputState>,
    pub jump_relay_command: gpui::Entity<gpui_component::input::InputState>,
    pub jump_relay_password: gpui::Entity<gpui_component::input::InputState>,
    pub default_dir: gpui::Entity<gpui_component::input::InputState>,
    pub group: gpui::Entity<gpui_component::input::InputState>,
}

#[derive(Clone, Debug)]
pub struct NewS3Form {
    pub editing_id: Option<String>,
    pub name: String,
    pub provider: velodeck_core::resource::ObjectStorageProvider,
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    pub session_token: String,
    pub force_path_style: bool,
    pub env: String,
    pub group: String,
    pub color: String,
    pub read_only: bool,
    pub mcp_allowed: bool,
    pub testing: bool,
    pub test_status: Option<Result<String, String>>,
    pub error: Option<String>,
    pub show_secrets: bool,
    pub discovering_buckets: bool,
    pub discovered_buckets: Vec<String>,
}

impl Default for NewS3Form {
    fn default() -> Self {
        Self {
            editing_id: None,
            name: String::new(),
            provider: velodeck_core::resource::ObjectStorageProvider::AwsS3,
            endpoint: String::new(),
            region: String::from("us-east-1"),
            bucket: String::new(),
            prefix: String::new(),
            access_key_id: String::new(),
            secret_access_key: String::new(),
            session_token: String::new(),
            force_path_style: false,
            env: String::from("custom"),
            group: String::new(),
            color: String::from("#f59e0b"),
            read_only: false,
            mcp_allowed: true,
            testing: false,
            test_status: None,
            error: None,
            show_secrets: false,
            discovering_buckets: false,
            discovered_buckets: Vec::new(),
        }
    }
}

impl NewS3Form {
    pub fn from_resource(store: &velodeck_core::resource::ObjectStorageConfig) -> Self {
        Self {
            editing_id: Some(store.id.clone()),
            name: store.name.clone(),
            provider: store.provider,
            endpoint: store.endpoint.clone(),
            region: store.region.clone(),
            bucket: store.bucket.clone(),
            prefix: store.prefix.clone(),
            access_key_id: store.access_key_id.clone(),
            secret_access_key: store.secret_access_key.clone(),
            session_token: store.session_token.clone().unwrap_or_default(),
            force_path_style: store.force_path_style,
            env: store.env.clone(),
            group: store.group.clone().unwrap_or_default(),
            color: store.color.clone(),
            read_only: store.read_only,
            mcp_allowed: store.mcp_allowed,
            testing: false,
            test_status: None,
            error: None,
            show_secrets: false,
            discovering_buckets: false,
            discovered_buckets: Vec::new(),
        }
    }
}

pub struct NewS3Inputs {
    pub name: gpui::Entity<gpui_component::input::InputState>,
    pub endpoint: gpui::Entity<gpui_component::input::InputState>,
    pub region: gpui::Entity<gpui_component::input::InputState>,
    pub bucket: gpui::Entity<gpui_component::input::InputState>,
    pub prefix: gpui::Entity<gpui_component::input::InputState>,
    pub access_key_id: gpui::Entity<gpui_component::input::InputState>,
    pub secret_access_key: gpui::Entity<gpui_component::input::InputState>,
    pub session_token: gpui::Entity<gpui_component::input::InputState>,
    pub group: gpui::Entity<gpui_component::input::InputState>,
    pub _subs: Vec<gpui::Subscription>,
}
