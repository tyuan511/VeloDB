// Modified by Longbridge for gpui-fast.
#![cfg(any(target_os = "macos", target_os = "ios"))]
//! Shared Apple rendering, task dispatch, and system services for GPUI.
//!
//! This crate renders GPUI scenes directly with Metal on Apple platforms. It
//! owns GPU resources, text rendering, Keychain access, and thermal notifications
//! while leaving application lifecycle, windowing, and input to each platform backend.

mod dispatcher;
pub mod display_link;
mod fast;
pub mod keychain;
mod metal_atlas;
pub mod metal_renderer;
pub mod process_info;

#[cfg(feature = "font-kit")]
mod open_type;
#[cfg(feature = "font-kit")]
mod text_system;

use objc2::MainThreadMarker;

pub use dispatcher::{AppleActivity, AppleDispatcher};
#[cfg(feature = "font-kit")]
pub use text_system::AppleTextSystem;

/// Warm thread-safe startup resources while the main thread initializes AppKit.
/// Call from a background thread; falling back to lazy initialization is safe.
#[cfg(all(target_os = "macos", feature = "font-kit"))]
pub fn prewarm_startup() {
    objc2::rc::autoreleasepool(|_| {
        let _ = text_system::system_font_families();
        // Only Apple Silicon has a single GPU. Don't wake a discrete GPU on Intel.
        #[cfg(target_arch = "aarch64")]
        let _ = objc2_metal::MTLCreateSystemDefaultDevice();
    });
}

#[inline]
pub fn main_thread_marker() -> Option<MainThreadMarker> {
    thread_local! {
        static MAIN_THREAD_MARKER: Option<MainThreadMarker> = MainThreadMarker::new();
    }
    MAIN_THREAD_MARKER.with(|marker| *marker)
}

#[cfg(test)]
mod tests {
    use super::main_thread_marker;

    #[test]
    fn main_thread_marker_rejects_background_threads() {
        std::thread::spawn(|| {
            assert_eq!(main_thread_marker(), None);
            assert_eq!(main_thread_marker(), None);
        })
        .join()
        .expect("background thread panicked");
    }
}
