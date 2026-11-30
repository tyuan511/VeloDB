pub mod cassandra;
pub mod clickhouse;
mod doc_common;
pub mod mongo;
pub mod mysql;
pub mod neo4j;
pub mod postgres;
pub mod redis;
pub mod search;
pub mod sqlite;
pub mod sqlserver;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AdapterError {
    #[error("Connection error: {0}")]
    Connection(String),
    #[error("Query error: {0}")]
    Query(String),
    #[error("Unsupported driver: {0}")]
    UnsupportedDriver(String),
    #[error("暂不支持新建 {0} 连接")]
    NewConnectionUnavailable(&'static str),
    #[error("Read-only mode enabled: write/DDL operations are blocked")]
    ReadOnlyViolation,
    #[error("Invalid configuration: {0}")]
    InvalidConfig(String),
}

pub type AdapterResult<T> = Result<T, AdapterError>;

mod catalog;
pub use catalog::DbDriver;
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

impl ConnectionConfig {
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
            return Err(AdapterError::InvalidConfig("连接 URI 需要主机或项目名".into()));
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
            return Err(AdapterError::InvalidConfig("请输入本地数据库文件的绝对路径".into()));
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
    pub rows: Vec<Vec<Option<String>>>,
    pub total_estimate: i64,
    pub elapsed_ms: f64,
}

#[derive(serde::Deserialize)]
pub struct TablePage {
    pub rows: Vec<Vec<Option<String>>>,
    pub has_more: bool,
    pub total_estimate: i64,
    pub elapsed_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryResult {
    pub columns: Vec<String>,
    pub column_types: Vec<String>,
    pub rows: Vec<Vec<Option<String>>>,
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
    pub schema: String,
    pub table: String,
    pub row_idx: usize,
    pub pk_col: String,
    pub pk_val: Option<String>,
    pub kind: StagedChangeKind,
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
    Json,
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
}
