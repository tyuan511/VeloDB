mod s3;
mod webdav;
#[cfg(test)]
mod tests;

use velodeck_core::ConnectionConfig;
use velodeck_core::resource::{
    ObjectStorageConfig, PortForwardRule, ShellSnippet, SshResourceConfig,
};
use crate::{AppSettings, SqlSnippet};
use velodeck_core::config_dir;
use velodeck_core::i18n::tr;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::time::Duration;

pub const SYNC_SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncProvider {
    S3,
    WebDav,
}

impl Default for SyncProvider {
    fn default() -> Self {
        Self::S3
    }
}

impl SyncProvider {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::S3 => tr("S3 兼容存储", "S3-Compatible Storage"),
            Self::WebDav => "WebDAV",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SyncPullStrategy {
    Merge,
    Overwrite,
}

impl Default for SyncPullStrategy {
    fn default() -> Self {
        Self::Merge
    }
}

impl SyncPullStrategy {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Merge => tr("合并主机（保留本地独有）", "Merge hosts (keep local-only)"),
            Self::Overwrite => tr("完全覆盖本地", "Overwrite local completely"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct S3SyncConfig {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key_id: String,
    pub secret_access_key: String,
    #[serde(default)]
    pub session_token: String,
    pub object_key: String,
    pub path_style: bool,
}

impl Default for S3SyncConfig {
    fn default() -> Self {
        Self {
            endpoint: "https://s3.amazonaws.com".to_string(),
            region: "us-east-1".to_string(),
            bucket: String::new(),
            access_key_id: String::new(),
            secret_access_key: String::new(),
            session_token: String::new(),
            object_key: "velodb/config-sync.json".to_string(),
            path_style: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebDavSyncConfig {
    pub endpoint: String,
    pub username: String,
    pub password: String,
    pub remote_path: String,
}

impl Default for WebDavSyncConfig {
    fn default() -> Self {
        Self {
            endpoint: String::new(),
            username: String::new(),
            password: String::new(),
            remote_path: "velodb/config-sync.json".to_string(),
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_device_id() -> String {
    format!("dev-{}", uuid::Uuid::new_v4().simple())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub provider: SyncProvider,
    #[serde(default)]
    pub pull_strategy: SyncPullStrategy,
    #[serde(default)]
    pub auto_sync_on_startup: bool,
    #[serde(default)]
    pub auto_push_on_change: bool,
    #[serde(default = "default_true")]
    pub sync_snippets: bool,
    #[serde(default = "default_true")]
    pub sync_favorites: bool,
    #[serde(default = "default_true")]
    pub sync_ssh_resources: bool,
    #[serde(default = "default_true")]
    pub sync_object_storages: bool,
    #[serde(default = "default_true")]
    pub sync_shell_snippets: bool,
    #[serde(default = "default_true")]
    pub sync_port_forwards: bool,
    #[serde(default = "default_true")]
    pub include_secrets: bool,
    #[serde(default = "default_device_id")]
    pub device_id: String,
    #[serde(default)]
    pub last_sync_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_sync_status: Option<String>,
    #[serde(default)]
    pub s3: S3SyncConfig,
    #[serde(default)]
    pub webdav: WebDavSyncConfig,
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            provider: SyncProvider::S3,
            pull_strategy: SyncPullStrategy::Merge,
            auto_sync_on_startup: false,
            auto_push_on_change: false,
            sync_snippets: true,
            sync_favorites: true,
            sync_ssh_resources: true,
            sync_object_storages: true,
            sync_shell_snippets: true,
            sync_port_forwards: true,
            include_secrets: true,
            device_id: default_device_id(),
            last_sync_at: None,
            last_sync_status: None,
            s3: S3SyncConfig::default(),
            webdav: WebDavSyncConfig::default(),
        }
    }
}

impl SyncConfig {
    pub fn is_configured(&self) -> bool {
        match self.provider {
            SyncProvider::S3 => {
                !self.s3.endpoint.trim().is_empty()
                    && !self.s3.bucket.trim().is_empty()
                    && !self.s3.access_key_id.trim().is_empty()
                    && !self.s3.secret_access_key.trim().is_empty()
            }
            SyncProvider::WebDav => !self.webdav.endpoint.trim().is_empty(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncSnapshot {
    pub schema_version: u32,
    pub updated_at: DateTime<Utc>,
    pub device_id: String,
    pub device_name: String,
    pub settings: AppSettings,
    pub connections: Vec<ConnectionConfig>,
    #[serde(default)]
    pub snippets: Option<Vec<SqlSnippet>>,
    #[serde(default)]
    pub favorites: Option<Vec<String>>,
    #[serde(default)]
    pub connection_groups: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ssh_resources: Option<Vec<SshResourceConfig>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_storage_resources: Option<Vec<ObjectStorageConfig>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell_snippets: Option<Vec<ShellSnippet>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port_forwards: Option<Vec<PortForwardRule>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resource_groups: Option<Vec<String>>,
}

impl SyncSnapshot {
    pub fn build(
        device_id: String,
        settings: AppSettings,
        connections: Vec<ConnectionConfig>,
        snippets: Option<Vec<SqlSnippet>>,
        favorites: Option<&HashSet<String>>,
    ) -> Self {
        let fav_vec = favorites.map(|set| {
            let mut v: Vec<String> = set.iter().cloned().collect();
            v.sort();
            v
        });
        Self {
            schema_version: SYNC_SCHEMA_VERSION,
            updated_at: Utc::now(),
            device_id,
            device_name: current_device_name(),
            settings,
            connections,
            snippets,
            favorites: fav_vec,
            connection_groups: None,
            ssh_resources: None,
            object_storage_resources: None,
            shell_snippets: None,
            port_forwards: None,
            resource_groups: None,
        }
    }

    pub fn with_connection_groups(mut self, groups: Vec<String>) -> Self {
        self.connection_groups = Some(groups);
        self
    }

    pub fn with_ssh_resources(mut self, items: Vec<SshResourceConfig>) -> Self {
        self.ssh_resources = Some(items);
        self
    }

    pub fn with_object_storage_resources(mut self, items: Vec<ObjectStorageConfig>) -> Self {
        self.object_storage_resources = Some(items);
        self
    }

    pub fn with_shell_snippets(mut self, items: Vec<ShellSnippet>) -> Self {
        self.shell_snippets = Some(items);
        self
    }

    pub fn with_port_forwards(mut self, items: Vec<PortForwardRule>) -> Self {
        self.port_forwards = Some(items);
        self
    }

    pub fn with_resource_groups(mut self, groups: Vec<String>) -> Self {
        self.resource_groups = Some(groups);
        self
    }

    pub fn strip_secrets(mut self) -> Self {
        for conn in &mut self.connections {
            conn.password.clear();
            if let Some(ssh) = conn.ssh.as_mut() {
                ssh.password = None;
                ssh.passphrase = None;
            }
        }
        if let Some(hosts) = self.ssh_resources.as_mut() {
            for host in hosts {
                host.password.clear();
                host.passphrase.clear();
                host.jump_relay_password.clear();
            }
        }
        if let Some(stores) = self.object_storage_resources.as_mut() {
            for store in stores {
                store.secret_access_key.clear();
                store.session_token = None;
            }
        }
        self
    }
}

pub fn current_device_name() -> String {
    std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "VeloDeck Desktop".to_string())
}

pub fn load_sync_config() -> SyncConfig {
    let path = config_dir().join("sync.json");
    let Ok(raw) = fs::read_to_string(path) else {
        // No sync configuration to hydrate. Don't launch the Keychain helper
        // or probe legacy credentials for profiles that never configured sync.
        return SyncConfig::default();
    };
    let mut cfg = serde_json::from_str(&raw).unwrap_or_default();
    if crate::secrets::hydrate_sync_config_from_keyring(&mut cfg) {
        save_sync_config(&cfg);
    }
    cfg
}

pub fn save_sync_config(cfg: &SyncConfig) {
    let path = config_dir().join("sync.json");
    let redacted = crate::secrets::redact_sync_config_for_disk(cfg);
    let _ = fs::write(
        path,
        serde_json::to_string_pretty(&redacted).unwrap_or_default(),
    );
}

fn merge_by_id<T: Clone>(
    local: &[T],
    remote: &[T],
    strategy: SyncPullStrategy,
    id_of: impl Fn(&T) -> &str,
    mut preserve: impl FnMut(&mut T, &T),
) -> Vec<T> {
    match strategy {
        SyncPullStrategy::Overwrite => remote.to_vec(),
        SyncPullStrategy::Merge => {
            let local_by_id: HashMap<&str, &T> =
                local.iter().map(|item| (id_of(item), item)).collect();
            let remote_ids: HashSet<&str> = remote.iter().map(&id_of).collect();
            let mut merged: Vec<T> = remote
                .iter()
                .cloned()
                .map(|mut item| {
                    if let Some(prev) = local_by_id.get(id_of(&item)) {
                        preserve(&mut item, prev);
                    }
                    item
                })
                .collect();
            for item in local {
                if !remote_ids.contains(id_of(item)) {
                    merged.push(item.clone());
                }
            }
            merged
        }
    }
}

pub fn merge_connections(
    local: &[ConnectionConfig],
    remote: &[ConnectionConfig],
    strategy: SyncPullStrategy,
) -> Vec<ConnectionConfig> {
    merge_by_id(
        local,
        remote,
        strategy,
        |c| c.id.as_str(),
        |dest, prev| {
            if dest.password.is_empty() && !prev.password.is_empty() {
                dest.password = prev.password.clone();
            }
            if let (Some(dest_ssh), Some(prev_ssh)) = (dest.ssh.as_mut(), prev.ssh.as_ref()) {
                if dest_ssh.password.as_deref().unwrap_or("").is_empty() {
                    if let Some(pw) = &prev_ssh.password {
                        dest_ssh.password = Some(pw.clone());
                    }
                }
                if dest_ssh.passphrase.as_deref().unwrap_or("").is_empty() {
                    if let Some(pp) = &prev_ssh.passphrase {
                        dest_ssh.passphrase = Some(pp.clone());
                    }
                }
            }
        },
    )
}

pub fn merge_ssh_resources(
    local: &[SshResourceConfig],
    remote: &[SshResourceConfig],
    strategy: SyncPullStrategy,
) -> Vec<SshResourceConfig> {
    merge_by_id(
        local,
        remote,
        strategy,
        |h| h.id.as_str(),
        |dest, prev| {
            if dest.password.is_empty() && !prev.password.is_empty() {
                dest.password = prev.password.clone();
            }
            if dest.passphrase.is_empty() && !prev.passphrase.is_empty() {
                dest.passphrase = prev.passphrase.clone();
            }
            if dest.jump_relay_password.is_empty() && !prev.jump_relay_password.is_empty() {
                dest.jump_relay_password = prev.jump_relay_password.clone();
            }
        },
    )
}

pub fn merge_object_storage_resources(
    local: &[ObjectStorageConfig],
    remote: &[ObjectStorageConfig],
    strategy: SyncPullStrategy,
) -> Vec<ObjectStorageConfig> {
    merge_by_id(
        local,
        remote,
        strategy,
        |s| s.id.as_str(),
        |dest, prev| {
            if dest.secret_access_key.is_empty() && !prev.secret_access_key.is_empty() {
                dest.secret_access_key = prev.secret_access_key.clone();
            }
            if dest.session_token.as_deref().unwrap_or("").is_empty() {
                if let Some(tok) = &prev.session_token {
                    dest.session_token = Some(tok.clone());
                }
            }
        },
    )
}

pub fn merge_shell_snippets(
    local: &[ShellSnippet],
    remote: &[ShellSnippet],
    strategy: SyncPullStrategy,
) -> Vec<ShellSnippet> {
    merge_by_id(local, remote, strategy, |s| s.id.as_str(), |_, _| {})
}

pub fn merge_port_forwards(
    local: &[PortForwardRule],
    remote: &[PortForwardRule],
    strategy: SyncPullStrategy,
) -> Vec<PortForwardRule> {
    merge_by_id(local, remote, strategy, |r| r.id.as_str(), |_, _| {})
}

pub fn merge_groups(
    local: &[String],
    remote: &[String],
    strategy: SyncPullStrategy,
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut push_unique = |raw: &str| {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && seen.insert(trimmed.to_owned()) {
            out.push(trimmed.to_owned());
        }
    };
    for g in remote {
        push_unique(g);
    }
    if matches!(strategy, SyncPullStrategy::Merge) {
        for g in local {
            push_unique(g);
        }
    }
    out
}

pub fn merge_snippets(
    local: &[SqlSnippet],
    remote: &[SqlSnippet],
    strategy: SyncPullStrategy,
) -> Vec<SqlSnippet> {
    merge_by_id(local, remote, strategy, |s| s.id.as_str(), |_, _| {})
}

pub fn merge_favorites(
    local: &HashSet<String>,
    remote: &[String],
    strategy: SyncPullStrategy,
) -> HashSet<String> {
    match strategy {
        SyncPullStrategy::Overwrite => remote.iter().cloned().collect(),
        SyncPullStrategy::Merge => {
            let mut merged = local.clone();
            merged.extend(remote.iter().cloned());
            merged
        }
    }
}

#[derive(Debug, Clone)]
pub struct SyncTestResult {
    pub message: String,
    pub remote_exists: bool,
}

pub(super) fn build_http_client() -> Result<Client> {
    Client::builder()
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(10))
        .user_agent(format!("VeloDeck/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .context("Failed to initialize HTTP client")
}

pub async fn test_sync_connection(cfg: &SyncConfig) -> Result<SyncTestResult> {
    match cfg.provider {
        SyncProvider::S3 => s3::s3_test_connection(&cfg.s3).await,
        SyncProvider::WebDav => webdav::webdav_test_connection(&cfg.webdav).await,
    }
}

pub async fn push_snapshot(cfg: &SyncConfig, snapshot: &SyncSnapshot) -> Result<()> {
    let payload = serde_json::to_vec_pretty(snapshot).context("Failed to serialize sync snapshot")?;
    match cfg.provider {
        SyncProvider::S3 => s3::s3_put_object(&cfg.s3, payload).await,
        SyncProvider::WebDav => webdav::webdav_put_file(&cfg.webdav, payload).await,
    }
}

pub async fn pull_snapshot(cfg: &SyncConfig) -> Result<Option<SyncSnapshot>> {
    let raw = match cfg.provider {
        SyncProvider::S3 => s3::s3_get_object(&cfg.s3).await?,
        SyncProvider::WebDav => webdav::webdav_get_file(&cfg.webdav).await?,
    };
    match raw {
        None => Ok(None),
        Some(bytes) => {
            let snap: SyncSnapshot = serde_json::from_slice(&bytes)
                .context(tr("远端配置文件格式无效（无法解析 JSON 快照）", "Invalid remote config format (failed to parse JSON snapshot)"))?;
            Ok(Some(snap))
        }
    }
}

