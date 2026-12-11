use crate::i18n::tr;
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;

static NEXT_TRANSFER_ID: AtomicU64 = AtomicU64::new(1);

pub fn next_transfer_id() -> u64 {
    NEXT_TRANSFER_ID.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileProtocol {
    Local,
    Sftp,
    S3,
}

impl FileProtocol {
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Local => tr("本地文件", "Local"),
            Self::Sftp => "SFTP",
            Self::S3 => "S3",
        }
    }

    pub fn short_badge(&self) -> &'static str {
        match self {
            Self::Local => "LOCAL",
            Self::Sftp => "SFTP",
            Self::S3 => "S3",
        }
    }

    pub fn icon_name(&self) -> &'static str {
        match self {
            Self::Local => "hard-drive",
            Self::Sftp => "server",
            Self::S3 => "bucket",
        }
    }

    pub fn supports_permissions(&self) -> bool {
        matches!(self, Self::Local | Self::Sftp)
    }

    pub fn supports_etag(&self) -> bool {
        matches!(self, Self::S3)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageEntry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
}

impl StorageEntry {
    pub fn sort(entries: &mut [Self]) {
        entries.sort_by_cached_key(|entry| (!entry.is_dir, entry.name.to_lowercase()));
    }
}

pub fn join_storage_path(dir: &str, name: &str) -> String {
    let clean_name = name.trim_start_matches('/');
    if dir.is_empty() || dir == "/" {
        format!("/{clean_name}")
    } else {
        format!("{}/{clean_name}", dir.trim_end_matches('/'))
    }
}

pub fn parent_storage_path(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if trimmed.is_empty() || trimmed == "/" {
        return "/".to_string();
    }
    match trimmed.rsplit_once('/') {
        Some(("", _)) | None => "/".to_string(),
        Some((parent, _)) => parent.to_string(),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_length: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub etag: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storage_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_control: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListPageResult {
    pub entries: Vec<StorageEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferKind {
    Upload,
    Download,
    Copy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferState {
    Queued,
    Running,
    Completed,
    Cancelled,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferProgress {
    pub id: u64,
    pub kind: TransferKind,
    pub label: String,
    pub source: String,
    pub destination: String,
    pub transferred_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_bytes: Option<u64>,
    pub state: TransferState,
}

impl TransferProgress {
    pub fn is_terminal(&self) -> bool {
        matches!(
            self.state,
            TransferState::Completed | TransferState::Cancelled | TransferState::Failed(_)
        )
    }

    pub fn percent(&self) -> f32 {
        match (&self.state, self.total_bytes) {
            (TransferState::Completed, _) => 100.0,
            (_, Some(total)) if total > 0 => {
                ((self.transferred_bytes as f64 / total as f64) * 100.0).clamp(0.0, 100.0) as f32
            }
            _ => 0.0,
        }
    }
}

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("Storage connection failed: {0}")]
    Connection(String),
    #[error("Storage path not found: {0}")]
    NotFound(String),
    #[error("Storage permission denied: {0}")]
    PermissionDenied(String),
    #[error("Storage read-only mode enabled")]
    ReadOnly,
    #[error("Storage I/O error: {0}")]
    Io(String),
}

impl From<std::io::Error> for StorageError {
    fn from(err: std::io::Error) -> Self {
        match err.kind() {
            std::io::ErrorKind::NotFound => Self::NotFound(err.to_string()),
            std::io::ErrorKind::PermissionDenied => Self::PermissionDenied(err.to_string()),
            _ => Self::Io(err.to_string()),
        }
    }
}

#[async_trait]
pub trait FileResourceProvider: Send + Sync {
    async fn list(&self, path: &str) -> Result<Vec<StorageEntry>, StorageError>;
    async fn read_bytes(&self, path: &str, max_bytes: usize) -> Result<Vec<u8>, StorageError>;
    async fn write_bytes(&self, path: &str, data: &[u8]) -> Result<(), StorageError>;
    async fn mkdir(&self, path: &str) -> Result<(), StorageError>;
    async fn delete(&self, path: &str, is_dir: bool) -> Result<(), StorageError>;
    async fn rename(&self, from: &str, to: &str) -> Result<(), StorageError>;
    async fn download_to_file(&self, remote_path: &str, local_path: &Path) -> Result<u64, StorageError>;
    async fn upload_from_file(&self, local_path: &Path, remote_path: &str) -> Result<u64, StorageError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sorts_directories_before_files_case_insensitively() {
        let mut entries = vec![
            StorageEntry {
                name: "zebra.txt".into(),
                path: "/zebra.txt".into(),
                is_dir: false,
                size: 10,
                modified_at: None,
                permissions: None,
                etag: None,
            },
            StorageEntry {
                name: "logs".into(),
                path: "/logs".into(),
                is_dir: true,
                size: 0,
                modified_at: None,
                permissions: None,
                etag: None,
            },
            StorageEntry {
                name: "Alpha.rs".into(),
                path: "/Alpha.rs".into(),
                is_dir: false,
                size: 20,
                modified_at: None,
                permissions: None,
                etag: None,
            },
            StorageEntry {
                name: "Apps".into(),
                path: "/Apps".into(),
                is_dir: true,
                size: 0,
                modified_at: None,
                permissions: None,
                etag: None,
            },
        ];
        StorageEntry::sort(&mut entries);
        let names: Vec<_> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["Apps", "logs", "Alpha.rs", "zebra.txt"]);
    }

    #[test]
    fn joins_and_computes_parent_storage_paths() {
        assert_eq!(join_storage_path("/", "etc"), "/etc");
        assert_eq!(join_storage_path("/var/log/", "nginx"), "/var/log/nginx");
        assert_eq!(parent_storage_path("/var/log/nginx"), "/var/log");
        assert_eq!(parent_storage_path("/etc/"), "/");
        assert_eq!(parent_storage_path("/"), "/");
    }

    #[test]
    fn file_protocol_capabilities_match_expected_variants() {
        assert!(FileProtocol::Local.supports_permissions());
        assert!(FileProtocol::Sftp.supports_permissions());
        assert!(!FileProtocol::S3.supports_permissions());
        assert!(!FileProtocol::Local.supports_etag());
        assert!(!FileProtocol::Sftp.supports_etag());
        assert!(FileProtocol::S3.supports_etag());
        assert_eq!(FileProtocol::S3.short_badge(), "S3");
    }
}
