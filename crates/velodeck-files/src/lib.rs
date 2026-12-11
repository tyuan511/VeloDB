use std::sync::OnceLock;

use tokio::runtime::{Handle, Runtime};

pub mod local;
pub mod s3;
pub mod session;
pub mod transfer;

pub use local::{default_local_dir, LocalFileProvider};
pub use s3::S3FileProvider;
pub use session::{FileSessionClient, FileSessionEvent, FileSessionTarget};
pub use transfer::{
    copy_entries_between_targets, download_remote_file_to_local, upload_local_file_to_target,
};

static EXTERNAL_RUNTIME: OnceLock<Handle> = OnceLock::new();
static FALLBACK_RUNTIME: OnceLock<Runtime> = OnceLock::new();

pub fn init_runtime(handle: Handle) {
    let _ = EXTERNAL_RUNTIME.set(handle);
}

pub fn runtime_handle() -> Handle {
    if let Some(handle) = EXTERNAL_RUNTIME.get() {
        return handle.clone();
    }
    FALLBACK_RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("failed to build fallback velodeck-files tokio runtime")
        })
        .handle()
        .clone()
}
