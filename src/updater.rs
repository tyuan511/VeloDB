use crate::i18n::tr;
use crate::tf;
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
const DEFAULT_REPOSITORY: &str = "tyuan511/VeloDB";
const INSTALL_SCRIPT: &str = include_str!("../scripts/update-macos.sh");

const CHINA_GITHUB_MIRRORS: &[&str] = &["https://ghfast.top", "https://gh-proxy.com"];
const DIRECT_CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
const DIRECT_REQUEST_TIMEOUT: Duration = Duration::from_secs(6);
const MIRROR_CONNECT_TIMEOUT: Duration = Duration::from_secs(4);
const MIRROR_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const DOWNLOAD_CONNECT_TIMEOUT: Duration = Duration::from_secs(6);

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct LatestManifest {
    tag: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct UnghResponse {
    release: Option<UnghRelease>,
}

#[derive(Debug, Deserialize)]
struct UnghRelease {
    tag: String,
    #[serde(default)]
    assets: Vec<UnghAsset>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct UnghAsset {
    #[serde(default)]
    size: u64,
    download_url: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub(crate) struct Asset {
    name: String,
    #[serde(default)]
    size: u64,
    #[serde(default, alias = "sha256")]
    digest: Option<String>,
    #[serde(default, alias = "url", alias = "downloadUrl")]
    browser_download_url: Option<String>,
    #[serde(skip)]
    mirror_urls: Vec<String>,
}

impl Asset {
    fn normalized_sha256(&self) -> Option<Vec<u8>> {
        let raw = self.digest.as_deref()?.trim();
        let hex_part = raw
            .strip_prefix("sha256:")
            .or_else(|| raw.strip_prefix("SHA256:"))
            .unwrap_or(raw);
        hex::decode(hex_part)
            .ok()
            .filter(|digest| digest.len() == 32)
    }

    fn canonical_url(&self, repo: &str, version: &Version) -> String {
        self.browser_download_url
            .clone()
            .filter(|u| !u.trim().is_empty())
            .unwrap_or_else(|| {
                format!(
                    "https://github.com/{repo}/releases/download/v{version}/{}",
                    self.name
                )
            })
    }

    fn download_candidates(&self, repo: &str, version: &Version) -> Vec<String> {
        let primary = self.canonical_url(repo, version);
        let mut candidates = Vec::with_capacity(1 + self.mirror_urls.len());
        candidates.push(primary);
        for url in &self.mirror_urls {
            if !candidates.contains(url) {
                candidates.push(url.clone());
            }
        }
        candidates
    }
}

#[derive(Clone)]
pub(crate) struct Release {
    pub version: Version,
    pub asset: Option<Asset>,
    repository: String,
}

impl Release {
    pub fn page(&self) -> String {
        format!(
            "https://github.com/{}/releases/tag/v{}",
            self.repository, self.version
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MirrorPreference {
    Auto,
    DirectOnly,
    Custom(String),
}

fn update_repo() -> String {
    std::env::var("VELODB_UPDATE_REPO")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_REPOSITORY.to_owned())
}

fn custom_update_api_url() -> Option<String> {
    std::env::var("VELODB_UPDATE_API_URL")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
}

fn mirror_preference() -> MirrorPreference {
    match std::env::var("VELODB_UPDATE_MIRROR") {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") {
                MirrorPreference::Auto
            } else if trimmed.eq_ignore_ascii_case("direct")
                || trimmed.eq_ignore_ascii_case("off")
                || trimmed.eq_ignore_ascii_case("none")
            {
                MirrorPreference::DirectOnly
            } else {
                MirrorPreference::Custom(trimmed.trim_end_matches('/').to_owned())
            }
        }
        Err(_) => MirrorPreference::Auto,
    }
}

fn mirror_prefixed_url(mirror_base: &str, target_url: &str) -> String {
    let base = mirror_base.trim_end_matches('/');
    if base.is_empty() || !target_url.starts_with("https://") {
        return target_url.to_owned();
    }
    format!("{base}/{target_url}")
}

fn latest_manifest_url(repo: &str) -> String {
    format!("https://github.com/{repo}/releases/latest/download/latest.json")
}

fn github_latest_release_url(repo: &str) -> String {
    format!("https://api.github.com/repos/{repo}/releases/latest")
}

fn ungh_latest_release_url(repo: &str) -> String {
    format!("https://ungh.cc/repos/{repo}/releases/latest")
}

fn build_client(connect_timeout: Duration) -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("VeloDB/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(connect_timeout)
        .build()?)
}

fn newer_release_from_parts(
    repo: &str,
    tag_name: &str,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
    current: &Version,
    platform_asset: Option<&str>,
) -> Result<Option<Release>> {
    if draft || prerelease {
        return Ok(None);
    }
    let tag = tag_name
        .trim()
        .strip_prefix('v')
        .or_else(|| tag_name.trim().strip_prefix('V'))
        .context(tr("无法识别发布标签", "Unrecognized release tag"))?;
    let version = Version::parse(tag).context(tr("无法识别发布版本", "Unrecognized release version"))?;
    if !version.pre.is_empty() || !version.cmp_precedence(current).is_gt() {
        return Ok(None);
    }
    let asset = platform_asset.and_then(|suffix| {
        let name = format!("VeloDB-v{version}-{suffix}.dmg");
        assets.into_iter().find(|asset| asset.name == name)
    });
    Ok(Some(Release {
        version,
        asset,
        repository: repo.to_owned(),
    }))
}

#[cfg(test)]
fn newer_release(
    release: GithubRelease,
    current: &Version,
    platform_asset: Option<&str>,
) -> Result<Option<Release>> {
    newer_release_from_parts(
        DEFAULT_REPOSITORY,
        &release.tag_name,
        release.draft,
        release.prerelease,
        release.assets,
        current,
        platform_asset,
    )
}

fn parse_latest_manifest_json(
    repo: &str,
    bytes: &[u8],
    current: &Version,
    platform_asset: Option<&str>,
) -> Result<Option<Release>> {
    let manifest: LatestManifest = serde_json::from_slice(bytes)?;
    if manifest.assets.is_empty() {
        return Ok(None);
    }
    newer_release_from_parts(
        repo,
        &manifest.tag,
        false,
        false,
        manifest.assets,
        current,
        platform_asset,
    )
}

fn parse_github_release_json(
    repo: &str,
    bytes: &[u8],
    current: &Version,
    platform_asset: Option<&str>,
) -> Result<Option<Release>> {
    let release: GithubRelease = serde_json::from_slice(bytes)?;
    newer_release_from_parts(
        repo,
        &release.tag_name,
        release.draft,
        release.prerelease,
        release.assets,
        current,
        platform_asset,
    )
}

fn parse_release_response(
    repo: &str,
    bytes: &[u8],
    current: &Version,
    platform_asset: Option<&str>,
) -> Result<Option<Release>> {
    if let Ok(result) = parse_latest_manifest_json(repo, bytes, current, platform_asset) {
        return Ok(result);
    }
    parse_github_release_json(repo, bytes, current, platform_asset)
}

fn parse_ungh_release_json(
    repo: &str,
    bytes: &[u8],
    current: &Version,
    platform_asset: Option<&str>,
) -> Result<Option<Release>> {
    let parsed: UnghResponse = serde_json::from_slice(bytes)?;
    let Some(release) = parsed.release else {
        return Ok(None);
    };
    let assets = release
        .assets
        .into_iter()
        .filter_map(|item| {
            let name = item.download_url.rsplit('/').next()?.to_owned();
            if name.is_empty() {
                return None;
            }
            Some(Asset {
                name,
                size: item.size,
                digest: None,
                browser_download_url: Some(item.download_url),
                mirror_urls: Vec::new(),
            })
        })
        .collect();
    newer_release_from_parts(
        repo,
        &release.tag,
        false,
        false,
        assets,
        current,
        platform_asset,
    )
}

fn apply_mirror_routes(
    release: &mut Release,
    preferred_mirror: Option<&str>,
    allow_mirrors: bool,
) {
    let Some(asset) = release.asset.as_mut() else {
        return;
    };
    if !allow_mirrors {
        asset.mirror_urls.clear();
        return;
    }

    let direct_url = asset.canonical_url(&release.repository, &release.version);
    let mut ordered_mirrors = Vec::new();
    if let Some(pref) = preferred_mirror {
        ordered_mirrors.push(mirror_prefixed_url(pref, &direct_url));
    }
    for &mirror in CHINA_GITHUB_MIRRORS {
        if preferred_mirror == Some(mirror) {
            continue;
        }
        let candidate = mirror_prefixed_url(mirror, &direct_url);
        if !ordered_mirrors.contains(&candidate) {
            ordered_mirrors.push(candidate);
        }
    }

    if preferred_mirror.is_some() && !ordered_mirrors.is_empty() {
        // When GitHub connectivity is poor, try the working mirror first and keep direct as last fallback.
        asset.browser_download_url = Some(ordered_mirrors.remove(0));
        ordered_mirrors.push(direct_url);
    } else {
        asset.browser_download_url = Some(direct_url);
    }

    asset.mirror_urls = ordered_mirrors;
}

async fn get_bytes(
    url: &str,
    accept: &str,
    github_api: bool,
    connect_timeout: Duration,
    request_timeout: Duration,
) -> Result<(StatusCode, Vec<u8>)> {
    let client = build_client(connect_timeout)?;
    let mut req = client.get(url).header("Accept", accept).timeout(request_timeout);
    if github_api {
        req = req.header("X-GitHub-Api-Version", "2022-11-28");
    }
    let response = req.send().await?;
    let status = response.status();
    let bytes = if status.is_success() {
        response.bytes().await?.to_vec()
    } else {
        Vec::new()
    };
    Ok((status, bytes))
}

async fn fetch_from_api(
    repo: &str,
    url: &str,
    current: &Version,
    platform_asset: Option<&str>,
    connect_timeout: Duration,
    request_timeout: Duration,
) -> Result<Option<Release>> {
    let (status, bytes) = get_bytes(
        url,
        "application/vnd.github+json, application/json",
        true,
        connect_timeout,
        request_timeout,
    )
    .await
    .context(tr("无法连接 GitHub", "Failed to connect to GitHub"))?;

    if status == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if status == StatusCode::FORBIDDEN {
        bail!(tr("GitHub API 请求受限，请稍后再试", "GitHub API rate limit exceeded, please try again later"));
    }
    ensure!(
        status.is_success(),
        tf!("更新服务器返回状态码 {}", "Update server returned HTTP {}", status.as_u16())
    );
    parse_release_response(repo, &bytes, current, platform_asset)
}

async fn try_fetch_manifest(
    repo: &str,
    url: &str,
    current: &Version,
    platform_asset: Option<&str>,
    connect_timeout: Duration,
    request_timeout: Duration,
) -> Result<(StatusCode, Option<Release>), anyhow::Error> {
    let (status, bytes) = get_bytes(
        url,
        "application/json",
        false,
        connect_timeout,
        request_timeout,
    )
    .await?;
    if !status.is_success() {
        return Ok((status, None));
    }
    let parsed = parse_latest_manifest_json(repo, &bytes, current, platform_asset)?;
    Ok((status, parsed))
}

async fn fetch_via_china_mirrors(
    repo: &str,
    manifest_url: &str,
    current: &Version,
    platform_asset: Option<&str>,
) -> Result<Option<Release>> {
    let mut saw_404 = false;
    let mut working_mirror: Option<&str> = None;

    for &mirror in CHINA_GITHUB_MIRRORS {
        let proxied = mirror_prefixed_url(mirror, manifest_url);
        if let Ok((status, maybe_release)) = try_fetch_manifest(
            repo,
            &proxied,
            current,
            platform_asset,
            MIRROR_CONNECT_TIMEOUT,
            MIRROR_REQUEST_TIMEOUT,
        )
        .await
        {
            if status.is_success() {
                return Ok(maybe_release.map(|mut r| {
                    apply_mirror_routes(&mut r, Some(mirror), true);
                    r
                }));
            }
            if status == StatusCode::NOT_FOUND {
                saw_404 = true;
                if working_mirror.is_none() {
                    working_mirror = Some(mirror);
                }
            }
        }
    }

    let api_url = github_latest_release_url(repo);
    let proxied_api = mirror_prefixed_url("https://gh-proxy.com", &api_url);
    if let Ok(parsed) = fetch_from_api(
        repo,
        &proxied_api,
        current,
        platform_asset,
        MIRROR_CONNECT_TIMEOUT,
        MIRROR_REQUEST_TIMEOUT,
    )
    .await
    {
        let mirror = working_mirror.unwrap_or(CHINA_GITHUB_MIRRORS[0]);
        return Ok(parsed.map(|mut r| {
            apply_mirror_routes(&mut r, Some(mirror), true);
            r
        }));
    }

    if let Ok((status, bytes)) = get_bytes(
        &ungh_latest_release_url(repo),
        "application/json",
        false,
        MIRROR_CONNECT_TIMEOUT,
        MIRROR_REQUEST_TIMEOUT,
    )
    .await
    {
        if status.is_success() {
            if let Ok(parsed) = parse_ungh_release_json(repo, &bytes, current, platform_asset) {
                let mirror = working_mirror.unwrap_or(CHINA_GITHUB_MIRRORS[0]);
                return Ok(parsed.map(|mut r| {
                    apply_mirror_routes(&mut r, Some(mirror), true);
                    r
                }));
            }
        }
    }

    if saw_404 {
        return Ok(None);
    }
    bail!(tr("无法连接 GitHub 或国内更新镜像", "Failed to connect to GitHub or update mirrors"))
}

pub(crate) async fn check() -> Result<Option<Release>> {
    let repo = update_repo();
    let current = Version::parse(CURRENT)?;
    let platform_asset = macos_asset();

    if let Some(custom_url) = custom_update_api_url() {
        return fetch_from_api(
            &repo,
            &custom_url,
            &current,
            platform_asset,
            MIRROR_CONNECT_TIMEOUT,
            MIRROR_REQUEST_TIMEOUT,
        )
        .await;
    }

    let manifest_url = latest_manifest_url(&repo);
    let pref = mirror_preference();

    if let MirrorPreference::Custom(ref custom_mirror) = pref {
        let proxied_manifest = mirror_prefixed_url(custom_mirror, &manifest_url);
        if let Ok((status, maybe_release)) = try_fetch_manifest(
            &repo,
            &proxied_manifest,
            &current,
            platform_asset,
            MIRROR_CONNECT_TIMEOUT,
            MIRROR_REQUEST_TIMEOUT,
        )
        .await
        {
            if status.is_success() {
                return Ok(maybe_release.map(|mut r| {
                    apply_mirror_routes(&mut r, Some(custom_mirror), true);
                    r
                }));
            }
        }

        let api_url = github_latest_release_url(&repo);
        let proxied_api = mirror_prefixed_url(custom_mirror, &api_url);
        let release = fetch_from_api(
            &repo,
            &proxied_api,
            &current,
            platform_asset,
            MIRROR_CONNECT_TIMEOUT,
            MIRROR_REQUEST_TIMEOUT,
        )
        .await?;
        return Ok(release.map(|mut r| {
            apply_mirror_routes(&mut r, Some(custom_mirror), true);
            r
        }));
    }

    let allow_mirrors = pref == MirrorPreference::Auto;
    let mut direct_github_reachable = false;

    // Step 1: Probe direct GitHub quickly via latest.json (zero API rate limit).
    match get_bytes(
        &manifest_url,
        "application/json",
        false,
        DIRECT_CONNECT_TIMEOUT,
        DIRECT_REQUEST_TIMEOUT,
    )
    .await
    {
        Ok((status, bytes)) if status.is_success() => {
            if let Ok(parsed) =
                parse_latest_manifest_json(&repo, &bytes, &current, platform_asset)
            {
                return Ok(parsed.map(|mut r| {
                    apply_mirror_routes(&mut r, None, allow_mirrors);
                    r
                }));
            }
            direct_github_reachable = true;
        }
        Ok((StatusCode::NOT_FOUND, _)) => {
            // GitHub responded, just no latest.json on the current tag yet.
            direct_github_reachable = true;
        }
        _ => {}
    }

    if direct_github_reachable {
        let api_url = github_latest_release_url(&repo);
        match fetch_from_api(
            &repo,
            &api_url,
            &current,
            platform_asset,
            DIRECT_CONNECT_TIMEOUT + Duration::from_secs(1),
            DIRECT_REQUEST_TIMEOUT + Duration::from_secs(2),
        )
        .await
        {
            Ok(Some(mut r)) => {
                apply_mirror_routes(&mut r, None, allow_mirrors);
                return Ok(Some(r));
            }
            Ok(None) => return Ok(None),
            Err(err) if !allow_mirrors => return Err(err),
            Err(_) => {}
        }
    }

    if !allow_mirrors {
        bail!(tr("无法直连 GitHub，且已禁用更新镜像", "Cannot reach GitHub directly and update mirrors are disabled"));
    }

    // Step 2: Direct GitHub connectivity is poor or timed out; fall back to domestic mirrors.
    fetch_via_china_mirrors(&repo, &manifest_url, &current, platform_asset).await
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
            .context(tr("无法启动更新安装程序", "Failed to launch update installer"))?;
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
    let asset = release
        .asset
        .as_ref()
        .context(tr("缺少匹配的安装包", "No matching installer package found"))?;
    let Some(expected_sha256) = asset.normalized_sha256() else {
        return Ok(DownloadOutcome::Manual);
    };
    // Stage next to the target so all bundle renames stay on one filesystem.
    let parent = target
        .parent()
        .context(tr("无法定位应用目录", "Failed to locate application directory"))?;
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
    let candidates = asset.download_candidates(&release.repository, &release.version);
    tokio::select! {
        biased;
        _ = cancel => return Ok(DownloadOutcome::Cancelled),
        result = download_with_mirrors(asset.size, &expected_sha256, &candidates, &dmg, &progress) => result?,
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
        .context(tr("无法准备安装包", "Failed to prepare installer package"))?;
    ensure!(
        result.status.success(),
        tf!(
            "准备更新失败：{}",
            "Failed to prepare update: {}",
            String::from_utf8_lossy(&result.stderr).trim()
        )
    );
    tokio::fs::remove_file(&dmg).await?;
    Ok(DownloadOutcome::Ready(PreparedUpdate { root, target }))
}

async fn download_with_mirrors(
    expected_size: u64,
    expected_sha256: &[u8],
    candidates: &[String],
    dmg: &Path,
    progress: &watch::Sender<Progress>,
) -> Result<()> {
    ensure!(expected_size > 0, tr("GitHub 安装包为空", "GitHub installer package is empty"));
    let client = build_client(DOWNLOAD_CONNECT_TIMEOUT)?;
    let mut last_err: Option<anyhow::Error> = None;

    for url in candidates {
        progress.send_replace(Progress::Download(0));
        match download_single(&client, url, expected_size, expected_sha256, dmg, progress).await {
            Ok(()) => return Ok(()),
            Err(err) => last_err = Some(err),
        }
    }

    Err(last_err.unwrap_or_else(|| anyhow::anyhow!(tr("下载更新安装包失败", "Failed to download update package"))))
}

async fn download_single(
    client: &Client,
    url: &str,
    expected_size: u64,
    expected_sha256: &[u8],
    dmg: &Path,
    progress: &watch::Sender<Progress>,
) -> Result<()> {
    let mut response = client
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
        ensure!(
            received <= expected_size,
            tr("安装包超出 GitHub 标注的大小", "Installer package exceeds size declared by GitHub")
        );
        file.write_all(&chunk).await?;
        digest.update(&chunk);
        let percent = (received.saturating_mul(100) / expected_size) as u8;
        if percent != last_percent {
            last_percent = percent;
            progress.send_replace(Progress::Download(percent));
        }
    }
    file.flush().await?;
    if received != expected_size || digest.finalize()[..] != *expected_sha256 {
        bail!(tr("安装包大小或 SHA-256 校验失败，请重新下载", "Package size or SHA-256 checksum mismatch, please retry download"));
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

    #[test]
    fn parses_latest_manifest_with_bare_sha256_and_url() {
        let hex = "ac7f662631601efdc60de6aca8a65807c6b22613eb4f4406d5f2eac546154d83";
        let payload = serde_json::to_vec(&json!({
            "version": "0.6.0",
            "tag": "v0.6.0",
            "releaseUrl": "https://github.com/tyuan511/VeloDB/releases/tag/v0.6.0",
            "assets": [{
                "name": "VeloDB-v0.6.0-macos-arm64.dmg",
                "size": 14713010,
                "sha256": hex,
                "url": "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg"
            }]
        }))
        .unwrap();

        let rel = parse_latest_manifest_json(
            DEFAULT_REPOSITORY,
            &payload,
            &Version::new(0, 5, 1),
            Some("macos-arm64"),
        )
        .unwrap()
        .unwrap();

        assert_eq!(rel.version, Version::new(0, 6, 0));
        let asset = rel.asset.unwrap();
        assert_eq!(asset.normalized_sha256().unwrap(), hex::decode(hex).unwrap());
        assert_eq!(
            asset.canonical_url(DEFAULT_REPOSITORY, &rel.version),
            "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg"
        );
    }

    #[test]
    fn parses_ungh_release_and_derives_asset_name() {
        let payload = serde_json::to_vec(&json!({
            "release": {
                "tag": "v0.6.0",
                "assets": [{
                    "size": 12345,
                    "downloadUrl": "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg"
                }]
            }
        }))
        .unwrap();

        let rel = parse_ungh_release_json(
            DEFAULT_REPOSITORY,
            &payload,
            &Version::new(0, 5, 1),
            Some("macos-arm64"),
        )
        .unwrap()
        .unwrap();
        let asset = rel.asset.unwrap();
        assert_eq!(asset.name, "VeloDB-v0.6.0-macos-arm64.dmg");
        assert!(asset.normalized_sha256().is_none());
    }

    #[test]
    fn apply_mirror_routes_orders_candidates_correctly() {
        let base_release = Release {
            version: Version::new(0, 6, 0),
            repository: DEFAULT_REPOSITORY.to_owned(),
            asset: Some(Asset {
                name: "VeloDB-v0.6.0-macos-arm64.dmg".into(),
                size: 100,
                digest: None,
                browser_download_url: Some(
                    "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg".into(),
                ),
                mirror_urls: Vec::new(),
            }),
        };

        // Direct reachable + auto mirrors: direct stays primary, mirrors are backups.
        let mut direct_auto = base_release.clone();
        apply_mirror_routes(&mut direct_auto, None, true);
        let candidates = direct_auto
            .asset
            .as_ref()
            .unwrap()
            .download_candidates(DEFAULT_REPOSITORY, &direct_auto.version);
        assert_eq!(
            candidates,
            vec![
                "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
                "https://ghfast.top/https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
                "https://gh-proxy.com/https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
            ]
        );

        // Mirror preferred: working mirror becomes primary, direct becomes final fallback.
        let mut via_mirror = base_release.clone();
        apply_mirror_routes(&mut via_mirror, Some("https://gh-proxy.com"), true);
        let mirror_candidates = via_mirror
            .asset
            .as_ref()
            .unwrap()
            .download_candidates(DEFAULT_REPOSITORY, &via_mirror.version);
        assert_eq!(
            mirror_candidates,
            vec![
                "https://gh-proxy.com/https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
                "https://ghfast.top/https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
                "https://github.com/tyuan511/VeloDB/releases/download/v0.6.0/VeloDB-v0.6.0-macos-arm64.dmg",
            ]
        );

        // DirectOnly: no mirrors attached.
        let mut direct_only = base_release;
        apply_mirror_routes(&mut direct_only, None, false);
        assert!(direct_only.asset.unwrap().mirror_urls.is_empty());
    }
}
