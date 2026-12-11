fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--keychain-helper") {
        return velodeck::config::secrets::keychain_helper_main();
    }
    velodeck::crash::install_panic_hook(false);
    velodeck::mcp::stdio_main()
}
