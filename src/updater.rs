use anyhow::{bail, ensure, Context, Result};
use reqwest::{Client, StatusCode};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tempfile::TempDir;
use tokio::{io::AsyncWriteExt, sync::watch};

pub(crate) const CURRENT: &str = env!("CARGO_PKG_VERSION");
const REPOSITORY: &str = "tyuan511/VeloDB";
const INSTALL_SCRIPT: &str = include_str!("../scripts/update-macos.sh");

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Clone, Deserialize)]
pub(crate) struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Release {
    pub version: Version,
    pub asset: Option<Asset>,
}

impl Release {
    pub fn page(&self) -> String {
        format!(
            "https://github.com/{REPOSITORY}/releases/tag/v{}",
            self.version
        )
    }
}

fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("VeloDB/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .build()?)
}

fn newer_release(
    release: GithubRelease,
    current: &Version,
    platform_asset: Option<&str>,
) -> Result<Option<Release>> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let tag = release
        .tag_name
        .strip_prefix('v')
        .context("无法识别发布标签")?;
    let version = Version::parse(tag).context("无法识别发布版本")?;
    if !version.pre.is_empty() || !version.cmp_precedence(current).is_gt() {
        return Ok(None);
    }
    let asset = platform_asset.and_then(|suffix| {
        let name = format!("VeloDB-v{version}-{suffix}.dmg");
        release.assets.into_iter().find(|asset| asset.name == name)
    });
    Ok(Some(Release { version, asset }))
}

pub(crate) async fn check() -> Result<Option<Release>> {
    let response = client()?
        .get(format!(
            "https://api.github.com/repos/{REPOSITORY}/releases/latest"
        ))
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .context("无法连接 GitHub")?;
    if response.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    let bytes = response.error_for_status()?.bytes().await?;
    newer_release(
        serde_json::from_slice(&bytes)?,
        &Version::parse(CURRENT)?,
        macos_asset().as_deref(),
    )
}

/// The release-asset suffix for this Mac, or `None` on platforms without
/// a self-installing bundle (auto-update falls back to the release page).
fn macos_asset() -> Option<&'static str> {
    if !cfg!(target_os = "macos") {
        return None;
    }
    if cfg!(target_arch = "aarch64") {
        Some("macos-arm64")
    } else {
        Some("macos-x86_64")
    }
}

pub(crate) fn installed_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let bundle = exe.ancestors().nth(3)?;
    (bundle.extension()? == "app"
        && exe.strip_prefix(bundle).ok()? == Path::new("Contents/MacOS/velodb"))
    .then(|| bundle.to_owned())
}

pub(crate) struct PreparedUpdate {
    root: TempDir,
    target: PathBuf,
}

impl PreparedUpdate {
    // Only the helper owns cleanup once GPUI starts shutting down.
    pub fn restart(&mut self) -> Result<()> {
        Command::new("/bin/sh")
            .args(["-c", INSTALL_SCRIPT, "velodb-update", "install"])
            .arg(self.root.path())
            .arg(&self.target)
            .arg(std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .context("无法启动更新安装程序")?;
        self.root.disable_cleanup(true);
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub(crate) enum Progress {
    Download(u8),
    Preparing,
}

pub(crate) enum DownloadOutcome {
    Ready(PreparedUpdate),
    Manual,
    Cancelled,
}

pub(crate) async fn prepare(
    release: Release,
    target: PathBuf,
    progress: watch::Sender<Progress>,
    cancel: tokio::sync::oneshot::Receiver<()>,
) -> Result<DownloadOutcome> {
    let asset = release.asset.as_ref().context("缺少匹配的安装包")?;
    // Stage next to the target so all bundle renames stay on one filesystem.
    let parent = target.parent().context("无法定位应用目录")?;
    let mut staging = tempfile::Builder::new();
    staging.prefix(".velodb-update-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staging.permissions(std::fs::Permissions::from_mode(0o700));
    }
    let root = match staging.tempdir_in(parent) {
        Ok(root) => root,
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem
            ) =>
        {
            return Ok(DownloadOutcome::Manual);
        }
        Err(e) => return Err(e.into()),
    };
    let dmg = root.path().join("update.dmg");
    tokio::select! {
        biased;
        _ = cancel => return Ok(DownloadOutcome::Cancelled),
        result = download(asset, &release.version, &dmg, &progress) => result?,
    }
    progress.send_replace(Progress::Preparing);
    let result = tokio::process::Command::new("/bin/sh")
        .args(["-c", INSTALL_SCRIPT, "velodb-update", "stage"])
        .arg(root.path())
        .arg(&target)
        .arg(release.version.to_string())
        .arg(CURRENT)
        .output()
        .await
        .context("无法准备安装包")?;
    ensure!(
        result.status.success(),
        "准备更新失败：{}",
        String::from_utf8_lossy(&result.stderr).trim()
    );
    tokio::fs::remove_file(&dmg).await?;
    Ok(DownloadOutcome::Ready(PreparedUpdate { root, target }))
}

async fn download(
    asset: &Asset,
    version: &Version,
    dmg: &Path,
    progress: &watch::Sender<Progress>,
) -> Result<()> {
    let expected = asset
        .digest
        .as_deref()
        .and_then(|s| s.strip_prefix("sha256:"))
        .and_then(|s| hex::decode(s).ok())
        .filter(|digest| digest.len() == 32)
        .context("GitHub 未提供有效的 SHA-256 校验值")?;
    ensure!(asset.size > 0, "GitHub 安装包为空");
    let url = format!(
        "https://github.com/{REPOSITORY}/releases/download/v{version}/{}",
        asset.name
    );
    let mut response = client()?
        .get(url)
        .timeout(Duration::from_secs(600))
        .send()
        .await?
        .error_for_status()?;
    let mut file = tokio::fs::File::create(dmg).await?;
    let mut digest = Sha256::new();
    let mut received = 0u64;
    let mut last_percent = 0;
    while let Some(chunk) = response.chunk().await? {
        received += chunk.len() as u64;
        ensure!(received <= asset.size, "安装包超出 GitHub 标注的大小");
        file.write_all(&chunk).await?;
        digest.update(&chunk);
        let percent = (received.saturating_mul(100) / asset.size) as u8;
        if percent != last_percent {
            last_percent = percent;
            progress.send_replace(Progress::Download(percent));
        }
    }
    file.flush().await?;
    if received != asset.size || digest.finalize()[..] != expected {
        bail!("安装包大小或 SHA-256 校验失败，请重新下载");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release(tag: &str) -> GithubRelease {
        serde_json::from_value(json!({
            "tag_name": tag, "draft": false, "prerelease": false,
            "assets": [
                {"name": "VeloDB-v1.10.0-macos-x86_64.dmg", "size": 42},
                {"name": "VeloDB-v1.9.0-macos-arm64.dmg", "size": 42},
                {"name": "VeloDB-v1.10.0-macos-arm64.dmg", "size": 42}
            ]
        }))
        .unwrap()
    }

    #[test]
    fn selects_only_the_exact_release_and_platform_asset() {
        let current = Version::new(1, 9, 0);
        let update = newer_release(release("v1.10.0"), &current, Some("macos-arm64"))
            .unwrap()
            .unwrap();
        assert_eq!(update.asset.unwrap().name, "VeloDB-v1.10.0-macos-arm64.dmg");
        let update = newer_release(release("v1.10.0"), &current, Some("macos-x86_64"))
            .unwrap()
            .unwrap();
        assert_eq!(update.asset.unwrap().name, "VeloDB-v1.10.0-macos-x86_64.dmg");
        assert!(newer_release(release("v1.10.0"), &current, None)
            .unwrap()
            .unwrap()
            .asset
            .is_none());
        assert!(newer_release(release("v1.11.0"), &current, Some("macos-arm64"))
            .unwrap()
            .unwrap()
            .asset
            .is_none());
    }

    #[test]
    fn offers_only_a_newer_published_stable_version() {
        let current = Version::new(1, 9, 0);
        for tag in ["v1.9.0", "v1.8.9", "v2.0.0-rc.1"] {
            assert!(newer_release(release(tag), &current, Some("macos-arm64"))
                .unwrap()
                .is_none());
        }
        let mut draft = release("v1.10.0");
        draft.draft = true;
        assert!(newer_release(draft, &current, Some("macos-arm64"))
            .unwrap()
            .is_none());
        let mut preview = release("v1.10.0");
        preview.prerelease = true;
        assert!(newer_release(preview, &current, Some("macos-arm64"))
            .unwrap()
            .is_none());
        assert!(newer_release(release("invalid"), &current, Some("macos-arm64")).is_err());
    }
}
