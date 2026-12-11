use std::collections::{BTreeMap, HashSet};
use std::net::IpAddr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use reqwest::header::{HeaderName, HeaderValue, HOST};
use reqwest::{Client, Method, StatusCode};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use url::Url;
use velodeck_core::resource::{ObjectStorageConfig, ObjectStorageProvider};
use velodeck_core::storage::{
    FileResourceProvider, ListPageResult, ObjectMetadata, StorageEntry, StorageError,
};

type HmacSha256 = Hmac<Sha256>;

const DEFAULT_TIMEOUT_SECS: u64 = 45;
const MAX_LIST_PAGES: usize = 50;
pub const DEFAULT_MULTIPART_THRESHOLD: u64 = 5 * 1024 * 1024;
pub const DEFAULT_MULTIPART_PART_SIZE: usize = 5 * 1024 * 1024;

#[derive(Clone)]
pub struct S3FileProvider {
    config: ObjectStorageConfig,
    client: Client,
}

impl S3FileProvider {
    pub fn new(config: ObjectStorageConfig) -> Result<Self, StorageError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(DEFAULT_TIMEOUT_SECS))
            .build()
            .map_err(|e| StorageError::Connection(format!("HTTP client init failed: {e}")))?;
        Ok(Self { config, client })
    }

    pub fn config(&self) -> &ObjectStorageConfig {
        &self.config
    }

    pub fn initial_path(&self) -> String {
        let trimmed = self.config.prefix.trim().trim_matches('/');
        if trimmed.is_empty() {
            "/".to_owned()
        } else {
            format!("/{trimmed}")
        }
    }

    pub async fn test_connection(&self) -> Result<usize, StorageError> {
        let prefix = dir_prefix_from_storage_path(&self.initial_path());
        let page = self.list_objects_v2(&prefix, Some("/"), None, 1).await?;
        Ok(page.entries.len())
    }

    fn effective_region(&self) -> &str {
        let region = self.config.region.trim();
        if region.is_empty() {
            match self.config.provider {
                ObjectStorageProvider::CloudflareR2 => "auto",
                _ => "us-east-1",
            }
        } else {
            region
        }
    }

    fn normalized_endpoint(&self) -> Result<Url, StorageError> {
        let raw = self.config.endpoint.trim().trim_end_matches('/');
        let base = if raw.is_empty() {
            match self.config.provider {
                ObjectStorageProvider::AwsS3 => {
                    format!("https://s3.{}.amazonaws.com", self.effective_region())
                }
                _ => {
                    return Err(StorageError::Connection(
                        "Object storage endpoint URL is required".to_owned(),
                    ));
                }
            }
        } else if raw.contains("://") {
            raw.to_owned()
        } else {
            format!("https://{raw}")
        };

        Url::parse(&base)
            .map_err(|e| StorageError::Connection(format!("Invalid endpoint URL '{base}': {e}")))
    }

    fn resolve_target(
        &self,
        key: &str,
        query_pairs: &[(&str, &str)],
    ) -> Result<(String, String, String), StorageError> {
        let bucket = self.config.bucket.trim();
        if bucket.is_empty() {
            return Err(StorageError::Connection(
                "Bucket name is required".to_owned(),
            ));
        }

        let endpoint = self.normalized_endpoint()?;
        let scheme = endpoint.scheme();
        let host = endpoint
            .host_str()
            .ok_or_else(|| StorageError::Connection("Endpoint URL has no host".to_owned()))?;
        let port_suffix = endpoint
            .port()
            .map(|p| format!(":{p}"))
            .unwrap_or_default();
        let base_path = endpoint.path().trim_end_matches('/');

        let is_ip_or_local =
            host.parse::<IpAddr>().is_ok() || host.eq_ignore_ascii_case("localhost");
        let use_path_style =
            self.config.force_path_style || is_ip_or_local || bucket.contains('.');

        let clean_key = key.trim_start_matches('/');
        let (host_header, raw_path) = if use_path_style {
            let authority = format!("{host}{port_suffix}");
            let path = if clean_key.is_empty() {
                format!("{base_path}/{bucket}")
            } else {
                format!("{base_path}/{bucket}/{clean_key}")
            };
            (authority, path)
        } else {
            let authority = format!("{bucket}.{host}{port_suffix}");
            let path = if clean_key.is_empty() {
                if base_path.is_empty() {
                    "/".to_owned()
                } else {
                    format!("{base_path}/")
                }
            } else {
                format!("{base_path}/{clean_key}")
            };
            (authority, path)
        };

        let canonical_uri = encode_s3_uri_path(&raw_path);
        let canonical_query = build_canonical_query(query_pairs);
        let mut full_url = format!("{scheme}://{host_header}{canonical_uri}");
        if !canonical_query.is_empty() {
            full_url.push('?');
            full_url.push_str(&canonical_query);
        }

        Ok((full_url, host_header, canonical_uri))
    }

    async fn send_signed(
        &self,
        method: Method,
        key: &str,
        query_pairs: &[(&str, &str)],
        payload: Vec<u8>,
        extra_headers: &[(&str, &str)],
    ) -> Result<reqwest::Response, StorageError> {
        let (url, host_header, canonical_uri) = self.resolve_target(key, query_pairs)?;
        self.send_signed_to(
            method,
            &url,
            &host_header,
            &canonical_uri,
            query_pairs,
            payload,
            extra_headers,
        )
        .await
    }

    #[allow(clippy::too_many_arguments)]
    async fn send_signed_to(
        &self,
        method: Method,
        url: &str,
        host_header: &str,
        canonical_uri: &str,
        query_pairs: &[(&str, &str)],
        payload: Vec<u8>,
        extra_headers: &[(&str, &str)],
    ) -> Result<reqwest::Response, StorageError> {
        let access_key = self.config.access_key_id.trim();
        let secret_key = self.config.secret_access_key.trim();
        if access_key.is_empty() || secret_key.is_empty() {
            return Err(StorageError::PermissionDenied(
                "Access Key ID and Secret Access Key are required".to_owned(),
            ));
        }

        let canonical_query = build_canonical_query(query_pairs);
        let region = self.effective_region();
        let now = Utc::now();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();
        let payload_hash = hex::encode(Sha256::digest(&payload));

        let mut signed_map: BTreeMap<String, String> = BTreeMap::new();
        signed_map.insert("host".to_owned(), host_header.to_owned());
        signed_map.insert("x-amz-content-sha256".to_owned(), payload_hash.clone());
        signed_map.insert("x-amz-date".to_owned(), amz_date.clone());
        let session_token = self
            .config
            .session_token
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        if !session_token.is_empty() {
            signed_map.insert("x-amz-security-token".to_owned(), session_token.to_owned());
        }
        for (name, val) in extra_headers {
            signed_map.insert(name.to_ascii_lowercase(), val.trim().to_owned());
        }

        let mut canonical_headers = String::new();
        let mut signed_headers = String::new();
        for (idx, (k, v)) in signed_map.iter().enumerate() {
            canonical_headers.push_str(k);
            canonical_headers.push(':');
            canonical_headers.push_str(v);
            canonical_headers.push('\n');
            if idx > 0 {
                signed_headers.push(';');
            }
            signed_headers.push_str(k);
        }

        let canonical_request = format!(
            "{}\n{}\n{}\n{}\n{}\n{}",
            method.as_str(),
            canonical_uri,
            canonical_query,
            canonical_headers,
            signed_headers,
            payload_hash
        );
        let canonical_req_hash = hex::encode(Sha256::digest(canonical_request.as_bytes()));
        let scope = format!("{date_stamp}/{region}/s3/aws4_request");
        let string_to_sign =
            format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{canonical_req_hash}");

        let signing_key = derive_signing_key(secret_key, &date_stamp, region, "s3");
        let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));
        let authorization = format!(
            "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
        );

        let mut req = self.client.request(method, url);
        req = req.header(HOST, host_header);
        for (k, v) in &signed_map {
            if k == "host" {
                continue;
            }
            let hname = HeaderName::from_bytes(k.as_bytes())
                .map_err(|e| StorageError::Connection(format!("Invalid header {k}: {e}")))?;
            let hval = HeaderValue::from_str(v)
                .map_err(|e| StorageError::Connection(format!("Invalid header value: {e}")))?;
            req = req.header(hname, hval);
        }
        req = req.header("authorization", authorization);
        if !payload.is_empty() {
            req = req.body(payload);
        }

        req.send()
            .await
            .map_err(|e| StorageError::Connection(format!("S3 request failed: {e}")))
    }

    pub async fn list_buckets(&self) -> Result<Vec<String>, StorageError> {
        let endpoint = self.normalized_endpoint()?;
        let scheme = endpoint.scheme();
        let host = endpoint
            .host_str()
            .ok_or_else(|| StorageError::Connection("Endpoint URL has no host".to_owned()))?;
        let port_suffix = endpoint
            .port()
            .map(|p| format!(":{p}"))
            .unwrap_or_default();
        let host_header = format!("{host}{port_suffix}");
        let base_path = endpoint.path().trim_end_matches('/');
        let raw_path = if base_path.is_empty() {
            "/".to_owned()
        } else {
            format!("{base_path}/")
        };
        let canonical_uri = encode_s3_uri_path(&raw_path);
        let url = format!("{scheme}://{host_header}{canonical_uri}");

        let resp = self
            .send_signed_to(
                Method::GET,
                &url,
                &host_header,
                &canonical_uri,
                &[],
                Vec::new(),
                &[],
            )
            .await?;
        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| StorageError::Io(format!("Failed reading S3 buckets response: {e}")))?;
        if !status.is_success() {
            return Err(map_s3_http_error(status, &body));
        }
        parse_list_buckets_xml(&body)
    }

    pub async fn list_page(
        &self,
        path: &str,
        continuation_token: Option<&str>,
        max_keys: usize,
    ) -> Result<ListPageResult, StorageError> {
        let prefix = dir_prefix_from_storage_path(path);
        let page = self
            .list_objects_v2(&prefix, Some("/"), continuation_token, max_keys.clamp(1, 1000))
            .await?;
        let mut entries = page.entries;
        StorageEntry::sort(&mut entries);
        let next_cursor = if page.is_truncated {
            page.next_token
        } else {
            None
        };
        Ok(ListPageResult {
            entries,
            next_cursor,
        })
    }

    pub async fn head_metadata(&self, remote_path: &str) -> Result<ObjectMetadata, StorageError> {
        let key = object_key_from_storage_path(remote_path)?;
        let resp = self
            .send_signed(Method::HEAD, &key, &[], Vec::new(), &[])
            .await?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Err(StorageError::NotFound(remote_path.to_owned()));
        }
        if !status.is_success() {
            let msg = resp.text().await.unwrap_or_default();
            return Err(map_s3_http_error(status, &msg));
        }
        let header_str = |name: reqwest::header::HeaderName| {
            resp.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let header_name_str = |name: &str| {
            resp.headers()
                .get(name)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
        };
        let mut custom = Vec::new();
        for (name, value) in resp.headers() {
            let lower = name.as_str().to_ascii_lowercase();
            if let Some(meta_key) = lower.strip_prefix("x-amz-meta-") {
                if let Ok(val) = value.to_str() {
                    custom.push((meta_key.to_owned(), val.trim().to_owned()));
                }
            }
        }
        custom.sort_by(|a, b| a.0.cmp(&b.0));

        Ok(ObjectMetadata {
            content_type: header_str(reqwest::header::CONTENT_TYPE),
            content_length: resp
                .headers()
                .get(reqwest::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok()),
            etag: header_str(reqwest::header::ETAG).map(|s| s.trim_matches('"').to_owned()),
            last_modified: header_str(reqwest::header::LAST_MODIFIED),
            storage_class: header_name_str("x-amz-storage-class"),
            cache_control: header_str(reqwest::header::CACHE_CONTROL),
            custom,
        })
    }

    pub fn presign_get_url(
        &self,
        remote_path: &str,
        expires_secs: u64,
    ) -> Result<String, StorageError> {
        self.presign_get_url_at(remote_path, expires_secs, Utc::now())
    }

    pub fn presign_get_url_at(
        &self,
        remote_path: &str,
        expires_secs: u64,
        now: DateTime<Utc>,
    ) -> Result<String, StorageError> {
        let access_key = self.config.access_key_id.trim();
        let secret_key = self.config.secret_access_key.trim();
        if access_key.is_empty() || secret_key.is_empty() {
            return Err(StorageError::PermissionDenied(
                "Access Key ID and Secret Access Key are required".to_owned(),
            ));
        }

        let key = object_key_from_storage_path(remote_path)?;
        let (base_url, host_header, canonical_uri) = self.resolve_target(&key, &[])?;
        let scheme = base_url.split("://").next().unwrap_or("https");
        let region = self.effective_region();
        let amz_date = now.format("%Y%m%dT%H%M%SZ").to_string();
        let date_stamp = now.format("%Y%m%d").to_string();
        let scope = format!("{date_stamp}/{region}/s3/aws4_request");
        let credential = format!("{access_key}/{scope}");
        let exp = expires_secs.clamp(1, 604_800).to_string();

        let mut query_pairs: Vec<(&str, &str)> = vec![
            ("X-Amz-Algorithm", "AWS4-HMAC-SHA256"),
            ("X-Amz-Credential", &credential),
            ("X-Amz-Date", &amz_date),
            ("X-Amz-Expires", &exp),
            ("X-Amz-SignedHeaders", "host"),
        ];
        let session_token = self
            .config
            .session_token
            .as_deref()
            .map(str::trim)
            .unwrap_or("");
        if !session_token.is_empty() {
            query_pairs.push(("X-Amz-Security-Token", session_token));
        }

        let canonical_query = build_canonical_query(&query_pairs);
        let canonical_headers = format!("host:{host_header}\n");
        let canonical_request = format!(
            "GET\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\nhost\nUNSIGNED-PAYLOAD"
        );
        let canonical_req_hash = hex::encode(Sha256::digest(canonical_request.as_bytes()));
        let string_to_sign =
            format!("AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{canonical_req_hash}");
        let signing_key = derive_signing_key(secret_key, &date_stamp, region, "s3");
        let signature = hex::encode(hmac_sha256(&signing_key, string_to_sign.as_bytes()));

        Ok(format!(
            "{scheme}://{host_header}{canonical_uri}?{canonical_query}&X-Amz-Signature={signature}"
        ))
    }

    pub async fn download_to_file_with_progress(
        &self,
        remote_path: &str,
        local_path: &Path,
        cancel: &AtomicBool,
        on_progress: &(dyn Fn(u64, Option<u64>) + Send + Sync),
    ) -> Result<u64, StorageError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(StorageError::Io("Transfer cancelled".to_owned()));
        }
        let key = object_key_from_storage_path(remote_path)?;
        let mut resp = self
            .send_signed(Method::GET, &key, &[], Vec::new(), &[])
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_s3_http_error(status, &body));
        }
        let total = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok());

        if let Some(parent) = local_path.parent() {
            if !parent.as_os_str().is_empty() {
                tokio::fs::create_dir_all(parent)
                    .await
                    .map_err(|e| StorageError::Io(e.to_string()))?;
            }
        }
        let mut file = tokio::fs::File::create(local_path)
            .await
            .map_err(|e| StorageError::Io(e.to_string()))?;
        let mut done = 0u64;
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| StorageError::Io(format!("Failed reading download stream: {e}")))?
        {
            if cancel.load(Ordering::Relaxed) {
                drop(file);
                let _ = tokio::fs::remove_file(local_path).await;
                return Err(StorageError::Io("Transfer cancelled".to_owned()));
            }
            file.write_all(&chunk)
                .await
                .map_err(|e| StorageError::Io(e.to_string()))?;
            done += chunk.len() as u64;
            on_progress(done, total);
        }
        if done == 0 {
            on_progress(0, total);
        }
        file.flush()
            .await
            .map_err(|e| StorageError::Io(e.to_string()))?;
        file.shutdown()
            .await
            .map_err(|e| StorageError::Io(e.to_string()))?;
        Ok(done)
    }

    pub async fn upload_from_file_with_progress(
        &self,
        local_path: &Path,
        remote_path: &str,
        cancel: &AtomicBool,
        on_progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<u64, StorageError> {
        self.upload_from_file_with_threshold(
            local_path,
            remote_path,
            DEFAULT_MULTIPART_THRESHOLD,
            DEFAULT_MULTIPART_PART_SIZE,
            cancel,
            on_progress,
        )
        .await
    }

    pub(crate) async fn upload_from_file_with_threshold(
        &self,
        local_path: &Path,
        remote_path: &str,
        threshold: u64,
        part_size: usize,
        cancel: &AtomicBool,
        on_progress: &(dyn Fn(u64, u64) + Send + Sync),
    ) -> Result<u64, StorageError> {
        if self.config.read_only {
            return Err(StorageError::ReadOnly);
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(StorageError::Io("Transfer cancelled".to_owned()));
        }
        let meta = tokio::fs::metadata(local_path)
            .await
            .map_err(|e| StorageError::Io(e.to_string()))?;
        let total_size = meta.len();

        if total_size <= threshold {
            let bytes = tokio::fs::read(local_path)
                .await
                .map_err(|e| StorageError::Io(e.to_string()))?;
            self.write_bytes(remote_path, &bytes).await?;
            on_progress(total_size, total_size);
            return Ok(total_size);
        }

        let key = object_key_from_storage_path(remote_path)?;
        let part_cap = part_size.max(1);
        let init_resp = self
            .send_signed(Method::POST, &key, &[("uploads", "")], Vec::new(), &[])
            .await?;
        let init_status = init_resp.status();
        let init_body = init_resp.text().await.unwrap_or_default();
        if !init_status.is_success() {
            return Err(map_s3_http_error(init_status, &init_body));
        }
        let upload_id = parse_upload_id_xml(&init_body)?;

        let mut file = match tokio::fs::File::open(local_path).await {
            Ok(f) => f,
            Err(e) => {
                let _ = self.abort_multipart_upload(&key, &upload_id).await;
                return Err(StorageError::Io(e.to_string()));
            }
        };

        let mut parts: Vec<(usize, String)> = Vec::new();
        let mut uploaded = 0u64;
        let mut part_number = 0usize;

        loop {
            if cancel.load(Ordering::Relaxed) {
                let _ = self.abort_multipart_upload(&key, &upload_id).await;
                return Err(StorageError::Io("Transfer cancelled".to_owned()));
            }

            let mut chunk = Vec::with_capacity(part_cap);
            let mut buf = vec![0u8; 64 * 1024];
            while chunk.len() < part_cap {
                let want = (part_cap - chunk.len()).min(buf.len());
                match file.read(&mut buf[..want]).await {
                    Ok(0) => break,
                    Ok(n) => chunk.extend_from_slice(&buf[..n]),
                    Err(e) => {
                        let _ = self.abort_multipart_upload(&key, &upload_id).await;
                        return Err(StorageError::Io(e.to_string()));
                    }
                }
            }
            if chunk.is_empty() {
                break;
            }

            part_number += 1;
            let part_num_str = part_number.to_string();
            let chunk_len = chunk.len() as u64;
            let part_resp = match self
                .send_signed(
                    Method::PUT,
                    &key,
                    &[("partNumber", &part_num_str), ("uploadId", &upload_id)],
                    chunk,
                    &[],
                )
                .await
            {
                Ok(r) => r,
                Err(err) => {
                    let _ = self.abort_multipart_upload(&key, &upload_id).await;
                    return Err(err);
                }
            };
            let part_status = part_resp.status();
            let etag = part_resp
                .headers()
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(|s| s.trim().to_owned())
                .unwrap_or_else(|| format!("\"part-{part_number}\""));
            if !part_status.is_success() {
                let body = part_resp.text().await.unwrap_or_default();
                let _ = self.abort_multipart_upload(&key, &upload_id).await;
                return Err(map_s3_http_error(part_status, &body));
            }
            parts.push((part_number, etag));
            uploaded += chunk_len;
            on_progress(uploaded, total_size);
        }

        let mut complete_xml = String::from("<CompleteMultipartUpload>");
        for (num, etag) in parts {
            complete_xml.push_str(&format!(
                "<Part><PartNumber>{num}</PartNumber><ETag>{}</ETag></Part>",
                xml_escape(&etag)
            ));
        }
        complete_xml.push_str("</CompleteMultipartUpload>");

        let complete_resp = match self
            .send_signed(
                Method::POST,
                &key,
                &[("uploadId", &upload_id)],
                complete_xml.into_bytes(),
                &[("content-type", "application/xml")],
            )
            .await
        {
            Ok(r) => r,
            Err(err) => {
                let _ = self.abort_multipart_upload(&key, &upload_id).await;
                return Err(err);
            }
        };
        let complete_status = complete_resp.status();
        if !complete_status.is_success() {
            let body = complete_resp.text().await.unwrap_or_default();
            let _ = self.abort_multipart_upload(&key, &upload_id).await;
            return Err(map_s3_http_error(complete_status, &body));
        }

        Ok(uploaded)
    }

    async fn abort_multipart_upload(&self, key: &str, upload_id: &str) -> Result<(), StorageError> {
        let _ = self
            .send_signed(Method::DELETE, key, &[("uploadId", upload_id)], Vec::new(), &[])
            .await?;
        Ok(())
    }

    async fn list_objects_v2(
        &self,
        prefix: &str,
        delimiter: Option<&str>,
        continuation_token: Option<&str>,
        max_keys: usize,
    ) -> Result<ListPage, StorageError> {
        let max_keys_str = max_keys.to_string();
        let mut query: Vec<(&str, &str)> = vec![("list-type", "2"), ("max-keys", &max_keys_str)];
        if !prefix.is_empty() {
            query.push(("prefix", prefix));
        }
        if let Some(delim) = delimiter {
            query.push(("delimiter", delim));
        }
        if let Some(token) = continuation_token {
            query.push(("continuation-token", token));
        }

        let resp = self
            .send_signed(Method::GET, "", &query, Vec::new(), &[])
            .await?;
        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| StorageError::Io(format!("Failed reading S3 list response: {e}")))?;
        if !status.is_success() {
            return Err(map_s3_http_error(status, &body));
        }

        parse_list_objects_v2_xml(&body, prefix)
    }

    async fn list_all_keys_under_prefix(&self, prefix: &str) -> Result<Vec<String>, StorageError> {
        let mut keys = Vec::new();
        let mut token: Option<String> = None;
        for _ in 0..MAX_LIST_PAGES {
            let page = self
                .list_objects_v2(prefix, None, token.as_deref(), 1000)
                .await?;
            keys.extend(page.raw_keys);
            if page.is_truncated && page.next_token.is_some() {
                token = page.next_token;
            } else {
                break;
            }
        }
        Ok(keys)
    }

    async fn head_exists(&self, key: &str) -> Result<Option<u64>, StorageError> {
        let resp = self
            .send_signed(Method::HEAD, key, &[], Vec::new(), &[])
            .await?;
        let status = resp.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            let msg = resp.text().await.unwrap_or_default();
            return Err(map_s3_http_error(status, &msg));
        }
        let len = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(0);
        Ok(Some(len))
    }

    async fn copy_object(&self, from_key: &str, to_key: &str) -> Result<(), StorageError> {
        let bucket = self.config.bucket.trim();
        let copy_source = encode_s3_uri_path(&format!(
            "/{bucket}/{}",
            from_key.trim_start_matches('/')
        ));
        let resp = self
            .send_signed(
                Method::PUT,
                to_key,
                &[],
                Vec::new(),
                &[("x-amz-copy-source", &copy_source)],
            )
            .await?;
        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if !status.is_success() {
            return Err(map_s3_http_error(status, &body));
        }
        Ok(())
    }

    async fn delete_object(&self, key: &str) -> Result<(), StorageError> {
        let resp = self
            .send_signed(Method::DELETE, key, &[], Vec::new(), &[])
            .await?;
        let status = resp.status();
        if status.is_success() || status == StatusCode::NOT_FOUND {
            return Ok(());
        }
        let body = resp.text().await.unwrap_or_default();
        Err(map_s3_http_error(status, &body))
    }
}

#[async_trait]
impl FileResourceProvider for S3FileProvider {
    async fn list(&self, path: &str) -> Result<Vec<StorageEntry>, StorageError> {
        let prefix = dir_prefix_from_storage_path(path);
        let mut entries = Vec::new();
        let mut seen_paths = HashSet::new();
        let mut token: Option<String> = None;

        for _ in 0..MAX_LIST_PAGES {
            let page = self
                .list_objects_v2(&prefix, Some("/"), token.as_deref(), 1000)
                .await?;
            for entry in page.entries {
                if seen_paths.insert(entry.path.clone()) {
                    entries.push(entry);
                }
            }
            if page.is_truncated && page.next_token.is_some() {
                token = page.next_token;
            } else {
                break;
            }
        }

        StorageEntry::sort(&mut entries);
        Ok(entries)
    }

    async fn read_bytes(&self, path: &str, max_bytes: usize) -> Result<Vec<u8>, StorageError> {
        let key = object_key_from_storage_path(path)?;
        let extra: Vec<(&str, String)> = if max_bytes > 0 && max_bytes < usize::MAX {
            vec![("range", format!("bytes=0-{}", max_bytes.saturating_sub(1)))]
        } else {
            Vec::new()
        };
        let extra_refs: Vec<(&str, &str)> = extra.iter().map(|(k, v)| (*k, v.as_str())).collect();

        let resp = self
            .send_signed(Method::GET, &key, &[], Vec::new(), &extra_refs)
            .await?;
        let status = resp.status();
        if status == StatusCode::RANGE_NOT_SATISFIABLE {
            if let Some(0) = self.head_exists(&key).await? {
                return Ok(Vec::new());
            }
        }
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_s3_http_error(status, &body));
        }
        let mut bytes = resp
            .bytes()
            .await
            .map_err(|e| StorageError::Io(format!("Failed reading S3 object: {e}")))?
            .to_vec();
        if bytes.len() > max_bytes {
            bytes.truncate(max_bytes);
        }
        Ok(bytes)
    }

    async fn write_bytes(&self, path: &str, data: &[u8]) -> Result<(), StorageError> {
        if self.config.read_only {
            return Err(StorageError::ReadOnly);
        }
        let key = object_key_from_storage_path(path)?;
        let resp = self
            .send_signed(Method::PUT, &key, &[], data.to_vec(), &[])
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_s3_http_error(status, &body));
        }
        Ok(())
    }

    async fn mkdir(&self, path: &str) -> Result<(), StorageError> {
        if self.config.read_only {
            return Err(StorageError::ReadOnly);
        }
        let key = object_key_from_storage_path(path)?;
        let marker = format!("{}/", key.trim_end_matches('/'));
        let resp = self
            .send_signed(Method::PUT, &marker, &[], Vec::new(), &[])
            .await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(map_s3_http_error(status, &body));
        }
        Ok(())
    }

    async fn delete(&self, path: &str, is_dir: bool) -> Result<(), StorageError> {
        if self.config.read_only {
            return Err(StorageError::ReadOnly);
        }
        let key = object_key_from_storage_path(path)?;
        if !is_dir {
            return self.delete_object(&key).await;
        }
        let prefix = format!("{}/", key.trim_end_matches('/'));
        let keys = self.list_all_keys_under_prefix(&prefix).await?;
        for child_key in keys {
            self.delete_object(&child_key).await?;
        }
        self.delete_object(&prefix).await
    }

    async fn rename(&self, from: &str, to: &str) -> Result<(), StorageError> {
        if self.config.read_only {
            return Err(StorageError::ReadOnly);
        }
        let from_key = object_key_from_storage_path(from)?;
        let to_key = object_key_from_storage_path(to)?;
        if from_key == to_key {
            return Ok(());
        }

        if self.head_exists(&from_key).await?.is_some() {
            self.copy_object(&from_key, &to_key).await?;
            return self.delete_object(&from_key).await;
        }

        let from_prefix = format!("{}/", from_key.trim_end_matches('/'));
        let to_prefix = format!("{}/", to_key.trim_end_matches('/'));
        let keys = self.list_all_keys_under_prefix(&from_prefix).await?;
        if keys.is_empty() {
            return Err(StorageError::NotFound(format!("S3 object not found: {from}")));
        }

        for old_key in keys {
            if let Some(rel) = old_key.strip_prefix(&from_prefix) {
                let new_key = format!("{to_prefix}{rel}");
                self.copy_object(&old_key, &new_key).await?;
                self.delete_object(&old_key).await?;
            }
        }
        Ok(())
    }

    async fn download_to_file(
        &self,
        remote_path: &str,
        local_path: &Path,
    ) -> Result<u64, StorageError> {
        let cancel = AtomicBool::new(false);
        self.download_to_file_with_progress(remote_path, local_path, &cancel, &|_, _| {})
            .await
    }

    async fn upload_from_file(
        &self,
        local_path: &Path,
        remote_path: &str,
    ) -> Result<u64, StorageError> {
        let cancel = AtomicBool::new(false);
        self.upload_from_file_with_progress(local_path, remote_path, &cancel, &|_, _| {})
            .await
    }
}

struct ListPage {
    entries: Vec<StorageEntry>,
    raw_keys: Vec<String>,
    is_truncated: bool,
    next_token: Option<String>,
}

fn dir_prefix_from_storage_path(path: &str) -> String {
    let trimmed = path.trim().trim_matches('/');
    if trimmed.is_empty() {
        String::new()
    } else {
        format!("{trimmed}/")
    }
}

fn object_key_from_storage_path(path: &str) -> Result<String, StorageError> {
    let key = path.trim().trim_start_matches('/').to_owned();
    if key.is_empty() {
        return Err(StorageError::NotFound("Empty S3 object key".to_owned()));
    }
    Ok(key)
}

fn parse_list_objects_v2_xml(xml: &str, current_prefix: &str) -> Result<ListPage, StorageError> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| StorageError::Io(format!("Invalid S3 XML response: {e}")))?;

    let mut entries = Vec::new();
    let mut raw_keys = Vec::new();
    let mut seen_dirs = HashSet::new();
    let mut is_truncated = false;
    let mut next_token = None;

    for node in doc.descendants().filter(|n| n.is_element()) {
        match node.tag_name().name() {
            "IsTruncated" => {
                if let Some(txt) = node.text() {
                    is_truncated = txt.trim().eq_ignore_ascii_case("true");
                }
            }
            "NextContinuationToken" => {
                if let Some(txt) = node.text() {
                    let trimmed = txt.trim();
                    if !trimmed.is_empty() {
                        next_token = Some(trimmed.to_owned());
                    }
                }
            }
            "CommonPrefixes" => {
                let Some(pref_node) = node
                    .children()
                    .find(|c| c.is_element() && c.tag_name().name() == "Prefix")
                else {
                    continue;
                };
                let Some(full_prefix) = pref_node.text() else {
                    continue;
                };
                let rel = full_prefix
                    .strip_prefix(current_prefix)
                    .unwrap_or(full_prefix)
                    .trim_end_matches('/');
                if rel.is_empty() {
                    continue;
                }
                let entry_path = format!("/{}", full_prefix.trim_matches('/'));
                if seen_dirs.insert(entry_path.clone()) {
                    entries.push(StorageEntry {
                        name: rel.to_owned(),
                        path: entry_path,
                        is_dir: true,
                        size: 0,
                        modified_at: None,
                        permissions: None,
                        etag: None,
                    });
                }
            }
            "Contents" => {
                let mut key: Option<String> = None;
                let mut size: u64 = 0;
                let mut modified_at: Option<u64> = None;
                let mut etag: Option<String> = None;

                for child in node.children().filter(|c| c.is_element()) {
                    let txt = child.text().map(str::trim).unwrap_or("");
                    match child.tag_name().name() {
                        "Key" => key = Some(txt.to_owned()),
                        "Size" => size = txt.parse::<u64>().unwrap_or(0),
                        "LastModified" => {
                            modified_at = chrono::DateTime::parse_from_rfc3339(txt)
                                .ok()
                                .map(|dt| dt.timestamp().max(0) as u64);
                        }
                        "ETag" => {
                            let cleaned = txt.trim_matches('"');
                            if !cleaned.is_empty() {
                                etag = Some(cleaned.to_owned());
                            }
                        }
                        _ => {}
                    }
                }

                let Some(full_key) = key else {
                    continue;
                };
                if full_key.is_empty() {
                    continue;
                }
                raw_keys.push(full_key.clone());

                if full_key == current_prefix || full_key.ends_with('/') {
                    continue;
                }

                let rel_name = full_key
                    .strip_prefix(current_prefix)
                    .unwrap_or(&full_key)
                    .trim_matches('/');
                if rel_name.is_empty() {
                    continue;
                }

                entries.push(StorageEntry {
                    name: rel_name.to_owned(),
                    path: format!("/{}", full_key.trim_start_matches('/')),
                    is_dir: false,
                    size,
                    modified_at,
                    permissions: None,
                    etag,
                });
            }
            _ => {}
        }
    }

    Ok(ListPage {
        entries,
        raw_keys,
        is_truncated,
        next_token,
    })
}

fn parse_list_buckets_xml(xml: &str) -> Result<Vec<String>, StorageError> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| StorageError::Io(format!("Invalid S3 buckets XML: {e}")))?;
    let mut names: Vec<String> = doc
        .descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == "Bucket")
        .filter_map(|bucket| {
            bucket
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "Name")
                .and_then(|c| c.text())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .collect();
    names.sort();
    names.dedup();
    Ok(names)
}

fn parse_upload_id_xml(xml: &str) -> Result<String, StorageError> {
    let doc = roxmltree::Document::parse(xml)
        .map_err(|e| StorageError::Io(format!("Invalid multipart init XML: {e}")))?;
    doc.descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "UploadId")
        .and_then(|n| n.text())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .ok_or_else(|| StorageError::Io("Missing UploadId in multipart init response".to_owned()))
}

fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn map_s3_http_error(status: StatusCode, body: &str) -> StorageError {
    let xml_msg = roxmltree::Document::parse(body).ok().and_then(|doc| {
        let code = doc
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "Code")
            .and_then(|n| n.text())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let message = doc
            .descendants()
            .find(|n| n.is_element() && n.tag_name().name() == "Message")
            .and_then(|n| n.text())
            .map(str::trim)
            .filter(|s| !s.is_empty());
        match (code, message) {
            (Some(c), Some(m)) => Some(format!("{c}: {m}")),
            (None, Some(m)) => Some(m.to_owned()),
            (Some(c), None) => Some(c.to_owned()),
            (None, None) => None,
        }
    });

    let detail = xml_msg.unwrap_or_else(|| {
        let snippet: String = body.trim().chars().take(180).collect();
        if snippet.is_empty() {
            format!("HTTP {}", status.as_u16())
        } else {
            format!("HTTP {}: {snippet}", status.as_u16())
        }
    });

    match status {
        StatusCode::NOT_FOUND => StorageError::NotFound(detail),
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => StorageError::PermissionDenied(detail),
        _ => StorageError::Io(detail),
    }
}

fn build_canonical_query(pairs: &[(&str, &str)]) -> String {
    let mut encoded: Vec<(String, String)> = pairs
        .iter()
        .map(|(k, v)| (uri_encode(k, true), uri_encode(v, true)))
        .collect();
    encoded.sort();
    encoded
        .into_iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("&")
}

fn encode_s3_uri_path(path: &str) -> String {
    path.split('/')
        .map(|seg| uri_encode(seg, true))
        .collect::<Vec<_>>()
        .join("/")
}

fn uri_encode(input: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        let is_unreserved = matches!(
            byte,
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~'
        ) || (!encode_slash && byte == b'/');
        if is_unreserved {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC can accept keys of any size");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn derive_signing_key(secret: &str, date_stamp: &str, region: &str, service: &str) -> Vec<u8> {
    let k_date = hmac_sha256(format!("AWS4{secret}").as_bytes(), date_stamp.as_bytes());
    let k_region = hmac_sha256(&k_date, region.as_bytes());
    let k_service = hmac_sha256(&k_region, service.as_bytes());
    hmac_sha256(&k_service, b"aws4_request")
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    fn test_s3_config(endpoint: String) -> ObjectStorageConfig {
        ObjectStorageConfig {
            id: "s3-test".into(),
            name: "MinIO Local".into(),
            provider: ObjectStorageProvider::Minio,
            endpoint,
            region: "us-east-1".into(),
            bucket: "velodeck-bucket".into(),
            prefix: String::new(),
            access_key_id: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            session_token: None,
            force_path_style: true,
            env: "dev".into(),
            label: String::new(),
            color: "#f59e0b".into(),
            group: None,
            tags: Vec::new(),
            pinned: false,
            read_only: false,
            mcp_allowed: true,
            last_connected_at: None,
        }
    }

    #[test]
    fn canonical_query_sorts_lexicographically_and_encodes_prefix() {
        let q = build_canonical_query(&[
            ("prefix", "logs/2026 01/"),
            ("delimiter", "/"),
            ("list-type", "2"),
            ("max-keys", "1000"),
        ]);
        assert_eq!(
            q,
            "delimiter=%2F&list-type=2&max-keys=1000&prefix=logs%2F2026%2001%2F"
        );
    }

    #[test]
    fn parses_list_objects_v2_folders_and_files() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListBucketResult xmlns="http://s3.amazonaws.com/doc/2006-03-01/">
  <Name>velodeck-bucket</Name>
  <Prefix>logs/</Prefix>
  <IsTruncated>true</IsTruncated>
  <NextContinuationToken>tok-2</NextContinuationToken>
  <CommonPrefixes><Prefix>logs/2026/</Prefix></CommonPrefixes>
  <Contents>
    <Key>logs/</Key>
    <Size>0</Size>
  </Contents>
  <Contents>
    <Key>logs/app.log</Key>
    <LastModified>2026-12-01T10:15:30.000Z</LastModified>
    <ETag>"abc123"</ETag>
    <Size>512</Size>
  </Contents>
</ListBucketResult>"#;

        let page = parse_list_objects_v2_xml(xml, "logs/").unwrap();
        assert!(page.is_truncated);
        assert_eq!(page.next_token.as_deref(), Some("tok-2"));
        assert_eq!(page.entries.len(), 2);
        assert!(page.entries[0].is_dir);
        assert_eq!(page.entries[0].name, "2026");
        assert_eq!(page.entries[0].path, "/logs/2026");
        assert!(!page.entries[1].is_dir);
        assert_eq!(page.entries[1].name, "app.log");
        assert_eq!(page.entries[1].path, "/logs/app.log");
        assert_eq!(page.entries[1].size, 512);
        assert_eq!(page.entries[1].etag.as_deref(), Some("abc123"));
        assert!(page.entries[1].modified_at.is_some());
    }

    #[test]
    fn resolves_path_style_and_virtual_hosted_urls() {
        let path_cfg = test_s3_config("http://127.0.0.1:9000".into());
        let p1 = S3FileProvider::new(path_cfg).unwrap();
        let (url1, host1, uri1) = p1.resolve_target("dir/file name.txt", &[]).unwrap();
        assert_eq!(host1, "127.0.0.1:9000");
        assert_eq!(uri1, "/velodeck-bucket/dir/file%20name.txt");
        assert_eq!(
            url1,
            "http://127.0.0.1:9000/velodeck-bucket/dir/file%20name.txt"
        );

        let mut vhost_cfg = test_s3_config("https://s3.us-east-1.amazonaws.com".into());
        vhost_cfg.force_path_style = false;
        let p2 = S3FileProvider::new(vhost_cfg).unwrap();
        let (url2, host2, uri2) = p2.resolve_target("", &[("list-type", "2")]).unwrap();
        assert_eq!(host2, "velodeck-bucket.s3.us-east-1.amazonaws.com");
        assert_eq!(uri2, "/");
        assert_eq!(
            url2,
            "https://velodeck-bucket.s3.us-east-1.amazonaws.com/?list-type=2"
        );
    }

    #[tokio::test]
    async fn s3_provider_roundtrips_against_mock_s3_server() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let server_store = Arc::clone(&store);

        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let store = Arc::clone(&server_store);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0_u8; 4096];
                    let header_end;
                    loop {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let header_text = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let mut lines = header_text.lines();
                    let req_line = lines.next().unwrap_or("");
                    let mut parts = req_line.split_whitespace();
                    let method = parts.next().unwrap_or("");
                    let target = parts.next().unwrap_or("/");
                    let mut content_length = 0usize;
                    let mut copy_source: Option<String> = None;
                    let mut has_auth = false;
                    for line in lines {
                        if let Some((k, v)) = line.split_once(':') {
                            let kl = k.trim().to_ascii_lowercase();
                            let vt = v.trim();
                            if kl == "content-length" {
                                content_length = vt.parse().unwrap_or(0);
                            } else if kl == "x-amz-copy-source" {
                                copy_source = Some(vt.to_owned());
                            } else if kl == "authorization" && vt.starts_with("AWS4-HMAC-SHA256") {
                                has_auth = true;
                            }
                        }
                    }
                    while buf.len() < header_end + content_length {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    if !has_auth {
                        let _ = sock
                            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
                            .await;
                        return;
                    }

                    let body = buf[header_end..header_end + content_length].to_vec();
                    let (path_only, query_only) = target.split_once('?').unwrap_or((target, ""));
                    let key = path_only
                        .strip_prefix("/velodeck-bucket/")
                        .or_else(|| path_only.strip_prefix("/velodeck-bucket"))
                        .unwrap_or("")
                        .to_owned();

                    let (status_line, resp_body): (&str, Vec<u8>) = match method {
                        "GET" if query_only.contains("list-type=2") => {
                            let map = store.lock().unwrap();
                            let mut prefix = "";
                            let mut delim = "";
                            for pair in query_only.split('&') {
                                if let Some((k, v)) = pair.split_once('=') {
                                    if k == "prefix" {
                                        prefix = v;
                                    } else if k == "delimiter" {
                                        delim = v;
                                    }
                                }
                            }
                            let prefix = prefix.replace("%2F", "/").replace("%20", " ");
                            let delim = delim.replace("%2F", "/");
                            let mut common = HashSet::new();
                            let mut contents = String::new();
                            for (k, val) in map.iter() {
                                if !k.starts_with(&prefix) {
                                    continue;
                                }
                                let rem = &k[prefix.len()..];
                                if !delim.is_empty() {
                                    if let Some(idx) = rem.find(&delim) {
                                        common.insert(format!("{}{}/", prefix, &rem[..idx]));
                                        continue;
                                    }
                                }
                                contents.push_str(&format!(
                                    "<Contents><Key>{k}</Key><Size>{}</Size><ETag>\"etag-{}\"</ETag></Contents>",
                                    val.len(),
                                    val.len()
                                ));
                            }
                            let common_xml: String = common
                                .into_iter()
                                .map(|p| format!("<CommonPrefixes><Prefix>{p}</Prefix></CommonPrefixes>"))
                                .collect();
                            let xml = format!(
                                "<ListBucketResult><IsTruncated>false</IsTruncated>{common_xml}{contents}</ListBucketResult>"
                            );
                            ("200 OK", xml.into_bytes())
                        }
                        "PUT" => {
                            let mut map = store.lock().unwrap();
                            if let Some(src) = copy_source {
                                let src_key = src
                                    .strip_prefix("/velodeck-bucket/")
                                    .unwrap_or("")
                                    .to_owned();
                                if let Some(existing) = map.get(&src_key).cloned() {
                                    map.insert(key, existing);
                                    ("200 OK", b"<CopyObjectResult/>".to_vec())
                                } else {
                                    ("404 Not Found", Vec::new())
                                }
                            } else {
                                map.insert(key, body);
                                ("200 OK", Vec::new())
                            }
                        }
                        "HEAD" => {
                            let map = store.lock().unwrap();
                            if map.contains_key(&key) {
                                ("200 OK", Vec::new())
                            } else {
                                ("404 Not Found", Vec::new())
                            }
                        }
                        "GET" => {
                            let map = store.lock().unwrap();
                            if let Some(data) = map.get(&key) {
                                ("200 OK", data.clone())
                            } else {
                                ("404 Not Found", b"<Error><Code>NoSuchKey</Code></Error>".to_vec())
                            }
                        }
                        "DELETE" => {
                            let mut map = store.lock().unwrap();
                            map.remove(&key);
                            ("204 No Content", Vec::new())
                        }
                        _ => ("400 Bad Request", Vec::new()),
                    };

                    let resp = format!(
                        "HTTP/1.1 {status_line}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        resp_body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.write_all(&resp_body).await;
                });
            }
        });

        let cfg = test_s3_config(format!("http://{addr}"));
        let provider = S3FileProvider::new(cfg).unwrap();

        assert_eq!(provider.test_connection().await.unwrap(), 0);
        provider.mkdir("/reports").await.unwrap();
        provider
            .write_bytes("/reports/q4.csv", b"id,total\n1,42\n")
            .await
            .unwrap();

        let root_entries = provider.list("/").await.unwrap();
        assert_eq!(root_entries.len(), 1);
        assert!(root_entries[0].is_dir);
        assert_eq!(root_entries[0].name, "reports");

        let report_entries = provider.list("/reports").await.unwrap();
        assert_eq!(report_entries.len(), 1);
        assert_eq!(report_entries[0].name, "q4.csv");
        assert_eq!(report_entries[0].size, 14);

        let bytes = provider.read_bytes("/reports/q4.csv", 1024).await.unwrap();
        assert_eq!(bytes, b"id,total\n1,42\n");

        provider
            .rename("/reports/q4.csv", "/reports/q4_final.csv")
            .await
            .unwrap();
        let after_rename = provider.list("/reports").await.unwrap();
        assert_eq!(after_rename.len(), 1);
        assert_eq!(after_rename[0].name, "q4_final.csv");

        provider.delete("/reports", true).await.unwrap();
        let after_delete = provider.list("/").await.unwrap();
        assert!(after_delete.is_empty());

        server.abort();
    }

    #[test]
    fn presign_get_url_signs_query_parameters_deterministically() {
        let ts = chrono::DateTime::parse_from_rfc3339("2026-12-10T01:02:03Z")
            .unwrap()
            .with_timezone(&Utc);
        let path_cfg = test_s3_config("http://127.0.0.1:9000".into());
        let p1 = S3FileProvider::new(path_cfg).unwrap();
        let u1 = p1
            .presign_get_url_at("/reports/q4 report.csv", 0, ts)
            .unwrap();
        assert!(u1.starts_with(
            "http://127.0.0.1:9000/velodeck-bucket/reports/q4%20report.csv?"
        ));
        assert!(u1.contains("X-Amz-Algorithm=AWS4-HMAC-SHA256"));
        assert!(u1.contains("X-Amz-Expires=1"));
        assert!(u1.contains("X-Amz-Date=20261210T010203Z"));
        assert!(u1.contains("&X-Amz-Signature="));

        let mut vhost_cfg = test_s3_config("https://s3.us-east-1.amazonaws.com".into());
        vhost_cfg.force_path_style = false;
        let p2 = S3FileProvider::new(vhost_cfg).unwrap();
        let u2 = p2.presign_get_url_at("/data/dump.json", 999_999, ts).unwrap();
        assert!(u2.starts_with(
            "https://velodeck-bucket.s3.us-east-1.amazonaws.com/data/dump.json?"
        ));
        assert!(u2.contains("X-Amz-Expires=604800"));
        assert!(u2.contains("&X-Amz-Signature="));
    }

    #[test]
    fn parses_list_buckets_xml_sorted() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<ListAllMyBucketsResult>
  <Buckets>
    <Bucket><Name>zeta-logs</Name></Bucket>
    <Bucket><Name>alpha-data</Name></Bucket>
    <Bucket><Name>zeta-logs</Name></Bucket>
  </Buckets>
</ListAllMyBucketsResult>"#;
        let buckets = parse_list_buckets_xml(xml).unwrap();
        assert_eq!(buckets, vec!["alpha-data", "zeta-logs"]);
    }

    #[tokio::test]
    async fn multipart_upload_head_metadata_and_pagination_against_mock_s3() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let store: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::new(Mutex::new(HashMap::new()));
        let uploads: Arc<Mutex<HashMap<String, Vec<(usize, Vec<u8>)>>>> =
            Arc::new(Mutex::new(HashMap::new()));
        store
            .lock()
            .unwrap()
            .insert("items/a.txt".into(), b"aaa".to_vec());
        store
            .lock()
            .unwrap()
            .insert("items/b.txt".into(), b"bbb".to_vec());

        let s_store = Arc::clone(&store);
        let s_uploads = Arc::clone(&uploads);
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    break;
                };
                let store = Arc::clone(&s_store);
                let uploads = Arc::clone(&s_uploads);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut tmp = [0_u8; 4096];
                    let header_end;
                    loop {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = pos + 4;
                            break;
                        }
                    }
                    let header_text = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let req_line = header_text.lines().next().unwrap_or("");
                    let mut parts = req_line.split_whitespace();
                    let method = parts.next().unwrap_or("");
                    let target = parts.next().unwrap_or("/");
                    let mut content_length = 0usize;
                    for line in header_text.lines().skip(1) {
                        if let Some((k, v)) = line.split_once(':') {
                            if k.trim().eq_ignore_ascii_case("content-length") {
                                content_length = v.trim().parse().unwrap_or(0);
                            }
                        }
                    }
                    while buf.len() < header_end + content_length {
                        let n = sock.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let body = buf[header_end..header_end + content_length].to_vec();
                    let (path_only, query_only) = target.split_once('?').unwrap_or((target, ""));
                    let key = path_only
                        .strip_prefix("/velodeck-bucket/")
                        .or_else(|| path_only.strip_prefix("/velodeck-bucket"))
                        .unwrap_or("")
                        .to_owned();

                    let mut extra_headers = String::new();
                    let (status_line, resp_body): (&str, Vec<u8>) = match method {
                        "GET" if query_only.contains("list-type=2") => {
                            if query_only.contains("continuation-token=p2") {
                                (
                                    "200 OK",
                                    b"<ListBucketResult><IsTruncated>false</IsTruncated><Contents><Key>items/b.txt</Key><Size>3</Size></Contents></ListBucketResult>".to_vec(),
                                )
                            } else {
                                (
                                    "200 OK",
                                    b"<ListBucketResult><IsTruncated>true</IsTruncated><NextContinuationToken>p2</NextContinuationToken><Contents><Key>items/a.txt</Key><Size>3</Size></Contents></ListBucketResult>".to_vec(),
                                )
                            }
                        }
                        "GET" if path_only == "/" => (
                            "200 OK",
                            b"<ListAllMyBucketsResult><Buckets><Bucket><Name>velodeck-bucket</Name></Bucket><Bucket><Name>archive-bucket</Name></Bucket></Buckets></ListAllMyBucketsResult>".to_vec(),
                        ),
                        "POST" if query_only.contains("uploads") => {
                            uploads.lock().unwrap().insert("up-1".into(), Vec::new());
                            (
                                "200 OK",
                                b"<InitiateMultipartUploadResult><UploadId>up-1</UploadId></InitiateMultipartUploadResult>".to_vec(),
                            )
                        }
                        "PUT" if query_only.contains("uploadId=up-1") => {
                            let part_num = query_only
                                .split('&')
                                .find_map(|p| p.strip_prefix("partNumber="))
                                .and_then(|s| s.parse::<usize>().ok())
                                .unwrap_or(1);
                            uploads
                                .lock()
                                .unwrap()
                                .entry("up-1".into())
                                .or_default()
                                .push((part_num, body));
                            extra_headers.push_str("ETag: \"part-etag\"\r\n");
                            ("200 OK", Vec::new())
                        }
                        "POST" if query_only.contains("uploadId=up-1") => {
                            let mut part_list =
                                uploads.lock().unwrap().remove("up-1").unwrap_or_default();
                            part_list.sort_by_key(|(n, _)| *n);
                            let mut combined = Vec::new();
                            for (_, data) in part_list {
                                combined.extend_from_slice(&data);
                            }
                            store.lock().unwrap().insert(key, combined);
                            ("200 OK", b"<CompleteMultipartUploadResult/>".to_vec())
                        }
                        "HEAD" => {
                            let map = store.lock().unwrap();
                            if let Some(data) = map.get(&key) {
                                extra_headers.push_str(&format!(
                                    "Content-Length: {}\r\nContent-Type: application/octet-stream\r\nETag: \"abc\"\r\nx-amz-storage-class: STANDARD_IA\r\nx-amz-meta-owner: velodeck\r\n",
                                    data.len()
                                ));
                                ("200 OK", Vec::new())
                            } else {
                                ("404 Not Found", Vec::new())
                            }
                        }
                        _ => ("400 Bad Request", Vec::new()),
                    };

                    let resp = format!(
                        "HTTP/1.1 {status_line}\r\n{extra_headers}Content-Length: {}\r\nConnection: close\r\n\r\n",
                        resp_body.len()
                    );
                    let _ = sock.write_all(resp.as_bytes()).await;
                    let _ = sock.write_all(&resp_body).await;
                });
            }
        });

        let provider = S3FileProvider::new(test_s3_config(format!("http://{addr}"))).unwrap();
        let buckets = provider.list_buckets().await.unwrap();
        assert_eq!(buckets, vec!["archive-bucket", "velodeck-bucket"]);

        let p1 = provider.list_page("/items", None, 1).await.unwrap();
        assert_eq!(p1.entries.len(), 1);
        assert_eq!(p1.entries[0].name, "a.txt");
        assert_eq!(p1.next_cursor.as_deref(), Some("p2"));

        let p2 = provider
            .list_page("/items", p1.next_cursor.as_deref(), 1)
            .await
            .unwrap();
        assert_eq!(p2.entries.len(), 1);
        assert_eq!(p2.entries[0].name, "b.txt");
        assert!(p2.next_cursor.is_none());

        let tmp = tempfile::tempdir().unwrap();
        let src_file = tmp.path().join("big.bin");
        std::fs::write(&src_file, b"abcdefghij").unwrap();
        let cancel = AtomicBool::new(false);
        let uploaded = provider
            .upload_from_file_with_threshold(&src_file, "/big.bin", 3, 4, &cancel, &|_, _| {})
            .await
            .unwrap();
        assert_eq!(uploaded, 10);
        assert_eq!(store.lock().unwrap().get("big.bin").unwrap(), b"abcdefghij");

        let meta = provider.head_metadata("/big.bin").await.unwrap();
        assert_eq!(meta.content_length, Some(10));
        assert_eq!(meta.content_type.as_deref(), Some("application/octet-stream"));
        assert_eq!(meta.etag.as_deref(), Some("abc"));
        assert_eq!(meta.storage_class.as_deref(), Some("STANDARD_IA"));
        assert_eq!(meta.custom, vec![("owner".into(), "velodeck".into())]);

        server.abort();
    }
}
