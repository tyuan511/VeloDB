use gpui::{transparent_black, App, Styled as _, Window, WindowBackgroundAppearance};
use gpui_component::Root;

/// Effective window opacity when Liquid Glass vibrancy is enabled vs disabled.
pub fn effective_opacity(vibrancy: bool, opacity: u8) -> u8 {
    if vibrancy {
        opacity.clamp(50, 100)
    } else {
        100
    }
}

pub fn window_background_appearance(vibrancy: bool, opacity: u8) -> WindowBackgroundAppearance {
    if effective_opacity(vibrancy, opacity) < 100 {
        // Use `Transparent` so GPUI keeps the Metal surface alpha-composited
        // without injecting its legacy `BlurredView`; we apply native macOS
        // WindowServer behind-window optical blur directly via SkyLight below.
        WindowBackgroundAppearance::Transparent
    } else {
        WindowBackgroundAppearance::Opaque
    }
}

#[cfg(target_os = "macos")]
fn set_macos_window_blur_radius(window_number: isize, radius: i32) {
    use std::ffi::c_void;
    use std::sync::OnceLock;

    type CgsMainConnectionIdFn = unsafe extern "C" fn() -> u32;
    type CgsSetWindowBlurFn = unsafe extern "C" fn(u32, u32, i32) -> i32;

    extern "C" {
        fn dlopen(path: *const std::ffi::c_char, mode: i32) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const std::ffi::c_char) -> *mut c_void;
    }

    const RTLD_LAZY: i32 = 0x1;

    static SYMBOLS: OnceLock<Option<(CgsMainConnectionIdFn, CgsSetWindowBlurFn)>> = OnceLock::new();
    let syms = SYMBOLS.get_or_init(|| unsafe {
        let handle = dlopen(
            c"/System/Library/PrivateFrameworks/SkyLight.framework/SkyLight".as_ptr(),
            RTLD_LAZY,
        );
        if handle.is_null() {
            return None;
        }
        let cid_ptr = dlsym(handle, c"CGSMainConnectionID".as_ptr());
        let blur_ptr = dlsym(handle, c"CGSSetWindowBackgroundBlurRadius".as_ptr());
        if cid_ptr.is_null() || blur_ptr.is_null() {
            return None;
        }
        Some((
            std::mem::transmute::<*mut c_void, CgsMainConnectionIdFn>(cid_ptr),
            std::mem::transmute::<*mut c_void, CgsSetWindowBlurFn>(blur_ptr),
        ))
    });

    if let Some((get_cid, set_blur)) = syms {
        if window_number > 0 {
            unsafe {
                let cid = get_cid();
                let _ = set_blur(cid, window_number as u32, radius);
            }
        }
    }
}

#[cfg(target_os = "macos")]
fn sync_macos_window_vibrancy(window: &Window, opacity: u8, forced_dark: Option<bool>) {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    let Some(native) = view.window() else {
        return;
    };

    // Match the native window's NSAppearance to VeloDB's active theme override
    // (`None` restores `nil` so the window tracks macOS system appearance live).
    unsafe {
        let win_obj: &AnyObject = &native;
        match forced_dark {
            Some(dark) => {
                if let (Some(ns_string_cls), Some(ns_appearance_cls)) = (
                    AnyClass::get(c"NSString"),
                    AnyClass::get(c"NSAppearance"),
                ) {
                    let name_cstr = if dark {
                        c"NSAppearanceNameDarkAqua"
                    } else {
                        c"NSAppearanceNameAqua"
                    };
                    let name: *mut AnyObject =
                        msg_send![ns_string_cls, stringWithUTF8String: name_cstr.as_ptr()];
                    let appearance: *mut AnyObject = if !name.is_null() {
                        msg_send![ns_appearance_cls, appearanceNamed: name]
                    } else {
                        std::ptr::null_mut()
                    };
                    if !appearance.is_null() {
                        let _: () = msg_send![win_obj, setAppearance: appearance];
                    }
                }
            }
            None => {
                let nil: *mut AnyObject = std::ptr::null_mut();
                let _: () = msg_send![win_obj, setAppearance: nil];
            }
        }
    }

    // Apply pure behind-window Gaussian glass blur via macOS WindowServer
    // (same mechanism used by Portus/Ghostty/Alacritty/Kitty), smoothly ramping
    // blur radius from 100% -> 84% so opacity adjustments never pop harshly.
    let win_obj: &AnyObject = &native;
    let window_number: isize = unsafe { msg_send![win_obj, windowNumber] };
    let blur_radius = if opacity >= 100 {
        0
    } else {
        let delta = i32::from(100u8.saturating_sub(opacity.clamp(50, 100)));
        ((delta * 38) / 16).clamp(1, 44)
    };
    set_macos_window_blur_radius(window_number, blur_radius);
}

#[cfg(not(target_os = "macos"))]
fn sync_macos_window_vibrancy(_window: &Window, _opacity: u8, _forced_dark: Option<bool>) {}

/// Applies GPUI `WindowBackgroundAppearance`, macOS `NSAppearance`, and
/// WindowServer behind-window Gaussian blur without leasing `Root`.
pub fn apply_window_surface(
    window: &Window,
    vibrancy: bool,
    opacity: u8,
    forced_dark: Option<bool>,
) {
    let eff_opacity = effective_opacity(vibrancy, opacity);
    window.set_background_appearance(window_background_appearance(vibrancy, eff_opacity));
    sync_macos_window_vibrancy(window, eff_opacity, forced_dark);
}

/// Synchronizes GPUI's Root backdrop, WindowBackgroundAppearance, macOS
/// NSAppearance, and WindowServer behind-window Gaussian blur safely from any
/// callback (deferring `Root` style clearing to avoid re-entrant entity leases).
pub fn apply_window_style(
    window: &Window,
    vibrancy: bool,
    opacity: u8,
    forced_dark: Option<bool>,
    cx: &mut App,
) {
    apply_window_surface(window, vibrancy, opacity, forced_dark);
    // `gpui-component`'s Root paints an opaque `theme.tokens.background` unless
    // cleared on `Root`'s own style. Defer clearing so callers already inside a
    // `Root` update never hit a double-lease panic.
    window.defer(cx, |window, cx| {
        if let Some(Some(root)) = window.root::<Root>() {
            root.update(cx, |root, cx| {
                root.style().background = Some(transparent_black().into());
                cx.notify();
            });
        }
    });
}

/// Returns whether VeloDB is currently the active (foreground) OS application.
#[cfg(target_os = "macos")]
pub fn is_app_active() -> bool {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSApplication;

    let Some(mtm) = MainThreadMarker::new() else {
        return true;
    };
    NSApplication::sharedApplication(mtm).isActive()
}

#[cfg(not(target_os = "macos"))]
pub fn is_app_active() -> bool {
    true
}

/// Requests macOS Dock attention when VeloDB is not currently the active foreground app.
#[cfg(target_os = "macos")]
pub fn request_user_attention() {
    use objc2::{msg_send, runtime::AnyObject, MainThreadMarker};
    use objc2_app_kit::NSApplication;

    const NS_INFORMATIONAL_REQUEST: isize = 10;
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    if !app.isActive() {
        let obj: &AnyObject = &app;
        let _: isize = unsafe { msg_send![obj, requestUserAttention: NS_INFORMATIONAL_REQUEST] };
    }
}

#[cfg(not(target_os = "macos"))]
pub fn request_user_attention() {}

/// Sends a non-blocking macOS desktop notification via `osascript` so it works
/// reliably in both `.app` bundles and `cargo run` dev sessions.
#[cfg(target_os = "macos")]
pub fn send_os_notification_with_sound(title: &str, body: &str, sound: &str) {
    fn escape_applescript(input: &str) -> String {
        input
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace(['\r', '\n'], " ")
    }
    let title = escape_applescript(title.trim());
    let body = escape_applescript(body.trim());
    if body.is_empty() && title.is_empty() {
        return;
    }
    let mut script = if title.is_empty() {
        format!("display notification \"{body}\" with title \"VeloDB\"")
    } else {
        format!("display notification \"{body}\" with title \"{title}\"")
    };
    if !sound.trim().is_empty() {
        script.push_str(&format!(" sound name \"{}\"", escape_applescript(sound)));
    }
    std::thread::spawn(move || {
        let _ = std::process::Command::new("osascript")
            .arg("-e")
            .arg(script)
            .status();
    });
}

#[cfg(not(target_os = "macos"))]
pub fn send_os_notification_with_sound(_title: &str, _body: &str, _sound: &str) {}
