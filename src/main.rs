use velodb::ui::{app::open_workspace_window, icons::VeloAssetSource, menus};

fn main() -> anyhow::Result<()> {
    velodb::bench::record_process_start();
    let cli_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    #[cfg(target_os = "macos")]
    if cli_args.first().is_some_and(|a| a == "--keychain-helper") {
        return velodb::config::secrets::keychain_helper_main();
    }
    if cli_args
        .iter()
        .any(|a| a == "--mcp-stdio" || a == "--mcp-http" || a == "--http")
    {
        velodb::crash::install_panic_hook(false);
        return velodb::mcp::stdio_main();
    }
    velodb::crash::install_panic_hook(true);

    // Core Text and Metal discovery can overlap desktop platform startup.
    #[cfg(target_os = "macos")]
    let _ = std::thread::Builder::new()
        .name("native-resource-warmup".into())
        .spawn(gpui_apple::prewarm_startup);

    let worker_threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 4))
        .unwrap_or(2);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads)
        .max_blocking_threads(16)
        .enable_all()
        .build()
        .expect("Failed to create Tokio runtime");

    velodb::bench::record_startup_stage("tokio_ready");
    let application = gpui_platform::application().with_assets(VeloAssetSource);
    let reopen_rt = rt.handle().clone();
    application.on_reopen(move |cx| {
        if cx.windows().is_empty() {
            if let Err(err) = open_workspace_window(cx, reopen_rt.clone(), None) {
                eprintln!("Failed to reopen VeloDB main window: {err}");
            }
        }
    });

    let rt_handle = rt.handle().clone();
    velodb::bench::record_runtime_init();
    application.run(move |cx| {
        velodb::bench::record_startup_stage("platform_launched");
        let initial_settings = velodb::config::load_settings();
        velodb::i18n::init(&initial_settings.language);
        gpui_component::init(cx);
        velodb::ui::mcp_approval::init_mcp_approval_monitor(cx);
        velodb::bench::record_startup_stage("components_ready");
        let menu_rt = rt_handle.clone();
        let new_win_rt = rt_handle.clone();
        menus::register_actions(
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
        #[cfg(not(target_os = "macos"))]
        menus::refresh_menus(cx);
        let initial_conn = velodb::bench::initial_bench_connection();
        let _window = open_workspace_window(cx, rt_handle, initial_conn)
            .expect("Failed to open VeloDB main window");
        #[cfg(target_os = "macos")]
        _window
            .update(cx, |_, window, _| {
                // Keyboard bindings are already live. Build the native menu on
                // the next event-loop turn rather than before the initial draw.
                window.on_next_frame(|_, cx| {
                    cx.spawn(async |cx| {
                        cx.update(menus::refresh_menus);
                    })
                    .detach();
                });
            })
            .expect("VeloDB main window must be open");
    });
    Ok(())
}
