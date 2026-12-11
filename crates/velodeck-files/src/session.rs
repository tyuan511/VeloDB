use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use async_channel::{Receiver, Sender};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::runtime::Handle;
use tokio::sync::Semaphore;
use velodeck_core::resource::{ObjectStorageConfig, SshResourceConfig};
use velodeck_core::storage::{
    join_storage_path, next_transfer_id, FileProtocol, FileResourceProvider, ListPageResult,
    ObjectMetadata, StorageEntry, StorageError, TransferKind, TransferProgress, TransferState,
};
use velodeck_ssh::sftp::{SftpClient, SftpEvent};
use velodeck_ssh::ssh::{SshControl, SshPrompt};

use crate::{LocalFileProvider, S3FileProvider};

const MAX_CONCURRENT_TRANSFERS: usize = 3;
const PROGRESS_EMIT_STEP_BYTES: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileSessionTarget {
    Local {
        id: String,
        name: String,
        initial_dir: PathBuf,
        read_only: bool,
    },
    Sftp {
        host: Box<SshResourceConfig>,
        all_hosts: Vec<SshResourceConfig>,
    },
    S3 {
        store: Box<ObjectStorageConfig>,
    },
}

impl FileSessionTarget {
    pub fn protocol(&self) -> FileProtocol {
        match self {
            Self::Local { .. } => FileProtocol::Local,
            Self::Sftp { .. } => FileProtocol::Sftp,
            Self::S3 { .. } => FileProtocol::S3,
        }
    }

    pub fn target_id(&self) -> &str {
        match self {
            Self::Local { id, .. } => id,
            Self::Sftp { host, .. } => &host.id,
            Self::S3 { store } => &store.id,
        }
    }

    pub fn title(&self) -> String {
        match self {
            Self::Local { name, .. } => name.clone(),
            Self::Sftp { host, .. } => host.display_title().to_owned(),
            Self::S3 { store } => store.display_title().to_owned(),
        }
    }

    pub fn subtitle(&self) -> String {
        match self {
            Self::Local { initial_dir, .. } => initial_dir.to_string_lossy().into_owned(),
            Self::Sftp { host, .. } => host.endpoint(),
            Self::S3 { store } => store.endpoint_summary(),
        }
    }

    pub fn read_only(&self) -> bool {
        match self {
            Self::Local { read_only, .. } => *read_only,
            Self::Sftp { host, .. } => host.read_only,
            Self::S3 { store } => store.read_only,
        }
    }
}

pub enum FileSessionEvent {
    Connecting(String),
    Prompt(SshPrompt),
    Ready {
        protocol: FileProtocol,
        path: String,
        entries: Vec<StorageEntry>,
        next_cursor: Option<String>,
        shared_ssh: bool,
    },
    Listed {
        path: String,
        entries: Vec<StorageEntry>,
        next_cursor: Option<String>,
    },
    PageAppended {
        path: String,
        entries: Vec<StorageEntry>,
        next_cursor: Option<String>,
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
    MetadataReady {
        path: String,
        metadata: ObjectMetadata,
    },
    PresignedUrlReady {
        path: String,
        url: String,
        expires_secs: u64,
    },
    Transfer(TransferProgress),
    Status(String),
    Error(String),
    Disconnected,
}

enum ProviderCommand {
    List {
        path: String,
    },
    LoadMore {
        path: String,
        cursor: String,
    },
    Preview {
        path: String,
        max_bytes: usize,
    },
    WriteFile {
        path: String,
        bytes: Vec<u8>,
        parent_dir: String,
    },
    FetchMetadata {
        path: String,
    },
    Presign {
        path: String,
        expires_secs: u64,
    },
    Upload {
        local_paths: Vec<PathBuf>,
        remote_dir: String,
    },
    Download {
        remote_path: String,
        local_path: PathBuf,
        is_dir: bool,
    },
    DownloadMany {
        entries: Vec<(String, bool)>,
        local_dir: PathBuf,
    },
    Mkdir {
        path: String,
        parent_dir: String,
    },
    Rename {
        from: String,
        to: String,
        parent_dir: String,
    },
    Remove {
        path: String,
        is_dir: bool,
        parent_dir: String,
    },
    RemoveMany {
        items: Vec<(String, bool)>,
        parent_dir: String,
    },
    Close,
}

#[derive(Clone)]
pub struct FileSessionClient {
    inner: ClientInner,
}

#[derive(Clone)]
enum ClientInner {
    Provider {
        tx: Sender<ProviderCommand>,
        cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
    },
    Sftp(Arc<SftpClient>),
}

#[derive(Clone)]
enum SessionBackend {
    Local(LocalFileProvider),
    S3(Arc<S3FileProvider>),
}

impl SessionBackend {
    async fn list_page(
        &self,
        path: &str,
        cursor: Option<&str>,
    ) -> Result<ListPageResult, StorageError> {
        match self {
            Self::Local(local) => Ok(ListPageResult {
                entries: local.list(path).await?,
                next_cursor: None,
            }),
            Self::S3(s3) => s3.list_page(path, cursor, 1000).await,
        }
    }

    async fn read_bytes(&self, path: &str, max_bytes: usize) -> Result<Vec<u8>, StorageError> {
        match self {
            Self::Local(local) => local.read_bytes(path, max_bytes).await,
            Self::S3(s3) => s3.read_bytes(path, max_bytes).await,
        }
    }

    async fn write_bytes(&self, path: &str, data: &[u8]) -> Result<(), StorageError> {
        match self {
            Self::Local(local) => local.write_bytes(path, data).await,
            Self::S3(s3) => s3.write_bytes(path, data).await,
        }
    }

    async fn mkdir(&self, path: &str) -> Result<(), StorageError> {
        match self {
            Self::Local(local) => local.mkdir(path).await,
            Self::S3(s3) => s3.mkdir(path).await,
        }
    }

    async fn delete(&self, path: &str, is_dir: bool) -> Result<(), StorageError> {
        match self {
            Self::Local(local) => local.delete(path, is_dir).await,
            Self::S3(s3) => s3.delete(path, is_dir).await,
        }
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), StorageError> {
        match self {
            Self::Local(local) => local.rename(from, to).await,
            Self::S3(s3) => s3.rename(from, to).await,
        }
    }

    async fn head_metadata(&self, path: &str) -> Result<ObjectMetadata, StorageError> {
        match self {
            Self::Local(_) => Err(StorageError::Io(
                "Object metadata is only supported on S3 resources".to_owned(),
            )),
            Self::S3(s3) => s3.head_metadata(path).await,
        }
    }

    fn presign_get_url(&self, path: &str, expires_secs: u64) -> Result<String, StorageError> {
        match self {
            Self::Local(_) => Err(StorageError::Io(
                "Presigned URLs are only supported on S3 resources".to_owned(),
            )),
            Self::S3(s3) => s3.presign_get_url(path, expires_secs),
        }
    }

    async fn upload_file_with_progress(
        &self,
        local_path: &Path,
        remote_path: &str,
        cancel: &AtomicBool,
        on_progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
    ) -> Result<u64, StorageError> {
        match self {
            Self::S3(s3) => {
                s3.upload_from_file_with_progress(local_path, remote_path, cancel, &|done, total| {
                    on_progress(done, Some(total));
                })
                .await
            }
            Self::Local(local) => {
                if local.read_only {
                    return Err(StorageError::ReadOnly);
                }
                copy_local_file_with_progress(
                    local_path,
                    Path::new(remote_path),
                    cancel,
                    on_progress,
                )
                .await
            }
        }
    }

    async fn download_file_with_progress(
        &self,
        remote_path: &str,
        local_path: &Path,
        cancel: &AtomicBool,
        on_progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
    ) -> Result<u64, StorageError> {
        match self {
            Self::S3(s3) => {
                s3.download_to_file_with_progress(remote_path, local_path, cancel, on_progress)
                    .await
            }
            Self::Local(_) => {
                copy_local_file_with_progress(
                    Path::new(remote_path),
                    local_path,
                    cancel,
                    on_progress,
                )
                .await
            }
        }
    }
}

async fn copy_local_file_with_progress(
    src_path: &Path,
    dst_path: &Path,
    cancel: &AtomicBool,
    on_progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
) -> Result<u64, StorageError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(StorageError::Io("Transfer cancelled".to_owned()));
    }
    let meta = tokio::fs::metadata(src_path).await?;
    let total = Some(meta.len());
    if let Some(parent) = dst_path.parent() {
        if !parent.as_os_str().is_empty() {
            tokio::fs::create_dir_all(parent).await?;
        }
    }
    let mut src = tokio::fs::File::open(src_path).await?;
    let mut dst = tokio::fs::File::create(dst_path).await?;
    let mut buf = [0u8; 64 * 1024];
    let mut done = 0u64;
    let mut last_reported = 0u64;
    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(dst);
            let _ = tokio::fs::remove_file(dst_path).await;
            return Err(StorageError::Io("Transfer cancelled".to_owned()));
        }
        let n = src.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        dst.write_all(&buf[..n]).await?;
        done += n as u64;
        if done.saturating_sub(last_reported) >= PROGRESS_EMIT_STEP_BYTES {
            last_reported = done;
            on_progress(done, total);
        }
    }
    if done == 0 || done > last_reported {
        on_progress(done, total);
    }
    dst.flush().await?;
    dst.shutdown().await?;
    Ok(done)
}

impl FileSessionClient {
    pub fn connect(
        target: FileSessionTarget,
        reusable_ssh: Option<SshControl>,
    ) -> (Self, Receiver<FileSessionEvent>) {
        let rt = crate::runtime_handle();
        Self::connect_on(&rt, target, reusable_ssh)
    }

    pub fn connect_on(
        rt: &Handle,
        target: FileSessionTarget,
        reusable_ssh: Option<SshControl>,
    ) -> (Self, Receiver<FileSessionEvent>) {
        let (event_tx, event_rx) = async_channel::unbounded();
        match target {
            FileSessionTarget::Local {
                initial_dir,
                read_only,
                ..
            } => {
                let (cmd_tx, cmd_rx) = async_channel::unbounded();
                let cancels = Arc::new(Mutex::new(HashMap::new()));
                let backend = SessionBackend::Local(LocalFileProvider::new(read_only));
                let init_path = initial_dir.to_string_lossy().into_owned();
                rt.spawn(run_provider_loop(
                    FileProtocol::Local,
                    backend,
                    init_path,
                    cmd_rx,
                    event_tx,
                    Arc::clone(&cancels),
                ));
                (
                    Self {
                        inner: ClientInner::Provider {
                            tx: cmd_tx,
                            cancels,
                        },
                    },
                    event_rx,
                )
            }
            FileSessionTarget::S3 { store } => {
                let (cmd_tx, cmd_rx) = async_channel::unbounded();
                let cancels = Arc::new(Mutex::new(HashMap::new()));
                match S3FileProvider::new(*store) {
                    Ok(s3) => {
                        let init_path = s3.initial_path();
                        let backend = SessionBackend::S3(Arc::new(s3));
                        rt.spawn(run_provider_loop(
                            FileProtocol::S3,
                            backend,
                            init_path,
                            cmd_rx,
                            event_tx,
                            Arc::clone(&cancels),
                        ));
                    }
                    Err(err) => {
                        let _ = event_tx.try_send(FileSessionEvent::Error(err.to_string()));
                    }
                }
                (
                    Self {
                        inner: ClientInner::Provider {
                            tx: cmd_tx,
                            cancels,
                        },
                    },
                    event_rx,
                )
            }
            FileSessionTarget::Sftp { host, all_hosts } => {
                let (sftp_tx, sftp_rx) = async_channel::unbounded();
                let sftp = SftpClient::connect(*host, all_hosts, reusable_ssh, sftp_tx);
                rt.spawn(forward_sftp_events(sftp_rx, event_tx));
                (
                    Self {
                        inner: ClientInner::Sftp(Arc::new(sftp)),
                    },
                    event_rx,
                )
            }
        }
    }

    pub fn list_dir(&self, path: impl Into<String>) {
        let path = path.into();
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::List { path });
            }
            ClientInner::Sftp(sftp) => sftp.list_dir(path),
        }
    }

    pub fn load_more(&self, path: impl Into<String>, cursor: String) {
        let path = path.into();
        if let ClientInner::Provider { tx, .. } = &self.inner {
            let _ = tx.try_send(ProviderCommand::LoadMore { path, cursor });
        }
    }

    pub fn read_preview(&self, path: impl Into<String>, max_bytes: usize) {
        let path = path.into();
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::Preview { path, max_bytes });
            }
            ClientInner::Sftp(sftp) => sftp.read_preview(path, max_bytes),
        }
    }

    pub fn write_file(
        &self,
        path: impl Into<String>,
        bytes: Vec<u8>,
        parent_dir: impl Into<String>,
    ) {
        let path = path.into();
        let parent_dir = parent_dir.into();
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::WriteFile {
                    path,
                    bytes,
                    parent_dir,
                });
            }
            ClientInner::Sftp(sftp) => sftp.write_file(path, bytes),
        }
    }

    pub fn fetch_metadata(&self, path: impl Into<String>) {
        let path = path.into();
        if let ClientInner::Provider { tx, .. } = &self.inner {
            let _ = tx.try_send(ProviderCommand::FetchMetadata { path });
        }
    }

    pub fn presign_url(&self, path: impl Into<String>, expires_secs: u64) {
        let path = path.into();
        if let ClientInner::Provider { tx, .. } = &self.inner {
            let _ = tx.try_send(ProviderCommand::Presign { path, expires_secs });
        }
    }

    pub fn upload_files(&self, local_paths: Vec<PathBuf>, remote_dir: impl Into<String>) {
        let remote_dir = remote_dir.into();
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::Upload {
                    local_paths,
                    remote_dir,
                });
            }
            ClientInner::Sftp(sftp) => sftp.upload_files(local_paths, remote_dir),
        }
    }

    pub fn download(&self, remote_path: impl Into<String>, local_path: PathBuf) {
        let remote_path = remote_path.into();
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::Download {
                    remote_path,
                    local_path,
                    is_dir: false,
                });
            }
            ClientInner::Sftp(sftp) => sftp.download(remote_path, local_path),
        }
    }

    pub fn download_dir(&self, remote_path: impl Into<String>, local_path: PathBuf) {
        let remote_path = remote_path.into();
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::Download {
                    remote_path,
                    local_path,
                    is_dir: true,
                });
            }
            ClientInner::Sftp(sftp) => sftp.download_dir(remote_path, local_path),
        }
    }

    pub fn download_many(&self, entries: Vec<(String, bool)>, local_dir: PathBuf) {
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::DownloadMany { entries, local_dir });
            }
            ClientInner::Sftp(sftp) => sftp.download_entries(entries, local_dir),
        }
    }

    pub fn mkdir(&self, path: impl Into<String>, parent_dir: impl Into<String>) {
        let path = path.into();
        let parent_dir = parent_dir.into();
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::Mkdir { path, parent_dir });
            }
            ClientInner::Sftp(sftp) => sftp.mkdir(path),
        }
    }

    pub fn rename(
        &self,
        from: impl Into<String>,
        to: impl Into<String>,
        parent_dir: impl Into<String>,
    ) {
        let from = from.into();
        let to = to.into();
        let parent_dir = parent_dir.into();
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::Rename {
                    from,
                    to,
                    parent_dir,
                });
            }
            ClientInner::Sftp(sftp) => sftp.rename(from, to),
        }
    }

    pub fn remove(&self, path: impl Into<String>, is_dir: bool, parent_dir: impl Into<String>) {
        let path = path.into();
        let parent_dir = parent_dir.into();
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::Remove {
                    path,
                    is_dir,
                    parent_dir,
                });
            }
            ClientInner::Sftp(sftp) => sftp.remove(path, is_dir),
        }
    }

    pub fn remove_many(&self, items: Vec<(String, bool)>, parent_dir: impl Into<String>) {
        let parent_dir = parent_dir.into();
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::RemoveMany { items, parent_dir });
            }
            ClientInner::Sftp(sftp) => sftp.remove_many(items, parent_dir),
        }
    }

    pub fn cancel_transfer(&self, id: u64) {
        match &self.inner {
            ClientInner::Provider { cancels, .. } => {
                if let Ok(map) = cancels.lock() {
                    if let Some(flag) = map.get(&id) {
                        flag.store(true, Ordering::Relaxed);
                    }
                }
            }
            ClientInner::Sftp(sftp) => sftp.cancel_transfer(id),
        }
    }

    pub fn close(&self) {
        match &self.inner {
            ClientInner::Provider { tx, .. } => {
                let _ = tx.try_send(ProviderCommand::Close);
            }
            ClientInner::Sftp(sftp) => sftp.close(),
        }
    }
}

async fn collect_local_upload_items(
    backend: &SessionBackend,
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
            let _ = backend.mkdir(&remote).await;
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

async fn collect_backend_download_items(
    backend: &SessionBackend,
    sources: Vec<(String, PathBuf, bool)>,
) -> Result<Vec<(String, PathBuf, Option<u64>)>, StorageError> {
    let mut files = Vec::new();
    let mut queue: VecDeque<(String, PathBuf, bool)> = sources.into_iter().collect();
    while let Some((remote, local, is_dir)) = queue.pop_front() {
        if !is_dir {
            files.push((remote, local, None));
            continue;
        }
        tokio::fs::create_dir_all(&local).await?;
        let mut cursor: Option<String> = None;
        loop {
            let page = backend.list_page(&remote, cursor.as_deref()).await?;
            for entry in page.entries {
                let child_local = local.join(&entry.name);
                queue.push_back((entry.path, child_local, entry.is_dir));
            }
            match page.next_cursor {
                Some(tok) => cursor = Some(tok),
                None => break,
            }
        }
    }
    Ok(files)
}

async fn spawn_upload_batch(
    backend: SessionBackend,
    sem: Arc<Semaphore>,
    cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
    event_tx: Sender<FileSessionEvent>,
    local_paths: Vec<PathBuf>,
    remote_dir: String,
) {
    let items = collect_local_upload_items(&backend, local_paths, &remote_dir).await;
    let mut handles = Vec::with_capacity(items.len());
    for (local, remote, total_bytes) in items {
        let backend = backend.clone();
        let sem = Arc::clone(&sem);
        let cancels = Arc::clone(&cancels);
        let event_tx = event_tx.clone();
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
            let label = local
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| remote.clone());
            let src_display = local.to_string_lossy().into_owned();
            let make_prog = |done: u64, total: Option<u64>, state: TransferState| TransferProgress {
                id: transfer_id,
                kind: TransferKind::Upload,
                label: label.clone(),
                source: src_display.clone(),
                destination: remote.clone(),
                transferred_bytes: done,
                total_bytes: total.or(total_bytes),
                state,
            };
            let _ = event_tx
                .send(FileSessionEvent::Transfer(make_prog(
                    0,
                    total_bytes,
                    TransferState::Running,
                )))
                .await;
            let res = backend
                .upload_file_with_progress(&local, &remote, &cancel, &|done, total| {
                    let _ = event_tx.try_send(FileSessionEvent::Transfer(make_prog(
                        done,
                        total,
                        TransferState::Running,
                    )));
                })
                .await;
            if let Ok(mut map) = cancels.lock() {
                map.remove(&transfer_id);
            }
            match res {
                Ok(written) => {
                    let _ = event_tx
                        .send(FileSessionEvent::Transfer(make_prog(
                            written,
                            Some(written),
                            TransferState::Completed,
                        )))
                        .await;
                    let _ = event_tx
                        .send(FileSessionEvent::Status(format!("Uploaded {label}")))
                        .await;
                    true
                }
                Err(err) => {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = event_tx
                            .send(FileSessionEvent::Transfer(make_prog(
                                0,
                                total_bytes,
                                TransferState::Cancelled,
                            )))
                            .await;
                    } else {
                        let msg = err.to_string();
                        let _ = event_tx
                            .send(FileSessionEvent::Transfer(make_prog(
                                0,
                                total_bytes,
                                TransferState::Failed(msg.clone()),
                            )))
                            .await;
                        let _ = event_tx
                            .send(FileSessionEvent::Error(format!(
                                "Upload {label} failed: {msg}"
                            )))
                            .await;
                    }
                    false
                }
            }
        }));
    }

    for handle in handles {
        let _ = handle.await;
    }
    if let Ok(page) = backend.list_page(&remote_dir, None).await {
        let _ = event_tx
            .send(FileSessionEvent::Listed {
                path: remote_dir,
                entries: page.entries,
                next_cursor: page.next_cursor,
            })
            .await;
    }
}

async fn spawn_download_batch(
    backend: SessionBackend,
    sem: Arc<Semaphore>,
    cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
    event_tx: Sender<FileSessionEvent>,
    sources: Vec<(String, PathBuf, bool)>,
) {
    let items = match collect_backend_download_items(&backend, sources).await {
        Ok(items) => items,
        Err(err) => {
            let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
            return;
        }
    };
    for (remote, local, total_hint) in items {
        let backend = backend.clone();
        let sem = Arc::clone(&sem);
        let cancels = Arc::clone(&cancels);
        let event_tx = event_tx.clone();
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
            let label = local
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| remote.clone());
            let dst_display = local.to_string_lossy().into_owned();
            let make_prog = |done: u64, total: Option<u64>, state: TransferState| TransferProgress {
                id: transfer_id,
                kind: TransferKind::Download,
                label: label.clone(),
                source: remote.clone(),
                destination: dst_display.clone(),
                transferred_bytes: done,
                total_bytes: total.or(total_hint),
                state,
            };
            let _ = event_tx
                .send(FileSessionEvent::Transfer(make_prog(
                    0,
                    total_hint,
                    TransferState::Running,
                )))
                .await;
            let res = backend
                .download_file_with_progress(&remote, &local, &cancel, &|done, total| {
                    let _ = event_tx.try_send(FileSessionEvent::Transfer(make_prog(
                        done,
                        total,
                        TransferState::Running,
                    )));
                })
                .await;
            if let Ok(mut map) = cancels.lock() {
                map.remove(&transfer_id);
            }
            match res {
                Ok(bytes) => {
                    let _ = event_tx
                        .send(FileSessionEvent::Transfer(make_prog(
                            bytes,
                            Some(bytes),
                            TransferState::Completed,
                        )))
                        .await;
                    let _ = event_tx
                        .send(FileSessionEvent::Status(format!(
                            "Downloaded {} ({bytes} B)",
                            local.display()
                        )))
                        .await;
                }
                Err(err) => {
                    if cancel.load(Ordering::Relaxed) {
                        let _ = event_tx
                            .send(FileSessionEvent::Transfer(make_prog(
                                0,
                                total_hint,
                                TransferState::Cancelled,
                            )))
                            .await;
                    } else {
                        let msg = err.to_string();
                        let _ = event_tx
                            .send(FileSessionEvent::Transfer(make_prog(
                                0,
                                total_hint,
                                TransferState::Failed(msg.clone()),
                            )))
                            .await;
                        let _ = event_tx
                            .send(FileSessionEvent::Error(format!(
                                "Download {label} failed: {msg}"
                            )))
                            .await;
                    }
                }
            }
        });
    }
}

async fn run_provider_loop(
    protocol: FileProtocol,
    backend: SessionBackend,
    initial_path: String,
    cmd_rx: Receiver<ProviderCommand>,
    event_tx: Sender<FileSessionEvent>,
    cancels: Arc<Mutex<HashMap<u64, Arc<AtomicBool>>>>,
) {
    let transfer_sem = Arc::new(Semaphore::new(MAX_CONCURRENT_TRANSFERS));
    let _ = event_tx
        .send(FileSessionEvent::Connecting(format!(
            "Connecting {}...",
            protocol.display_name()
        )))
        .await;

    match backend.list_page(&initial_path, None).await {
        Ok(page) => {
            if event_tx
                .send(FileSessionEvent::Ready {
                    protocol,
                    path: initial_path,
                    entries: page.entries,
                    next_cursor: page.next_cursor,
                    shared_ssh: false,
                })
                .await
                .is_err()
            {
                return;
            }
        }
        Err(err) => {
            let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
            return;
        }
    }

    while let Ok(cmd) = cmd_rx.recv().await {
        match cmd {
            ProviderCommand::Close => {
                let _ = event_tx.send(FileSessionEvent::Disconnected).await;
                break;
            }
            ProviderCommand::List { path } => match backend.list_page(&path, None).await {
                Ok(page) => {
                    let _ = event_tx
                        .send(FileSessionEvent::Listed {
                            path,
                            entries: page.entries,
                            next_cursor: page.next_cursor,
                        })
                        .await;
                }
                Err(err) => {
                    let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                }
            },
            ProviderCommand::LoadMore { path, cursor } => {
                match backend.list_page(&path, Some(&cursor)).await {
                    Ok(page) => {
                        let _ = event_tx
                            .send(FileSessionEvent::PageAppended {
                                path,
                                entries: page.entries,
                                next_cursor: page.next_cursor,
                            })
                            .await;
                    }
                    Err(err) => {
                        let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                    }
                }
            }
            ProviderCommand::Preview { path, max_bytes } => {
                match backend.read_bytes(&path, max_bytes.saturating_add(1)).await {
                    Ok(mut bytes) => {
                        let truncated = bytes.len() > max_bytes;
                        if truncated {
                            bytes.truncate(max_bytes);
                        }
                        let _ = event_tx
                            .send(FileSessionEvent::PreviewReady {
                                path,
                                bytes,
                                truncated,
                            })
                            .await;
                    }
                    Err(err) => {
                        let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                    }
                }
            }
            ProviderCommand::WriteFile {
                path,
                bytes,
                parent_dir,
            } => {
                let size = bytes.len() as u64;
                match backend.write_bytes(&path, &bytes).await {
                    Ok(()) => {
                        let _ = event_tx
                            .send(FileSessionEvent::Saved {
                                path: path.clone(),
                                size,
                            })
                            .await;
                        if let Ok(page) = backend.list_page(&parent_dir, None).await {
                            let _ = event_tx
                                .send(FileSessionEvent::Listed {
                                    path: parent_dir,
                                    entries: page.entries,
                                    next_cursor: page.next_cursor,
                                })
                                .await;
                        }
                    }
                    Err(err) => {
                        let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                    }
                }
            }
            ProviderCommand::FetchMetadata { path } => match backend.head_metadata(&path).await {
                Ok(metadata) => {
                    let _ = event_tx
                        .send(FileSessionEvent::MetadataReady { path, metadata })
                        .await;
                }
                Err(err) => {
                    let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                }
            },
            ProviderCommand::Presign { path, expires_secs } => {
                match backend.presign_get_url(&path, expires_secs) {
                    Ok(url) => {
                        let _ = event_tx
                            .send(FileSessionEvent::PresignedUrlReady {
                                path,
                                url,
                                expires_secs,
                            })
                            .await;
                    }
                    Err(err) => {
                        let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                    }
                }
            }
            ProviderCommand::Upload {
                local_paths,
                remote_dir,
            } => {
                tokio::spawn(spawn_upload_batch(
                    backend.clone(),
                    Arc::clone(&transfer_sem),
                    Arc::clone(&cancels),
                    event_tx.clone(),
                    local_paths,
                    remote_dir,
                ));
            }
            ProviderCommand::Download {
                remote_path,
                local_path,
                is_dir,
            } => {
                tokio::spawn(spawn_download_batch(
                    backend.clone(),
                    Arc::clone(&transfer_sem),
                    Arc::clone(&cancels),
                    event_tx.clone(),
                    vec![(remote_path, local_path, is_dir)],
                ));
            }
            ProviderCommand::DownloadMany { entries, local_dir } => {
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
                tokio::spawn(spawn_download_batch(
                    backend.clone(),
                    Arc::clone(&transfer_sem),
                    Arc::clone(&cancels),
                    event_tx.clone(),
                    sources,
                ));
            }
            ProviderCommand::Mkdir { path, parent_dir } => match backend.mkdir(&path).await {
                Ok(()) => {
                    if let Ok(page) = backend.list_page(&parent_dir, None).await {
                        let _ = event_tx
                            .send(FileSessionEvent::Listed {
                                path: parent_dir,
                                entries: page.entries,
                                next_cursor: page.next_cursor,
                            })
                            .await;
                    }
                }
                Err(err) => {
                    let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                }
            },
            ProviderCommand::Rename {
                from,
                to,
                parent_dir,
            } => match backend.rename(&from, &to).await {
                Ok(()) => {
                    if let Ok(page) = backend.list_page(&parent_dir, None).await {
                        let _ = event_tx
                            .send(FileSessionEvent::Listed {
                                path: parent_dir,
                                entries: page.entries,
                                next_cursor: page.next_cursor,
                            })
                            .await;
                    }
                }
                Err(err) => {
                    let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                }
            },
            ProviderCommand::Remove {
                path,
                is_dir,
                parent_dir,
            } => match backend.delete(&path, is_dir).await {
                Ok(()) => {
                    if let Ok(page) = backend.list_page(&parent_dir, None).await {
                        let _ = event_tx
                            .send(FileSessionEvent::Listed {
                                path: parent_dir,
                                entries: page.entries,
                                next_cursor: page.next_cursor,
                            })
                            .await;
                    }
                }
                Err(err) => {
                    let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                }
            },
            ProviderCommand::RemoveMany { items, parent_dir } => {
                let mut removed = 0usize;
                for (path, is_dir) in items {
                    match backend.delete(&path, is_dir).await {
                        Ok(()) => removed += 1,
                        Err(err) => {
                            let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                        }
                    }
                }
                let _ = event_tx
                    .send(FileSessionEvent::Status(format!("Deleted {removed} item(s)")))
                    .await;
                if let Ok(page) = backend.list_page(&parent_dir, None).await {
                    let _ = event_tx
                        .send(FileSessionEvent::Listed {
                            path: parent_dir,
                            entries: page.entries,
                            next_cursor: page.next_cursor,
                        })
                        .await;
                }
            }
        }
    }
}

async fn forward_sftp_events(rx: Receiver<SftpEvent>, tx: Sender<FileSessionEvent>) {
    while let Ok(ev) = rx.recv().await {
        let mapped = match ev {
            SftpEvent::Connecting(msg) => FileSessionEvent::Connecting(msg),
            SftpEvent::Prompt(p) => FileSessionEvent::Prompt(p),
            SftpEvent::Ready {
                path,
                entries,
                shared,
            } => FileSessionEvent::Ready {
                protocol: FileProtocol::Sftp,
                path,
                entries,
                next_cursor: None,
                shared_ssh: shared,
            },
            SftpEvent::Listed { path, entries } | SftpEvent::Refreshed { path, entries } => {
                FileSessionEvent::Listed {
                    path,
                    entries,
                    next_cursor: None,
                }
            }
            SftpEvent::PreviewReady {
                path,
                bytes,
                truncated,
            } => FileSessionEvent::PreviewReady {
                path,
                bytes,
                truncated,
            },
            SftpEvent::Saved { path, size } => FileSessionEvent::Saved { path, size },
            SftpEvent::Transfer(prog) => FileSessionEvent::Transfer(prog),
            SftpEvent::Status(s) => FileSessionEvent::Status(s),
            SftpEvent::Error(e) => FileSessionEvent::Error(e),
            SftpEvent::Disconnected => FileSessionEvent::Disconnected,
        };
        if tx.send(mapped).await.is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn session_client_lists_previews_mkdirs_renames_and_deletes_local() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("hello.txt");
        std::fs::write(&file, b"hello unified files").unwrap();

        let target = FileSessionTarget::Local {
            id: "local".into(),
            name: "Local".into(),
            initial_dir: dir.path().to_path_buf(),
            read_only: false,
        };
        let handle = Handle::current();
        let (client, rx) = FileSessionClient::connect_on(&handle, target, None);

        let mut initial_entries = Vec::new();
        while let Ok(ev) = rx.recv().await {
            match ev {
                FileSessionEvent::Connecting(_) => {}
                FileSessionEvent::Ready {
                    protocol,
                    path,
                    entries,
                    ..
                } => {
                    assert_eq!(protocol, FileProtocol::Local);
                    assert_eq!(path, dir.path().to_string_lossy());
                    initial_entries = entries;
                    break;
                }
                other => panic!("unexpected initial event: {:?}", std::mem::discriminant(&other)),
            }
        }
        assert_eq!(initial_entries.len(), 1);
        assert_eq!(initial_entries[0].name, "hello.txt");

        client.read_preview(file.to_string_lossy().into_owned(), 5);
        match rx.recv().await.unwrap() {
            FileSessionEvent::PreviewReady {
                bytes, truncated, ..
            } => {
                assert_eq!(bytes, b"hello");
                assert!(truncated);
            }
            _ => panic!("expected PreviewReady"),
        }

        let dir_str = dir.path().to_string_lossy().into_owned();
        client.write_file(
            file.to_string_lossy().into_owned(),
            b"updated file body".to_vec(),
            dir_str.clone(),
        );
        match rx.recv().await.unwrap() {
            FileSessionEvent::Saved { size, .. } => assert_eq!(size, 17),
            _ => panic!("expected Saved"),
        }
        let _ = rx.recv().await.unwrap();

        let sub = velodeck_core::storage::join_storage_path(&dir_str, "docs");
        client.mkdir(sub.clone(), dir_str.clone());
        match rx.recv().await.unwrap() {
            FileSessionEvent::Listed { entries, .. } => {
                assert_eq!(entries.len(), 2);
                assert!(entries.iter().any(|e| e.is_dir && e.name == "docs"));
            }
            _ => panic!("expected Listed after mkdir"),
        }

        client.close();
        let _ = rx.recv().await;
    }
}
