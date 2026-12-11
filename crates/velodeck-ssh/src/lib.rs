pub mod sftp;
pub mod ssh;
pub mod tunnel;

use std::sync::OnceLock;
use tokio::runtime::{Handle, Runtime};

static EXTERNAL_RUNTIME: OnceLock<Handle> = OnceLock::new();
static FALLBACK_RUNTIME: OnceLock<Runtime> = OnceLock::new();

/// Registers the application's shared Tokio runtime handle.
/// Safe to call once on startup; repeated calls with the same runtime are no-ops.
pub fn init_runtime(handle: Handle) {
    let _ = EXTERNAL_RUNTIME.set(handle);
}

/// Returns the shared Tokio runtime handle, falling back to a standalone
/// multi-thread runtime in unit tests or headless helpers if `init_runtime` was
/// not called yet.
pub fn runtime_handle() -> Handle {
    if let Some(handle) = EXTERNAL_RUNTIME.get() {
        return handle.clone();
    }
    FALLBACK_RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(4)
                .enable_all()
                .build()
                .expect("failed to build fallback velodeck-ssh tokio runtime")
        })
        .handle()
        .clone()
}
