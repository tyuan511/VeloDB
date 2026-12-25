use crate::{handle_request, JsonRpcRequest, JsonRpcResponse, McpSession};
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

const HTTP_IO_TIMEOUT: Duration = Duration::from_secs(15);

/// Runs a lightweight Streamable HTTP MCP endpoint (`POST /mcp`, `GET /health`)
/// using only Tokio TCP sockets so no heavy HTTP framework is added to the binary.
pub(crate) async fn run_http_mcp(
    bind_addr: &str,
    session: McpSession,
    explicit_token: Option<String>,
) -> std::io::Result<()> {
    let listener = TcpListener::bind(bind_addr).await?;
    let local_addr = listener.local_addr()?;

    let env_token = std::env::var("VELODB_MCP_TOKEN")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let provided_token = explicit_token
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or(env_token);

    if !local_addr.ip().is_loopback() && provided_token.is_none() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "Refusing to bind MCP HTTP server on a non-loopback address without --token or VELODB_MCP_TOKEN",
        ));
    }

    let auth_token = Arc::new(provided_token.unwrap_or_else(generate_ephemeral_token));
    let shared = Arc::new(Mutex::new(session));
    eprintln!(
        "VeloDB MCP Streamable HTTP server listening on http://{local_addr}/mcp (Authorization: Bearer {})",
        auth_token.as_str()
    );
    loop {
        let (stream, _) = listener.accept().await?;
        let sess = Arc::clone(&shared);
        let tok = Arc::clone(&auth_token);
        tokio::spawn(async move {
            let _ = handle_http_connection(stream, sess, local_addr, &tok).await;
        });
    }
}

fn is_allowed_host(host: &str, bound: SocketAddr) -> bool {
    let host_only = host.trim();
    if host_only.is_empty() {
        return false;
    }
    let normalized = if let Some(rest) = host_only.strip_prefix('[') {
        rest.split(']').next().unwrap_or("")
    } else {
        host_only.split(':').next().unwrap_or("")
    };
    if normalized.eq_ignore_ascii_case("localhost")
        || normalized == "127.0.0.1"
        || normalized == "::1"
    {
        return true;
    }
    normalized == bound.ip().to_string()
}

fn generate_ephemeral_token() -> String {
    let mut bytes = [0u8; 16];
    let mut filled = false;
    #[cfg(unix)]
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read as _;
        if f.read_exact(&mut bytes).is_ok() {
            filled = true;
        }
    }
    if !filled {
        use std::collections::hash_map::RandomState;
        use std::hash::{BuildHasher as _, Hasher as _};
        let s1 = RandomState::new().build_hasher().finish();
        let s2 = RandomState::new().build_hasher().finish();
        bytes[..8].copy_from_slice(&s1.to_le_bytes());
        bytes[8..].copy_from_slice(&s2.to_le_bytes());
    }
    let mut hex = String::with_capacity(36);
    hex.push_str("vdb_");
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

fn is_allowed_origin(origin: &str) -> bool {
    let trimmed = origin.trim();
    if trimmed.is_empty() {
        return true;
    }
    let rest = trimmed
        .strip_prefix("http://")
        .or_else(|| trimmed.strip_prefix("https://"));
    let Some(rest) = rest else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.contains('@') {
        return false;
    }
    let host = if let Some(after) = authority.strip_prefix('[') {
        after.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    let ab = a.as_bytes();
    let bb = b.as_bytes();
    if ab.len() != bb.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in ab.iter().zip(bb.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) async fn handle_http_connection(
    mut stream: TcpStream,
    session: Arc<Mutex<McpSession>>,
    bound: SocketAddr,
    auth_token: &str,
) -> std::io::Result<()> {
    let mut raw = Vec::with_capacity(4096);
    let mut buf = [0u8; 4096];
    let header_end = loop {
        let n = match tokio::time::timeout(HTTP_IO_TIMEOUT, stream.read(&mut buf)).await {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => return Err(e),
            Err(_) => {
                let _ = write_http_json(&mut stream, 408, &json!({"error": "request timeout"})).await;
                return Ok(());
            }
        };
        if n == 0 {
            return Ok(());
        }
        raw.extend_from_slice(&buf[..n]);
        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break pos + 4;
        }
        if raw.len() > 64 * 1024 {
            write_http_json(&mut stream, 431, &json!({"error": "headers too large"})).await?;
            return Ok(());
        }
    };

    let (method, path, content_len, is_chunked, host_hdr, origin_hdr, auth_hdr) = {
        let header_text = String::from_utf8_lossy(&raw[..header_end]);
        let mut lines = header_text.lines();
        let req_line = lines.next().unwrap_or("");
        let mut parts = req_line.split_whitespace();
        let method = parts.next().unwrap_or("").to_string();
        let raw_path = parts.next().unwrap_or("/");
        let path = raw_path.split('?').next().unwrap_or("/").to_string();

        let mut content_len = 0usize;
        let mut is_chunked = false;
        let mut host_hdr = None;
        let mut origin_hdr = None;
        let mut auth_hdr = None;
        for line in lines {
            if let Some((k, v)) = line.split_once(':') {
                let key = k.trim();
                let val = v.trim();
                if key.eq_ignore_ascii_case("content-length") {
                    content_len = val.parse().unwrap_or(0);
                } else if key.eq_ignore_ascii_case("transfer-encoding")
                    && val.to_ascii_lowercase().contains("chunked")
                {
                    is_chunked = true;
                } else if key.eq_ignore_ascii_case("host") {
                    host_hdr = Some(val.to_string());
                } else if key.eq_ignore_ascii_case("origin") {
                    origin_hdr = Some(val.to_string());
                } else if key.eq_ignore_ascii_case("authorization") {
                    auth_hdr = Some(val.to_string());
                }
            }
        }
        (method, path, content_len, is_chunked, host_hdr, origin_hdr, auth_hdr)
    };

    // Block DNS rebinding via Host header validation.
    if let Some(host) = host_hdr.as_deref() {
        if !is_allowed_host(host, bound) {
            write_http_json(&mut stream, 403, &json!({"error": "forbidden host"})).await?;
            return Ok(());
        }
    }
    // Block cross-origin browser requests per MCP Streamable HTTP security spec.
    if let Some(origin) = origin_hdr.as_deref() {
        if !is_allowed_origin(origin) {
            write_http_json(&mut stream, 403, &json!({"error": "forbidden origin"})).await?;
            return Ok(());
        }
    }

    if method == "OPTIONS" {
        let resp = "HTTP/1.1 204 No Content\r\nAllow: POST, GET, OPTIONS\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        stream.write_all(resp.as_bytes()).await?;
        return Ok(());
    }

    if method == "GET" && path == "/health" {
        write_http_json(
            &mut stream,
            200,
            &json!({"status": "ok", "server": "velodb-mcp", "version": env!("CARGO_PKG_VERSION")}),
        )
        .await?;
        return Ok(());
    }

    if !auth_token.is_empty() {
        let provided = auth_hdr
            .as_deref()
            .and_then(|v| v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")))
            .map(str::trim)
            .unwrap_or("");
        if !constant_time_eq(provided, auth_token) {
            write_http_json(
                &mut stream,
                401,
                &json!({"error": "unauthorized: valid Authorization: Bearer <token> required"}),
            )
            .await?;
            return Ok(());
        }
    }

    if is_chunked {
        write_http_json(
            &mut stream,
            501,
            &json!({"error": "Transfer-Encoding: chunked is not supported; send Content-Length"}),
        )
        .await?;
        return Ok(());
    }
    if content_len > 4 * 1024 * 1024 {
        write_http_json(&mut stream, 413, &json!({"error": "payload too large"})).await?;
        return Ok(());
    }
    while raw.len() < header_end + content_len {
        let n = match tokio::time::timeout(HTTP_IO_TIMEOUT, stream.read(&mut buf)).await {
            Ok(Ok(n)) => n,
            Ok(Err(e)) => return Err(e),
            Err(_) => {
                let _ = write_http_json(&mut stream, 408, &json!({"error": "body read timeout"})).await;
                return Ok(());
            }
        };
        if n == 0 {
            break;
        }
        raw.extend_from_slice(&buf[..n]);
    }
    if raw.len() < header_end + content_len {
        write_http_json(
            &mut stream,
            400,
            &json!({"error": "incomplete request body"}),
        )
        .await?;
        return Ok(());
    }
    let body = &raw[header_end..header_end + content_len];

    if method != "POST" || (path != "/mcp" && path != "/") {
        write_http_json(&mut stream, 404, &json!({"error": "Not found. POST /mcp"})).await?;
        return Ok(());
    }

    let req: JsonRpcRequest = match serde_json::from_slice(body) {
        Ok(r) => r,
        Err(e) => {
            let err_resp = JsonRpcResponse {
                jsonrpc: "2.0",
                id: Value::Null,
                result: None,
                error: Some(json!({"code": -32700, "message": format!("Parse error: {e}")})),
            };
            write_http_json(
                &mut stream,
                400,
                &serde_json::to_value(err_resp).unwrap_or(Value::Null),
            )
            .await?;
            return Ok(());
        }
    };
    let Some(id) = req.id.clone() else {
        let resp = "HTTP/1.1 202 Accepted\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        stream.write_all(resp.as_bytes()).await?;
        return Ok(());
    };

    // Clone the lightweight session handle so DB queries and interactive approval waits
    // do not block other HTTP requests on the shared mutex.
    let mut local_session = {
        let guard = session.lock().await;
        guard.clone()
    };
    let rpc_resp = handle_request(&mut local_session, id, &req.method, req.params).await;
    if req.method == "initialize"
        || (req.method == "tools/call" && local_session.active.is_some())
    {
        let mut guard = session.lock().await;
        if req.method == "initialize" && local_session.client_name.is_some() {
            guard.client_name = local_session.client_name;
        }
        if !guard.pinned && local_session.active.is_some() {
            let prev_id = guard.active.as_ref().map(|a| a.config().id.as_str());
            let next_id = local_session.active.as_ref().map(|a| a.config().id.as_str());
            let prev_db = guard.active.as_ref().map(|a| a.config().database.as_str());
            let next_db = local_session
                .active
                .as_ref()
                .map(|a| a.config().database.as_str());
            if prev_id != next_id || prev_db != next_db {
                guard.active = local_session.active;
            }
        }
    }
    let val = serde_json::to_value(rpc_resp).unwrap_or(Value::Null);
    write_http_json(&mut stream, 200, &val).await
}

async fn write_http_json(stream: &mut TcpStream, status: u16, body: &Value) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        408 => "Request Timeout",
        413 => "Payload Too Large",
        431 => "Request Header Fields Too Large",
        501 => "Not Implemented",
        _ => "Error",
    };
    let payload = serde_json::to_vec(body).unwrap_or_default();
    let header = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        payload.len()
    );
    tokio::time::timeout(HTTP_IO_TIMEOUT, async {
        stream.write_all(header.as_bytes()).await?;
        stream.write_all(&payload).await?;
        stream.flush().await
    })
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "HTTP write timed out"))?
}
