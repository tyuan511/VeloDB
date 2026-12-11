fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=PROFILE");

    // On macOS release builds, standalone executables don't need to export 40k+ Rust/C
    // symbols in LC_DYLD_INFO_ONLY's export trie (~4.4 MB of dead metadata). Limiting
    // exports to `_main` and enabling `-dead_strip` + `-x` removes the entire export
    // trie and local symbol table while preserving full symbols in debug builds and tests.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && std::env::var("PROFILE").as_deref() == Ok("release")
    {
        for bin in ["velodeck", "velodeck-mcp"] {
            println!("cargo:rustc-link-arg-bin={bin}=-Wl,-exported_symbol,_main");
            println!("cargo:rustc-link-arg-bin={bin}=-Wl,-dead_strip");
            println!("cargo:rustc-link-arg-bin={bin}=-Wl,-x");
        }
    }
}
