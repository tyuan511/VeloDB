use velodb::ui::{app::open_workspace_window, icons::VeloAssetSource, menus};

fn main() -> anyhow::Result<()> {
    velodb::bench::record_process_start();
    if let Some(arg1) = std::env::args_os().nth(1) {
        #[cfg(target_os = "macos")]
        if arg1 == "--keychain-helper" {
            return velodb::config::secrets::keychain_helper_main();
        }
        if arg1 == "--mcp-stdio" {
            velodb::crash::install_panic_hook(false);
            return velodb::mcp::stdio_main();
        }
    }
    velodb::crash::install_panic_hook(true);

    let worker_threads = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 4))
        .unwrap_or(2);
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads)
        .max_blocking_threads(16)
        .enable_all()
        .build()
        .expect("Failed to create Tokio runtime");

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
        let initial_settings = velodb::config::load_settings();
        velodb::i18n::init(&initial_settings.language);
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
        let initial_conn = velodb::bench::initial_bench_connection();
        open_workspace_window(cx, rt_handle, initial_conn)
            .expect("Failed to open VeloDB main window");
    });
    Ok(())
}
