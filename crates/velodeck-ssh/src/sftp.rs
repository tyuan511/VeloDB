use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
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
    FileResourceProvider, StorageEntry, StorageError, TransferKind, TransferProgress,
    TransferState, join_storage_path, next_transfer_id, parent_storage_path,
};

use crate::ssh::{
    ClientHandler, SshControl, SshPrompt, SshUiEvent, connect_target, open_sftp_session,
};

const SFTP_MAX_CONCURRENT_TRANSFERS: usize = 3;
const PROGRESS_EMIT_STEP_BYTES: u64 = 64 * 1024;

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
    Saved {
        path: String,
        size: u64,
    },
    Transfer(TransferProgress),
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
        is_dir: bool,
    },
    DownloadEntries {
        entries: Vec<(String, bool)>,
        local_dir: PathBuf,
    },
    WriteFile {
        path: String,
        bytes: Vec<u8>,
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
    RemoveMany {
        items: Vec<(String, bool)>,
        parent_dir: String,
    },
    ReadPreview {
        path: String,
        max_bytes: usize,
    },
    Close,
}

pub struct SftpClient {
    tx: mpsc::UnboundedSender<SftpRequest>,
    cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
}

impl SftpClient {
    pub fn connect(
        host: SshResourceConfig,
        all_hosts: Vec<SshResourceConfig>,
        reusable: Option<SshControl>,
        events: Sender<SftpEvent>,
    ) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let cancels = Arc::new(Mutex::new(HashMap::new()));
        crate::runtime_handle().spawn(run_sftp(
            host,
            all_hosts,
            reusable,
            events,
            rx,
            Arc::clone(&cancels),
        ));
        Self { tx, cancels }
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
            is_dir: false,
        });
    }

    pub fn download_dir(&self, remote: impl Into<String>, local: PathBuf) {
        let _ = self.tx.send(SftpRequest::Download {
            remote: remote.into(),
            local,
            is_dir: true,
        });
    }

    pub fn download_entries(&self, entries: Vec<(String, bool)>, local_dir: PathBuf) {
        let _ = self
            .tx
            .send(SftpRequest::DownloadEntries { entries, local_dir });
    }

    pub fn write_file(&self, path: impl Into<String>, bytes: Vec<u8>) {
        let _ = self.tx.send(SftpRequest::WriteFile {
            path: path.into(),
            bytes,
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

    pub fn remove_many(&self, items: Vec<(String, bool)>, parent_dir: impl Into<String>) {
        let _ = self.tx.send(SftpRequest::RemoveMany {
            items,
            parent_dir: parent_dir.into(),
        });
    }

    pub fn read_preview(&self, path: impl Into<String>, max_bytes: usize) {
        let _ = self.tx.send(SftpRequest::ReadPreview {
            path: path.into(),
            max_bytes,
        });
    }

    pub fn cancel_transfer(&self, id: u64) {
        if let Ok(map) = self.cancels.lock()
            && let Some(flag) = map.get(&id)
        {
            flag.store(true, Ordering::Relaxed);
        }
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

pub async fn copy_sftp_file_with_progress<R, W>(
    src: &mut R,
    dst: &mut W,
    cancel: &AtomicBool,
    mut on_progress: impl FnMut(u64),
) -> std::io::Result<u64>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    let mut buf = [0u8; 32 * 1024];
    let mut total = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(
                std::io::ErrorKind::Interrupted,
                "Transfer cancelled",
            ));
        }
        let read = src.read(&mut buf).await?;
        if read == 0 {
            break;
        }
        dst.write_all(&buf[..read]).await?;
        total += u64::try_from(read).unwrap_or(u64::MAX);
        on_progress(total);
    }
    dst.flush().await?;
    Ok(total)
}

pub async fn copy_sftp_file<R, W>(src: &mut R, dst: &mut W) -> std::io::Result<u64>
where
    R: tokio::io::AsyncRead + Unpin,
    W: tokio::io::AsyncWrite + Unpin,
{
    copy_sftp_file_with_progress(src, dst, &AtomicBool::new(false), |_| {}).await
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

pub struct OwnedSftpProvider {
    pub provider: SftpFileProvider,
    sftp: Arc<SftpSession>,
    dedicated: Option<client::Handle<ClientHandler>>,
}

impl OwnedSftpProvider {
    pub async fn connect(
        host: &SshResourceConfig,
        all_hosts: &[SshResourceConfig],
        reusable: Option<SshControl>,
    ) -> Result<Self, StorageError> {
        let (dummy_tx, _dummy_rx) = async_channel::unbounded();
        let (sftp, connection) = connect_sftp(host, all_hosts, reusable, &dummy_tx)
            .await
            .map_err(StorageError::Connection)?;
        let sftp = Arc::new(sftp);
        let provider = SftpFileProvider::new(Arc::clone(&sftp), host.read_only);
        let dedicated = match connection {
            SftpConnection::Dedicated(handle) => Some(handle),
            SftpConnection::Shared(_) => None,
        };
        Ok(Self {
            provider,
            sftp,
            dedicated,
        })
    }

    pub async fn close(self) {
        let _ = self.sftp.close().await;
        if let Some(handle) = self.dedicated {
            let _ = handle.disconnect(Disconnect::ByApplication, "", "en").await;
        }
    }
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

async fn ensure_sftp_dir_all(sftp: &SftpSession, dir: &str) {
    let trimmed = dir.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return;
    }
    let mut accum = if trimmed.starts_with('/') {
        String::new()
    } else {
        String::new()
    };
    for seg in trimmed.split('/').filter(|s| !s.is_empty()) {
        accum.push('/');
        accum.push_str(seg);
        if sftp.metadata(&accum).await.is_err() {
            let _ = sftp.create_dir(&accum).await;
        }
    }
}

async fn delete_sftp_recursive(
    sftp: &SftpSession,
    path: &str,
    is_dir: bool,
) -> Result<(), StorageError> {
    if !is_dir {
        return sftp.remove_file(path).await.map_err(map_sftp_error);
    }
    if sftp.remove_dir(path).await.is_ok() {
        return Ok(());
    }
    let mut stack = vec![(path.to_owned(), false)];
    while let Some((dir, expanded)) = stack.pop() {
        if expanded {
            sftp.remove_dir(&dir).await.map_err(map_sftp_error)?;
            continue;
        }
        stack.push((dir.clone(), true));
        let entries = read_remote_dir(sftp, &dir).await?;
        for entry in entries {
            if entry.is_dir {
                stack.push((entry.path, false));
            } else {
                sftp.remove_file(&entry.path).await.map_err(map_sftp_error)?;
            }
        }
    }
    Ok(())
}

async fn collect_local_upload_items(
    sftp: &SftpSession,
    local_paths: Vec<PathBuf>,
    remote_dir: &str,
) -> Vec<(PathBuf, String, Option<u64>)> {
    let mut files = Vec::new();
    let mut queue: VecDeque<(PathBuf, String)> = VecDeque::new();
    for local in local_paths {
        let Some(name) = local.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        let remote = join_storage_path(remote_dir, &name);
        queue.push_back((local, remote));
    }

    while let Some((local, remote)) = queue.pop_front() {
        let Ok(meta) = tokio::fs::metadata(&local).await else {
            continue;
        };
        if meta.is_dir() {
            ensure_sftp_dir_all(sftp, &remote).await;
            if let Ok(mut rd) = tokio::fs::read_dir(&local).await {
                while let Ok(Some(item)) = rd.next_entry().await {
                    let child_name = item.file_name().to_string_lossy().into_owned();
                    let child_remote = join_storage_path(&remote, &child_name);
                    queue.push_back((item.path(), child_remote));
                }
            }
        } else {
            files.push((local, remote, Some(meta.len())));
        }
    }
    files
}

async fn collect_sftp_download_items(
    sftp: &SftpSession,
    sources: Vec<(String, PathBuf, bool)>,
) -> Result<Vec<(String, PathBuf, Option<u64>)>, StorageError> {
    let mut files = Vec::new();
    let mut queue: VecDeque<(String, PathBuf, bool)> = sources.into_iter().collect();
    while let Some((remote, local, is_dir)) = queue.pop_front() {
        if !is_dir {
            let size = sftp.metadata(&remote).await.ok().and_then(|m| m.size);
            files.push((remote, local, size));
            continue;
        }
        tokio::fs::create_dir_all(&local)
            .await
            .map_err(map_sftp_error)?;
        let entries = read_remote_dir(sftp, &remote).await?;
        for entry in entries {
            let child_local = local.join(&entry.name);
            queue.push_back((entry.path, child_local, entry.is_dir));
        }
    }
    Ok(files)
}

async fn run_sftp_upload_item(
    provider: &SftpFileProvider,
    transfer_id: u64,
    local: PathBuf,
    remote_path: String,
    total_bytes: Option<u64>,
    cancel: Arc<AtomicBool>,
    events: &Sender<SftpEvent>,
) -> bool {
    let label = local
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| remote_path.clone());
    let src_display = local.to_string_lossy().into_owned();
    let make_progress = |done: u64, state: TransferState| TransferProgress {
        id: transfer_id,
        kind: TransferKind::Upload,
        label: label.clone(),
        source: src_display.clone(),
        destination: remote_path.clone(),
        transferred_bytes: done,
        total_bytes,
        state,
    };

    let _ = events
        .send(SftpEvent::Transfer(make_progress(0, TransferState::Running)))
        .await;

    let remote_parent = parent_storage_path(&remote_path);
    ensure_sftp_dir_all(provider.session(), &remote_parent).await;

    let res: Result<u64, StorageError> = async {
        let mut src = tokio::fs::File::open(&local).await?;
        let mut dst = provider
            .session()
            .create(&remote_path)
            .await
            .map_err(map_sftp_error)?;
        let mut last_reported = 0u64;
        let written = copy_sftp_file_with_progress(&mut src, &mut dst, &cancel, |done| {
            if done.saturating_sub(last_reported) >= PROGRESS_EMIT_STEP_BYTES {
                last_reported = done;
                let _ = events.try_send(SftpEvent::Transfer(make_progress(
                    done,
                    TransferState::Running,
                )));
            }
        })
        .await?;
        dst.shutdown().await?;
        Ok(written)
    }
    .await;

    match res {
        Ok(written) => {
            let _ = events
                .send(SftpEvent::Transfer(make_progress(
                    written,
                    TransferState::Completed,
                )))
                .await;
            let _ = events.send(SftpEvent::Status(format!("Uploaded {label}"))).await;
            true
        }
        Err(err) => {
            if cancel.load(Ordering::Relaxed) {
                let _ = provider.session().remove_file(&remote_path).await;
                let _ = events
                    .send(SftpEvent::Transfer(make_progress(0, TransferState::Cancelled)))
                    .await;
            } else {
                let msg = err.to_string();
                let _ = events
                    .send(SftpEvent::Transfer(make_progress(
                        0,
                        TransferState::Failed(msg.clone()),
                    )))
                    .await;
                let _ = events
                    .send(SftpEvent::Error(format!("Upload {label} failed: {msg}")))
                    .await;
            }
            false
        }
    }
}

async fn run_sftp_download_item(
    provider: &SftpFileProvider,
    transfer_id: u64,
    remote: String,
    local: PathBuf,
    total_bytes: Option<u64>,
    cancel: Arc<AtomicBool>,
    events: &Sender<SftpEvent>,
) {
    let label = local
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| remote.clone());
    let dst_display = local.to_string_lossy().into_owned();
    let make_progress = |done: u64, state: TransferState| TransferProgress {
        id: transfer_id,
        kind: TransferKind::Download,
        label: label.clone(),
        source: remote.clone(),
        destination: dst_display.clone(),
        transferred_bytes: done,
        total_bytes,
        state,
    };

    let _ = events
        .send(SftpEvent::Transfer(make_progress(0, TransferState::Running)))
        .await;

    let res: Result<u64, StorageError> = async {
        if let Some(parent) = local.parent()
            && !parent.as_os_str().is_empty()
        {
            tokio::fs::create_dir_all(parent).await?;
        }
        let mut src = provider
            .session()
            .open(&remote)
            .await
            .map_err(map_sftp_error)?;
        let mut dst = tokio::fs::File::create(&local).await?;
        let mut last_reported = 0u64;
        let written = copy_sftp_file_with_progress(&mut src, &mut dst, &cancel, |done| {
            if done.saturating_sub(last_reported) >= PROGRESS_EMIT_STEP_BYTES {
                last_reported = done;
                let _ = events.try_send(SftpEvent::Transfer(make_progress(
                    done,
                    TransferState::Running,
                )));
            }
        })
        .await?;
        dst.shutdown().await?;
        Ok(written)
    }
    .await;

    match res {
        Ok(written) => {
            let _ = events
                .send(SftpEvent::Transfer(make_progress(
                    written,
                    TransferState::Completed,
                )))
                .await;
            let _ = events
                .send(SftpEvent::Status(format!("Downloaded {label}")))
                .await;
        }
        Err(err) => {
            if cancel.load(Ordering::Relaxed) {
                let _ = tokio::fs::remove_file(&local).await;
                let _ = events
                    .send(SftpEvent::Transfer(make_progress(0, TransferState::Cancelled)))
                    .await;
            } else {
                let msg = err.to_string();
                let _ = events
                    .send(SftpEvent::Transfer(make_progress(
                        0,
                        TransferState::Failed(msg.clone()),
                    )))
                    .await;
                let _ = events
                    .send(SftpEvent::Error(format!("Download {label} failed: {msg}")))
                    .await;
            }
        }
    }
}

async fn upload_files(
    provider: Arc<SftpFileProvider>,
    sem: Arc<Semaphore>,
    cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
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

    let items = collect_local_upload_items(provider.session(), local_paths, &remote_dir).await;
    let mut handles = Vec::with_capacity(items.len());
    for (local, remote_path, total_bytes) in items {
        let provider = Arc::clone(&provider);
        let sem = Arc::clone(&sem);
        let cancels = Arc::clone(&cancels);
        let events = events.clone();
        let transfer_id = next_transfer_id();
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = cancels.lock() {
            map.insert(transfer_id, Arc::clone(&cancel));
        }
        handles.push(tokio::spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                if let Ok(mut map) = cancels.lock() {
                    map.remove(&transfer_id);
                }
                return false;
            };
            let ok = run_sftp_upload_item(
                &provider,
                transfer_id,
                local,
                remote_path,
                total_bytes,
                cancel,
                &events,
            )
            .await;
            if let Ok(mut map) = cancels.lock() {
                map.remove(&transfer_id);
            }
            ok
        }));
    }

    let mut needs_refresh = false;
    for handle in handles {
        if matches!(handle.await, Ok(true)) {
            needs_refresh = true;
        }
    }

    if (needs_refresh || !remote_dir.is_empty())
        && let Ok(entries) = provider.list(&remote_dir).await
    {
        let _ = events
            .send(SftpEvent::Refreshed {
                path: remote_dir,
                entries,
            })
            .await;
    }
}

async fn download_items(
    provider: Arc<SftpFileProvider>,
    sem: Arc<Semaphore>,
    cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
    events: Sender<SftpEvent>,
    sources: Vec<(String, PathBuf, bool)>,
) {
    let items = match collect_sftp_download_items(provider.session(), sources).await {
        Ok(items) => items,
        Err(err) => {
            let _ = events.send(SftpEvent::Error(err.to_string())).await;
            return;
        }
    };
    for (remote, local, total_bytes) in items {
        let provider = Arc::clone(&provider);
        let sem = Arc::clone(&sem);
        let cancels = Arc::clone(&cancels);
        let events = events.clone();
        let transfer_id = next_transfer_id();
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut map) = cancels.lock() {
            map.insert(transfer_id, Arc::clone(&cancel));
        }
        tokio::spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                if let Ok(mut map) = cancels.lock() {
                    map.remove(&transfer_id);
                }
                return;
            };
            run_sftp_download_item(
                &provider,
                transfer_id,
                remote,
                local,
                total_bytes,
                cancel,
                &events,
            )
            .await;
            if let Ok(mut map) = cancels.lock() {
                map.remove(&transfer_id);
            }
        });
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
    cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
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
                    Arc::clone(&cancels),
                    events.clone(),
                    local_paths,
                    remote_dir,
                ));
            }
            SftpRequest::Download {
                remote,
                local,
                is_dir,
            } => {
                tokio::spawn(download_items(
                    Arc::clone(&provider),
                    Arc::clone(&transfer_sem),
                    Arc::clone(&cancels),
                    events.clone(),
                    vec![(remote, local, is_dir)],
                ));
            }
            SftpRequest::DownloadEntries { entries, local_dir } => {
                let sources = entries
                    .into_iter()
                    .map(|(remote, is_dir)| {
                        let name = remote
                            .trim_end_matches('/')
                            .rsplit('/')
                            .next()
                            .filter(|s| !s.is_empty())
                            .unwrap_or("download")
                            .to_owned();
                        (remote, local_dir.join(name), is_dir)
                    })
                    .collect();
                tokio::spawn(download_items(
                    Arc::clone(&provider),
                    Arc::clone(&transfer_sem),
                    Arc::clone(&cancels),
                    events.clone(),
                    sources,
                ));
            }
            SftpRequest::WriteFile { path, bytes } => {
                let len = bytes.len() as u64;
                match provider.write_bytes(&path, &bytes).await {
                    Ok(()) => {
                        let _ = events
                            .send(SftpEvent::Saved {
                                path: path.clone(),
                                size: len,
                            })
                            .await;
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
                }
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
            SftpRequest::Remove { path, is_dir } => {
                match delete_sftp_recursive(provider.session(), &path, is_dir).await {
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
                }
            }
            SftpRequest::RemoveMany { items, parent_dir } => {
                if let Err(err) = provider.ensure_writable() {
                    let _ = events.send(SftpEvent::Error(err.to_string())).await;
                    continue;
                }
                let mut removed = 0usize;
                for (path, is_dir) in items {
                    match delete_sftp_recursive(provider.session(), &path, is_dir).await {
                        Ok(()) => removed += 1,
                        Err(err) => {
                            let _ = events.send(SftpEvent::Error(err.to_string())).await;
                        }
                    }
                }
                let _ = events
                    .send(SftpEvent::Status(format!("Deleted {removed} item(s)")))
                    .await;
                if let Ok(entries) = provider.list(&parent_dir).await {
                    let _ = events
                        .send(SftpEvent::Listed {
                            path: parent_dir,
                            entries,
                        })
                        .await;
                }
            }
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

    #[test]
    fn copy_sftp_file_with_progress_reports_bytes_and_cancels() {
        crate::runtime_handle().block_on(async {
            let (mut producer, mut source) = duplex(64);
            let (writer, mut consumer) = duplex(64);
            let mut destination = BufWriter::with_capacity(64, writer);

            let cancel = AtomicBool::new(false);
            let mut progress = Vec::new();
            producer.write_all(b"abcdef").await.unwrap();
            drop(producer);

            let total = copy_sftp_file_with_progress(&mut source, &mut destination, &cancel, |n| {
                progress.push(n);
            })
            .await
            .unwrap();
            assert_eq!(total, 6);
            assert_eq!(progress, vec![6]);

            let mut out = [0; 6];
            consumer.read_exact(&mut out).await.unwrap();
            assert_eq!(&out, b"abcdef");

            let cancel_now = AtomicBool::new(true);
            let (_tx2, mut src2) = duplex(16);
            let (w2, _rx2) = duplex(16);
            let mut dst2 = BufWriter::with_capacity(16, w2);
            let err = copy_sftp_file_with_progress(&mut src2, &mut dst2, &cancel_now, |_| {})
                .await
                .unwrap_err();
            assert_eq!(err.kind(), std::io::ErrorKind::Interrupted);
        });
    }
}
