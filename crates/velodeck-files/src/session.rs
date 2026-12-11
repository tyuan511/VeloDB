use std::path::PathBuf;
use std::sync::Arc;

use async_channel::{Receiver, Sender};
use tokio::runtime::Handle;
use velodeck_core::resource::{ObjectStorageConfig, SshResourceConfig};
use velodeck_core::storage::{FileProtocol, FileResourceProvider, StorageEntry};
use velodeck_ssh::sftp::{SftpClient, SftpEvent};
use velodeck_ssh::ssh::{SshControl, SshPrompt};

use crate::{LocalFileProvider, S3FileProvider};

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
        shared_ssh: bool,
    },
    Listed {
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

enum ProviderCommand {
    List {
        path: String,
    },
    Preview {
        path: String,
        max_bytes: usize,
    },
    Upload {
        local_paths: Vec<PathBuf>,
        remote_dir: String,
    },
    Download {
        remote_path: String,
        local_path: PathBuf,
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
    Close,
}

#[derive(Clone)]
pub struct FileSessionClient {
    inner: ClientInner,
}

#[derive(Clone)]
enum ClientInner {
    Provider(Sender<ProviderCommand>),
    Sftp(Arc<SftpClient>),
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
                let provider: Arc<dyn FileResourceProvider> =
                    Arc::new(LocalFileProvider::new(read_only));
                let init_path = initial_dir.to_string_lossy().into_owned();
                rt.spawn(run_provider_loop(
                    FileProtocol::Local,
                    provider,
                    init_path,
                    cmd_rx,
                    event_tx,
                ));
                (
                    Self {
                        inner: ClientInner::Provider(cmd_tx),
                    },
                    event_rx,
                )
            }
            FileSessionTarget::S3 { store } => {
                let (cmd_tx, cmd_rx) = async_channel::unbounded();
                match S3FileProvider::new(*store) {
                    Ok(s3) => {
                        let init_path = s3.initial_path();
                        let provider: Arc<dyn FileResourceProvider> = Arc::new(s3);
                        rt.spawn(run_provider_loop(
                            FileProtocol::S3,
                            provider,
                            init_path,
                            cmd_rx,
                            event_tx,
                        ));
                    }
                    Err(err) => {
                        let _ = event_tx.try_send(FileSessionEvent::Error(err.to_string()));
                    }
                }
                (
                    Self {
                        inner: ClientInner::Provider(cmd_tx),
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
            ClientInner::Provider(tx) => {
                let _ = tx.try_send(ProviderCommand::List { path });
            }
            ClientInner::Sftp(sftp) => sftp.list_dir(path),
        }
    }

    pub fn read_preview(&self, path: impl Into<String>, max_bytes: usize) {
        let path = path.into();
        match &self.inner {
            ClientInner::Provider(tx) => {
                let _ = tx.try_send(ProviderCommand::Preview { path, max_bytes });
            }
            ClientInner::Sftp(sftp) => sftp.read_preview(path, max_bytes),
        }
    }

    pub fn upload_files(&self, local_paths: Vec<PathBuf>, remote_dir: impl Into<String>) {
        let remote_dir = remote_dir.into();
        match &self.inner {
            ClientInner::Provider(tx) => {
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
            ClientInner::Provider(tx) => {
                let _ = tx.try_send(ProviderCommand::Download {
                    remote_path,
                    local_path,
                });
            }
            ClientInner::Sftp(sftp) => sftp.download(remote_path, local_path),
        }
    }

    pub fn mkdir(&self, path: impl Into<String>, parent_dir: impl Into<String>) {
        let path = path.into();
        let parent_dir = parent_dir.into();
        match &self.inner {
            ClientInner::Provider(tx) => {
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
            ClientInner::Provider(tx) => {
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
            ClientInner::Provider(tx) => {
                let _ = tx.try_send(ProviderCommand::Remove {
                    path,
                    is_dir,
                    parent_dir,
                });
            }
            ClientInner::Sftp(sftp) => sftp.remove(path, is_dir),
        }
    }

    pub fn close(&self) {
        match &self.inner {
            ClientInner::Provider(tx) => {
                let _ = tx.try_send(ProviderCommand::Close);
            }
            ClientInner::Sftp(sftp) => sftp.close(),
        }
    }
}

async fn run_provider_loop(
    protocol: FileProtocol,
    provider: Arc<dyn FileResourceProvider>,
    initial_path: String,
    cmd_rx: Receiver<ProviderCommand>,
    event_tx: Sender<FileSessionEvent>,
) {
    let _ = event_tx
        .send(FileSessionEvent::Connecting(format!(
            "Connecting {}...",
            protocol.display_name()
        )))
        .await;

    match provider.list(&initial_path).await {
        Ok(entries) => {
            if event_tx
                .send(FileSessionEvent::Ready {
                    protocol,
                    path: initial_path,
                    entries,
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
            ProviderCommand::List { path } => match provider.list(&path).await {
                Ok(entries) => {
                    let _ = event_tx
                        .send(FileSessionEvent::Listed { path, entries })
                        .await;
                }
                Err(err) => {
                    let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                }
            },
            ProviderCommand::Preview { path, max_bytes } => {
                match provider.read_bytes(&path, max_bytes.saturating_add(1)).await {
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
            ProviderCommand::Upload {
                local_paths,
                remote_dir,
            } => {
                let mut uploaded = 0usize;
                for local in local_paths {
                    let Some(name) = local.file_name().map(|n| n.to_string_lossy().into_owned())
                    else {
                        continue;
                    };
                    let remote = velodeck_core::storage::join_storage_path(&remote_dir, &name);
                    match provider.upload_from_file(&local, &remote).await {
                        Ok(_) => uploaded += 1,
                        Err(err) => {
                            let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                        }
                    }
                }
                let _ = event_tx
                    .send(FileSessionEvent::Status(format!(
                        "Uploaded {uploaded} file(s)"
                    )))
                    .await;
                if let Ok(entries) = provider.list(&remote_dir).await {
                    let _ = event_tx
                        .send(FileSessionEvent::Listed {
                            path: remote_dir,
                            entries,
                        })
                        .await;
                }
            }
            ProviderCommand::Download {
                remote_path,
                local_path,
            } => match provider.download_to_file(&remote_path, &local_path).await {
                Ok(bytes) => {
                    let _ = event_tx
                        .send(FileSessionEvent::Status(format!(
                            "Downloaded {} ({bytes} B)",
                            local_path.display()
                        )))
                        .await;
                }
                Err(err) => {
                    let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                }
            },
            ProviderCommand::Mkdir { path, parent_dir } => match provider.mkdir(&path).await {
                Ok(()) => {
                    if let Ok(entries) = provider.list(&parent_dir).await {
                        let _ = event_tx
                            .send(FileSessionEvent::Listed {
                                path: parent_dir,
                                entries,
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
            } => match provider.rename(&from, &to).await {
                Ok(()) => {
                    if let Ok(entries) = provider.list(&parent_dir).await {
                        let _ = event_tx
                            .send(FileSessionEvent::Listed {
                                path: parent_dir,
                                entries,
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
            } => match provider.delete(&path, is_dir).await {
                Ok(()) => {
                    if let Ok(entries) = provider.list(&parent_dir).await {
                        let _ = event_tx
                            .send(FileSessionEvent::Listed {
                                path: parent_dir,
                                entries,
                            })
                            .await;
                    }
                }
                Err(err) => {
                    let _ = event_tx.send(FileSessionEvent::Error(err.to_string())).await;
                }
            },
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
                shared_ssh: shared,
            },
            SftpEvent::Listed { path, entries } | SftpEvent::Refreshed { path, entries } => {
                FileSessionEvent::Listed { path, entries }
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
