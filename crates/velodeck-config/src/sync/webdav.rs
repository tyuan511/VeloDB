use super::{build_http_client, SyncTestResult, WebDavSyncConfig};
use anyhow::{bail, Context, Result};
use base64::Engine as _;
use super::s3::encode_uri_segment;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, CONTENT_TYPE};
use reqwest::{Method, StatusCode};
use url::Url;
use velodeck_core::i18n::tr;
use velodeck_core::tf;

fn normalize_webdav_path(path: &str) -> String {
    let trimmed = path.trim().trim_start_matches('/');
    if trimmed.is_empty() {
        "velodb/config-sync.json".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(super) fn build_webdav_urls(cfg: &WebDavSyncConfig) -> Result<(Url, Vec<Url>, Url)> {
    let endpoint_str = cfg.endpoint.trim();
    if endpoint_str.is_empty() {
        bail!(tr("WebDAV 服务器地址不能为空", "WebDAV server URL cannot be empty"));
    }
    let endpoint_with_scheme = if endpoint_str.starts_with("http://") || endpoint_str.starts_with("https://") {
        endpoint_str.to_string()
    } else {
        format!("https://{endpoint_str}")
    };
    let mut base_url = Url::parse(&endpoint_with_scheme)
        .with_context(|| tf!("无效的 WebDAV 地址: {endpoint_str}", "Invalid WebDAV URL: {endpoint_str}"))?;
    if !base_url.path().ends_with('/') {
        let p = format!("{}/", base_url.path());
        base_url.set_path(&p);
    }

    let rel_path = normalize_webdav_path(&cfg.remote_path);
    let segments: Vec<&str> = rel_path.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        bail!(tr("WebDAV 远端路径无效", "Invalid WebDAV remote path"));
    }

    let mut parent_dirs = Vec::new();
    if segments.len() > 1 {
        let mut accum = String::new();
        for seg in &segments[..segments.len() - 1] {
            if !accum.is_empty() {
                accum.push('/');
            }
            accum.push_str(&encode_uri_segment(seg));
            let dir_url = base_url
                .join(&format!("{accum}/"))
                .context(tr("构造 WebDAV 目录 URL 失败", "Failed to build WebDAV directory URL"))?;
            parent_dirs.push(dir_url);
        }
    }

    let encoded_rel = segments
        .iter()
        .map(|s| encode_uri_segment(s))
        .collect::<Vec<_>>()
        .join("/");
    let file_url = base_url
        .join(&encoded_rel)
        .context(tr("构造 WebDAV 文件 URL 失败", "Failed to build WebDAV file URL"))?;

    Ok((base_url, parent_dirs, file_url))
}

fn webdav_auth_headers(cfg: &WebDavSyncConfig) -> Result<HeaderMap> {
    let mut headers = HeaderMap::new();
    if !cfg.username.trim().is_empty() || !cfg.password.is_empty() {
        let raw = format!("{}:{}", cfg.username.trim(), cfg.password);
        let encoded = base64::engine::general_purpose::STANDARD.encode(raw.as_bytes());
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {encoded}"))?,
        );
    }
    Ok(headers)
}

pub(super) async fn webdav_test_connection(cfg: &WebDavSyncConfig) -> Result<SyncTestResult> {
    let (base_url, _, file_url) = build_webdav_urls(cfg)?;
    let headers = webdav_auth_headers(cfg)?;
    let client = build_http_client()?;

    // Check base endpoint with PROPFIND (Depth: 0), fallback to OPTIONS/HEAD
    let propfind = Method::from_bytes(b"PROPFIND")?;
    let mut probe_headers = headers.clone();
    probe_headers.insert(
        HeaderName::from_static("depth"),
        HeaderValue::from_static("0"),
    );

    let resp = client
        .request(propfind, base_url.clone())
        .headers(probe_headers)
        .send()
        .await
        .context(tr("无法连接到 WebDAV 服务器", "Failed to connect to WebDAV server"))?;

    let status = resp.status();
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        bail!(tf!(
            "WebDAV 认证失败 (HTTP {})，请检查用户名与密码/应用密码",
            "WebDAV authentication failed (HTTP {}); check username and password/app password",
            status.as_u16()
        ));
    }
    if !(status.is_success() || status.as_u16() == 207 || status == StatusCode::METHOD_NOT_ALLOWED) {
        bail!(tf!("WebDAV 服务器响应异常 (HTTP {})", "Unexpected WebDAV server response (HTTP {})", status.as_u16()));
    }

    // Check whether the target sync file exists
    let head_resp = client.head(file_url).headers(headers).send().await;
    let remote_exists = matches!(head_resp, Ok(r) if r.status().is_success());
    let message = if remote_exists {
        tr("WebDAV 连接成功（远端已存在同步配置）", "WebDAV connected (remote sync config found)").to_string()
    } else {
        tr("WebDAV 连接成功（远端尚无配置，可点击上传）", "WebDAV connected (no remote config yet; click Upload to create)").to_string()
    };

    Ok(SyncTestResult {
        message,
        remote_exists,
    })
}

pub(super) async fn webdav_put_file(cfg: &WebDavSyncConfig, payload: Vec<u8>) -> Result<()> {
    let (_, parent_dirs, file_url) = build_webdav_urls(cfg)?;
    let headers = webdav_auth_headers(cfg)?;
    let client = build_http_client()?;

    // Ensure parent directories exist via MKCOL
    let mkcol = Method::from_bytes(b"MKCOL")?;
    for dir_url in parent_dirs {
        let resp = client
            .request(mkcol.clone(), dir_url)
            .headers(headers.clone())
            .send()
            .await
            .context(tr("创建 WebDAV 远端目录失败", "Failed to create WebDAV remote directory"))?;
        let status = resp.status();
        // 201 Created, 405 Already Exists, 301/302 Redirect, 409/200 accepted
        if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
            bail!(tf!("WebDAV 权限不足 (HTTP {})", "Insufficient WebDAV permissions (HTTP {})", status.as_u16()));
        }
    }

    let mut put_headers = headers;
    put_headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );

    let resp = client
        .put(file_url)
        .headers(put_headers)
        .body(payload)
        .send()
        .await
        .context(tr("上传配置到 WebDAV 失败", "Failed to upload config to WebDAV"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(200).collect();
        bail!(tf!("WebDAV 上传失败 (HTTP {}): {}", "WebDAV upload failed (HTTP {}): {}", status.as_u16(), snippet));
    }
    Ok(())
}

pub(super) async fn webdav_get_file(cfg: &WebDavSyncConfig) -> Result<Option<Vec<u8>>> {
    let (_, _, file_url) = build_webdav_urls(cfg)?;
    let headers = webdav_auth_headers(cfg)?;
    let client = build_http_client()?;

    let resp = client
        .get(file_url)
        .headers(headers)
        .send()
        .await
        .context(tr("从 WebDAV 拉取配置失败", "Failed to pull config from WebDAV"))?;

    if resp.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(200).collect();
        bail!(tf!("WebDAV 拉取失败 (HTTP {}): {}", "WebDAV pull failed (HTTP {}): {}", status.as_u16(), snippet));
    }

    let bytes = resp
        .bytes()
        .await
        .context(tr("读取 WebDAV 响应内容失败", "Failed to read WebDAV response body"))?;
    Ok(Some(bytes.to_vec()))
}

