fn main() -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    if std::env::args_os().nth(1).is_some_and(|arg| arg == "--keychain-helper") {
        return velodb::config::secrets::keychain_helper_main();
    }
    velodb::crash::install_panic_hook(false);
    velodb::mcp::stdio_main()
}
