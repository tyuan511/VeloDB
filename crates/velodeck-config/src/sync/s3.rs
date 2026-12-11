use super::{build_http_client, S3SyncConfig, SyncTestResult};
use anyhow::{anyhow, bail, Context, Result};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, AUTHORIZATION, CONTENT_TYPE, HOST};
use reqwest::{Method, StatusCode};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;
use url::Url;
use velodeck_core::i18n::tr;
use velodeck_core::tf;

fn normalize_object_key(key: &str) -> String {
    let trimmed = key.trim().trim_start_matches('/');
    if trimmed.is_empty() {
        "velodb/config-sync.json".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(super) fn build_s3_object_url(cfg: &S3SyncConfig) -> Result<(Url, String)> {
    let endpoint_str = cfg.endpoint.trim();
    if endpoint_str.is_empty() {
        bail!(tr("S3 Endpoint 不能为空", "S3 Endpoint cannot be empty"));
    }
    let bucket = cfg.bucket.trim();
    if bucket.is_empty() {
        bail!(tr("S3 Bucket 不能为空", "S3 Bucket cannot be empty"));
    }

    let endpoint_with_scheme = if endpoint_str.starts_with("http://") || endpoint_str.starts_with("https://") {
        endpoint_str.to_string()
    } else {
        format!("https://{endpoint_str}")
    };

    let mut url = Url::parse(&endpoint_with_scheme)
        .with_context(|| tf!("无效的 S3 Endpoint URL: {endpoint_str}", "Invalid S3 Endpoint URL: {endpoint_str}"))?;

    let key = normalize_object_key(&cfg.object_key);
    let encoded_key = encode_s3_path(&key);

    if cfg.path_style {
        let base_path = url.path().trim_end_matches('/');
        let encoded_bucket = encode_uri_segment(bucket);
        let full_path = if base_path.is_empty() {
            format!("/{encoded_bucket}/{encoded_key}")
        } else {
            format!("{base_path}/{encoded_bucket}/{encoded_key}")
        };
        url.set_path(&full_path);
    } else {
        let host = url
            .host_str()
            .ok_or_else(|| anyhow!(tr("S3 Endpoint 缺少主机名", "S3 Endpoint is missing a hostname")))?
            .to_string();
        let new_host = format!("{bucket}.{host}");
        url.set_host(Some(&new_host))
            .map_err(|e| anyhow!(tf!("构造 Virtual-Hosted S3 域名失败: {e}", "Failed to build virtual-hosted S3 domain: {e}")))?;
        let base_path = url.path().trim_end_matches('/');
        let full_path = if base_path.is_empty() {
            format!("/{encoded_key}")
        } else {
            format!("{base_path}/{encoded_key}")
        };
        url.set_path(&full_path);
    }

    let canonical_uri = url.path().to_string();
    Ok((url, canonical_uri))
}

pub(super) fn encode_uri_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

fn encode_s3_path(path: &str) -> String {
    path.split('/')
        .map(encode_uri_segment)
        .collect::<Vec<_>>()
        .join("/")
}

fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn host_header_for_url(url: &Url) -> Result<String> {
    let host = url
        .host_str()
        .ok_or_else(|| anyhow!(tr("URL 缺少主机名", "URL is missing a hostname")))?;
    match url.port() {
        Some(port) => Ok(format!("{host}:{port}")),
        None => Ok(host.to_string()),
    }
}

pub(super) fn sign_s3_headers(
    method: &Method,
    url: &Url,
    canonical_uri: &str,
    payload: &[u8],
    cfg: &S3SyncConfig,
    now: DateTime<Utc>,
) -> Result<HeaderMap> {
    let access_key = cfg.access_key_id.trim();
    let secret_key = cfg.secret_access_key.trim();
    if access_key.is_empty() || secret_key.is_empty() {
        bail!(tr("S3 Access Key ID 和 Secret Access Key 不能为空", "S3 Access Key ID and Secret Access Key cannot be empty"));
    }
    let region = if cfg.region.trim().is_empty() {
        "us-east-1"
    } else {
        cfg.region.trim()
    };

    let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
    let date_stamp = now.format("%Y%m%d").to_string();
    let payload_hash = sha256_hex(payload);
    let host_header = host_header_for_url(url)?;

    let mut canonical_headers_list: Vec<(&str, String)> = vec![
        ("host", host_header.clone()),
        ("x-amz-content-sha256", payload_hash.clone()),
        ("x-amz-date", amz_date.clone()),
    ];
    let session_token = cfg.session_token.trim();
    if !session_token.is_empty() {
        canonical_headers_list.push(("x-amz-security-token", session_token.to_string()));
    }
    canonical_headers_list.sort_by(|a, b| a.0.cmp(b.0));

    let mut canonical_headers = String::new();
    let mut signed_headers_names = Vec::with_capacity(canonical_headers_list.len());
    for (k, v) in &canonical_headers_list {
        canonical_headers.push_str(k);
        canonical_headers.push(':');
        canonical_headers.push_str(v.trim());
        canonical_headers.push('\n');
        signed_headers_names.push(*k);
    }
    let signed_headers = signed_headers_names.join(";");

    let canonical_query = url.query().unwrap_or("");
    let canonical_request = format!(
        "{}\n{}\n{}\n{}\n{}\n{}",
        method.as_str(),
        canonical_uri,
        canonical_query,
        canonical_headers,
        signed_headers,
        payload_hash
    );

    let credential_scope = format!("{date_stamp}/{region}/s3/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{}\n{}\n{}",
        amz_date,
        credential_scope,
        sha256_hex(canonical_request.as_bytes())
    );

    let k_date = hmac_sha256(format!("AWS4{secret_key}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, b"s3");
    let k_signing = hmac_sha256(&k_service, b"aws4_request");
    let signature = hex::encode(hmac_sha256(&k_signing, string_to_sign.as_bytes()));

    let authorization = format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{credential_scope}, SignedHeaders={signed_headers}, Signature={signature}"
    );

    let mut headers = HeaderMap::new();
    headers.insert(HOST, HeaderValue::from_str(&host_header)?);
    headers.insert(
        HeaderName::from_static("x-amz-content-sha256"),
        HeaderValue::from_str(&payload_hash)?,
    );
    headers.insert(
        HeaderName::from_static("x-amz-date"),
        HeaderValue::from_str(&amz_date)?,
    );
    if !session_token.is_empty() {
        headers.insert(
            HeaderName::from_static("x-amz-security-token"),
            HeaderValue::from_str(session_token)?,
        );
    }
    headers.insert(AUTHORIZATION, HeaderValue::from_str(&authorization)?);
    Ok(headers)
}

pub(super) async fn s3_test_connection(cfg: &S3SyncConfig) -> Result<SyncTestResult> {
    let (url, canonical_uri) = build_s3_object_url(cfg)?;
    let headers = sign_s3_headers(&Method::HEAD, &url, &canonical_uri, &[], cfg, Utc::now())?;
    let client = build_http_client()?;
    let resp = client
        .head(url)
        .headers(headers)
        .send()
        .await
        .context(tr("无法连接到 S3 服务器", "Failed to connect to S3 server"))?;

    match resp.status() {
        s if s.is_success() => Ok(SyncTestResult {
            message: tr("S3 连接成功（远端已存在同步配置）", "S3 connected (remote sync config found)").to_string(),
            remote_exists: true,
        }),
        StatusCode::NOT_FOUND => Ok(SyncTestResult {
            message: tr("S3 连接成功（远端尚无配置，可点击上传）", "S3 connected (no remote config yet; click Upload to create)").to_string(),
            remote_exists: false,
        }),
        StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED => {
            bail!(tf!(
                "S3 鉴权失败 (HTTP {})，请检查 Access Key / Secret Key / Region 与权限",
                "S3 authentication failed (HTTP {}); check Access Key, Secret Key, Region, and permissions",
                resp.status().as_u16()
            ))
        }
        other => {
            bail!(tf!("S3 响应异常 (HTTP {})", "Unexpected S3 response (HTTP {})", other.as_u16()))
        }
    }
}

pub(super) async fn s3_put_object(cfg: &S3SyncConfig, payload: Vec<u8>) -> Result<()> {
    let (url, canonical_uri) = build_s3_object_url(cfg)?;
    let mut headers = sign_s3_headers(&Method::PUT, &url, &canonical_uri, &payload, cfg, Utc::now())?;
    headers.insert(
        CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );

    let client = build_http_client()?;
    let resp = client
        .put(url)
        .headers(headers)
        .body(payload)
        .send()
        .await
        .context(tr("上传配置到 S3 失败", "Failed to upload config to S3"))?;

    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(200).collect();
        bail!(tf!("S3 上传失败 (HTTP {}): {}", "S3 upload failed (HTTP {}): {}", status.as_u16(), snippet));
    }
    Ok(())
}

pub(super) async fn s3_get_object(cfg: &S3SyncConfig) -> Result<Option<Vec<u8>>> {
    let (url, canonical_uri) = build_s3_object_url(cfg)?;
    let headers = sign_s3_headers(&Method::GET, &url, &canonical_uri, &[], cfg, Utc::now())?;
    let client = build_http_client()?;
    let resp = client
        .get(url)
        .headers(headers)
        .send()
        .await
        .context(tr("从 S3 拉取配置失败", "Failed to pull config from S3"))?;

    if resp.status() == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !resp.status().is_success() {
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(200).collect();
        bail!(tf!("S3 拉取失败 (HTTP {}): {}", "S3 pull failed (HTTP {}): {}", status.as_u16(), snippet));
    }
    let bytes = resp
        .bytes()
        .await
        .context(tr("读取 S3 响应内容失败", "Failed to read S3 response body"))?;
    Ok(Some(bytes.to_vec()))
}

// ============================================================================
// WebDAV Storage
// ============================================================================

