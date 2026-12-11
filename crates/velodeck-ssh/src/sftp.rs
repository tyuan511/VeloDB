use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_channel::Sender;
use async_trait::async_trait;
use russh::Disconnect;
use russh::client;
use russh_sftp::client::SftpSession;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc};

use velodeck_core::resource::SshResourceConfig;
use velodeck_core::storage::{
    FileResourceProvider, StorageEntry, StorageError, join_storage_path, parent_storage_path,
};

use crate::ssh::{
    ClientHandler, SshControl, SshPrompt, SshUiEvent, connect_target, open_sftp_session,
};

const SFTP_MAX_CONCURRENT_TRANSFERS: usize = 3;

#[derive(Debug, Clone)]
pub enum SftpEvent {
    Connecting(String),
    Prompt(SshPrompt),
    Ready {
        path: String,
        entries: Vec<StorageEntry>,
        shared: bool,
    },
    Listed {
        path: String,
        entries: Vec<StorageEntry>,
    },
    Refreshed {
        path: String,
        entries: Vec<StorageEntry>,
    },
    PreviewReady {
        path: String,
        bytes: Vec<u8>,
        truncated: bool,
    },
    Status(String),
    Error(String),
    Disconnected,
}

#[derive(Debug)]
pub enum SftpRequest {
    ListDir(String),
    UploadFiles {
        local_paths: Vec<PathBuf>,
        remote_dir: String,
    },
    Download {
        remote: String,
        local: PathBuf,
    },
    Mkdir(String),
    Rename {
        from: String,
        to: String,
    },
    Remove {
        path: String,
        is_dir: bool,
    },
    ReadPreview {
        path: String,
        max_bytes: usize,
    },
    Close,
}

pub struct SftpClient {
    tx: mpsc::UnboundedSender<SftpRequest>,
}

impl SftpClient {
    pub fn connect(
        host: SshResourceConfig,
        all_hosts: Vec<SshResourceConfig>,
        reusable: Option<SshControl>,
        events: Sender<SftpEvent>,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        crate::runtime_handle().spawn(run_sftp(host, all_hosts, reusable, events, rx));
        Self { tx }
    }

    pub fn list_dir(&self, path: impl Into<String>) {
        let _ = self.tx.send(SftpRequest::ListDir(path.into()));
    }

    pub fn upload_files(&self, local_paths: Vec<PathBuf>, remote_dir: impl Into<String>) {
        let _ = self.tx.send(SftpRequest::UploadFiles {
            local_paths,
            remote_dir: remote_dir.into(),
        });
    }

    pub fn download(&self, remote: impl Into<String>, local: PathBuf) {
        let _ = self.tx.send(SftpRequest::Download {
            remote: remote.into(),
            local,
        });
    }

    pub fn mkdir(&self, path: impl Into<String>) {
        let _ = self.tx.send(SftpRequest::Mkdir(path.into()));
    }

    pub fn rename(&self, from: impl Into<String>, to: impl Into<String>) {
        let _ = self.tx.send(SftpRequest::Rename {
            from: from.into(),
            to: to.into(),
        });
    }

    pub fn remove(&self, path: impl Into<String>, is_dir: bool) {
        let _ = self.tx.send(SftpRequest::Remove {
            path: path.into(),
            is_dir,
        });
    }

    pub fn read_preview(&self, path: impl Into<String>, max_bytes: usize) {
        let _ = self.tx.send(SftpRequest::ReadPreview {
            path: path.into(),
            max_bytes,
        });
    }

    pub fn close(&self) {
        let _ = self.tx.send(SftpRequest::Close);
    }
}

impl Drop for SftpClient {
    fn drop(&mut self) {
        self.close();
    }
}

fn map_sftp_error(err: impl std::fmt::Display) -> StorageError {
    let msg = err.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("no such file") || lower.contains("not found") {
        StorageError::NotFound(msg)
    } else if lower.contains("permission denied") {
        StorageError::PermissionDenied(msg)
    } else {
        StorageError::Io(msg)
    }
}

pub async fn copy_sftp_file<R, W>(src: &mut R, dst: &mut W) -> std::io::Result<u64>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut buf = [0u8; 32 * 1024];
    let mut total = 0u64;
    loop {
        let read = src.read(&mut buf).await?;
        if read == 0 {
            break;
        }
        dst.write_all(&buf[..read]).await?;
        total += u64::try_from(read).unwrap_or(u64::MAX);
    }
    dst.flush().await?;
    Ok(total)
}

pub async fn read_remote_dir(
    sftp: &SftpSession,
    path: &str,
) -> Result<Vec<StorageEntry>, StorageError> {
    let dir = sftp.read_dir(path).await.map_err(map_sftp_error)?;
    let mut entries = Vec::new();
    for entry in dir {
        let name = entry.file_name();
        if name == "." || name == ".." {
            continue;
        }
        let is_dir = entry.file_type().is_dir();
        let meta = entry.metadata();
        entries.push(StorageEntry {
            path: join_storage_path(path, &name),
            name,
            is_dir,
            size: meta.size.unwrap_or(0),
            modified_at: meta.mtime.map(u64::from),
            permissions: meta.permissions.map(|p| format!("{:04o}", p & 0o7777)),
            etag: None,
        });
    }
    StorageEntry::sort(&mut entries);
    Ok(entries)
}

pub struct SftpFileProvider {
    session: Arc<SftpSession>,
    read_only: bool,
}

impl SftpFileProvider {
    pub fn new(session: Arc<SftpSession>, read_only: bool) -> Self {
        Self { session, read_only }
    }

    pub fn session(&self) -> &Arc<SftpSession> {
        &self.session
    }

    fn ensure_writable(&self) -> Result<(), StorageError> {
        if self.read_only {
            Err(StorageError::ReadOnly)
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl FileResourceProvider for SftpFileProvider {
    async fn list(&self, path: &str) -> Result<Vec<StorageEntry>, StorageError> {
        read_remote_dir(&self.session, path).await
    }

    async fn read_bytes(&self, path: &str, max_bytes: usize) -> Result<Vec<u8>, StorageError> {
        let mut file = self.session.open(path).await.map_err(map_sftp_error)?;
        let mut out = Vec::with_capacity(max_bytes.min(64 * 1024));
        let mut chunk = [0u8; 8192];
        while out.len() < max_bytes {
            let to_read = chunk.len().min(max_bytes - out.len());
            let n = file.read(&mut chunk[..to_read]).await?;
            if n == 0 {
                break;
            }
            out.extend_from_slice(&chunk[..n]);
        }
        Ok(out)
    }

    async fn write_bytes(&self, path: &str, data: &[u8]) -> Result<(), StorageError> {
        self.ensure_writable()?;
        let mut file = self.session.create(path).await.map_err(map_sftp_error)?;
        file.write_all(data).await?;
        file.flush().await?;
        file.shutdown().await?;
        Ok(())
    }

    async fn mkdir(&self, path: &str) -> Result<(), StorageError> {
        self.ensure_writable()?;
        self.session
            .create_dir(path)
            .await
            .map_err(map_sftp_error)
    }

    async fn delete(&self, path: &str, is_dir: bool) -> Result<(), StorageError> {
        self.ensure_writable()?;
        if is_dir {
            self.session.remove_dir(path).await.map_err(map_sftp_error)
        } else {
            self.session.remove_file(path).await.map_err(map_sftp_error)
        }
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), StorageError> {
        self.ensure_writable()?;
        self.session.rename(from, to).await.map_err(map_sftp_error)
    }

    async fn download_to_file(
        &self,
        remote_path: &str,
        local_path: &Path,
    ) -> Result<u64, StorageError> {
        let mut src = self.session.open(remote_path).await.map_err(map_sftp_error)?;
        let mut dst = tokio::fs::File::create(local_path).await?;
        let bytes = copy_sftp_file(&mut src, &mut dst).await?;
        dst.shutdown().await?;
        Ok(bytes)
    }

    async fn upload_from_file(
        &self,
        local_path: &Path,
        remote_path: &str,
    ) -> Result<u64, StorageError> {
        self.ensure_writable()?;
        let mut src = tokio::fs::File::open(local_path).await?;
        let mut dst = self.session.create(remote_path).await.map_err(map_sftp_error)?;
        let bytes = copy_sftp_file(&mut src, &mut dst).await?;
        dst.shutdown().await?;
        Ok(bytes)
    }
}

async fn upload_files(
    provider: Arc<SftpFileProvider>,
    sem: Arc<Semaphore>,
    events: Sender<SftpEvent>,
    local_paths: Vec<PathBuf>,
    remote_dir: String,
) {
    if provider.read_only {
        let _ = events
            .send(SftpEvent::Error("SSH host is marked read-only".into()))
            .await;
        return;
    }

    let mut handles = Vec::with_capacity(local_paths.len());
    for local in local_paths {
        let provider = Arc::clone(&provider);
        let sem = Arc::clone(&sem);
        let events = events.clone();
        let remote_dir = remote_dir.clone();
        handles.push(tokio::spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return false;
            };
            let Some(file_name) = local.file_name() else {
                return false;
            };
            let name = file_name.to_string_lossy().into_owned();
            let remote_path = join_storage_path(&remote_dir, &name);
            match provider.upload_from_file(&local, &remote_path).await {
                Ok(_) => {
                    let _ = events.send(SftpEvent::Status(format!("Uploaded {name}"))).await;
                    true
                }
                Err(err) => {
                    let _ = events
                        .send(SftpEvent::Error(format!("Upload {name} failed: {err}")))
                        .await;
                    false
                }
            }
        }));
    }

    let mut needs_refresh = false;
    for handle in handles {
        if matches!(handle.await, Ok(true)) {
            needs_refresh = true;
        }
    }

    if needs_refresh && let Ok(entries) = provider.list(&remote_dir).await {
        let _ = events
            .send(SftpEvent::Refreshed {
                path: remote_dir,
                entries,
            })
            .await;
    }
}

enum SftpConnection {
    Shared(SshControl),
    Dedicated(client::Handle<ClientHandler>),
}

async fn connect_sftp(
    host: &SshResourceConfig,
    all_hosts: &[SshResourceConfig],
    reusable: Option<SshControl>,
    events: &Sender<SftpEvent>,
) -> Result<(SftpSession, SftpConnection), String> {
    if let Some(control) = reusable
        && let Ok(Ok(sftp)) =
            tokio::time::timeout(Duration::from_secs(5), control.open_sftp()).await
    {
        return Ok((sftp, SftpConnection::Shared(control)));
    }

    let (ssh_tx, ssh_rx) = async_channel::unbounded::<SshUiEvent>();
    let bridge_events = events.clone();
    tokio::spawn(async move {
        while let Ok(ev) = ssh_rx.recv().await {
            match ev {
                SshUiEvent::Connecting(target) => {
                    let _ = bridge_events.send(SftpEvent::Connecting(target)).await;
                }
                SshUiEvent::Prompt(prompt) => {
                    let _ = bridge_events.send(SftpEvent::Prompt(prompt)).await;
                }
                SshUiEvent::Error(err) => {
                    let _ = bridge_events.send(SftpEvent::Error(err)).await;
                }
                SshUiEvent::Connected | SshUiEvent::Telemetry(_) => {}
            }
        }
    });

    let session = connect_target(host, all_hosts, &ssh_tx).await?;
    let sftp = open_sftp_session(&session).await?;
    Ok((sftp, SftpConnection::Dedicated(session)))
}

async fn run_sftp(
    host: SshResourceConfig,
    all_hosts: Vec<SshResourceConfig>,
    reusable: Option<SshControl>,
    events: Sender<SftpEvent>,
    mut rx: mpsc::UnboundedReceiver<SftpRequest>,
) {
    let (sftp, connection) = match connect_sftp(&host, &all_hosts, reusable, &events).await {
        Ok(connection) => connection,
        Err(err) => {
            let _ = events.send(SftpEvent::Error(err)).await;
            return;
        }
    };

    let sftp = Arc::new(sftp);
    let provider = Arc::new(SftpFileProvider::new(Arc::clone(&sftp), host.read_only));
    let transfer_sem = Arc::new(Semaphore::new(SFTP_MAX_CONCURRENT_TRANSFERS));

    let initial_target = host
        .default_dir
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(".");
    let initial_dir = sftp
        .canonicalize(initial_target)
        .await
        .unwrap_or_else(|_| "/".to_owned());
    match provider.list(&initial_dir).await {
        Ok(entries) => {
            let _ = events
                .send(SftpEvent::Ready {
                    path: initial_dir,
                    entries,
                    shared: matches!(&connection, SftpConnection::Shared(_)),
                })
                .await;
        }
        Err(err) => {
            let _ = events.send(SftpEvent::Error(err.to_string())).await;
        }
    }

    loop {
        let request = match &connection {
            SftpConnection::Shared(control) => tokio::select! {
                request = rx.recv() => request,
                _ = control.closed() => {
                    let _ = events.send(SftpEvent::Disconnected).await;
                    break;
                }
            },
            SftpConnection::Dedicated(_) => rx.recv().await,
        };
        let Some(req) = request else {
            break;
        };
        match req {
            SftpRequest::ListDir(path) => match provider.list(&path).await {
                Ok(entries) => {
                    let _ = events.send(SftpEvent::Listed { path, entries }).await;
                }
                Err(err) => {
                    let _ = events.send(SftpEvent::Error(err.to_string())).await;
                }
            },
            SftpRequest::UploadFiles {
                local_paths,
                remote_dir,
            } => {
                tokio::spawn(upload_files(
                    Arc::clone(&provider),
                    Arc::clone(&transfer_sem),
                    events.clone(),
                    local_paths,
                    remote_dir,
                ));
            }
            SftpRequest::Download { remote, local } => {
                let provider = Arc::clone(&provider);
                let sem = Arc::clone(&transfer_sem);
                let events = events.clone();
                tokio::spawn(async move {
                    let Ok(_permit) = sem.acquire_owned().await else {
                        return;
                    };
                    let name = local
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    match provider.download_to_file(&remote, &local).await {
                        Ok(_) => {
                            let _ = events
                                .send(SftpEvent::Status(format!("Downloaded {name}")))
                                .await;
                        }
                        Err(err) => {
                            let _ = events
                                .send(SftpEvent::Error(format!("Download {name} failed: {err}")))
                                .await;
                        }
                    }
                });
            }
            SftpRequest::Mkdir(path) => match provider.mkdir(&path).await {
                Ok(()) => {
                    let parent = parent_storage_path(&path);
                    if let Ok(entries) = provider.list(&parent).await {
                        let _ = events
                            .send(SftpEvent::Listed {
                                path: parent,
                                entries,
                            })
                            .await;
                    }
                }
                Err(err) => {
                    let _ = events.send(SftpEvent::Error(err.to_string())).await;
                }
            },
            SftpRequest::Rename { from, to } => match provider.rename(&from, &to).await {
                Ok(()) => {
                    let parent = parent_storage_path(&from);
                    if let Ok(entries) = provider.list(&parent).await {
                        let _ = events
                            .send(SftpEvent::Listed {
                                path: parent,
                                entries,
                            })
                            .await;
                    }
                }
                Err(err) => {
                    let _ = events.send(SftpEvent::Error(err.to_string())).await;
                }
            },
            SftpRequest::Remove { path, is_dir } => match provider.delete(&path, is_dir).await {
                Ok(()) => {
                    let parent = parent_storage_path(&path);
                    if let Ok(entries) = provider.list(&parent).await {
                        let _ = events
                            .send(SftpEvent::Listed {
                                path: parent,
                                entries,
                            })
                            .await;
                    }
                }
                Err(err) => {
                    let _ = events.send(SftpEvent::Error(err.to_string())).await;
                }
            },
            SftpRequest::ReadPreview { path, max_bytes } => {
                match provider.read_bytes(&path, max_bytes.saturating_add(1)).await {
                    Ok(mut bytes) => {
                        let truncated = bytes.len() > max_bytes;
                        if truncated {
                            bytes.truncate(max_bytes);
                        }
                        let _ = events
                            .send(SftpEvent::PreviewReady {
                                path,
                                bytes,
                                truncated,
                            })
                            .await;
                    }
                    Err(err) => {
                        let _ = events.send(SftpEvent::Error(err.to_string())).await;
                    }
                }
            }
            SftpRequest::Close => break,
        }
    }

    let _ = sftp.close().await;
    if let SftpConnection::Dedicated(session) = connection {
        let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::{Future, poll_fn};
    use std::pin::pin;
    use std::task::Poll;
    use tokio::io::{BufWriter, duplex};

    #[test]
    fn joins_and_walks_storage_paths() {
        assert_eq!(join_storage_path("/", "etc"), "/etc");
        assert_eq!(join_storage_path("/var/log/", "syslog"), "/var/log/syslog");
        assert_eq!(parent_storage_path("/var/log/syslog"), "/var/log");
        assert_eq!(parent_storage_path("/var"), "/");
        assert_eq!(parent_storage_path("/"), "/");
    }

    #[test]
    fn file_transfer_flushes_after_eof() {
        crate::runtime_handle().block_on(async {
            let (mut producer, mut source) = duplex(32);
            let (writer, mut consumer) = duplex(32);
            let mut destination = BufWriter::with_capacity(32, writer);

            producer.write_all(b"hello ").await.unwrap();
            let mut transfer = pin!(copy_sftp_file(&mut source, &mut destination));
            let stalled = poll_fn(|cx| Poll::Ready(transfer.as_mut().poll(cx))).await;
            assert!(stalled.is_pending());
            {
                let mut probe = [0];
                let mut read = pin!(consumer.read(&mut probe));
                let unread = poll_fn(|cx| Poll::Ready(read.as_mut().poll(cx))).await;
                assert!(unread.is_pending());
            }

            producer.write_all(b"world").await.unwrap();
            drop(producer);
            assert_eq!(transfer.await.unwrap(), 11);

            let mut result = [0; 11];
            consumer.read_exact(&mut result).await.unwrap();
            assert_eq!(&result, b"hello world");
        });
    }
}
