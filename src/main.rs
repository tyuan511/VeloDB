use gpui::{
    px, size, App, AppContext, Bounds, TitlebarOptions, WindowBackgroundAppearance, WindowBounds,
    WindowOptions,
};
use gpui_component::Root;
use tokio::runtime::Handle;
use velodb::ui::{app::VeloDbApp, menus};

fn main() -> anyhow::Result<()> {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--mcp-stdio")) {
        return velodb::mcp::stdio_main();
    }

    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("Failed to create Tokio runtime");

    let application = gpui_platform::application();
    let reopen_rt = rt.handle().clone();
    application.on_reopen(move |cx| {
        if cx.windows().is_empty() {
            if let Err(err) = open_main_window(cx, reopen_rt.clone()) {
                eprintln!("Failed to reopen VeloDB main window: {err}");
            }
        }
    });

    let rt_handle = rt.handle().clone();
    application.run(move |cx| {
        gpui_component::init(cx);
        let menu_rt = rt_handle.clone();
        menus::init(cx, move |cx| {
            if let Some(window) = cx.windows().first() {
                let _ = window.update(cx, |_, window, _| window.activate_window());
            } else if let Err(err) = open_main_window(cx, menu_rt.clone()) {
                eprintln!("Failed to open VeloDB main window: {err}");
            }
        });
        open_main_window(cx, rt_handle).expect("Failed to open VeloDB main window");
    });
    Ok(())
}

fn open_main_window(cx: &mut App, rt: Handle) -> anyhow::Result<()> {
    let bounds = Bounds::centered(None, size(px(1440.0), px(900.0)), cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(900.0), px(620.0))),
        titlebar: Some(TitlebarOptions {
            title: Some("VeloDB".into()),
            appears_transparent: true,
            traffic_light_position: Some(gpui::point(px(12.0), px(14.0))),
        }),
        app_owns_titlebar_drag: true,
        window_background: WindowBackgroundAppearance::Blurred,
        focus: true,
        show: true,
        ..Default::default()
    };

    cx.open_window(options, move |window, cx| {
        let app_view = cx.new(|cx| VeloDbApp::new(rt, window, cx));
        cx.new(|cx| Root::new(app_view, window, cx))
    })?;

    cx.activate(true);
    Ok(())
}
