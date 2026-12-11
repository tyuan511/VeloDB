use crate::adapter::DbDriver;
use gpui::{
    div, img, linear_color_stop, linear_gradient, px, rgb, svg, AnyElement, Hsla, Image,
    ImageFormat, IntoElement, ParentElement, Styled, Svg,
};
use std::sync::{Arc, OnceLock};

macro_rules! hgi_svg {
    ($body:expr) => {
        concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="black" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">"#,
            $body,
            r#"</svg>"#
        )
        .as_bytes()
    };
}

/// Returns the static SVG bytes for a Hugeicons (Stroke Rounded) icon by name.
pub fn hgi_bytes(name: &str) -> &'static [u8] {
    match name {
        "search" => hgi_svg!(r#"<circle cx="11" cy="11" r="8"/><path d="M17.5 17.5L22 22"/>"#),
        "arrow-down" => hgi_svg!(r#"<path d="M6 9l6 6 6-6"/>"#),
        "arrow-left" => hgi_svg!(r#"<path d="M15 6l-6 6 6 6"/>"#),
        "arrow-right" => hgi_svg!(r#"<path d="M9 6l6 6-6 6"/>"#),
        "activity" => hgi_svg!(r#"<path d="M22 12h-4l-3 9L9 3l-3 9H2"/>"#),
        "shield-check" => hgi_svg!(
            r#"<path d="M12 2.5L4.5 5.5v6c0 5.2 3.2 8.7 7.5 10 4.3-1.3 7.5-4.8 7.5-10v-6L12 2.5z"/><path d="M9 12l2 2 4-4"/>"#
        ),
        "alert" => hgi_svg!(
            r#"<path d="M12 9v4m0 3.5h.01M10.3 3.9L2.6 17.3A2 2 0 0 0 4.3 20h15.4a2 2 0 0 0 1.7-2.7L13.7 3.9a2 2 0 0 0-3.4 0z"/>"#
        ),
        "plug" => hgi_svg!(r#"<path d="M12 22v-5m-3-9V3m6 5V3M6 8h12v3a6 6 0 0 1-12 0V8z"/>"#),
        "sidebar-left" => hgi_svg!(r#"<rect x="3" y="3" width="18" height="18" rx="3"/><path d="M9 3v18"/>"#),
        "sidebar-right" => hgi_svg!(r#"<rect x="3" y="3" width="18" height="18" rx="3"/><path d="M15 3v18"/>"#),
        "moon" => hgi_svg!(r#"<path d="M21 12.8A9 9 0 1 1 11.2 3a7 7 0 0 0 9.8 9.8z"/>"#),
        "sun" => hgi_svg!(
            r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2m0 16v2M4.9 4.9l1.4 1.4m11.4 11.4l1.4 1.4M2 12h2m16 0h2M4.9 19.1l1.4-1.4m11.4-11.4l1.4-1.4"/>"#
        ),
        "settings" => hgi_svg!(
            r#"<circle cx="12" cy="12" r="3"/><path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09a1.65 1.65 0 0 0-1-1.51 1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09a1.65 1.65 0 0 0 1.51-1 1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33h.08a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82v.08a1.65 1.65 0 0 0 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>"#
        ),
        "refresh" => hgi_svg!(r#"<path d="M21 12a9 9 0 1 1-2.6-6.4L21 8m0-5v5h-5"/>"#),
        "check" => hgi_svg!(r#"<path d="m4.5 12.5 5 5 10-11" stroke-width="3"/>"#),
        "plus" => hgi_svg!(r#"<path d="M12 5v14M5 12h14"/>"#),
        "code" => hgi_svg!(r#"<path d="M16 18l6-6-6-6M8 6l-6 6 6 6"/>"#),
        "table" => hgi_svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 10h18M9 10v10"/>"#),
        "view" => hgi_svg!(r#"<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7z"/><circle cx="12" cy="12" r="3"/>"#),
        "func" => hgi_svg!(r#"<path d="M9 17c2 0 2.8-1 2.8-2.8V10c0-2 1-3.3 3.2-3m-6 4.2h5.7"/>"#),
        "tag" => hgi_svg!(r#"<path d="M12.6 2.6L21 11l-8.4 8.4a2 2 0 0 1-2.8 0L3 12.6V4a1 1 0 0 1 1-1h8.6z"/><circle cx="7.5" cy="7.5" r="1.2"/>"#),
        "puzzle" => hgi_svg!(
            r#"<path d="M19.4 14.6a2 2 0 1 0 0-4H18V7a2 2 0 0 0-2-2h-3V3.6a2 2 0 1 0-4 0V5H6a2 2 0 0 0-2 2v3h1.4a2 2 0 1 1 0 4H4v3a2 2 0 0 0 2 2h10a2 2 0 0 0 2-2v-2.4h1.4z"/>"#
        ),
        "columns" => hgi_svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M9 4v16M15 4v16"/>"#),
        "trash" => hgi_svg!(r#"<path d="M3 6h18M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2m2 0v14a2 2 0 0 1-2 2H8a2 2 0 0 1-2-2V6"/>"#),
        "edit" => hgi_svg!(r#"<path d="M16.5 3.5a2.12 2.12 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z"/>"#),
        "upload" => hgi_svg!(r#"<path d="M12 16V4m0 0l-4 4m4-4l4 4M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/>"#),
        "download" => hgi_svg!(r#"<path d="M12 4v12m0 0l-4-4m4 4l4-4M4 17v2a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2v-2"/>"#),
        "play" => hgi_svg!(r#"<path d="M7 4.8v14.4a1 1 0 0 0 1.5.85l11.2-7.2a1 1 0 0 0 0-1.7L8.5 3.95A1 1 0 0 0 7 4.8z"/>"#),
        "flash" => hgi_svg!(r#"<path d="M13 2L4 14h7l-1 8 9-12h-7l1-8z"/>"#),
        "magic" => hgi_svg!(
            r#"<path d="M15 4V2m0 14v-2M8 9h2m10 0h2m-4.2-3.8l1.4-1.4M10.8 13.2l-6.6 6.6a1.5 1.5 0 0 1-2.1-2.1l6.6-6.6m8.5 2.1l1.4 1.4M10.8 5.2L9.4 3.8"/>"#
        ),
        "cancel" => hgi_svg!(r#"<path d="M18 6L6 18M6 6l12 12"/>"#),
        "key" => hgi_svg!(r#"<circle cx="8" cy="15" r="4"/><path d="M11 12l9-9m-2 2l2 2m-4-1l2 2"/>"#),
        "link-up" => hgi_svg!(r#"<path d="M7 17L17 7m0 0H9m8 0v8"/>"#),
        "paint" => hgi_svg!(
            r#"<circle cx="12" cy="12" r="9"/><circle cx="8.5" cy="10.5" r="1"/><circle cx="12" cy="8" r="1"/><circle cx="15.5" cy="10.5" r="1"/><path d="M15 15.5a2 2 0 0 1-2 2h-1a1.5 1.5 0 0 0 0 3"/>"#
        ),
        "keyboard" => hgi_svg!(
            r#"<rect x="2" y="5" width="20" height="14" rx="2.5"/><path d="M6 9h.01M10 9h.01M14 9h.01M18 9h.01M6 13h.01M18 13h.01M9 15h6"/>"#
        ),
        "database" => hgi_svg!(
            r#"<ellipse cx="12" cy="5" rx="8" ry="3"/><path d="M4 5v14c0 1.66 3.58 3 8 3s8-1.34 8-3V5"/><path d="M4 12c0 1.66 3.58 3 8 3s8-1.34 8-3"/>"#
        ),
        "sliders" => hgi_svg!(r#"<path d="M4 21v-7m0-4V3m8 18v-9m0-4V3m8 18v-5m0-4V3M2 14h4m4-6h4m4 8h4"/>"#),
        "star" => hgi_svg!(r#"<path d="M12 2.8l2.85 5.77 6.37.93-4.61 4.49 1.09 6.34L12 17.34l-5.7 2.99 1.09-6.34-4.61-4.49 6.37-.93L12 2.8z"/>"#),
        "star-filled" => concat!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="black" stroke="black" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">"#,
            r#"<path d="M12 2.8l2.85 5.77 6.37.93-4.61 4.49 1.09 6.34L12 17.34l-5.7 2.99 1.09-6.34-4.61-4.49 6.37-.93L12 2.8z"/>"#,
            r#"</svg>"#
        ).as_bytes(),
        "copy" => hgi_svg!(r#"<rect x="9" y="9" width="12" height="12" rx="2"/><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"/>"#),
        "file-code" => hgi_svg!(r#"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6M10 13l-2 2 2 2M14 13l2 2-2 2"/>"#),
        "cloud" => hgi_svg!(r#"<path d="M6.5 19h11a4.5 4.5 0 0 0 .9-8.9A6 6 0 0 0 6.7 8.4 4.2 4.2 0 0 0 6.5 19z"/>"#),
        "folder" => hgi_svg!(r#"<path d="M3 7a2 2 0 0 1 2-2h4.2a2 2 0 0 1 1.5.7l1.1 1.3a2 2 0 0 0 1.5.7H19a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7z"/>"#),
        "folder-plus" => hgi_svg!(r#"<path d="M3 7a2 2 0 0 1 2-2h4.2a2 2 0 0 1 1.5.7l1.1 1.3a2 2 0 0 0 1.5.7H19a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7z"/><path d="M12 11v5M9.5 13.5h5"/>"#),
        "grid" => hgi_svg!(r#"<rect x="3" y="3" width="7.5" height="7.5" rx="1.8"/><rect x="13.5" y="3" width="7.5" height="7.5" rx="1.8"/><rect x="3" y="13.5" width="7.5" height="7.5" rx="1.8"/><rect x="13.5" y="13.5" width="7.5" height="7.5" rx="1.8"/>"#),
        "list" => hgi_svg!(r#"<path d="M8 6h13M8 12h13M8 18h13M3.5 6h.01M3.5 12h.01M3.5 18h.01"/>"#),
        "more-horizontal" => hgi_svg!(r#"<circle cx="5" cy="12" r="1.4"/><circle cx="12" cy="12" r="1.4"/><circle cx="19" cy="12" r="1.4"/>"#),
        "layers" => hgi_svg!(r#"<path d="M12 2.5L2.5 7.5 12 12.5l9.5-5L12 2.5z"/><path d="M2.5 12.5L12 17.5l9.5-5"/><path d="M2.5 17.5L12 22.5l9.5-5"/>"#),
        "inbox" => hgi_svg!(r#"<path d="M4 13l1.6-6.8A2 2 0 0 1 7.5 4.7h9a2 2 0 0 1 1.9 1.5L20 13v5a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2v-5z"/><path d="M4 13h4.5l1.5 2.5h4L15.5 13H20"/>"#),
        "clock" => hgi_svg!(r#"<circle cx="12" cy="12" r="9"/><path d="M12 7v5l3 2"/>"#),
        "bookmark" => hgi_svg!(r#"<path d="M6 4.5A2.5 2.5 0 0 1 8.5 2h7A2.5 2.5 0 0 1 18 4.5V21l-6-3.8L6 21V4.5z"/>"#),
        "new-window" => hgi_svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 9h18M12 12v5M9.5 14.5h5"/>"#),
        "home" => hgi_svg!(r#"<path d="M3 10.5L12 3l9 7.5V20a1 1 0 0 1-1 1h-5.5v-6h-5v6H4a1 1 0 0 1-1-1z"/>"#),
        "terminal" => hgi_svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M7 9l4 3-4 3m5 0h5"/>"#),
        "server" => hgi_svg!(r#"<rect x="3" y="4" width="18" height="7" rx="2"/><rect x="3" y="13" width="18" height="7" rx="2"/><circle cx="7" cy="7.5" r=".8"/><circle cx="7" cy="16.5" r=".8"/><path d="M11 7.5h6M11 16.5h6"/>"#),
        "hard-drive" => hgi_svg!(r#"<path d="M4 14l2-8a2 2 0 0 1 2-1.5h8a2 2 0 0 1 2 1.5l2 8"/><rect x="3" y="14" width="18" height="6" rx="2"/><circle cx="16.5" cy="17" r=".8"/>"#),
        "split-horizontal" => hgi_svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M12 4v16"/>"#),
        "split-vertical" => hgi_svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 12h18"/>"#),
        "file" => hgi_svg!(r#"<path d="M14 2H6a2 2 0 0 0-2 2v16a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V8z"/><path d="M14 2v6h6"/>"#),
        "network" => hgi_svg!(r#"<circle cx="12" cy="5" r="2.5"/><circle cx="6" cy="18" r="2.5"/><circle cx="18" cy="18" r="2.5"/><path d="M12 7.5v4.5m0 0l-4.5 3.8M12 12l4.5 3.8"/>"#),
        "bucket" => hgi_svg!(r#"<path d="M5 7h14l-1.5 11.5a2 2 0 0 1-2 1.5h-7a2 2 0 0 1-2-1.5L5 7z"/><path d="M4 7h16M9 7V5a3 3 0 0 1 6 0v2"/>"#),
        "chevron-up" => hgi_svg!(r#"<path d="M18 15l-6-6-6 6"/>"#),
        "chevron-down" => hgi_svg!(r#"<path d="M6 9l6 6 6-6"/>"#),
        _ => hgi_svg!(r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M3 10h18M9 10v10"/>"#),
    }
}

/// Zero-copy GPUI `AssetSource` serving all built-in Hugeicons SVGs from static memory.
/// Avoids per-icon hashing, `format!` allocation, and `Arc<[u8]>` byte copying on every frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct VeloAssetSource;

impl gpui::AssetSource for VeloAssetSource {
    fn load(&self, path: &str) -> gpui::Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(name) = path.strip_prefix("hgi/").and_then(|p| p.strip_suffix(".svg")) {
            return Ok(Some(std::borrow::Cow::Borrowed(hgi_bytes(name))));
        }
        Ok(None)
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<gpui::SharedString>> {
        Ok(Vec::new())
    }
}

fn hgi_asset_path(name: &str) -> &'static str {
    match name {
        "search" => "hgi/search.svg",
        "arrow-down" => "hgi/arrow-down.svg",
        "arrow-left" => "hgi/arrow-left.svg",
        "arrow-right" => "hgi/arrow-right.svg",
        "activity" => "hgi/activity.svg",
        "shield-check" => "hgi/shield-check.svg",
        "alert" => "hgi/alert.svg",
        "plug" => "hgi/plug.svg",
        "sidebar-left" => "hgi/sidebar-left.svg",
        "sidebar-right" => "hgi/sidebar-right.svg",
        "moon" => "hgi/moon.svg",
        "sun" => "hgi/sun.svg",
        "settings" => "hgi/settings.svg",
        "refresh" => "hgi/refresh.svg",
        "check" => "hgi/check.svg",
        "plus" => "hgi/plus.svg",
        "code" => "hgi/code.svg",
        "table" => "hgi/table.svg",
        "view" => "hgi/view.svg",
        "func" => "hgi/func.svg",
        "tag" => "hgi/tag.svg",
        "puzzle" => "hgi/puzzle.svg",
        "columns" => "hgi/columns.svg",
        "trash" => "hgi/trash.svg",
        "edit" => "hgi/edit.svg",
        "upload" => "hgi/upload.svg",
        "download" => "hgi/download.svg",
        "play" => "hgi/play.svg",
        "flash" => "hgi/flash.svg",
        "magic" => "hgi/magic.svg",
        "cancel" => "hgi/cancel.svg",
        "key" => "hgi/key.svg",
        "link-up" => "hgi/link-up.svg",
        "paint" => "hgi/paint.svg",
        "keyboard" => "hgi/keyboard.svg",
        "database" => "hgi/database.svg",
        "sliders" => "hgi/sliders.svg",
        "star" => "hgi/star.svg",
        "star-filled" => "hgi/star-filled.svg",
        "copy" => "hgi/copy.svg",
        "file-code" => "hgi/file-code.svg",
        "cloud" => "hgi/cloud.svg",
        "folder" => "hgi/folder.svg",
        "folder-plus" => "hgi/folder-plus.svg",
        "grid" => "hgi/grid.svg",
        "list" => "hgi/list.svg",
        "more-horizontal" => "hgi/more-horizontal.svg",
        "layers" => "hgi/layers.svg",
        "inbox" => "hgi/inbox.svg",
        "clock" => "hgi/clock.svg",
        "bookmark" => "hgi/bookmark.svg",
        "new-window" => "hgi/new-window.svg",
        "home" => "hgi/home.svg",
        "terminal" => "hgi/terminal.svg",
        "server" => "hgi/server.svg",
        "hard-drive" => "hgi/hard-drive.svg",
        "split-horizontal" => "hgi/split-horizontal.svg",
        "split-vertical" => "hgi/split-vertical.svg",
        "file" => "hgi/file.svg",
        "network" => "hgi/network.svg",
        "bucket" => "hgi/bucket.svg",
        "chevron-up" => "hgi/chevron-up.svg",
        "chevron-down" => "hgi/chevron-down.svg",
        _ => "hgi/table.svg",
    }
}

/// Renders a crisp Hugeicons SVG element tinted with `color`.
pub fn hgi(name: &str, size_px: f32, color: Hsla) -> Svg {
    svg()
        .path(gpui::SharedString::new_static(hgi_asset_path(name)))
        .size(px(size_px))
        .flex_shrink_0()
        .text_color(color)
}

/// Renders a macOS System Settings squircle icon (22x22, rounded 6px, gradient background, 13px white Hugeicon).
pub fn macos_icon(top_hex: u32, bottom_hex: u32, icon_name: &str) -> AnyElement {
    div()
        .w(px(22.0))
        .h(px(22.0))
        .rounded(px(6.0))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .shadow_sm()
        .bg(linear_gradient(
            180.0,
            linear_color_stop(rgb(top_hex), 0.0),
            linear_color_stop(rgb(bottom_hex), 1.0),
        ))
        .child(hgi(icon_name, 13.0, gpui::white()))
        .into_any_element()
}

/// Returns the cached VeloDeck application icon (256x256 PNG).
pub fn app_icon() -> Arc<Image> {
    static ICON: OnceLock<Arc<Image>> = OnceLock::new();
    ICON.get_or_init(|| {
        Arc::new(Image::from_bytes(
            ImageFormat::Png,
            include_bytes!("../../assets/app_icon_256.png").to_vec(),
        ))
    })
    .clone()
}

fn db_driver_image(driver: DbDriver) -> Arc<Image> {
    macro_rules! brand_image {
        ($format:ident, $filename:literal) => {{
            static IMAGE: OnceLock<Arc<Image>> = OnceLock::new();
            IMAGE
                .get_or_init(|| {
                    Arc::new(Image::from_bytes(
                        ImageFormat::$format,
                        include_bytes!(concat!("../../assets/databases/", $filename)).to_vec(),
                    ))
                })
                .clone()
        }};
    }

    match driver {
        DbDriver::Postgres => brand_image!(Svg, "postgresql.svg"),
        DbDriver::Mysql => brand_image!(Svg, "mysql.svg"),
        DbDriver::Sqlite => brand_image!(Gif, "sqlite.gif"),
        DbDriver::Mariadb => brand_image!(Png, "mariadb.png"),
        DbDriver::Supabase => brand_image!(Svg, "supabase.svg"),
        DbDriver::Cockroachdb => brand_image!(Png, "cockroachdb.png"),
        DbDriver::Sqlserver => brand_image!(Svg, "sqlserver.svg"),
        DbDriver::Clickhouse => brand_image!(Svg, "clickhouse.svg"),
        DbDriver::Mongodb => brand_image!(Png, "mongodb.png"),
        DbDriver::Redis => brand_image!(Png, "redis.png"),
        DbDriver::Valkey => brand_image!(Png, "valkey.png"),
        DbDriver::Elasticsearch => brand_image!(Svg, "elasticsearch.svg"),
        DbDriver::Opensearch => brand_image!(Webp, "opensearch.webp"),
        DbDriver::Neo4j => brand_image!(Png, "neo4j.png"),
        DbDriver::Cassandra => brand_image!(Png, "cassandra.png"),
    }
}

/// A white tile with a little more room for thin or wide brand marks.
pub fn db_driver_icon(driver: DbDriver, border: Hsla) -> gpui::Div {
    let mark_size = match driver {
        DbDriver::Mysql | DbDriver::Cassandra => 21.0,
        _ => 19.0,
    };
    div()
        .size(px(32.0))
        .flex_shrink_0()
        .rounded(px(8.0))
        .bg(gpui::white())
        .border_1()
        .border_color(border)
        .flex()
        .items_center()
        .justify_center()
        .child(img(db_driver_image(driver)).size(px(mark_size)).flex_shrink_0())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_database_icon_renders_in_gpui() {
        let renderer = gpui::SvgRenderer::new(Arc::new(()));
        for driver in DbDriver::ALL {
            let frame = db_driver_image(driver)
                .to_image_data(renderer.clone())
                .unwrap_or_else(|error| panic!("{driver:?} icon: {error}"));
            let pixels = frame.as_bytes(0).expect("missing first frame");
            assert!(pixels.chunks_exact(4).any(|p| p[3] > 0), "{driver:?} icon is empty");
        }
    }
}
