use velodb::ui::{app::open_workspace_window, menus};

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
            if let Err(err) = open_workspace_window(cx, reopen_rt.clone(), None) {
                eprintln!("Failed to reopen VeloDB main window: {err}");
            }
        }
    });

    let rt_handle = rt.handle().clone();
    application.run(move |cx| {
        gpui_component::init(cx);
        let menu_rt = rt_handle.clone();
        let new_win_rt = rt_handle.clone();
        menus::init(
            cx,
            move |cx| {
                if let Some(window) = cx.windows().first() {
                    let _ = window.update(cx, |_, window, _| window.activate_window());
                } else if let Err(err) = open_workspace_window(cx, menu_rt.clone(), None) {
                    eprintln!("Failed to open VeloDB main window: {err}");
                }
            },
            move |cx| {
                if let Err(err) = open_workspace_window(cx, new_win_rt.clone(), None) {
                    eprintln!("Failed to open new VeloDB window: {err}");
                }
            },
        );
        open_workspace_window(cx, rt_handle, None).expect("Failed to open VeloDB main window");
    });
    Ok(())
}
