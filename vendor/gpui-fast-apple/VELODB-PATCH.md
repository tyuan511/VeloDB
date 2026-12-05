# Local GPUI Apple backend patch

This is the published `gpui-fast-apple` **0.1.19** source from crates.io, under its original Apache-2.0 license. The root `Cargo.toml` patches only this crate; the other GPUI crates stay on their registry versions.

On macOS, `src/text_system.rs` asks Core Text for available family names directly instead of constructing descriptors for every installed face. The process-level cache holds only system family names; each lookup still includes fonts registered in that text system. `prewarm_startup()` starts the font catalog and, on Apple Silicon only, Metal device discovery off the main thread. iOS and actual font resolution are unchanged. The `src/fast/release_gpui` files are upstream inputs for the shader binding generator, not another GPUI build.

When upgrading GPUI, check whether the new Apple backend already uses the family-name API. If so, remove the local patch and rerun `scripts/bench/startup.sh` plus a custom-font smoke test.
