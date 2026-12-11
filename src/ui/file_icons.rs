use gpui::{img, px, AnyElement, Image, ImageFormat, IntoElement, Styled};
use std::sync::{Arc, OnceLock};

macro_rules! define_material_icons {
    ($($key:literal),+ $(,)?) => {
        #[cfg(test)]
        pub(crate) const ALL_MATERIAL_ICON_KEYS: &[&str] = &[$($key),+];

        fn material_icon_image(key: &str) -> Arc<Image> {
            macro_rules! embedded {
                ($name:literal) => {{
                    static IMG: OnceLock<Arc<Image>> = OnceLock::new();
                    IMG.get_or_init(|| {
                        Arc::new(Image::from_bytes(
                            ImageFormat::Svg,
                            include_bytes!(concat!("../../assets/file-icons/", $name, ".svg"))
                                .to_vec(),
                        ))
                    })
                    .clone()
                }};
            }
            match key {
                $($key => embedded!($key),)+
                _ => embedded!("file"),
            }
        }
    };
}

define_material_icons!(
    "astro",
    "audio",
    "bun",
    "c",
    "caddy",
    "certificate",
    "changelog",
    "cmake",
    "console",
    "contributing",
    "cpp",
    "csharp",
    "css",
    "dart",
    "database",
    "diff",
    "dll",
    "docker",
    "document",
    "editorconfig",
    "elixir",
    "eslint",
    "exe",
    "file",
    "folder",
    "folder-api",
    "folder-app",
    "folder-archive",
    "folder-aws",
    "folder-backup",
    "folder-components",
    "folder-config",
    "folder-database",
    "folder-desktop",
    "folder-dist",
    "folder-docker",
    "folder-docs",
    "folder-download",
    "folder-environment",
    "folder-git",
    "folder-github",
    "folder-home",
    "folder-images",
    "folder-keys",
    "folder-kubernetes",
    "folder-log",
    "folder-node",
    "folder-open",
    "folder-other",
    "folder-packages",
    "folder-public",
    "folder-resource",
    "folder-scripts",
    "folder-src",
    "folder-target",
    "folder-temp",
    "folder-test",
    "folder-utils",
    "font",
    "gemfile",
    "git",
    "github-actions-workflow",
    "go",
    "go-mod",
    "gradle",
    "graphql",
    "haskell",
    "helm",
    "html",
    "image",
    "java",
    "javascript",
    "json",
    "jupyter",
    "key",
    "kotlin",
    "kubernetes",
    "less",
    "lib",
    "license",
    "lock",
    "log",
    "lua",
    "makefile",
    "markdown",
    "maven",
    "mdx",
    "nginx",
    "nix",
    "nodejs",
    "npm",
    "pdf",
    "php",
    "pnpm",
    "powerpoint",
    "powershell",
    "prettier",
    "prisma",
    "proto",
    "python",
    "r",
    "react",
    "react_ts",
    "readme",
    "ruby",
    "rust",
    "sass",
    "scala",
    "settings",
    "svelte",
    "svg",
    "swift",
    "table",
    "tailwindcss",
    "taskfile",
    "terraform",
    "tex",
    "toml",
    "tune",
    "typescript",
    "typescript-def",
    "video",
    "vite",
    "vue",
    "webassembly",
    "webpack",
    "word",
    "xml",
    "yaml",
    "yarn",
    "zig",
    "zip"
);

/// Maps a directory or filename to its VS Code Material Icon Theme icon key.
pub fn material_icon_key(name: &str, is_dir: bool) -> &'static str {
    let trimmed = name.trim().trim_end_matches('/');
    let lower = trimmed.to_ascii_lowercase();
    if is_dir {
        return match lower.as_str() {
            "src" | "srcs" | "source" | "sources" | "code" => "folder-src",
            "doc" | "docs" | "documentation" | "documents" => "folder-docs",
            "test" | "tests" | "testing" | "__tests__" | "__test__" | "spec" | "specs" => {
                "folder-test"
            }
            "config" | "configs" | "cfg" | "conf" | ".config" | "settings" => "folder-config",
            "img" | "image" | "images" | "icon" | "icons" | "asset" | "assets" | "media"
            | "pictures" => "folder-images",
            "script" | "scripts" | "bin" => "folder-scripts",
            "docker" | ".docker" => "folder-docker",
            ".git" | "git" => "folder-git",
            ".github" => "folder-github",
            "node_modules" => "folder-node",
            "dist" | "build" | "out" | "output" | "release" => "folder-dist",
            "target" => "folder-target",
            "db" | "database" | "databases" | "data" | "migration" | "migrations" | "sql" => {
                "folder-database"
            }
            "log" | "logs" => "folder-log",
            "tmp" | "temp" | ".tmp" | "cache" | ".cache" => "folder-temp",
            "public" | "static" | "www" | "wwwroot" => "folder-public",
            "component" | "components" | "ui" | "widgets" => "folder-components",
            "util" | "utils" | "helper" | "helpers" | "lib" | "libs" => "folder-utils",
            "app" | "apps" => "folder-app",
            "pkg" | "pkgs" | "package" | "packages" | "crate" | "crates" | "module"
            | "modules" => "folder-packages",
            "res" | "resource" | "resources" => "folder-resource",
            "key" | "keys" | "cert" | "certs" | "certificate" | "certificates" | ".ssh"
            | "ssh" => "folder-keys",
            "aws" | ".aws" => "folder-aws",
            "k8s" | "kube" | "kubernetes" | ".kube" => "folder-kubernetes",
            "archive" | "archives" => "folder-archive",
            "env" | "envs" | ".env" | "environment" | "environments" => "folder-environment",
            "backup" | "backups" | "bak" => "folder-backup",
            "api" | "apis" => "folder-api",
            "home" => "folder-home",
            "desktop" => "folder-desktop",
            "download" | "downloads" => "folder-download",
            "other" | "others" | "misc" => "folder-other",
            _ => "folder",
        };
    }

    // Exact / prefix / compound filename rules (case-insensitive)
    if lower == "dockerfile"
        || lower.starts_with("dockerfile.")
        || lower == ".dockerignore"
        || (lower.contains("compose") && (lower.ends_with(".yml") || lower.ends_with(".yaml")))
    {
        return "docker";
    }
    if matches!(lower.as_str(), "makefile" | "gnumakefile") || lower.ends_with(".mk") {
        return "makefile";
    }
    if lower == "cmakelists.txt" || lower.ends_with(".cmake") {
        return "cmake";
    }
    if lower == "cargo.lock" {
        return "lock";
    }
    if matches!(lower.as_str(), "package.json" | "package-lock.json") {
        return "nodejs";
    }
    if matches!(lower.as_str(), ".npmrc" | ".npmignore") {
        return "npm";
    }
    if lower == "yarn.lock" || lower.starts_with(".yarnrc") {
        return "yarn";
    }
    if matches!(
        lower.as_str(),
        "pnpm-lock.yaml" | "pnpm-workspace.yaml" | ".pnpmfile.cjs"
    ) {
        return "pnpm";
    }
    if matches!(lower.as_str(), "bun.lock" | "bun.lockb" | "bunfig.toml") {
        return "bun";
    }
    if matches!(lower.as_str(), "go.mod" | "go.sum" | "go.work" | "go.work.sum") {
        return "go-mod";
    }
    if lower == "readme" || lower.starts_with("readme.") {
        return "readme";
    }
    if lower == "license"
        || lower.starts_with("license.")
        || lower == "licence"
        || lower.starts_with("licence.")
        || lower == "copying"
    {
        return "license";
    }
    if lower == "changelog" || lower.starts_with("changelog.") {
        return "changelog";
    }
    if lower == "contributing" || lower.starts_with("contributing.") {
        return "contributing";
    }
    if matches!(
        lower.as_str(),
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" | ".gitconfig"
    ) {
        return "git";
    }
    if lower == ".env" || lower.starts_with(".env.") || lower.ends_with(".env") {
        return "tune";
    }
    if lower == ".editorconfig" {
        return "editorconfig";
    }
    if lower.starts_with(".eslintrc") || lower.starts_with("eslint.config.") {
        return "eslint";
    }
    if lower.starts_with(".prettierrc") || lower.starts_with("prettier.config.") {
        return "prettier";
    }
    if (lower.starts_with("tsconfig") || lower.starts_with("jsconfig"))
        && lower.ends_with(".json")
    {
        return "typescript";
    }
    if lower.starts_with("vite.config.") {
        return "vite";
    }
    if lower.starts_with("webpack.config.") {
        return "webpack";
    }
    if lower.starts_with("tailwind.config.") {
        return "tailwindcss";
    }
    if lower == "nginx.conf" {
        return "nginx";
    }
    if lower == "caddyfile" {
        return "caddy";
    }
    if matches!(lower.as_str(), "gemfile" | "gemfile.lock") {
        return "gemfile";
    }
    if matches!(lower.as_str(), "taskfile.yml" | "taskfile.yaml") {
        return "taskfile";
    }
    if matches!(lower.as_str(), "helmfile.yaml" | "chart.yaml") {
        return "helm";
    }
    if lower == "pom.xml" {
        return "maven";
    }
    if matches!(
        lower.as_str(),
        "build.gradle" | "build.gradle.kts" | "settings.gradle" | "settings.gradle.kts"
    ) || lower.ends_with(".gradle")
    {
        return "gradle";
    }
    if lower.starts_with(".github/workflows/")
        || (lower.ends_with("-workflow.yml") || lower.ends_with("-workflow.yaml"))
    {
        return "github-actions-workflow";
    }
    if lower.ends_with(".d.ts") || lower.ends_with(".d.mts") || lower.ends_with(".d.cts") {
        return "typescript-def";
    }
    if lower.ends_with(".tar.gz")
        || lower.ends_with(".tar.bz2")
        || lower.ends_with(".tar.xz")
        || lower.ends_with(".tar.zst")
    {
        return "zip";
    }

    let ext = match lower.rsplit_once('.') {
        Some((_, ext)) => ext,
        None => return "file",
    };

    match ext {
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "react_ts",
        "js" | "mjs" | "cjs" => "javascript",
        "jsx" => "react",
        "py" | "pyi" | "pyw" => "python",
        "go" => "go",
        "java" | "jar" => "java",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "c" | "h" => "c",
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "hxx" => "cpp",
        "cs" => "csharp",
        "php" => "php",
        "rb" => "ruby",
        "html" | "htm" | "xhtml" => "html",
        "css" => "css",
        "scss" | "sass" => "sass",
        "less" => "less",
        "vue" => "vue",
        "svelte" => "svelte",
        "astro" => "astro",
        "json" | "jsonc" | "json5" | "jsonl" | "ndjson" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "xml" | "plist" | "xsl" | "xsd" => "xml",
        "md" | "markdown" => "markdown",
        "mdx" => "mdx",
        "sql" | "sqlite" | "sqlite3" | "db" | "duckdb" => "database",
        "sh" | "bash" | "zsh" | "fish" | "ksh" | "csh" => "console",
        "ps1" | "psm1" | "psd1" => "powershell",
        "tf" | "tfvars" | "hcl" => "terraform",
        "k8s" => "kubernetes",
        "proto" => "proto",
        "graphql" | "gql" => "graphql",
        "prisma" => "prisma",
        "lua" => "lua",
        "zig" => "zig",
        "dart" => "dart",
        "ex" | "exs" => "elixir",
        "hs" => "haskell",
        "scala" | "sbt" => "scala",
        "r" | "rmd" => "r",
        "ipynb" => "jupyter",
        "tex" | "bib" => "tex",
        "diff" | "patch" => "diff",
        "nix" => "nix",
        "wasm" => "webassembly",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "ico" | "avif" | "heic" | "tiff" => {
            "image"
        }
        "svg" => "svg",
        "pdf" => "pdf",
        "doc" | "docx" | "rtf" | "odt" => "word",
        "ppt" | "pptx" | "keynote" => "powerpoint",
        "csv" | "tsv" | "xls" | "xlsx" | "parquet" => "table",
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "m4v" => "video",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => "audio",
        "ttf" | "otf" | "woff" | "woff2" => "font",
        "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "7z" | "rar" | "zst" | "dmg" | "pkg" => {
            "zip"
        }
        "pem" | "key" | "pub" | "p12" | "pfx" | "jks" => "key",
        "crt" | "cer" | "ca" => "certificate",
        "lock" => "lock",
        "ini" | "conf" | "cfg" | "cnf" | "properties" | "service" => "settings",
        "log" => "log",
        "txt" => "document",
        "exe" | "msi" | "bat" | "cmd" => "exe",
        "dll" | "so" | "dylib" => "dll",
        "a" | "lib" => "lib",
        _ => "file",
    }
}

pub fn material_icon_element(key: &str, size_px: f32) -> AnyElement {
    img(material_icon_image(key))
        .size(px(size_px))
        .flex_shrink_0()
        .into_any_element()
}

pub fn material_file_icon(name: &str, is_dir: bool, size_px: f32) -> AnyElement {
    material_icon_element(material_icon_key(name, is_dir), size_px)
}

pub fn material_folder_open_icon(size_px: f32) -> AnyElement {
    material_icon_element("folder-open", size_px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_material_file_icon_renders_in_gpui() {
        let renderer = gpui::SvgRenderer::new(Arc::new(()));
        for &key in ALL_MATERIAL_ICON_KEYS {
            let frame = material_icon_image(key)
                .to_image_data(renderer.clone())
                .unwrap_or_else(|error| panic!("material icon '{key}': {error}"));
            let pixels = frame.as_bytes(0).expect("missing first frame");
            assert!(
                pixels.chunks_exact(4).any(|p| p[3] > 0),
                "material icon '{key}' rendered empty"
            );
        }
    }

    #[test]
    fn maps_common_folders_and_files_like_vscode_material_theme() {
        assert_eq!(material_icon_key("src", true), "folder-src");
        assert_eq!(material_icon_key("docs", true), "folder-docs");
        assert_eq!(material_icon_key("tests", true), "folder-test");
        assert_eq!(material_icon_key("node_modules", true), "folder-node");
        assert_eq!(material_icon_key(".git", true), "folder-git");
        assert_eq!(material_icon_key("target", true), "folder-target");
        assert_eq!(material_icon_key("custom_dir", true), "folder");

        assert_eq!(material_icon_key("Dockerfile", false), "docker");
        assert_eq!(material_icon_key("docker-compose.yml", false), "docker");
        assert_eq!(material_icon_key("Makefile", false), "makefile");
        assert_eq!(material_icon_key(".env.local", false), "tune");
        assert_eq!(material_icon_key("README.md", false), "readme");
        assert_eq!(material_icon_key("Cargo.lock", false), "lock");
        assert_eq!(material_icon_key("Cargo.toml", false), "toml");
        assert_eq!(material_icon_key("package.json", false), "nodejs");
        assert_eq!(material_icon_key("index.d.ts", false), "typescript-def");
        assert_eq!(material_icon_key("go.mod", false), "go-mod");

        assert_eq!(material_icon_key("main.rs", false), "rust");
        assert_eq!(material_icon_key("App.tsx", false), "react_ts");
        assert_eq!(material_icon_key("script.py", false), "python");
        assert_eq!(material_icon_key("schema.sql", false), "database");
        assert_eq!(material_icon_key("config.json", false), "json");
        assert_eq!(material_icon_key("logo.png", false), "image");
        assert_eq!(material_icon_key("diagram.svg", false), "svg");
        assert_eq!(material_icon_key("bundle.tar.gz", false), "zip");
        assert_eq!(material_icon_key("id_ed25519.pem", false), "key");
        assert_eq!(material_icon_key("metrics.csv", false), "table");
        assert_eq!(material_icon_key("server.log", false), "log");
        assert_eq!(material_icon_key("notes.txt", false), "document");
        assert_eq!(material_icon_key("archive.unknownext", false), "file");
    }
}
