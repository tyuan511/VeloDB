pub mod cassandra;
pub mod clickhouse;
mod doc_common;
pub mod mongo;
pub mod mysql;
pub mod neo4j;
pub mod postgres;
pub mod redis;
pub mod row_store;
pub mod search;
pub mod sqlite;
pub mod sqlserver;
pub mod ssh_tunnel;

pub use row_store::{RowBuilder, RowRef, RowStore};

use crate::i18n::tr;
use crate::tf;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use thiserror::Error;

fn fmt_new_connection_unavailable(driver: &str) -> String {
    tf!(
        "暂不支持新建 {driver} 连接",
        "Creating new {driver} connections is not supported yet"
    )
}

#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("Connection error: {0}")]
    Connection(String),
    #[error("Query error: {0}")]
    Query(String),
    #[error("Unsupported driver: {0}")]
    UnsupportedDriver(String),
    #[error("{}", fmt_new_connection_unavailable(.0))]
    NewConnectionUnavailable(&'static str),
    #[error("Read-only mode enabled: write/DDL operations are blocked")]
    ReadOnlyViolation,
    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
}

pub type AdapterResult<T> = Result<T, AdapterError>;

mod catalog;
pub use catalog::{category_display_name, DbDriver};
pub(crate) use catalog::CATEGORIES;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SslMode {
    Disable,
    Prefer,
    Require,
    VerifyFull,
}

impl Default for SslMode {
    fn default() -> Self {
        SslMode::Prefer
    }
}

impl SslMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            SslMode::Disable => "disable",
            SslMode::Prefer => "prefer",
            SslMode::Require => "require",
            SslMode::VerifyFull => "verify-full",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct SshTunnelConfig {
    pub enabled: bool,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth_type: String, // "key" | "password"
    pub private_key_path: String,
    pub passphrase: Option<String>,
    pub password: Option<String>,
}

fn default_true() -> bool {
    true
}

fn is_true(v: &bool) -> bool {
    *v
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionConfig {
    pub id: String,
    pub driver: DbDriver,
    pub name: String,
    pub env: String,   // "prod" | "staging" | "local" | "custom"
    pub label: String, // e.g. "生产", "预发", "本地", "数据分析"
    pub color: String, // hex e.g. "#ef4444"
    pub host: String,
    pub port: u16,
    pub database: String,
    pub username: String,
    pub password: String,
    pub file_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub driver_uri: Option<String>,
    pub ssl_mode: SslMode,
    pub ssh: Option<SshTunnelConfig>,
    pub read_only: bool,
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub mcp_allowed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn percent_encode_component(input: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let is_unreserved = byte.is_ascii_alphanumeric()
            || matches!(byte, b'-' | b'.' | b'_' | b'~')
            || (keep_slash && byte == b'/');
        if is_unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl ConnectionConfig {
    pub fn normalized_group(&self) -> Option<&str> {
        let group = self.group.as_deref()?.trim();
        (!group.is_empty()).then_some(group)
    }

    pub fn display_label(&self) -> Option<&str> {
        let label = self.label.trim();
        (!label.is_empty()).then_some(label)
    }

    pub fn display_host(&self) -> String {
        if self.driver.is_file_based() {
            self.file_path.clone().unwrap_or_else(|| self.database.clone())
        } else if self.database.is_empty() {
            format!("{}:{}", self.host, self.port)
        } else {
            format!("{}:{}/{}", self.host, self.port, self.database)
        }
    }

    pub fn to_dsn(&self) -> String {
        if let Some(uri) = self
            .driver_uri
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            return uri.to_string();
        }
        if self.driver.is_file_based() {
            let raw_path = self
                .file_path
                .as_deref()
                .filter(|p| !p.trim().is_empty())
                .unwrap_or(self.database.as_str());
            let encoded = percent_encode_component(raw_path, true);
            return if self.read_only {
                format!("sqlite://{encoded}?mode=ro")
            } else {
                format!("sqlite://{encoded}")
            };
        }

        let scheme = match self.driver {
            DbDriver::Postgres | DbDriver::Supabase | DbDriver::Cockroachdb => "postgresql",
            DbDriver::Mysql => "mysql",
            DbDriver::Mariadb => "mariadb",
            _ => self
                .driver
                .uri_placeholder()
                .split("://")
                .next()
                .unwrap_or("postgresql"),
        };

        let mut dsn = format!("{scheme}://");
        if !self.username.is_empty() || !self.password.is_empty() {
            dsn.push_str(&percent_encode_component(&self.username, false));
            if !self.password.is_empty() {
                dsn.push(':');
                dsn.push_str(&percent_encode_component(&self.password, false));
            }
            dsn.push('@');
        }

        let host = if self.host.trim().is_empty() {
            "127.0.0.1"
        } else {
            self.host.trim()
        };
        if host.contains(':') && !host.starts_with('[') {
            dsn.push('[');
            dsn.push_str(host);
            dsn.push(']');
        } else {
            dsn.push_str(host);
        }

        if self.port > 0 {
            dsn.push(':');
            dsn.push_str(&self.port.to_string());
        }

        if !self.database.trim().is_empty() {
            dsn.push('/');
            dsn.push_str(&percent_encode_component(self.database.trim(), false));
        }

        if self.driver.is_postgres() {
            let ssl = match self.ssl_mode {
                SslMode::Disable => Some("disable"),
                SslMode::Prefer => None,
                SslMode::Require => Some("require"),
                SslMode::VerifyFull => Some("verify-full"),
            };
            if let Some(mode) = ssl {
                dsn.push_str("?sslmode=");
                dsn.push_str(mode);
            }
        } else if self.driver.is_mysql_family() {
            let ssl = match self.ssl_mode {
                SslMode::Disable => Some("DISABLED"),
                SslMode::Prefer => None,
                SslMode::Require => Some("REQUIRED"),
                SslMode::VerifyFull => Some("VERIFY_IDENTITY"),
            };
            if let Some(mode) = ssl {
                dsn.push_str("?ssl-mode=");
                dsn.push_str(mode);
            }
        }

        dsn
    }

    pub fn from_uri(uri_str: &str) -> AdapterResult<Self> {
        Self::parse_uri(uri_str, |_| Ok(()))
    }

    pub(crate) fn from_connection_uri(
        uri_str: &str,
        existing_driver: Option<DbDriver>,
    ) -> AdapterResult<Self> {
        Self::parse_uri(uri_str, |driver| {
            driver.check_connection_availability(existing_driver)
        })
    }

    fn parse_uri(
        uri_str: &str,
        check_driver: impl FnOnce(DbDriver) -> AdapterResult<()>,
    ) -> AdapterResult<Self> {
        let raw = uri_str.trim();
        let scheme = raw.split_once(':').map(|(s, _)| s.to_ascii_lowercase()).unwrap_or_default();
        let driver = match scheme.as_str() {
            "postgres" | "postgresql" => DbDriver::Postgres,
            "mongodb+srv" => DbDriver::Mongodb,
            "rediss" => DbDriver::Redis,
            "valkeys" => DbDriver::Valkey,
            "bolt" | "bolt+s" | "neo4j+s" => DbDriver::Neo4j,
            "sqlserver" => DbDriver::Sqlserver,
            _ => DbDriver::ALL.into_iter().find(|d| {
                let base = d.uri_placeholder().split(':').next().unwrap().split('+').next().unwrap();
                scheme == base || (matches!(d, DbDriver::Elasticsearch | DbDriver::Opensearch | DbDriver::Clickhouse)
                    && (scheme == format!("{base}+http") || scheme == format!("{base}+https")))
            }).ok_or_else(|| AdapterError::UnsupportedDriver(scheme.clone()))?,
        };
        check_driver(driver)?;
        // MongoDB seed lists may contain multiple host:port pairs. Parse just
        // the first endpoint for the display fields and retain the full driver URI.
        let mut display_uri = raw.to_string();
        if driver == DbDriver::Mongodb {
            let (_, rest) = raw.split_once("://").ok_or_else(|| AdapterError::InvalidConfig("MongoDB URI requires ://".into()))?;
            let end = rest.find(['/', '?']).unwrap_or(rest.len());
            let (auth, seeds) = rest[..end].rsplit_once('@').map_or(("", &rest[..end]), |(a, s)| (&rest[..a.len()+1], s));
            display_uri = format!("{scheme}://{auth}{}{}", seeds.split(',').next().unwrap_or(""), &rest[end..]);
        }
        let parsed = url::Url::parse(&display_uri)
            .map_err(|e| AdapterError::InvalidConfig(format!("Invalid URI: {e}")))?;
        if driver.is_file_based() { return Self::from_file_uri(driver, &parsed); }
        if driver.uses_uri_form() && parsed.host_str().is_none() {
            return Err(AdapterError::InvalidConfig(
                tr("连接 URI 需要主机或项目名", "Connection URI requires a host or project name")
                    .into(),
            ));
        }
        let host = parsed.host_str().unwrap_or("localhost").to_string();
        let port = parsed.port().unwrap_or_else(|| driver.default_port());
        let database = percent_decode(parsed.path().trim_start_matches('/'));
        let database = if database.is_empty() {
            driver.default_db().to_string()
        } else {
            database
        };
        let username = if parsed.username().is_empty() {
            driver.default_user().to_string()
        } else {
            percent_decode(parsed.username())
        };
        let password = parsed.password().map(percent_decode).unwrap_or_default();
        let mut ssl_mode = SslMode::Prefer;
        for (k, v) in parsed.query_pairs() {
            if k == "sslmode" || k == "ssl-mode" {
                ssl_mode = match v.to_lowercase().as_str() {
                    "disable" | "disabled" => SslMode::Disable,
                    "require" | "required" => SslMode::Require,
                    "verify-full" | "verify_identity" => SslMode::VerifyFull,
                    _ => SslMode::Prefer,
                };
            }
        }
        let is_local = host == "localhost" || host == "127.0.0.1";
        let conn_name = if database.is_empty() {
            format!("{host}:{port}")
        } else {
            format!("{database}@{host}")
        };
        Ok(Self {
            id: format!("conn-{}", uuid::Uuid::new_v4().simple()),
            driver,
            name: conn_name,
            env: if is_local { "local" } else { "custom" }.into(),
            label: if is_local { "本地" } else { "自定义" }.into(),
            color: if is_local { "#10b981" } else { "#3b82f6" }.into(),
            host,
            port,
            database,
            username,
            password,
            file_path: None,
            driver_uri: driver.uses_uri_form().then(|| raw.to_owned()),
            ssl_mode,
            ssh: None,
            read_only: false,
            mcp_allowed: true,
            group: None,
            pinned: false,
        })
    }

    pub(crate) fn from_file_uri(driver: DbDriver, uri: &url::Url) -> AdapterResult<Self> {
        let path = percent_decode(uri.path());
        let file = std::path::Path::new(&path);
        let name = file.file_name().ok_or_else(|| AdapterError::InvalidConfig("File URI requires a file name".into()))?;
        if !file.is_absolute() || path.contains('\0')
            || uri.host_str().is_some_and(|h| !h.eq_ignore_ascii_case("localhost"))
            || !uri.username().is_empty() || uri.password().is_some() || uri.port().is_some()
            || uri.fragment().is_some()
        {
            return Err(AdapterError::InvalidConfig(
                tr(
                    "请输入本地数据库文件的绝对路径",
                    "Please enter the absolute path to the local database file",
                )
                .into(),
            ));
        }
        let mut read_only = false;
        for (key, value) in uri.query_pairs() {
            match (key.as_ref(), value.as_ref()) {
                ("mode", "ro") => read_only = true,
                ("mode", "rw") => {}
                _ => return Err(AdapterError::InvalidConfig(format!("Unsupported file URI option: {key}"))),
            }
        }
        Ok(Self {
            id: format!("conn-{}", uuid::Uuid::new_v4().simple()),
            driver,
            name: name.to_string_lossy().into_owned(),
            env: "local".into(),
            label: "本地".into(),
            color: "#10b981".into(),
            host: String::new(),
            port: 0,
            database: driver.default_db().into(),
            username: String::new(),
            password: String::new(),
            file_path: Some(path),
            driver_uri: None,
            ssl_mode: SslMode::Disable,
            ssh: None,
            read_only,
            mcp_allowed: true,
            group: None,
            pinned: false,
        })
    }

    pub fn from_postgres_uri(uri_str: &str) -> AdapterResult<Self> {
        let cfg = Self::from_uri(uri_str)?;
        if cfg.driver != DbDriver::Postgres {
            return Err(AdapterError::UnsupportedDriver(
                cfg.driver.display_name().to_string(),
            ));
        }
        Ok(cfg)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionTestInfo {
    pub server_version: String,
    pub rtt_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SchemaObjectType {
    Table,
    View,
    MaterializedView,
    Function,
    Sequence,
    Enum,
    Extension,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaObject {
    pub object_type: SchemaObjectType,
    pub name: String,
    pub meta: String,
    pub schema: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SchemaObjects {
    pub schemas: Vec<String>,
    pub groups: BTreeMap<String, Vec<SchemaObject>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ColumnDef {
    pub name: String,
    pub data_type: String,
    pub is_pk: bool,
    #[serde(default)]
    pub is_auto_increment: bool,
    pub fk_table: Option<String>,
    pub fk_column: Option<String>,
    pub nullable: bool,
    pub default_expr: Option<String>,
    pub comment: Option<String>,
    pub enum_values: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexDef {
    pub name: String,
    pub columns: String,
    pub method: String,
    pub is_unique: bool,
    pub size: String,
    pub scans: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConstraintDef {
    pub name: String,
    pub constraint_type: String,
    pub definition: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableStructure {
    pub schema: String,
    pub table: String,
    pub columns: Arc<[ColumnDef]>,
    pub indexes: Vec<IndexDef>,
    pub constraints: Vec<ConstraintDef>,
    pub ddl: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableDataQuery {
    pub schema: String,
    pub table: String,
    pub where_clause: Option<String>,
    pub sort_col: Option<String>,
    pub sort_asc: bool,
    pub limit: usize,
    pub offset: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableDataResult {
    pub columns: Arc<[ColumnDef]>,
    pub rows: RowStore,
    pub total_estimate: i64,
    pub elapsed_ms: f64,
}

#[derive(serde::Deserialize)]
pub struct TablePage {
    pub rows: RowStore,
    pub has_more: bool,
    pub total_estimate: i64,
    pub elapsed_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub column_types: Vec<String>,
    pub rows: RowStore,
    pub affected_rows: u64,
    pub elapsed_ms: f64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExplainNode {
    pub depth: usize,
    pub operation: String,
    pub detail: String,
    pub actual_rows: String,
    pub time_pct: f64,
    pub time_ms: String,
    pub is_warn: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExplainPlan {
    pub total_time_ms: f64,
    pub planning_time_ms: f64,
    pub shared_hit_blocks: i64,
    pub warnings: usize,
    pub nodes: Vec<ExplainNode>,
    pub raw_json: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum StagedChangeKind {
    Update {
        col: String,
        old_val: Option<String>,
        new_val: Option<String>,
    },
    Insert {
        values: BTreeMap<String, Option<String>>,
    },
    Delete,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StagedChange {
    #[serde(default)]
    pub tab_id: String,
    pub schema: String,
    pub table: String,
    pub row_idx: usize,
    pub pk_col: String,
    pub pk_val: Option<String>,
    #[serde(default)]
    pub extra_pk: Vec<(String, Option<String>)>,
    pub kind: StagedChangeKind,
}

impl StagedChange {
    pub fn pk_pairs(&self) -> Vec<(&str, Option<&str>)> {
        let mut out = Vec::with_capacity(1 + self.extra_pk.len());
        out.push((self.pk_col.as_str(), self.pk_val.as_deref()));
        for (col, val) in &self.extra_pk {
            out.push((col.as_str(), val.as_deref()));
        }
        out
    }

    /// Extracts `(primary_pk_col, primary_pk_val, extra_pk_pairs)` from a table row,
    /// returning `None` if the table has no primary key columns defined.
    /// If `prior_updates` contains an earlier staged `Update` on a PK column for the
    /// same row, its `old_val` is preferred so all statements target the original row.
    pub fn extract_row_pks(
        columns: &[ColumnDef],
        row: &[Option<String>],
        tab_id: &str,
        schema: &str,
        table: &str,
        row_idx: usize,
        prior_changes: &[StagedChange],
    ) -> Option<(String, Option<String>, Vec<(String, Option<String>)>)> {
        let pk_indices: Vec<usize> = columns
            .iter()
            .enumerate()
            .filter(|(_, c)| c.is_pk)
            .map(|(i, _)| i)
            .collect();
        if pk_indices.is_empty() {
            return None;
        }
        let resolve_val = |idx: usize| -> Option<String> {
            let col_name = &columns[idx].name;
            if let Some(orig) = prior_changes.iter().find_map(|ch| {
                if ch.tab_id == tab_id
                    && ch.schema == schema
                    && ch.table == table
                    && ch.row_idx == row_idx
                {
                    if let StagedChangeKind::Update { col, old_val, .. } = &ch.kind {
                        if col == col_name {
                            return Some(old_val.clone());
                        }
                    }
                }
                None
            }) {
                return orig;
            }
            row.get(idx).cloned().flatten()
        };
        let first_idx = pk_indices[0];
        let pk_col = columns[first_idx].name.clone();
        let pk_val = resolve_val(first_idx);
        let extra_pk = pk_indices[1..]
            .iter()
            .map(|&idx| (columns[idx].name.clone(), resolve_val(idx)))
            .collect();
        Some((pk_col, pk_val, extra_pk))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionInfo {
    pub pid: i32,
    pub username: String,
    pub state: String,
    pub duration: String,
    pub query: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TableStorageInfo {
    pub schema: String,
    pub name: String,
    pub total_size: String,
    pub data_size: String,
    pub index_size: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerMetrics {
    pub active_connections: i64,
    pub max_connections: i64,
    pub active_count: i64,
    pub idle_count: i64,
    pub waiting_count: i64,
    pub cache_hit_ratio: f64,
    pub db_size: String,
    pub data_size: String,
    pub index_size: String,
    pub tps: i64,
    pub avg_latency_ms: f64,
    pub sessions: Vec<SessionInfo>,
    pub top_tables: Vec<TableStorageInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Csv,
    Tsv,
    Xlsx,
    Json,
    Ndjson,
    Markdown,
    SqlInsert,
}

/// Unified Database Adapter abstraction layer.
/// Shared by the native workspace and MCP sessions.
#[async_trait]
pub trait DatabaseAdapter: Send + Sync {
    fn driver(&self) -> DbDriver;
    fn config(&self) -> &ConnectionConfig;

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo>;
    async fn list_databases(&self) -> AdapterResult<Vec<String>>;
    async fn list_schemas(&self) -> AdapterResult<Vec<String>>;
    async fn list_schema_objects(&self, schema: &str) -> AdapterResult<SchemaObjects>;
    async fn get_table_structure(&self, schema: &str, table: &str) -> AdapterResult<TableStructure>;
    async fn query_table_page(&self, query: &TableDataQuery, columns: &[ColumnDef]) -> AdapterResult<TablePage>;
    async fn query_table_data(&self, query: &TableDataQuery) -> AdapterResult<TableDataResult> {
        let started = std::time::Instant::now();
        let structure = self.get_table_structure(&query.schema, &query.table).await?;
        let page = self.query_table_page(query, &structure.columns).await?;
        Ok(TableDataResult {
            columns: structure.columns,
            rows: page.rows,
            total_estimate: page.total_estimate,
            elapsed_ms: started.elapsed().as_secs_f64() * 1000.0,
        })
    }
    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult>;
    async fn explain_sql(&self, sql: &str) -> AdapterResult<ExplainPlan>;
    async fn commit_staged_changes(&self, changes: &[StagedChange]) -> AdapterResult<u64>;
    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics>;
    async fn cancel_session(&self, pid: i32, terminate: bool) -> AdapterResult<bool>;
    async fn cancel_active_queries(&self) -> AdapterResult<usize> {
        Ok(0)
    }
    /// Return an adapter targeting `database` on the same server, reusing
    /// underlying clients, pools, or SSH tunnels where possible.
    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        let mut cfg = self.config().clone();
        cfg.database = database.to_string();
        create_adapter(cfg)
    }
}

/// Factory function creating the appropriate `DatabaseAdapter` for the given `ConnectionConfig`.
pub fn create_adapter(config: ConnectionConfig) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
    match config.driver {
        DbDriver::Postgres | DbDriver::Supabase | DbDriver::Cockroachdb => {
            Ok(Arc::new(postgres::PostgresAdapter::new(config)?))
        }
        DbDriver::Sqlite => Ok(Arc::new(sqlite::SqliteAdapter::new(config)?)),
        DbDriver::Mysql | DbDriver::Mariadb => Ok(Arc::new(mysql::MySqlAdapter::new(config)?)),
        DbDriver::Sqlserver => Ok(Arc::new(sqlserver::SqlServerAdapter::new(config)?)),
        DbDriver::Clickhouse => Ok(Arc::new(clickhouse::ClickHouseAdapter::new(config)?)),
        DbDriver::Mongodb => Ok(Arc::new(mongo::MongoAdapter::new(config)?)),
        DbDriver::Redis | DbDriver::Valkey => Ok(Arc::new(redis::RedisAdapter::new(config)?)),
        DbDriver::Elasticsearch | DbDriver::Opensearch => {
            Ok(Arc::new(search::SearchAdapter::new(config)?))
        }
        DbDriver::Neo4j => Ok(Arc::new(neo4j::Neo4jAdapter::new(config)?)),
        DbDriver::Cassandra => Ok(Arc::new(cassandra::CassandraAdapter::new(config)?)),
    }
}

struct TunneledAdapter {
    inner: Arc<dyn DatabaseAdapter>,
    original_config: ConnectionConfig,
    _tunnel: Arc<ssh_tunnel::SshTunnelGuard>,
}

#[async_trait]
impl DatabaseAdapter for TunneledAdapter {
    fn driver(&self) -> DbDriver {
        self.inner.driver()
    }

    fn config(&self) -> &ConnectionConfig {
        &self.original_config
    }

    async fn test_connection(&self) -> AdapterResult<ConnectionTestInfo> {
        self.inner.test_connection().await
    }

    async fn list_databases(&self) -> AdapterResult<Vec<String>> {
        self.inner.list_databases().await
    }

    async fn list_schemas(&self) -> AdapterResult<Vec<String>> {
        self.inner.list_schemas().await
    }

    async fn list_schema_objects(&self, schema: &str) -> AdapterResult<SchemaObjects> {
        self.inner.list_schema_objects(schema).await
    }

    async fn get_table_structure(&self, schema: &str, table: &str) -> AdapterResult<TableStructure> {
        self.inner.get_table_structure(schema, table).await
    }

    async fn query_table_page(&self, query: &TableDataQuery, columns: &[ColumnDef]) -> AdapterResult<TablePage> {
        self.inner.query_table_page(query, columns).await
    }

    async fn query_table_data(&self, query: &TableDataQuery) -> AdapterResult<TableDataResult> {
        self.inner.query_table_data(query).await
    }

    async fn execute_sql(&self, sql: &str, read_only_override: bool) -> AdapterResult<QueryResult> {
        self.inner.execute_sql(sql, read_only_override).await
    }

    async fn explain_sql(&self, sql: &str) -> AdapterResult<ExplainPlan> {
        self.inner.explain_sql(sql).await
    }

    async fn commit_staged_changes(&self, changes: &[StagedChange]) -> AdapterResult<u64> {
        self.inner.commit_staged_changes(changes).await
    }

    async fn get_server_metrics(&self) -> AdapterResult<ServerMetrics> {
        self.inner.get_server_metrics().await
    }

    async fn cancel_session(&self, pid: i32, terminate: bool) -> AdapterResult<bool> {
        self.inner.cancel_session(pid, terminate).await
    }

    async fn cancel_active_queries(&self) -> AdapterResult<usize> {
        self.inner.cancel_active_queries().await
    }

    async fn switch_database(&self, database: &str) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
        let inner = self.inner.switch_database(database).await?;
        let mut original_config = self.original_config.clone();
        original_config.database = database.to_string();
        Ok(Arc::new(TunneledAdapter {
            inner,
            original_config,
            _tunnel: Arc::clone(&self._tunnel),
        }))
    }
}

/// Async adapter factory that establishes an SSH port-forwarding tunnel when configured.
pub async fn create_adapter_async(
    config: ConnectionConfig,
) -> AdapterResult<Arc<dyn DatabaseAdapter>> {
    if let Some((tunneled_cfg, guard)) = ssh_tunnel::open_tunnel_for_config(&config).await? {
        let inner = create_adapter(tunneled_cfg)?;
        return Ok(Arc::new(TunneledAdapter {
            inner,
            original_config: config,
            _tunnel: Arc::new(guard),
        }));
    }
    create_adapter(config)
}

/// Escape a cell value for GitHub-Flavored Markdown table output without breaking `\|` sequences.
pub fn escape_markdown_cell(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                // Escape a backslash when it precedes `|` or another `\` before `|`
                // so that GFM never interprets `\\|` as an escaped backslash + unescaped pipe.
                let mut backslashes = 1usize;
                while chars.peek() == Some(&'\\') {
                    chars.next();
                    backslashes += 1;
                }
                if chars.peek() == Some(&'|') {
                    chars.next();
                    for _ in 0..(backslashes * 2) {
                        out.push('\\');
                    }
                    out.push_str("\\|");
                } else {
                    for _ in 0..backslashes {
                        out.push('\\');
                    }
                }
            }
            '|' => out.push_str("\\|"),
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                out.push_str("<br>");
            }
            '\n' => out.push_str("<br>"),
            other => out.push(other),
        }
    }
    out
}

/// Skip leading whitespace, `-- ...` line comments, and `/* ... */` (including nested) block comments.
pub(crate) fn strip_sql_leading_comments(mut s: &str) -> &str {
    loop {
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("--") {
            match rest.find('\n') {
                Some(nl) => s = &rest[nl + 1..],
                None => return "",
            }
            continue;
        }
        if let Some(rest) = s.strip_prefix("/*") {
            let bytes = rest.as_bytes();
            let mut i = 0usize;
            let mut depth = 1usize;
            while i < bytes.len() && depth > 0 {
                if i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                } else if i + 1 < bytes.len() && bytes[i] == b'*' && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                return "";
            }
            s = &rest[i..];
            continue;
        }
        return s;
    }
}

/// Strip leading comments, trailing semicolons, and any existing `EXPLAIN ...` prefix so
/// dialect adapters never double-wrap `EXPLAIN EXPLAIN ...` or run plain `EXPLAIN` without JSON.
pub(crate) fn strip_explain_prefix(sql: &str) -> &str {
    let mut s = strip_sql_leading_comments(sql)
        .trim_end()
        .trim_end_matches(';')
        .trim();
    if s.len() < 7 || !s[..7].eq_ignore_ascii_case("EXPLAIN") {
        return s;
    }
    let after_kw = &s[7..];
    if !after_kw
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_whitespace() || c == '(')
    {
        return s;
    }
    s = strip_sql_leading_comments(after_kw);
    // Optional parenthesized Postgres option list: EXPLAIN (ANALYZE, BUFFERS, FORMAT JSON)
    if let Some(rest) = s.strip_prefix('(') {
        let mut depth = 1usize;
        let mut end = None;
        for (idx, ch) in rest.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(idx + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        if let Some(end_idx) = end {
            return strip_sql_leading_comments(&rest[end_idx..]);
        }
        return s;
    }
    // SQLite `EXPLAIN QUERY PLAN <stmt>`
    if s.len() >= 5 && s[..5].eq_ignore_ascii_case("QUERY") {
        let r = strip_sql_leading_comments(&s[5..]);
        if r.len() >= 4
            && r[..4].eq_ignore_ascii_case("PLAN")
            && r[4..].chars().next().is_some_and(|c| c.is_ascii_whitespace())
        {
            return strip_sql_leading_comments(&r[4..]);
        }
    }
    // Strip known legacy EXPLAIN option tokens (MySQL FORMAT=JSON, Postgres ANALYZE/VERBOSE, CH AST/PLAN/PIPELINE)
    loop {
        s = strip_sql_leading_comments(s);
        let tok_end = s
            .find(|c: char| c.is_ascii_whitespace())
            .unwrap_or(s.len());
        let tok = &s[..tok_end];
        let upper = tok.to_ascii_uppercase();
        if upper == "FORMAT" {
            let after_fmt = strip_sql_leading_comments(&s[tok_end..]);
            let val_end = after_fmt
                .find(|c: char| c.is_ascii_whitespace())
                .unwrap_or(after_fmt.len());
            if val_end > 0 {
                s = &after_fmt[val_end..];
                continue;
            }
        }
        if matches!(
            upper.as_str(),
            "ANALYZE"
                | "ANALYSE"
                | "VERBOSE"
                | "EXTENDED"
                | "PARTITIONS"
                | "AST"
                | "SYNTAX"
                | "PLAN"
                | "PIPELINE"
                | "ESTIMATE"
                | "TREE"
        ) || upper.starts_with("FORMAT=")
        {
            s = &s[tok_end..];
            continue;
        }
        break;
    }
    strip_sql_leading_comments(s)
}

fn same_order_col(driver: DbDriver, a: &str, b: &str) -> bool {
    if matches!(
        driver,
        DbDriver::Mysql | DbDriver::Mariadb | DbDriver::Sqlserver | DbDriver::Sqlite
    ) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// Whether a column's declared type supports standard `ORDER BY` comparison on `driver`.
pub(crate) fn is_orderable_column_type(driver: DbDriver, data_type: &str) -> bool {
    let ty = data_type.trim().to_ascii_lowercase();
    match driver {
        DbDriver::Postgres | DbDriver::Supabase | DbDriver::Cockroachdb => {
            !matches!(
                ty.as_str(),
                "json"
                    | "_json"
                    | "json[]"
                    | "xml"
                    | "_xml"
                    | "xml[]"
                    | "point"
                    | "_point"
                    | "lseg"
                    | "_lseg"
                    | "box"
                    | "_box"
                    | "path"
                    | "_path"
                    | "polygon"
                    | "_polygon"
                    | "circle"
                    | "_circle"
            )
        }
        DbDriver::Mysql | DbDriver::Mariadb => {
            let base = ty.split('(').next().unwrap_or(&ty).trim();
            !matches!(
                base,
                "geometry"
                    | "point"
                    | "linestring"
                    | "polygon"
                    | "multipoint"
                    | "multilinestring"
                    | "multipolygon"
                    | "geometrycollection"
                    | "geomcollection"
            )
        }
        DbDriver::Sqlserver => {
            let base = ty.split('(').next().unwrap_or(&ty).trim();
            !matches!(
                base,
                "text" | "ntext" | "image" | "xml" | "geography" | "geometry" | "sql_variant"
            )
        }
        DbDriver::Clickhouse => {
            let mut inner = ty.as_str();
            loop {
                if let Some(rest) = inner
                    .strip_prefix("nullable(")
                    .and_then(|s| s.strip_suffix(')'))
                {
                    inner = rest.trim();
                } else if let Some(rest) = inner
                    .strip_prefix("lowcardinality(")
                    .and_then(|s| s.strip_suffix(')'))
                {
                    inner = rest.trim();
                } else {
                    break;
                }
            }
            !(inner.starts_with("array(")
                || inner.starts_with("map(")
                || inner.starts_with("nested(")
                || inner.starts_with("object(")
                || inner.starts_with("aggregatefunction(")
                || inner.starts_with("simpleaggregatefunction(")
                || matches!(
                    inner,
                    "json" | "point" | "ring" | "polygon" | "multipolygon"
                ))
        }
        _ => true,
    }
}

/// Build a deterministic `ORDER BY` term list (without the `ORDER BY` keyword)
/// so `LIMIT/OFFSET` pagination never repeats or drops rows across pages.
///
/// Order of preference for tie-breakers (and default order when `sort_col` is `None`):
/// 1. Primary key columns from `columns` (`is_pk == true`)
/// 2. Engine-provided `fallback_keys` (NOT-NULL unique index or physical row locator `ctid`/`_rowid_`)
/// 3. Remaining orderable columns from `columns` (for views, keyless tables without rowid,
///    and engines like ClickHouse whose primary/sorting key is non-unique)
pub(crate) fn build_stable_order_terms<'a>(
    driver: DbDriver,
    sort_col: Option<&'a str>,
    sort_asc: bool,
    columns: &'a [ColumnDef],
    fallback_keys: &'a [String],
) -> Vec<String> {
    let mut terms = Vec::new();
    let mut seen: Vec<&'a str> = Vec::new();

    if let Some(sc) = sort_col {
        let dir = if sort_asc { "ASC" } else { "DESC" };
        terms.push(format!("{} {dir}", driver.quote_ident(sc)));
        seen.push(sc);
    }

    let push_asc = |name: &'a str, terms: &mut Vec<String>, seen: &mut Vec<&'a str>| {
        if !seen.iter().any(|&s| same_order_col(driver, s, name)) {
            terms.push(format!("{} ASC", driver.quote_ident(name)));
            seen.push(name);
        }
    };

    let has_pk = columns.iter().any(|c| c.is_pk);
    if has_pk {
        for col in columns.iter().filter(|c| c.is_pk) {
            push_asc(&col.name, &mut terms, &mut seen);
        }
    }

    // For SQLite, a non-INTEGER PRIMARY KEY column can still allow NULLs unless declared NOT NULL,
    // and ClickHouse PRIMARY KEY is a sorting prefix rather than a uniqueness constraint.
    let pk_is_strictly_unique = has_pk
        && driver != DbDriver::Clickhouse
        && (driver != DbDriver::Sqlite
            || columns
                .iter()
                .filter(|c| c.is_pk)
                .all(|c| !c.nullable || c.data_type.trim().eq_ignore_ascii_case("integer")));

    if !pk_is_strictly_unique && !fallback_keys.is_empty() {
        for key in fallback_keys {
            push_asc(key, &mut terms, &mut seen);
        }
    }

    let need_all_columns =
        driver == DbDriver::Clickhouse || (!pk_is_strictly_unique && fallback_keys.is_empty());
    if need_all_columns {
        for col in columns {
            if is_orderable_column_type(driver, &col.data_type) {
                push_asc(&col.name, &mut terms, &mut seen);
            }
        }
    }

    terms
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_examples_open_native_adapters_and_survive_storage() {
        for driver in DbDriver::ALL {
            let config = ConnectionConfig::from_uri(driver.uri_placeholder()).unwrap();
            assert_eq!(config.driver, driver);
            let restored: ConnectionConfig =
                serde_json::from_value(serde_json::to_value(config).unwrap()).unwrap();
            assert_eq!(create_adapter(restored).unwrap().driver(), driver);
            assert!(CATEGORIES.contains(&driver.profile().category));
        }
        assert!(DbDriver::Sqlserver.matches_search("Azure SQL"));
        assert!(DbDriver::Clickhouse.matches_search("olap ch"));
        assert!(DbDriver::Mongodb.matches_search("ATLAS"));
        assert!(!DbDriver::Mongodb.matches_search("键值"));
    }

    #[test]
    fn connection_to_dsn_roundtrips_credentials_and_options() {
        let mut pg = ConnectionConfig::from_uri(
            "postgresql://admin:p%40ss%3Aword@db.example.com:5433/app_db?sslmode=require",
        )
        .unwrap();
        let dsn = pg.to_dsn();
        assert_eq!(
            dsn,
            "postgresql://admin:p%40ss%3Aword@db.example.com:5433/app_db?sslmode=require"
        );
        let reparsed = ConnectionConfig::from_uri(&dsn).unwrap();
        assert_eq!(reparsed.username, "admin");
        assert_eq!(reparsed.password, "p@ss:word");
        assert_eq!(reparsed.host, "db.example.com");
        assert_eq!(reparsed.port, 5433);
        assert_eq!(reparsed.database, "app_db");
        assert_eq!(reparsed.ssl_mode, SslMode::Require);

        pg.ssl_mode = SslMode::Prefer;
        assert_eq!(
            pg.to_dsn(),
            "postgresql://admin:p%40ss%3Aword@db.example.com:5433/app_db"
        );

        let sqlite = ConnectionConfig::from_uri("sqlite:///tmp/my%20data.db?mode=ro").unwrap();
        assert_eq!(sqlite.to_dsn(), "sqlite:///tmp/my%20data.db?mode=ro");

        let mongo = ConnectionConfig::from_uri(
            "mongodb+srv://u:p@cluster0.example.net/shop?retryWrites=true",
        )
        .unwrap();
        assert_eq!(
            mongo.to_dsn(),
            "mongodb+srv://u:p@cluster0.example.net/shop?retryWrites=true"
        );
    }

    #[test]
    fn staged_change_extract_row_pks_isolates_edits_across_tabs() {
        let cols = vec![
            ColumnDef {
                name: "id".into(),
                data_type: "int".into(),
                is_pk: true,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: false,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
            ColumnDef {
                name: "name".into(),
                data_type: "text".into(),
                is_pk: false,
                is_auto_increment: false,
                fk_table: None,
                fk_column: None,
                nullable: true,
                default_expr: None,
                comment: None,
                enum_values: Vec::new(),
            },
        ];
        // Tab A edited row 0's PK from 10 -> 11; Tab B (different page/filter) has row 0 with PK 99.
        let staged = vec![StagedChange {
            tab_id: "tab-a".into(),
            schema: "public".into(),
            table: "users".into(),
            row_idx: 0,
            pk_col: "id".into(),
            pk_val: Some("10".into()),
            extra_pk: Vec::new(),
            kind: StagedChangeKind::Update {
                col: "id".into(),
                old_val: Some("10".into()),
                new_val: Some("11".into()),
            },
        }];

        let tab_a_row = vec![Some("11".into()), Some("Alice".into())];
        let tab_b_row = vec![Some("99".into()), Some("Bob".into())];

        let pk_a = StagedChange::extract_row_pks(
            &cols, &tab_a_row, "tab-a", "public", "users", 0, &staged,
        )
        .unwrap();
        assert_eq!(pk_a.1, Some("10".into()));

        let pk_b = StagedChange::extract_row_pks(
            &cols, &tab_b_row, "tab-b", "public", "users", 0, &staged,
        )
        .unwrap();
        assert_eq!(pk_b.1, Some("99".into()));
    }

    fn test_col(name: &str, data_type: &str, is_pk: bool) -> ColumnDef {
        ColumnDef {
            name: name.into(),
            data_type: data_type.into(),
            is_pk,
            is_auto_increment: false,
            fk_table: None,
            fk_column: None,
            nullable: !is_pk,
            default_expr: None,
            comment: None,
            enum_values: Vec::new(),
        }
    }

    #[test]
    fn stable_order_terms_cover_pk_tiebreakers_fallbacks_and_unsortable_types() {
        let pk_cols = vec![
            test_col("order_id", "int4", true),
            test_col("item_id", "int4", true),
            test_col("status", "text", false),
        ];
        assert_eq!(
            build_stable_order_terms(DbDriver::Postgres, None, true, &pk_cols, &[]),
            vec!["\"order_id\" ASC", "\"item_id\" ASC"]
        );
        assert_eq!(
            build_stable_order_terms(DbDriver::Postgres, Some("status"), false, &pk_cols, &[]),
            vec!["\"status\" DESC", "\"order_id\" ASC", "\"item_id\" ASC"]
        );
        // Case-insensitive deduplication prevents SQL Server duplicate-column errors.
        assert_eq!(
            build_stable_order_terms(DbDriver::Sqlserver, Some("ORDER_ID"), false, &pk_cols, &[]),
            vec!["[ORDER_ID] DESC", "[item_id] ASC"]
        );

        // Keyless PG table uses ctid fallback even when user sorts by a non-unique column.
        let view_cols = vec![
            test_col("status", "text", false),
            test_col("raw_json", "json", false),
            test_col("doc_jsonb", "jsonb", false),
            test_col("loc", "point", false),
        ];
        let ctid = vec!["ctid".to_string()];
        assert_eq!(
            build_stable_order_terms(DbDriver::Postgres, Some("status"), true, &view_cols, &ctid),
            vec!["\"status\" ASC", "\"ctid\" ASC"]
        );
        // PG view without ctid falls back to orderable columns only (skips json & point, keeps jsonb).
        assert_eq!(
            build_stable_order_terms(DbDriver::Postgres, None, true, &view_cols, &[]),
            vec!["\"status\" ASC", "\"doc_jsonb\" ASC"]
        );

        // ClickHouse keeps sorting/PK prefix first and appends remaining orderable columns.
        let ch_cols = vec![
            test_col("tenant", "String", true),
            test_col("created_at", "Nullable(DateTime)", false),
            test_col("tags", "Array(String)", false),
        ];
        assert_eq!(
            build_stable_order_terms(DbDriver::Clickhouse, None, true, &ch_cols, &[]),
            vec!["`tenant` ASC", "`created_at` ASC"]
        );
    }
}
