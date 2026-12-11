use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use async_channel::Sender;
use velodeck_core::storage::{
    join_storage_path, FileResourceProvider, StorageError, TransferKind, TransferProgress,
    TransferState,
};
use velodeck_ssh::sftp::OwnedSftpProvider;
use velodeck_ssh::ssh::SshControl;

use crate::{FileSessionTarget, LocalFileProvider, S3FileProvider};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

struct OpenedProvider {
    provider: Arc<dyn FileResourceProvider>,
    sftp: Option<OwnedSftpProvider>,
    is_local: bool,
}

impl OpenedProvider {
    async fn open(
        target: FileSessionTarget,
        reusable_ssh: Option<SshControl>,
    ) -> Result<Self, StorageError> {
        match target {
            FileSessionTarget::Local { read_only, .. } => Ok(Self {
                provider: Arc::new(LocalFileProvider::new(read_only)),
                sftp: None,
                is_local: true,
            }),
            FileSessionTarget::S3 { store } => Ok(Self {
                provider: Arc::new(S3FileProvider::new(*store)?),
                sftp: None,
                is_local: false,
            }),
            FileSessionTarget::Sftp { host, all_hosts } => {
                let owned = OwnedSftpProvider::connect(&host, &all_hosts, reusable_ssh).await?;
                let session = Arc::clone(owned.provider.session());
                let provider = Arc::new(velodeck_ssh::sftp::SftpFileProvider::new(
                    session,
                    host.read_only,
                ));
                Ok(Self {
                    provider,
                    sftp: Some(owned),
                    is_local: false,
                })
            }
        }
    }

    async fn close(self) {
        drop(self.provider);
        if let Some(sftp) = self.sftp {
            sftp.close().await;
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub async fn copy_entries_between_targets(
    src_target: FileSessionTarget,
    src_ssh: Option<SshControl>,
    items: Vec<(String, bool)>,
    dst_target: FileSessionTarget,
    dst_ssh: Option<SshControl>,
    dst_dir: String,
    transfer_id: u64,
    cancel: Arc<AtomicBool>,
    progress_tx: Sender<TransferProgress>,
) -> Result<usize, StorageError> {
    if dst_target.read_only() {
        return Err(StorageError::ReadOnly);
    }

    let label = if items.len() == 1 {
        items[0]
            .0
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .unwrap_or("copy")
            .to_owned()
    } else {
        format!("{} items", items.len())
    };
    let src_label = format!("{} → {}", src_target.title(), dst_target.title());
    let make_prog = |done: u64, total: Option<u64>, state: TransferState| TransferProgress {
        id: transfer_id,
        kind: TransferKind::Copy,
        label: label.clone(),
        source: src_label.clone(),
        destination: dst_dir.clone(),
        transferred_bytes: done,
        total_bytes: total,
        state,
    };

    let _ = progress_tx
        .send(make_prog(0, None, TransferState::Running))
        .await;

    let src = match OpenedProvider::open(src_target, src_ssh).await {
        Ok(p) => p,
        Err(err) => {
            let _ = progress_tx
                .send(make_prog(0, None, TransferState::Failed(err.to_string())))
                .await;
            return Err(err);
        }
    };
    let dst = match OpenedProvider::open(dst_target, dst_ssh).await {
        Ok(p) => p,
        Err(err) => {
            src.close().await;
            let _ = progress_tx
                .send(make_prog(0, None, TransferState::Failed(err.to_string())))
                .await;
            return Err(err);
        }
    };

    let res = copy_with_providers(&src, &dst, &items, &dst_dir, transfer_id, &cancel, &progress_tx, &make_prog).await;
    src.close().await;
    dst.close().await;

    match &res {
        Ok(_) => {}
        Err(err) => {
            let state = if cancel.load(Ordering::Relaxed) {
                TransferState::Cancelled
            } else {
                TransferState::Failed(err.to_string())
            };
            let _ = progress_tx.send(make_prog(0, None, state)).await;
        }
    }
    res
}

#[allow(clippy::too_many_arguments)]
async fn copy_with_providers(
    src: &OpenedProvider,
    dst: &OpenedProvider,
    items: &[(String, bool)],
    dst_dir: &str,
    transfer_id: u64,
    cancel: &AtomicBool,
    progress_tx: &Sender<TransferProgress>,
    make_prog: &(dyn Fn(u64, Option<u64>, TransferState) -> TransferProgress + Send + Sync),
) -> Result<usize, StorageError> {
    let mut file_tasks: Vec<(String, String, u64)> = Vec::new();
    let mut queue: VecDeque<(String, String, bool, u64)> = VecDeque::new();
    for (path, is_dir) in items {
        let base_name = path
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|s| !s.is_empty())
            .unwrap_or("item");
        let dst_path = join_storage_path(dst_dir, base_name);
        queue.push_back((path.clone(), dst_path, *is_dir, 0));
    }

    while let Some((src_path, dst_path, is_dir, size_hint)) = queue.pop_front() {
        if cancel.load(Ordering::Relaxed) {
            return Err(StorageError::Io("Transfer cancelled".to_owned()));
        }
        if !is_dir {
            file_tasks.push((src_path, dst_path, size_hint));
            continue;
        }
        dst.provider.mkdir(&dst_path).await?;
        let children = src.provider.list(&src_path).await?;
        for child in children {
            let child_dst = join_storage_path(&dst_path, &child.name);
            queue.push_back((child.path, child_dst, child.is_dir, child.size));
        }
    }

    let known_total: u64 = file_tasks.iter().map(|(_, _, s)| *s).sum();
    let total_opt = if known_total > 0 {
        Some(known_total)
    } else {
        None
    };

    let mut done_bytes = 0u64;
    let mut copied_files = 0usize;

    for (src_file, dst_file, _) in file_tasks {
        if cancel.load(Ordering::Relaxed) {
            return Err(StorageError::Io("Transfer cancelled".to_owned()));
        }
        let _ = progress_tx
            .send(make_prog(done_bytes, total_opt, TransferState::Running))
            .await;

        let written = if src.is_local {
            dst.provider
                .upload_from_file(Path::new(&src_file), &dst_file)
                .await?
        } else if dst.is_local {
            src.provider
                .download_to_file(&src_file, Path::new(&dst_file))
                .await?
        } else {
            let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let tmp_path = std::env::temp_dir().join(format!(
                "velodeck-copy-{}-{transfer_id}-{seq}.tmp",
                std::process::id()
            ));
            let dl_res = src.provider.download_to_file(&src_file, &tmp_path).await;
            let upload_res = match dl_res {
                Ok(_) => dst.provider.upload_from_file(&tmp_path, &dst_file).await,
                Err(err) => Err(err),
            };
            let _ = tokio::fs::remove_file(&tmp_path).await;
            upload_res?
        };

        done_bytes += written;
        copied_files += 1;
        let _ = progress_tx
            .send(make_prog(done_bytes, total_opt, TransferState::Running))
            .await;
    }

    let _ = progress_tx
        .send(make_prog(
            done_bytes,
            Some(done_bytes),
            TransferState::Completed,
        ))
        .await;

    Ok(copied_files)
}

pub async fn upload_local_file_to_target(
    local_path: &Path,
    dst_target: FileSessionTarget,
    dst_ssh: Option<SshControl>,
    remote_path: &str,
) -> Result<u64, StorageError> {
    if dst_target.read_only() {
        return Err(StorageError::ReadOnly);
    }
    let opened = OpenedProvider::open(dst_target, dst_ssh).await?;
    let res = opened.provider.upload_from_file(local_path, remote_path).await;
    opened.close().await;
    res
}

pub async fn download_remote_file_to_local(
    src_target: FileSessionTarget,
    src_ssh: Option<SshControl>,
    remote_path: &str,
    local_path: &Path,
) -> Result<u64, StorageError> {
    if let Some(parent) = local_path.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let opened = OpenedProvider::open(src_target, src_ssh).await?;
    let res = opened
        .provider
        .download_to_file(remote_path, local_path)
        .await;
    opened.close().await;
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn copies_nested_directories_between_local_targets_and_supports_cancel() {
        let src_root = tempfile::tempdir().unwrap();
        let dst_root = tempfile::tempdir().unwrap();

        let sub = src_root.path().join("bundle");
        std::fs::create_dir_all(sub.join("nested")).unwrap();
        std::fs::write(sub.join("a.txt"), b"alpha").unwrap();
        std::fs::write(sub.join("nested").join("b.txt"), b"bravo").unwrap();

        let src_target = FileSessionTarget::Local {
            id: "src".into(),
            name: "Src".into(),
            initial_dir: src_root.path().to_path_buf(),
            read_only: false,
        };
        let dst_target = FileSessionTarget::Local {
            id: "dst".into(),
            name: "Dst".into(),
            initial_dir: dst_root.path().to_path_buf(),
            read_only: false,
        };

        let (tx, rx) = async_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let count = copy_entries_between_targets(
            src_target.clone(),
            None,
            vec![(sub.to_string_lossy().into_owned(), true)],
            dst_target.clone(),
            None,
            dst_root.path().to_string_lossy().into_owned(),
            1,
            cancel,
            tx,
        )
        .await
        .unwrap();

        assert_eq!(count, 2);
        assert_eq!(
            std::fs::read(dst_root.path().join("bundle").join("a.txt")).unwrap(),
            b"alpha"
        );
        assert_eq!(
            std::fs::read(dst_root.path().join("bundle").join("nested").join("b.txt")).unwrap(),
            b"bravo"
        );

        let mut saw_completed = false;
        while let Ok(p) = rx.try_recv() {
            if p.state == TransferState::Completed {
                saw_completed = true;
            }
        }
        assert!(saw_completed);

        let (tx2, rx2) = async_channel::unbounded();
        let cancel_now = Arc::new(AtomicBool::new(true));
        let err = copy_entries_between_targets(
            src_target,
            None,
            vec![(sub.join("a.txt").to_string_lossy().into_owned(), false)],
            dst_target,
            None,
            dst_root.path().to_string_lossy().into_owned(),
            2,
            cancel_now,
            tx2,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("cancelled"));
        let mut saw_cancelled = false;
        while let Ok(p) = rx2.try_recv() {
            if p.state == TransferState::Cancelled {
                saw_cancelled = true;
            }
        }
        assert!(saw_cancelled);
    }

    #[tokio::test]
    async fn single_file_upload_and_download_helpers_work_and_guard_read_only() {
        let src_dir = tempfile::tempdir().unwrap();
        let remote_dir = tempfile::tempdir().unwrap();
        let dl_dir = tempfile::tempdir().unwrap();

        let local_src = src_dir.path().join("export.csv");
        std::fs::write(&local_src, b"id,name\n1,alice\n").unwrap();

        let rw_target = FileSessionTarget::Local {
            id: "rw".into(),
            name: "RW".into(),
            initial_dir: remote_dir.path().to_path_buf(),
            read_only: false,
        };
        let mut ro_target = rw_target.clone();
        if let FileSessionTarget::Local { ref mut read_only, .. } = ro_target {
            *read_only = true;
        }

        let ro_dest = remote_dir.path().join("blocked.csv");
        let ro_err = upload_local_file_to_target(
            &local_src,
            ro_target,
            None,
            &ro_dest.to_string_lossy(),
        )
        .await
        .unwrap_err();
        assert!(matches!(ro_err, StorageError::ReadOnly));

        let rw_dest = remote_dir.path().join("uploaded.csv");
        let up_bytes = upload_local_file_to_target(
            &local_src,
            rw_target.clone(),
            None,
            &rw_dest.to_string_lossy(),
        )
        .await
        .unwrap();
        assert_eq!(up_bytes, 16);

        let local_dl = dl_dir.path().join("sub").join("fetched.csv");
        let dl_bytes = download_remote_file_to_local(
            rw_target,
            None,
            &rw_dest.to_string_lossy(),
            &local_dl,
        )
        .await
        .unwrap();
        assert_eq!(dl_bytes, 16);
        assert_eq!(std::fs::read(&local_dl).unwrap(), b"id,name\n1,alice\n");
    }
}
