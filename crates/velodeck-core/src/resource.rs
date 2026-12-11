use crate::i18n::tr;
use crate::matches_search_query;
use crate::types::ConnectionConfig;
use serde::{Deserialize, Serialize};

pub type ResourceId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Database,
    Ssh,
    LocalTerminal,
    ObjectStorage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceProtocolSpec {
    pub kind: ResourceKind,
    pub schemes: &'static [&'static str],
    pub default_port: Option<u16>,
    pub capabilities: &'static [ResourceCapability],
}

impl ResourceKind {
    pub const ALL: &'static [ResourceKind] = &[
        ResourceKind::Database,
        ResourceKind::Ssh,
        ResourceKind::LocalTerminal,
        ResourceKind::ObjectStorage,
    ];

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Database => tr("数据库", "Database"),
            Self::Ssh => tr("SSH 主机", "SSH Host"),
            Self::LocalTerminal => tr("本地终端", "Local Terminal"),
            Self::ObjectStorage => tr("对象存储 (S3)", "Object Storage (S3)"),
        }
    }

    pub fn icon_name(&self) -> &'static str {
        match self {
            Self::Database => "database",
            Self::Ssh => "server",
            Self::LocalTerminal => "terminal",
            Self::ObjectStorage => "bucket",
        }
    }

    pub fn protocol_spec(&self) -> ResourceProtocolSpec {
        match self {
            Self::Database => ResourceProtocolSpec {
                kind: Self::Database,
                schemes: &[
                    "postgres",
                    "postgresql",
                    "mysql",
                    "mariadb",
                    "sqlite",
                    "mongodb",
                    "redis",
                    "clickhouse",
                    "mssql",
                    "sqlserver",
                ],
                default_port: Some(5432),
                capabilities: DB_SQL_CAPABILITIES,
            },
            Self::Ssh => ResourceProtocolSpec {
                kind: Self::Ssh,
                schemes: &["ssh", "sftp"],
                default_port: Some(22),
                capabilities: SSH_CAPABILITIES,
            },
            Self::LocalTerminal => ResourceProtocolSpec {
                kind: Self::LocalTerminal,
                schemes: &["file", "local"],
                default_port: None,
                capabilities: LOCAL_TERM_CAPABILITIES,
            },
            Self::ObjectStorage => ResourceProtocolSpec {
                kind: Self::ObjectStorage,
                schemes: &["s3", "r2", "oss"],
                default_port: Some(443),
                capabilities: OBJECT_STORAGE_CAPABILITIES,
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceCapability {
    SqlWorkbench,
    SchemaBrowser,
    Terminal,
    FileBrowser,
    PortForwarding,
    Snippets,
    Monitoring,
    McpControllable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceMeta {
    pub id: ResourceId,
    pub name: String,
    pub kind: ResourceKind,
    #[serde(default = "default_env")]
    pub env: String,
    #[serde(default)]
    pub label: String,
    #[serde(default = "default_resource_color")]
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default = "default_true")]
    pub mcp_allowed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_connected_at: Option<u64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SshAuthMode {
    #[default]
    Key,
    Password,
    Agent,
}

impl SshAuthMode {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Key => tr("私钥", "Private Key"),
            Self::Password => tr("密码", "Password"),
            Self::Agent => "SSH Agent",
        }
    }
}

fn default_ssh_port() -> u16 {
    22
}

fn default_env() -> String {
    "custom".to_string()
}

fn default_resource_color() -> String {
    "#3b82f6".to_string()
}

fn default_ssh_color() -> String {
    "#06b6d4".to_string()
}

fn default_s3_color() -> String {
    "#f59e0b".to_string()
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SshResourceConfig {
    pub id: ResourceId,
    pub name: String,
    pub address: String,
    #[serde(default = "default_ssh_port")]
    pub port: u16,
    pub username: String,
    #[serde(default)]
    pub auth_mode: SshAuthMode,
    #[serde(default)]
    pub identity_file: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub passphrase: String,
    #[serde(default)]
    pub jump_host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jump_host_id: Option<ResourceId>,
    #[serde(default)]
    pub jump_relay_command: String,
    #[serde(default)]
    pub jump_relay_password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_dir: Option<String>,
    #[serde(default = "default_env")]
    pub env: String,
    #[serde(default)]
    pub label: String,
    #[serde(default = "default_ssh_color")]
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default = "default_true")]
    pub mcp_allowed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_connected_at: Option<u64>,
}

impl Default for SshResourceConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            address: String::new(),
            port: default_ssh_port(),
            username: String::new(),
            auth_mode: SshAuthMode::Key,
            identity_file: String::new(),
            password: String::new(),
            passphrase: String::new(),
            jump_host: String::new(),
            jump_host_id: None,
            jump_relay_command: String::new(),
            jump_relay_password: String::new(),
            default_dir: None,
            env: default_env(),
            label: String::new(),
            color: default_ssh_color(),
            group: None,
            tags: Vec::new(),
            pinned: false,
            read_only: false,
            mcp_allowed: true,
            last_connected_at: None,
        }
    }
}

impl SshResourceConfig {
    pub fn endpoint(&self) -> String {
        let addr = if self.address.contains(':') && !self.address.starts_with('[') {
            format!("[{}]", self.address)
        } else {
            self.address.clone()
        };
        if self.username.trim().is_empty() {
            format!("{addr}:{}", self.port)
        } else {
            format!("{}@{addr}:{}", self.username, self.port)
        }
    }

    pub fn ssh_jump_target(&self) -> String {
        self.endpoint()
    }

    pub fn normalized_group(&self) -> Option<&str> {
        self.group
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn display_title(&self) -> &str {
        let name = self.name.trim();
        if !name.is_empty() {
            name
        } else if !self.address.trim().is_empty() {
            self.address.trim()
        } else {
            "SSH"
        }
    }

    pub fn display_label(&self) -> Option<&str> {
        let trimmed = self.label.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }

    pub fn has_jump(&self) -> bool {
        self.jump_host_id.is_some() || !self.jump_host.trim().is_empty()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TunnelKind {
    #[default]
    Local,
    Remote,
    Dynamic,
}

impl TunnelKind {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Local => tr("本地转发 (-L)", "Local (-L)"),
            Self::Remote => tr("远程转发 (-R)", "Remote (-R)"),
            Self::Dynamic => tr("动态 SOCKS5 (-D)", "Dynamic SOCKS5 (-D)"),
        }
    }

    pub fn short_flag(&self) -> &'static str {
        match self {
            Self::Local => "-L",
            Self::Remote => "-R",
            Self::Dynamic => "-D",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PortForwardRule {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub kind: TunnelKind,
    pub resource_id: ResourceId,
    #[serde(default = "default_bind_addr")]
    pub bind_address: String,
    pub bind_port: u16,
    #[serde(default)]
    pub target_host: String,
    #[serde(default)]
    pub target_port: u16,
}

impl PortForwardRule {
    pub fn summary(&self) -> String {
        match self.kind {
            TunnelKind::Local => format!(
                "-L {}:{} -> {}:{}",
                self.bind_address, self.bind_port, self.target_host, self.target_port
            ),
            TunnelKind::Remote => format!(
                "-R {}:{} -> {}:{}",
                self.bind_address, self.bind_port, self.target_host, self.target_port
            ),
            TunnelKind::Dynamic => format!("-D {}:{}", self.bind_address, self.bind_port),
        }
    }
}

fn default_bind_addr() -> String {
    "127.0.0.1".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellSnippet {
    pub id: String,
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_enter: bool,
}

impl ShellSnippet {
    pub fn payload(&self) -> Vec<u8> {
        let mut bytes = self.command.as_bytes().to_vec();
        if self.auto_enter && !bytes.ends_with(b"\n") {
            bytes.push(b'\n');
        }
        bytes
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalTerminalConfig {
    pub shell: String,
    pub login: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub working_dir: Option<String>,
}

impl Default for LocalTerminalConfig {
    fn default() -> Self {
        Self {
            shell: String::new(),
            login: true,
            working_dir: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectStorageProvider {
    #[default]
    AwsS3,
    CloudflareR2,
    Minio,
    AliyunOss,
    GenericS3,
}

impl ObjectStorageProvider {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::AwsS3 => "AWS S3",
            Self::CloudflareR2 => "Cloudflare R2",
            Self::Minio => "MinIO",
            Self::AliyunOss => "Aliyun OSS",
            Self::GenericS3 => "S3 Compatible",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ObjectStorageConfig {
    pub id: ResourceId,
    pub name: String,
    pub provider: ObjectStorageProvider,
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub prefix: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_token: Option<String>,
    pub force_path_style: bool,
    #[serde(default = "default_env")]
    pub env: String,
    #[serde(default)]
    pub label: String,
    #[serde(default = "default_s3_color")]
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub read_only: bool,
    #[serde(default = "default_true")]
    pub mcp_allowed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_connected_at: Option<u64>,
}

impl Default for ObjectStorageConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            provider: ObjectStorageProvider::AwsS3,
            endpoint: String::new(),
            region: "us-east-1".to_string(),
            bucket: String::new(),
            prefix: String::new(),
            access_key_id: String::new(),
            secret_access_key: String::new(),
            session_token: None,
            force_path_style: false,
            env: default_env(),
            label: String::new(),
            color: default_s3_color(),
            group: None,
            tags: Vec::new(),
            pinned: false,
            read_only: false,
            mcp_allowed: true,
            last_connected_at: None,
        }
    }
}

impl ObjectStorageConfig {
    pub fn display_title(&self) -> &str {
        let name = self.name.trim();
        if !name.is_empty() {
            name
        } else if !self.bucket.trim().is_empty() {
            self.bucket.trim()
        } else if !self.endpoint.trim().is_empty() {
            self.endpoint.trim()
        } else {
            "S3"
        }
    }

    pub fn display_label(&self) -> Option<&str> {
        let trimmed = self.label.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed)
        }
    }

    pub fn normalized_group(&self) -> Option<&str> {
        self.group
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    pub fn endpoint_summary(&self) -> String {
        let bucket = self.bucket.trim();
        let trimmed_prefix = self.prefix.trim().trim_start_matches('/');
        if bucket.is_empty() {
            self.endpoint.trim().to_string()
        } else if trimmed_prefix.is_empty() {
            format!("s3://{bucket}")
        } else {
            format!("s3://{bucket}/{trimmed_prefix}")
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "spec_type", rename_all = "snake_case")]
pub enum ResourceSpec {
    Database(Box<ConnectionConfig>),
    Ssh(Box<SshResourceConfig>),
    LocalTerminal(LocalTerminalConfig),
    ObjectStorage(ObjectStorageConfig),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResourceRecord {
    #[serde(flatten)]
    pub meta: ResourceMeta,
    pub spec: ResourceSpec,
}

const DB_SQL_CAPABILITIES: &[ResourceCapability] = &[
    ResourceCapability::SqlWorkbench,
    ResourceCapability::SchemaBrowser,
    ResourceCapability::Monitoring,
    ResourceCapability::McpControllable,
];

const DB_KV_DOC_CAPABILITIES: &[ResourceCapability] = &[
    ResourceCapability::SchemaBrowser,
    ResourceCapability::Monitoring,
    ResourceCapability::McpControllable,
];

const SSH_CAPABILITIES: &[ResourceCapability] = &[
    ResourceCapability::Terminal,
    ResourceCapability::FileBrowser,
    ResourceCapability::PortForwarding,
    ResourceCapability::Snippets,
    ResourceCapability::Monitoring,
    ResourceCapability::McpControllable,
];

const LOCAL_TERM_CAPABILITIES: &[ResourceCapability] = &[
    ResourceCapability::Terminal,
    ResourceCapability::FileBrowser,
    ResourceCapability::Snippets,
];

const OBJECT_STORAGE_CAPABILITIES: &[ResourceCapability] = &[
    ResourceCapability::FileBrowser,
    ResourceCapability::McpControllable,
];

impl ResourceRecord {
    pub fn from_db_connection(conn: ConnectionConfig) -> Self {
        let meta = ResourceMeta {
            id: conn.id.clone(),
            name: conn.name.clone(),
            kind: ResourceKind::Database,
            env: conn.env.clone(),
            label: conn.label.clone(),
            color: conn.color.clone(),
            group: conn.group.clone(),
            tags: Vec::new(),
            pinned: conn.pinned,
            read_only: conn.read_only,
            mcp_allowed: conn.mcp_allowed,
            last_connected_at: None,
        };
        Self {
            meta,
            spec: ResourceSpec::Database(Box::new(conn)),
        }
    }

    pub fn from_ssh(ssh: SshResourceConfig) -> Self {
        let meta = ResourceMeta {
            id: ssh.id.clone(),
            name: ssh.name.clone(),
            kind: ResourceKind::Ssh,
            env: ssh.env.clone(),
            label: ssh.label.clone(),
            color: ssh.color.clone(),
            group: ssh.group.clone(),
            tags: ssh.tags.clone(),
            pinned: ssh.pinned,
            read_only: ssh.read_only,
            mcp_allowed: ssh.mcp_allowed,
            last_connected_at: ssh.last_connected_at,
        };
        Self {
            meta,
            spec: ResourceSpec::Ssh(Box::new(ssh)),
        }
    }

    pub fn from_local_terminal(
        id: impl Into<ResourceId>,
        name: impl Into<String>,
        cfg: LocalTerminalConfig,
    ) -> Self {
        let meta = ResourceMeta {
            id: id.into(),
            name: name.into(),
            kind: ResourceKind::LocalTerminal,
            env: "local".to_string(),
            label: String::new(),
            color: "#10b981".to_string(),
            group: None,
            tags: Vec::new(),
            pinned: false,
            read_only: false,
            mcp_allowed: false,
            last_connected_at: None,
        };
        Self {
            meta,
            spec: ResourceSpec::LocalTerminal(cfg),
        }
    }

    pub fn from_object_storage(mut meta: ResourceMeta, cfg: ObjectStorageConfig) -> Self {
        meta.kind = ResourceKind::ObjectStorage;
        Self {
            meta,
            spec: ResourceSpec::ObjectStorage(cfg),
        }
    }

    pub fn from_object_storage_config(cfg: ObjectStorageConfig) -> Self {
        let meta = ResourceMeta {
            id: cfg.id.clone(),
            name: cfg.display_title().to_string(),
            kind: ResourceKind::ObjectStorage,
            env: cfg.env.clone(),
            label: cfg.label.clone(),
            color: cfg.color.clone(),
            group: cfg.group.clone(),
            tags: cfg.tags.clone(),
            pinned: cfg.pinned,
            read_only: cfg.read_only,
            mcp_allowed: cfg.mcp_allowed,
            last_connected_at: cfg.last_connected_at,
        };
        Self {
            meta,
            spec: ResourceSpec::ObjectStorage(cfg),
        }
    }

    pub fn endpoint_summary(&self) -> String {
        match &self.spec {
            ResourceSpec::Database(conn) => conn.display_host(),
            ResourceSpec::Ssh(ssh) => ssh.endpoint(),
            ResourceSpec::LocalTerminal(term) => term
                .working_dir
                .as_deref()
                .filter(|s| !s.is_empty())
                .unwrap_or("~")
                .to_string(),
            ResourceSpec::ObjectStorage(s3) => s3.endpoint_summary(),
        }
    }

    pub fn subtype_label(&self) -> &'static str {
        match &self.spec {
            ResourceSpec::Database(conn) => conn.driver.display_name(),
            ResourceSpec::Ssh(_) => "SSH",
            ResourceSpec::LocalTerminal(_) => "PTY",
            ResourceSpec::ObjectStorage(s3) => s3.provider.display_name(),
        }
    }

    pub fn icon_name(&self) -> &'static str {
        self.meta.kind.icon_name()
    }

    pub fn capabilities(&self) -> &'static [ResourceCapability] {
        match &self.spec {
            ResourceSpec::Database(conn) => {
                if conn.driver.uses_json() {
                    DB_KV_DOC_CAPABILITIES
                } else {
                    DB_SQL_CAPABILITIES
                }
            }
            ResourceSpec::Ssh(_) => SSH_CAPABILITIES,
            ResourceSpec::LocalTerminal(_) => LOCAL_TERM_CAPABILITIES,
            ResourceSpec::ObjectStorage(_) => OBJECT_STORAGE_CAPABILITIES,
        }
    }

    pub fn matches_query(&self, query: &str) -> bool {
        let q = query.trim();
        if q.is_empty() {
            return true;
        }
        let endpoint = self.endpoint_summary();
        let subtype = self.subtype_label();
        let kind = self.meta.kind.display_name();
        let group = self.meta.group.as_deref().unwrap_or("");
        q.split_whitespace().all(|tok| {
            matches_search_query("", &self.meta.name, tok)
                || matches_search_query("", &endpoint, tok)
                || matches_search_query("", subtype, tok)
                || matches_search_query("", kind, tok)
                || (!group.is_empty() && matches_search_query("", group, tok))
                || (!self.meta.label.is_empty() && matches_search_query("", &self.meta.label, tok))
                || self
                    .meta
                    .tags
                    .iter()
                    .any(|tag| matches_search_query("", tag, tok))
        })
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ResourceDescriptor {
    pub kind: ResourceKind,
    pub available: bool,
    pub capabilities: &'static [ResourceCapability],
}

impl ResourceDescriptor {
    pub fn title(&self) -> &'static str {
        self.kind.display_name()
    }

    pub fn status_badge(&self) -> Option<&'static str> {
        (!self.available).then(|| tr("即将支持", "Coming Soon"))
    }
}

pub struct ResourceRegistry;

const DESCRIPTORS: &[ResourceDescriptor] = &[
    ResourceDescriptor {
        kind: ResourceKind::Database,
        available: true,
        capabilities: DB_SQL_CAPABILITIES,
    },
    ResourceDescriptor {
        kind: ResourceKind::Ssh,
        available: true,
        capabilities: SSH_CAPABILITIES,
    },
    ResourceDescriptor {
        kind: ResourceKind::LocalTerminal,
        available: true,
        capabilities: LOCAL_TERM_CAPABILITIES,
    },
    ResourceDescriptor {
        kind: ResourceKind::ObjectStorage,
        available: true,
        capabilities: OBJECT_STORAGE_CAPABILITIES,
    },
];

impl ResourceRegistry {
    pub fn descriptors() -> &'static [ResourceDescriptor] {
        DESCRIPTORS
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickS3Target {
    Direct(ObjectStorageConfig, Option<String>),
    SavedBucket {
        bucket: String,
        path: Option<String>,
    },
}

pub fn parse_quick_file_uri(raw: &str) -> Option<std::path::PathBuf> {
    let trimmed = raw.trim();
    if trimmed.len() < 7 || !trimmed[..7].eq_ignore_ascii_case("file://") {
        return None;
    }
    url::Url::parse(trimmed).ok()?.to_file_path().ok()
}

pub fn parse_quick_sftp_uri(raw: &str) -> Option<(SshResourceConfig, Option<String>)> {
    let trimmed = raw.trim();
    if trimmed.len() < 7 || !trimmed[..7].eq_ignore_ascii_case("sftp://") {
        return None;
    }
    let url = url::Url::parse(trimmed).ok()?;
    let host = url.host_str()?.trim();
    if host.is_empty() {
        return None;
    }
    let raw_user = url.username();
    let username = if raw_user.is_empty() {
        "root".to_owned()
    } else {
        crate::types::percent_decode(raw_user)
    };
    let password = url
        .password()
        .map(crate::types::percent_decode)
        .unwrap_or_default();
    let port = url.port().unwrap_or(22);
    let auth_mode = if password.is_empty() {
        SshAuthMode::Key
    } else {
        SshAuthMode::Password
    };
    let raw_path = crate::types::percent_decode(url.path());
    let initial_path = (!raw_path.trim().is_empty() && raw_path.trim() != "/").then_some(raw_path);

    let cfg = SshResourceConfig {
        id: format!("quick-sftp-{}", uuid::Uuid::new_v4().simple()),
        name: format!("{username}@{host}"),
        address: host.to_owned(),
        port,
        username,
        auth_mode,
        password,
        default_dir: initial_path.clone(),
        ..SshResourceConfig::default()
    };
    Some((cfg, initial_path))
}

pub fn parse_quick_s3_uri(raw: &str) -> Option<QuickS3Target> {
    let trimmed = raw.trim();
    if trimmed.len() < 5 || !trimmed[..5].eq_ignore_ascii_case("s3://") {
        return None;
    }
    let url = url::Url::parse(trimmed).ok()?;
    let host = url.host_str()?.trim();
    if host.is_empty() {
        return None;
    }
    let access_key = crate::types::percent_decode(url.username());
    let secret_key = url
        .password()
        .map(crate::types::percent_decode)
        .unwrap_or_default();

    if !access_key.is_empty() && !secret_key.is_empty() {
        let path_trimmed = url.path().trim_start_matches('/');
        let (bucket_raw, rest_prefix) = path_trimmed.split_once('/').unwrap_or((path_trimmed, ""));
        let bucket = crate::types::percent_decode(bucket_raw.trim());
        if bucket.is_empty() {
            return None;
        }
        let mut scheme: Option<String> = None;
        let mut region: Option<String> = None;
        let mut path_style: Option<bool> = None;
        let mut session_token: Option<String> = None;
        for (k, v) in url.query_pairs() {
            match k.as_ref() {
                "scheme" if v == "http" || v == "https" => scheme = Some(v.into_owned()),
                "region" if !v.trim().is_empty() => region = Some(v.trim().to_owned()),
                "path_style" => {
                    path_style = match v.as_ref() {
                        "true" | "1" => Some(true),
                        "false" | "0" => Some(false),
                        _ => path_style,
                    };
                }
                "session_token" if !v.is_empty() => session_token = Some(v.into_owned()),
                _ => {}
            }
        }
        let default_scheme = if host.eq_ignore_ascii_case("localhost")
            || host == "127.0.0.1"
            || host == "::1"
            || host == "[::1]"
        {
            "http"
        } else {
            "https"
        };
        let scheme_str = scheme.as_deref().unwrap_or(default_scheme);
        let endpoint_host = if let Some(p) = url.port() {
            format!("{host}:{p}")
        } else {
            host.to_owned()
        };
        let clean_prefix = crate::types::percent_decode(rest_prefix)
            .trim_matches('/')
            .to_owned();
        let initial_path = (!clean_prefix.is_empty()).then(|| format!("/{clean_prefix}"));
        let cfg = ObjectStorageConfig {
            id: format!("quick-s3-{}", uuid::Uuid::new_v4().simple()),
            name: bucket.clone(),
            provider: ObjectStorageProvider::GenericS3,
            endpoint: format!("{scheme_str}://{endpoint_host}"),
            region: region.unwrap_or_else(|| "us-east-1".to_owned()),
            bucket,
            prefix: clean_prefix,
            access_key_id: access_key,
            secret_access_key: secret_key,
            session_token,
            force_path_style: path_style.unwrap_or(true),
            ..ObjectStorageConfig::default()
        };
        Some(QuickS3Target::Direct(cfg, initial_path))
    } else {
        let decoded_path = crate::types::percent_decode(url.path());
        let path =
            (!decoded_path.trim().is_empty() && decoded_path.trim() != "/").then_some(decoded_path);
        Some(QuickS3Target::SavedBucket {
            bucket: host.to_owned(),
            path,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::DbDriver;
    use crate::types::SslMode;

    fn sample_db() -> ConnectionConfig {
        ConnectionConfig {
            id: "db-1".into(),
            driver: DbDriver::Postgres,
            name: "prod_pg".into(),
            env: "prod".into(),
            label: "生产".into(),
            color: "#ef4444".into(),
            host: "pg.internal".into(),
            port: 5432,
            database: "app".into(),
            username: "postgres".into(),
            password: "secret".into(),
            file_path: None,
            driver_uri: None,
            ssl_mode: SslMode::Require,
            ssh: None,
            read_only: true,
            mcp_allowed: true,
            group: Some("Core".into()),
            pinned: true,
        }
    }

    fn sample_ssh() -> SshResourceConfig {
        SshResourceConfig {
            id: "ssh-1".into(),
            name: "bastion-eu".into(),
            address: "2001:db8::1".into(),
            port: 2222,
            username: "ops".into(),
            auth_mode: SshAuthMode::Key,
            identity_file: "~/.ssh/id_ed25519".into(),
            group: Some("Infra".into()),
            tags: vec!["eu-west".into(), "edge".into()],
            pinned: true,
            ..Default::default()
        }
    }

    #[test]
    fn resource_records_roundtrip_all_variants() {
        let records = vec![
            ResourceRecord::from_db_connection(sample_db()),
            ResourceRecord::from_ssh(sample_ssh()),
            ResourceRecord::from_local_terminal(
                "local-1",
                "Local Shell",
                LocalTerminalConfig {
                    shell: "/bin/zsh".into(),
                    login: true,
                    working_dir: Some("/Users/dev".into()),
                },
            ),
            ResourceRecord::from_object_storage(
                ResourceMeta {
                    id: "s3-1".into(),
                    name: "media-bucket".into(),
                    kind: ResourceKind::ObjectStorage,
                    env: "prod".into(),
                    label: "Assets".into(),
                    color: "#f59e0b".into(),
                    group: Some("Storage".into()),
                    tags: vec!["s3".into()],
                    pinned: false,
                    read_only: false,
                    mcp_allowed: true,
                    last_connected_at: None,
                },
                ObjectStorageConfig {
                    id: "s3-1".into(),
                    name: "media-bucket".into(),
                    provider: ObjectStorageProvider::AwsS3,
                    endpoint: "https://s3.us-east-1.amazonaws.com".into(),
                    region: "us-east-1".into(),
                    bucket: "my-media".into(),
                    prefix: "uploads/".into(),
                    access_key_id: "AKIA...".into(),
                    secret_access_key: String::new(),
                    session_token: None,
                    force_path_style: false,
                    ..Default::default()
                },
            ),
        ];

        let json = serde_json::to_string_pretty(&records).unwrap();
        let decoded: Vec<ResourceRecord> = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.len(), 4);
        assert_eq!(decoded[0].meta.kind, ResourceKind::Database);
        assert_eq!(decoded[1].meta.kind, ResourceKind::Ssh);
        assert_eq!(decoded[1].endpoint_summary(), "ops@[2001:db8::1]:2222");
        assert_eq!(decoded[2].meta.kind, ResourceKind::LocalTerminal);
        assert_eq!(decoded[2].endpoint_summary(), "/Users/dev");
        assert_eq!(decoded[3].meta.kind, ResourceKind::ObjectStorage);
        assert_eq!(decoded[3].endpoint_summary(), "s3://my-media/uploads/");
    }

    #[test]
    fn resource_query_and_registry_cover_available_and_reserved_kinds() {
        let ssh = ResourceRecord::from_ssh(sample_ssh());
        assert!(ssh.matches_query("eu-west"));
        assert!(ssh.matches_query("infra bastion"));
        assert!(ssh.matches_query("2001:db8::1"));
        assert!(!ssh.matches_query("nonexistent"));
        assert!(ssh
            .capabilities()
            .contains(&ResourceCapability::FileBrowser));
        assert!(ssh
            .capabilities()
            .contains(&ResourceCapability::PortForwarding));

        let descriptors = ResourceRegistry::descriptors();
        assert!(descriptors
            .iter()
            .any(|d| d.kind == ResourceKind::Database && d.available));
        assert!(descriptors
            .iter()
            .any(|d| d.kind == ResourceKind::Ssh && d.available));
        assert!(descriptors
            .iter()
            .any(|d| d.kind == ResourceKind::LocalTerminal && d.available));
        assert!(descriptors
            .iter()
            .any(|d| d.kind == ResourceKind::ObjectStorage && d.available));
    }

    #[test]
    fn protocol_specs_and_quick_uri_parsers_handle_sftp_s3_and_file() {
        assert_eq!(ResourceKind::Ssh.protocol_spec().default_port, Some(22));
        assert!(ResourceKind::ObjectStorage
            .protocol_spec()
            .schemes
            .contains(&"s3"));

        assert_eq!(
            parse_quick_file_uri("file:///tmp/data").unwrap(),
            std::path::PathBuf::from("/tmp/data")
        );

        let (sftp, sftp_path) =
            parse_quick_sftp_uri("sftp://deploy:p%40ss@10.0.1.9:2222/var/log/app").unwrap();
        assert_eq!(sftp.username, "deploy");
        assert_eq!(sftp.password, "p@ss");
        assert_eq!(sftp.port, 2222);
        assert_eq!(sftp.auth_mode, SshAuthMode::Password);
        assert_eq!(sftp_path.as_deref(), Some("/var/log/app"));

        match parse_quick_s3_uri(
            "s3://AKIA:SEC%2FRET@127.0.0.1:9000/my-bucket/logs/app?region=ap-east-1",
        )
        .unwrap()
        {
            QuickS3Target::Direct(cfg, path) => {
                assert_eq!(cfg.endpoint, "http://127.0.0.1:9000");
                assert_eq!(cfg.bucket, "my-bucket");
                assert_eq!(cfg.prefix, "logs/app");
                assert_eq!(cfg.access_key_id, "AKIA");
                assert_eq!(cfg.secret_access_key, "SEC/RET");
                assert_eq!(cfg.region, "ap-east-1");
                assert!(cfg.force_path_style);
                assert_eq!(path.as_deref(), Some("/logs/app"));
            }
            other => panic!("expected Direct, got {other:?}"),
        }

        match parse_quick_s3_uri("s3://prod-logs/archive/2026").unwrap() {
            QuickS3Target::SavedBucket { bucket, path } => {
                assert_eq!(bucket, "prod-logs");
                assert_eq!(path.as_deref(), Some("/archive/2026"));
            }
            other => panic!("expected SavedBucket, got {other:?}"),
        }
    }
}
