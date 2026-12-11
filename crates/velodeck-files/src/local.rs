use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use async_trait::async_trait;
use tokio::io::AsyncReadExt as _;
use velodeck_core::storage::{join_storage_path, FileResourceProvider, StorageEntry, StorageError};

pub fn default_local_dir() -> PathBuf {
    dirs::home_dir()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"))
}

#[derive(Clone, Copy, Debug, Default)]
pub struct LocalFileProvider {
    pub read_only: bool,
}

impl LocalFileProvider {
    pub fn new(read_only: bool) -> Self {
        Self { read_only }
    }
}

fn map_io_err(err: std::io::Error) -> StorageError {
    match err.kind() {
        std::io::ErrorKind::NotFound => StorageError::NotFound(err.to_string()),
        std::io::ErrorKind::PermissionDenied => StorageError::PermissionDenied(err.to_string()),
        _ => StorageError::Io(err.to_string()),
    }
}

#[cfg(unix)]
fn format_permissions(is_dir: bool, meta: &std::fs::Metadata) -> Option<String> {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = meta.permissions().mode();
    let mut s = String::with_capacity(10);
    s.push(if is_dir { 'd' } else { '-' });
    for shift in [6_u32, 3, 0] {
        let bits = (mode >> shift) & 0o7;
        s.push(if bits & 0b100 != 0 { 'r' } else { '-' });
        s.push(if bits & 0b010 != 0 { 'w' } else { '-' });
        s.push(if bits & 0b001 != 0 { 'x' } else { '-' });
    }
    Some(s)
}

#[cfg(not(unix))]
fn format_permissions(_is_dir: bool, _meta: &std::fs::Metadata) -> Option<String> {
    None
}

fn resolve_dir(path: &str) -> PathBuf {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        default_local_dir()
    } else {
        PathBuf::from(trimmed)
    }
}

#[async_trait]
impl FileResourceProvider for LocalFileProvider {
    async fn list(&self, path: &str) -> Result<Vec<StorageEntry>, StorageError> {
        let dir = resolve_dir(path);
        let dir_str = dir.to_string_lossy().into_owned();
        let mut rd = tokio::fs::read_dir(&dir).await.map_err(map_io_err)?;
        let mut entries = Vec::new();
        while let Some(item) = rd.next_entry().await.map_err(map_io_err)? {
            let name = item.file_name().to_string_lossy().into_owned();
            let item_path = item.path();
            let meta = match tokio::fs::metadata(&item_path).await {
                Ok(m) => m,
                Err(_) => match item.metadata().await {
                    Ok(m) => m,
                    Err(_) => continue,
                },
            };
            let is_dir = meta.is_dir();
            let size = if is_dir { 0 } else { meta.len() };
            let modified_at = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs());
            let permissions = format_permissions(is_dir, &meta);
            let entry_path = join_storage_path(&dir_str, &name);
            entries.push(StorageEntry {
                name,
                path: entry_path,
                is_dir,
                size,
                modified_at,
                permissions,
                etag: None,
            });
        }
        StorageEntry::sort(&mut entries);
        Ok(entries)
    }

    async fn read_bytes(&self, path: &str, max_bytes: usize) -> Result<Vec<u8>, StorageError> {
        let target = Path::new(path);
        let meta = tokio::fs::metadata(target).await.map_err(map_io_err)?;
        if meta.is_dir() {
            return Err(StorageError::Io(format!(
                "Cannot preview directory: {path}"
            )));
        }
        let file = tokio::fs::File::open(target).await.map_err(map_io_err)?;
        let mut buf = Vec::new();
        let mut limited = file.take(max_bytes as u64);
        limited.read_to_end(&mut buf).await.map_err(map_io_err)?;
        Ok(buf)
    }

    async fn write_bytes(&self, path: &str, data: &[u8]) -> Result<(), StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnly);
        }
        let target = Path::new(path);
        if let Some(parent) = target.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent).await.map_err(map_io_err)?;
            }
        }
        tokio::fs::write(target, data).await.map_err(map_io_err)?;
        Ok(())
    }

    async fn mkdir(&self, path: &str) -> Result<(), StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnly);
        }
        tokio::fs::create_dir_all(path).await.map_err(map_io_err)?;
        Ok(())
    }

    async fn delete(&self, path: &str, is_dir: bool) -> Result<(), StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnly);
        }
        if is_dir {
            tokio::fs::remove_dir_all(path).await.map_err(map_io_err)?;
        } else {
            tokio::fs::remove_file(path).await.map_err(map_io_err)?;
        }
        Ok(())
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnly);
        }
        let dest = Path::new(to);
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent).await.map_err(map_io_err)?;
            }
        }
        tokio::fs::rename(from, dest).await.map_err(map_io_err)?;
        Ok(())
    }

    async fn download_to_file(
        &self,
        remote_path: &str,
        local_path: &Path,
    ) -> Result<u64, StorageError> {
        if let Some(parent) = local_path.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent).await.map_err(map_io_err)?;
            }
        }
        tokio::fs::copy(remote_path, local_path)
            .await
            .map_err(map_io_err)
    }

    async fn upload_from_file(
        &self,
        local_path: &Path,
        remote_path: &str,
    ) -> Result<u64, StorageError> {
        if self.read_only {
            return Err(StorageError::ReadOnly);
        }
        let dest = Path::new(remote_path);
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent).await.map_err(map_io_err)?;
            }
        }
        tokio::fs::copy(local_path, dest).await.map_err(map_io_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_provider_crud_preview_and_read_only_work() {
        let dir = tempfile::tempdir().unwrap();
        let provider = LocalFileProvider::new(false);

        let sub = dir.path().join("alpha");
        provider.mkdir(&sub.to_string_lossy()).await.unwrap();

        let file_a = dir.path().join("notes.txt");
        provider
            .write_bytes(&file_a.to_string_lossy(), b"hello velodeck files")
            .await
            .unwrap();

        let listed = provider.list(&dir.path().to_string_lossy()).await.unwrap();
        assert_eq!(listed.len(), 2);
        assert!(listed[0].is_dir);
        assert_eq!(listed[0].name, "alpha");
        assert!(!listed[1].is_dir);
        assert_eq!(listed[1].name, "notes.txt");
        assert_eq!(listed[1].size, 20);

        let preview = provider
            .read_bytes(&file_a.to_string_lossy(), 5)
            .await
            .unwrap();
        assert_eq!(preview, b"hello");

        let renamed = dir.path().join("notes_v2.txt");
        provider
            .rename(&file_a.to_string_lossy(), &renamed.to_string_lossy())
            .await
            .unwrap();
        assert!(!file_a.exists());
        assert!(renamed.exists());

        let dl_dest = dir.path().join("exports").join("copied.txt");
        let copied = provider
            .download_to_file(&renamed.to_string_lossy(), &dl_dest)
            .await
            .unwrap();
        assert_eq!(copied, 20);
        assert_eq!(std::fs::read(&dl_dest).unwrap(), b"hello velodeck files");

        let up_dest = dir.path().join("alpha").join("uploaded.txt");
        let uploaded = provider
            .upload_from_file(&dl_dest, &up_dest.to_string_lossy())
            .await
            .unwrap();
        assert_eq!(uploaded, 20);
        assert!(up_dest.exists());

        provider
            .delete(&sub.to_string_lossy(), true)
            .await
            .unwrap();
        assert!(!sub.exists());

        let ro = LocalFileProvider::new(true);
        assert!(matches!(
            ro.mkdir(&dir.path().join("blocked").to_string_lossy()).await,
            Err(StorageError::ReadOnly)
        ));
        assert!(matches!(
            ro.delete(&renamed.to_string_lossy(), false).await,
            Err(StorageError::ReadOnly)
        ));
    }
}
