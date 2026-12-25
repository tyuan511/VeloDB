use velodb_core::{AdapterError, AdapterResult, ConnectionConfig, SshTunnelConfig, SslMode};
use velodb_core::i18n::tr;
use velodb_core::tf;
use russh::client::{self, Handle, KeyboardInteractiveAuthResponse};
#[cfg(unix)]
use russh::keys::agent::client::AgentClient;
#[cfg(unix)]
use russh::keys::agent::AgentIdentity;
use russh::keys::{
    check_known_hosts, known_hosts::learn_known_hosts, load_secret_key, PublicKeyOrCertificate,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::sync::Mutex;
use tokio::task::AbortHandle;
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshConfigHostEntry {
    pub alias: String,
    pub host_name: String,
    pub port: u16,
    pub user: String,
    pub identity_file: Option<String>,
}

/// Parses an OpenSSH `~/.ssh/config` file into concrete host entries (skipping wildcard-only patterns
/// while inheriting defaults from `Host *` blocks).
pub fn parse_ssh_config(content: &str) -> Vec<SshConfigHostEntry> {
    #[derive(Default, Clone)]
    struct Block {
        patterns: Vec<String>,
        host_name: Option<String>,
        port: Option<u16>,
        user: Option<String>,
        identity_file: Option<String>,
    }

    let mut blocks: Vec<Block> = Vec::new();
    let mut current: Option<Block> = None;

    for raw_line in content.lines() {
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let (key, val) = if let Some((k, v)) = line.split_once('=') {
            (k.trim(), v.trim())
        } else {
            let mut parts = line.splitn(2, |c: char| c.is_whitespace());
            let k = parts.next().unwrap_or("").trim();
            let v = parts.next().unwrap_or("").trim();
            (k, v)
        };
        if key.is_empty() || val.is_empty() {
            continue;
        }
        let unquote = |s: &str| s.trim_matches(|c| c == '"' || c == '\'').to_string();
        if key.eq_ignore_ascii_case("Host") {
            if let Some(prev) = current.take() {
                blocks.push(prev);
            }
            let patterns = val
                .split_whitespace()
                .map(unquote)
                .filter(|s| !s.is_empty())
                .collect();
            current = Some(Block {
                patterns,
                ..Default::default()
            });
        } else if let Some(ref mut blk) = current {
            match key.to_ascii_lowercase().as_str() {
                "hostname" => {
                    if blk.host_name.is_none() {
                        blk.host_name = Some(unquote(val));
                    }
                }
                "port" => {
                    if blk.port.is_none() {
                        blk.port = unquote(val).parse::<u16>().ok();
                    }
                }
                "user" => {
                    if blk.user.is_none() {
                        blk.user = Some(unquote(val));
                    }
                }
                "identityfile"
                    if blk.identity_file.is_none() => {
                        blk.identity_file = Some(unquote(val));
                    }
                _ => {}
            }
        }
    }
    if let Some(last) = current {
        blocks.push(last);
    }

    let mut wildcard_port: Option<u16> = None;
    let mut wildcard_user: Option<String> = None;
    let mut wildcard_id: Option<String> = None;
    for b in &blocks {
        if b.patterns.iter().any(|p| p == "*") {
            if wildcard_port.is_none() {
                wildcard_port = b.port;
            }
            if wildcard_user.is_none() {
                wildcard_user = b.user.clone();
            }
            if wildcard_id.is_none() {
                wildcard_id = b.identity_file.clone();
            }
        }
    }

    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for b in blocks {
        for pat in b.patterns {
            if pat.contains('*') || pat.contains('?') || pat.starts_with('!') {
                continue;
            }
            if !seen.insert(pat.clone()) {
                continue;
            }
            let host_name = b.host_name.clone().unwrap_or_else(|| pat.clone());
            let port = b.port.or(wildcard_port).unwrap_or(22);
            let user = b
                .user
                .clone()
                .or_else(|| wildcard_user.clone())
                .unwrap_or_else(|| std::env::var("USER").unwrap_or_else(|_| "root".into()));
            let identity_file = b.identity_file.clone().or_else(|| wildcard_id.clone());
            out.push(SshConfigHostEntry {
                alias: pat,
                host_name,
                port,
                user,
                identity_file,
            });
        }
    }
    out
}

pub fn load_user_ssh_config_hosts() -> Vec<SshConfigHostEntry> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let path = home.join(".ssh").join("config");
    let Ok(content) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    parse_ssh_config(&content)
}

/// Detects an active SSH agent socket (`SSH_AUTH_SOCK` or common macOS 1Password agent paths).
pub fn detect_ssh_agent_socket() -> Option<PathBuf> {
    if let Ok(sock) = std::env::var("SSH_AUTH_SOCK") {
        let p = PathBuf::from(sock.trim());
        if !sock.trim().is_empty() && p.exists() {
            return Some(p);
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(home) = dirs::home_dir() {
        for rel in [
            "Library/Group Containers/2BUA8C4S2C.com.1password/t/agent.sock",
            ".1password/agent.sock",
        ] {
            let p = home.join(rel);
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

/// Heuristic check for connection/tunnel drops (e.g. after macOS sleep/wake or server idle timeout).
pub fn is_likely_disconnect_error(err_msg: &str) -> bool {
    let lower = err_msg.to_ascii_lowercase();
    [
        "connection closed",
        "connection reset",
        "broken pipe",
        "unexpected eof",
        "early eof",
        "server closed the connection",
        "terminating connection",
        "channel closed",
        "transport error",
        "io error",
        "socket closed",
        "ssh channel",
        "ssh transport",
        "ssh disconnect",
        "ssh connection",
        "ssh 连接",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
}

struct TunnelHandler {
    host: String,
    port: u16,
}

impl client::Handler for TunnelHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let key = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key,
            PublicKeyOrCertificate::Certificate(_) => return Ok(true),
        };
        match check_known_hosts(&self.host, self.port, key) {
            Ok(true) => Ok(true),
            Err(russh::keys::Error::KeyChanged { .. }) => Ok(false),
            Ok(false) | Err(_) => {
                let _ = learn_known_hosts(&self.host, self.port, key);
                Ok(true)
            }
        }
    }
}

pub struct SshTunnelGuard {
    local_port: u16,
    accept_task: AbortHandle,
    _session: Option<Arc<Mutex<Arc<Handle<TunnelHandler>>>>>,
}

impl SshTunnelGuard {
    pub fn local_port(&self) -> u16 {
        self.local_port
    }
}

impl Drop for SshTunnelGuard {
    fn drop(&mut self) {
        self.accept_task.abort();
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        if let Some(home) = dirs::home_dir() {
            return home.join(rest);
        }
    } else if trimmed == "~" {
        if let Some(home) = dirs::home_dir() {
            return home;
        }
    }
    PathBuf::from(trimmed)
}

fn resolve_target_endpoint(config: &ConnectionConfig) -> AdapterResult<(String, u16)> {
    if config.driver.is_file_based() {
        return Err(AdapterError::InvalidConfig(
            tr(
                "文件型数据库不支持 SSH 隧道",
                "SSH tunnels are not supported for file-based databases",
            )
            .into(),
        ));
    }
    if config.driver.uses_uri_form() {
        let raw_uri = config
            .driver_uri
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AdapterError::InvalidConfig(tr("缺少连接 URI", "Missing connection URI").into())
            })?;
        let parsed = Url::parse(raw_uri).map_err(|e| {
            AdapterError::InvalidConfig(tf!("URI 解析失败: {e}", "Failed to parse URI: {e}"))
        })?;
        if parsed.scheme().eq_ignore_ascii_case("mongodb+srv") {
            return Err(AdapterError::InvalidConfig(
                tr(
                    "mongodb+srv:// 集群地址不支持 SSH 端口转发，请使用标准 mongodb://host:port 连接",
                    "SSH port forwarding is not supported for mongodb+srv:// URIs; use a standard mongodb://host:port URI instead",
                )
                .into(),
            ));
        }
        let host = parsed
            .host_str()
            .filter(|h| !h.is_empty())
            .ok_or_else(|| {
                AdapterError::InvalidConfig(
                    tr("连接 URI 缺少主机名", "Connection URI is missing a hostname").into(),
                )
            })?
            .to_string();
        let port = parsed.port().unwrap_or_else(|| config.driver.default_port());
        return Ok((host, port));
    }

    let host = if config.host.trim().is_empty() {
        "127.0.0.1".to_string()
    } else {
        config.host.trim().to_string()
    };
    let port = if config.port == 0 {
        config.driver.default_port()
    } else {
        config.port
    };
    Ok((host, port))
}

fn rewrite_config_for_tunnel(config: &ConnectionConfig, local_port: u16) -> AdapterResult<ConnectionConfig> {
    let mut next = config.clone();
    next.ssh = None;
    // Traffic is forwarded to 127.0.0.1:<local_port>, so hostname-bound VerifyFull
    // would fail CN/SAN matching against loopback; keep TLS encryption with Require.
    if next.ssl_mode == SslMode::VerifyFull {
        next.ssl_mode = SslMode::Require;
    }
    if config.driver.uses_uri_form() {
        let raw_uri = config
            .driver_uri
            .as_deref()
            .map(str::trim)
            .ok_or_else(|| {
                AdapterError::InvalidConfig(tr("缺少连接 URI", "Missing connection URI").into())
            })?;
        let mut parsed = Url::parse(raw_uri).map_err(|e| {
            AdapterError::InvalidConfig(tf!("URI 解析失败: {e}", "Failed to parse URI: {e}"))
        })?;
        parsed.set_host(Some("127.0.0.1")).map_err(|_| {
            AdapterError::InvalidConfig(
                tr("无法重写 URI 主机地址", "Failed to rewrite URI host").into(),
            )
        })?;
        parsed.set_port(Some(local_port)).map_err(|_| {
            AdapterError::InvalidConfig(
                tr("无法重写 URI 端口", "Failed to rewrite URI port").into(),
            )
        })?;
        if config.driver == velodb_core::DbDriver::Mongodb {
            let has_direct = parsed
                .query_pairs()
                .any(|(k, _)| k.eq_ignore_ascii_case("directConnection"));
            if !has_direct {
                parsed
                    .query_pairs_mut()
                    .append_pair("directConnection", "true");
            }
        }
        next.driver_uri = Some(parsed.to_string());
    } else {
        next.host = "127.0.0.1".to_string();
        next.port = local_port;
    }
    Ok(next)
}

async fn establish_ssh_session(ssh: &SshTunnelConfig) -> AdapterResult<Handle<TunnelHandler>> {
    let ssh_host = ssh.host.trim();
    if ssh_host.is_empty() {
        return Err(AdapterError::InvalidConfig(
            tr("SSH 跳板机地址不能为空", "SSH bastion host cannot be empty").into(),
        ));
    }
    let ssh_user = ssh.username.trim();
    if ssh_user.is_empty() {
        return Err(AdapterError::InvalidConfig(
            tr("SSH 用户名不能为空", "SSH username cannot be empty").into(),
        ));
    }
    let ssh_port = if ssh.port == 0 { 22 } else { ssh.port };

    let client_cfg = Arc::new(client::Config {
        nodelay: true,
        inactivity_timeout: None,
        keepalive_interval: Some(Duration::from_secs(15)),
        keepalive_max: 3,
        ..Default::default()
    });

    let handler = TunnelHandler {
        host: ssh_host.to_string(),
        port: ssh_port,
    };

    let mut session = tokio::time::timeout(
        Duration::from_secs(15),
        client::connect(client_cfg, (ssh_host, ssh_port), handler),
    )
    .await
    .map_err(|_| {
        AdapterError::Connection(tf!(
            "SSH 连接超时 ({ssh_host}:{ssh_port})",
            "SSH connection timed out ({ssh_host}:{ssh_port})"
        ))
    })?
    .map_err(|e| {
        AdapterError::Connection(tf!(
            "SSH 连接失败 ({ssh_host}:{ssh_port}): {e}",
            "SSH connection failed ({ssh_host}:{ssh_port}): {e}"
        ))
    })?;

    if ssh.auth_type.eq_ignore_ascii_case("agent") {
        #[cfg(unix)]
        {
            let sock = detect_ssh_agent_socket().ok_or_else(|| {
                AdapterError::Connection(
                    tr(
                        "未检测到可用的 SSH Agent（请确认 SSH_AUTH_SOCK 或 1Password SSH Agent 已启用）",
                        "No available SSH agent detected (ensure SSH_AUTH_SOCK or 1Password SSH Agent is enabled)",
                    )
                    .into(),
                )
            })?;
            let mut agent = AgentClient::connect_uds(&sock).await.map_err(|e| {
                AdapterError::Connection(tf!(
                    "连接 SSH Agent 失败 ({}): {e}",
                    "Failed to connect to SSH agent ({}): {e}",
                    sock.display()
                ))
            })?;
            let identities = agent.request_identities().await.map_err(|e| {
                AdapterError::Connection(tf!(
                    "读取 SSH Agent 密钥列表失败: {e}",
                    "Failed to list SSH agent identities: {e}"
                ))
            })?;
            if identities.is_empty() {
                return Err(AdapterError::Connection(
                    tr(
                        "SSH Agent 中没有任何已加载的密钥（可执行 `ssh-add` 添加私钥）",
                        "No keys loaded in SSH agent (run `ssh-add` to add a private key)",
                    )
                    .into(),
                ));
            }
            let hash_alg = session
                .best_supported_rsa_hash()
                .await
                .map_err(|e| {
                    AdapterError::Connection(tf!(
                        "协商 SSH 密钥算法失败: {e}",
                        "Failed to negotiate SSH key algorithm: {e}"
                    ))
                })?
                .flatten();
            let mut authed = false;
            let mut last_err = None;
            for identity in identities {
                let pub_key = match identity {
                    AgentIdentity::PublicKey { key, .. } => key,
                    AgentIdentity::Certificate { certificate, .. } => {
                        russh::keys::ssh_key::PublicKey::from(certificate.public_key().clone())
                    }
                };
                match session
                    .authenticate_publickey_with(ssh_user, pub_key, hash_alg, &mut agent)
                    .await
                {
                    Ok(res) if res.success() => {
                        authed = true;
                        break;
                    }
                    Ok(_) => {}
                    Err(e) => {
                        last_err = Some(e.to_string());
                    }
                }
            }
            if !authed {
                let detail = last_err
                    .map(|e| tf!("（{e}）", " ({e})"))
                    .unwrap_or_default();
                return Err(AdapterError::Connection(tf!(
                    "SSH Agent 认证被跳板机拒绝，请检查用户名及 Agent 中的密钥{detail}",
                    "SSH agent authentication rejected by bastion; check username and loaded keys{detail}"
                )));
            }
        }
        #[cfg(not(unix))]
        {
            return Err(AdapterError::InvalidConfig(
                tr(
                    "当前平台暂不支持 Unix SSH Agent，请改用私钥或密码认证",
                    "Unix SSH agent is not supported on this platform; use a private key or password instead",
                )
                .into(),
            ));
        }
    } else if ssh.auth_type.eq_ignore_ascii_case("password") {
        let password = ssh
            .password
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                AdapterError::InvalidConfig(
                    tr("请输入 SSH 登录密码", "Please enter the SSH password").into(),
                )
            })?;
        let auth = session
            .authenticate_password(ssh_user, password)
            .await
            .map_err(|e| {
                AdapterError::Connection(tf!(
                    "SSH 密码认证失败: {e}",
                    "SSH password authentication failed: {e}"
                ))
            })?;
        if !auth.success() {
            // Many bastions disable plain "password" auth in favor of PAM "keyboard-interactive".
            let mut kbi = session
                .authenticate_keyboard_interactive_start(ssh_user, None::<String>)
                .await
                .map_err(|e| {
                    AdapterError::Connection(tf!(
                        "SSH 认证失败: {e}",
                        "SSH authentication failed: {e}"
                    ))
                })?;
            let mut authed = matches!(kbi, KeyboardInteractiveAuthResponse::Success);
            let mut rounds = 0u8;
            while let KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } = kbi {
                rounds += 1;
                if rounds > 4 {
                    break;
                }
                let responses = vec![password.to_string(); prompts.len()];
                kbi = session
                    .authenticate_keyboard_interactive_respond(responses)
                    .await
                    .map_err(|e| {
                        AdapterError::Connection(tf!(
                            "SSH 交互认证失败: {e}",
                            "SSH keyboard-interactive authentication failed: {e}"
                        ))
                    })?;
                if matches!(kbi, KeyboardInteractiveAuthResponse::Success) {
                    authed = true;
                    break;
                }
            }
            if !authed {
                return Err(AdapterError::Connection(
                    tr("SSH 用户名或密码错误", "Invalid SSH username or password").into(),
                ));
            }
        }
    } else {
        let raw_key_path = ssh.private_key_path.trim();
        if raw_key_path.is_empty() {
            return Err(AdapterError::InvalidConfig(
                tr("请填写 SSH 私钥路径", "Please enter the SSH private key path").into(),
            ));
        }
        let key_path = expand_tilde(raw_key_path);
        let passphrase = ssh.passphrase.as_deref().filter(|s| !s.is_empty());
        let key_pair = load_secret_key(&key_path, passphrase).map_err(|e| {
            AdapterError::Connection(tf!(
                "读取 SSH 私钥失败 ({}): {e}",
                "Failed to read SSH private key ({}): {e}",
                key_path.display()
            ))
        })?;
        let hash_alg = session
            .best_supported_rsa_hash()
            .await
            .map_err(|e| {
                AdapterError::Connection(tf!(
                    "协商 SSH 密钥算法失败: {e}",
                    "Failed to negotiate SSH key algorithm: {e}"
                ))
            })?
            .flatten();
        let auth = session
            .authenticate_publickey(
                ssh_user,
                russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key_pair), hash_alg),
            )
            .await
            .map_err(|e| {
                AdapterError::Connection(tf!(
                    "SSH 公钥认证失败: {e}",
                    "SSH public key authentication failed: {e}"
                ))
            })?;
        if !auth.success() {
            return Err(AdapterError::Connection(
                tr(
                    "SSH 公钥认证被跳板机拒绝，请检查用户名与公钥",
                    "SSH public key authentication rejected by bastion; check username and key",
                )
                .into(),
            ));
        }
    }

    Ok(session)
}

pub async fn open_tunnel_for_config(
    config: &ConnectionConfig,
) -> AdapterResult<Option<(ConnectionConfig, SshTunnelGuard)>> {
    let Some(ssh) = config.ssh.as_ref().filter(|s| s.enabled) else {
        return Ok(None);
    };
    let proto = ssh.protocol.trim().to_ascii_lowercase();
    if proto == "socks5" || proto == "http" || proto == "http_connect" {
        return open_proxy_tunnel_for_config(config, ssh, proto == "socks5").await;
    }
    let (target_host, target_port) = resolve_target_endpoint(config)?;
    let initial_session = Arc::new(establish_ssh_session(ssh).await?);
    let session_slot = Arc::new(Mutex::new(initial_session));
    let ssh_cfg = ssh.clone();

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| {
        AdapterError::Connection(tf!(
            "绑定本地隧道端口失败: {e}",
            "Failed to bind local tunnel port: {e}"
        ))
    })?;
    let local_port = listener
        .local_addr()
        .map_err(|e| {
            AdapterError::Connection(tf!(
                "获取本地隧道端口失败: {e}",
                "Failed to get local tunnel port: {e}"
            ))
        })?
        .port();

    let session_ref = Arc::clone(&session_slot);
    let accept_join = tokio::spawn(async move {
        while let Ok((mut stream, peer_addr)) = listener.accept().await {
            let _ = stream.set_nodelay(true);
            let slot = Arc::clone(&session_ref);
            let cfg_retry = ssh_cfg.clone();
            let dst_host = target_host.clone();
            let dst_port = target_port as u32;
            tokio::spawn(async move {
                let current_sess = { slot.lock().await.clone() };
                let opened = match current_sess
                    .channel_open_direct_tcpip(
                        dst_host.clone(),
                        dst_port,
                        peer_addr.ip().to_string(),
                        peer_addr.port() as u32,
                    )
                    .await
                {
                    Ok(ch) => Some(ch),
                    Err(_) => {
                        // Self-heal broken SSH tunnel after sleep/wake or bastion idle disconnect.
                        let mut guard = slot.lock().await;
                        let latest = if Arc::ptr_eq(&*guard, &current_sess) {
                            match establish_ssh_session(&cfg_retry).await {
                                Ok(fresh) => {
                                    let arc_fresh = Arc::new(fresh);
                                    *guard = Arc::clone(&arc_fresh);
                                    Some(arc_fresh)
                                }
                                Err(_) => None,
                            }
                        } else {
                            Some(Arc::clone(&*guard))
                        };
                        drop(guard);
                        if let Some(fresh_sess) = latest {
                            fresh_sess
                                .channel_open_direct_tcpip(
                                    dst_host,
                                    dst_port,
                                    peer_addr.ip().to_string(),
                                    peer_addr.port() as u32,
                                )
                                .await
                                .ok()
                        } else {
                            None
                        }
                    }
                };
                if let Some(channel) = opened {
                    let mut channel_stream = channel.into_stream();
                    let _ = tokio::io::copy_bidirectional(&mut stream, &mut channel_stream).await;
                }
            });
        }
    });

    let rewritten = rewrite_config_for_tunnel(config, local_port)?;
    let guard = SshTunnelGuard {
        local_port,
        accept_task: accept_join.abort_handle(),
        _session: Some(session_slot),
    };
    Ok(Some((rewritten, guard)))
}

fn base64_encode_std(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

const PROXY_DIAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

fn validate_proxy_target_host(target_host: &str) -> AdapterResult<&str> {
    let trimmed = target_host.trim();
    if trimmed.is_empty()
        || trimmed.bytes().any(|b| {
            b <= 0x20 || b == 0x7f || matches!(b, b'/' | b'?' | b'#' | b'\\' | b'@')
        })
    {
        return Err(AdapterError::InvalidConfig(
            tr("代理目标主机名无效", "Invalid proxy target host").into(),
        ));
    }
    Ok(trimmed)
}

/// Opens a TCP connection to `target_host:target_port` via a SOCKS5 proxy (RFC 1928 / RFC 1929).
pub async fn dial_socks5_proxy(
    proxy_host: &str,
    proxy_port: u16,
    username: &str,
    password: Option<&str>,
    target_host: &str,
    target_port: u16,
) -> AdapterResult<tokio::net::TcpStream> {
    tokio::time::timeout(
        PROXY_DIAL_TIMEOUT,
        dial_socks5_proxy_inner(
            proxy_host,
            proxy_port,
            username,
            password,
            target_host,
            target_port,
        ),
    )
    .await
    .map_err(|_| {
        AdapterError::Connection(
            tr("SOCKS5 代理连接超时（15 秒）", "SOCKS5 proxy connection timed out (15s)").into(),
        )
    })?
}

async fn dial_socks5_proxy_inner(
    proxy_host: &str,
    proxy_port: u16,
    username: &str,
    password: Option<&str>,
    target_host: &str,
    target_port: u16,
) -> AdapterResult<tokio::net::TcpStream> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let clean_target = validate_proxy_target_host(target_host)?;
    let mut stream = tokio::net::TcpStream::connect((proxy_host, proxy_port))
        .await
        .map_err(|e| AdapterError::Connection(tf!("连接 SOCKS5 代理失败: {e}", "Failed to connect SOCKS5 proxy: {e}")))?;
    let _ = stream.set_nodelay(true);

    let use_auth = !username.is_empty();
    if use_auth {
        stream.write_all(&[0x05, 0x02, 0x00, 0x02]).await
    } else {
        stream.write_all(&[0x05, 0x01, 0x00]).await
    }
    .map_err(|e| AdapterError::Connection(e.to_string()))?;

    let mut greeting = [0u8; 2];
    stream
        .read_exact(&mut greeting)
        .await
        .map_err(|e| AdapterError::Connection(e.to_string()))?;
    if greeting[0] != 0x05 {
        return Err(AdapterError::Connection("Invalid SOCKS5 proxy greeting".into()));
    }
    match greeting[1] {
        0x00 => {}
        0x02 if use_auth => {
            let u = username.as_bytes();
            let p = password.unwrap_or("").as_bytes();
            if u.len() > 255 || p.len() > 255 {
                return Err(AdapterError::InvalidConfig("SOCKS5 credentials too long".into()));
            }
            let mut auth_buf = Vec::with_capacity(3 + u.len() + p.len());
            auth_buf.push(0x01);
            auth_buf.push(u.len() as u8);
            auth_buf.extend_from_slice(u);
            auth_buf.push(p.len() as u8);
            auth_buf.extend_from_slice(p);
            stream
                .write_all(&auth_buf)
                .await
                .map_err(|e| AdapterError::Connection(e.to_string()))?;
            let mut auth_resp = [0u8; 2];
            stream
                .read_exact(&mut auth_resp)
                .await
                .map_err(|e| AdapterError::Connection(e.to_string()))?;
            if auth_resp[0] != 0x01 || auth_resp[1] != 0x00 {
                return Err(AdapterError::Connection("SOCKS5 proxy authentication failed".into()));
            }
        }
        _ => {
            return Err(AdapterError::Connection(
                "SOCKS5 proxy rejected authentication methods".into(),
            ));
        }
    }

    let bare_host = clean_target
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(clean_target);
    let mut req = Vec::with_capacity(24);
    req.extend_from_slice(&[0x05, 0x01, 0x00]);
    if let Ok(v4) = bare_host.parse::<std::net::Ipv4Addr>() {
        req.push(0x01);
        req.extend_from_slice(&v4.octets());
    } else if let Ok(v6) = bare_host.parse::<std::net::Ipv6Addr>() {
        req.push(0x04);
        req.extend_from_slice(&v6.octets());
    } else {
        let host_bytes = bare_host.as_bytes();
        if host_bytes.len() > 255 {
            return Err(AdapterError::InvalidConfig("Target host name too long".into()));
        }
        req.push(0x03);
        req.push(host_bytes.len() as u8);
        req.extend_from_slice(host_bytes);
    }
    req.extend_from_slice(&target_port.to_be_bytes());
    stream
        .write_all(&req)
        .await
        .map_err(|e| AdapterError::Connection(e.to_string()))?;

    let mut hdr = [0u8; 4];
    stream
        .read_exact(&mut hdr)
        .await
        .map_err(|e| AdapterError::Connection(e.to_string()))?;
    if hdr[0] != 0x05 || hdr[1] != 0x00 {
        return Err(AdapterError::Connection(format!(
            "SOCKS5 CONNECT failed with code 0x{:02x}",
            hdr[1]
        )));
    }
    let addr_len = match hdr[3] {
        0x01 => 4usize,
        0x04 => 16usize,
        0x03 => {
            let mut l = [0u8; 1];
            stream
                .read_exact(&mut l)
                .await
                .map_err(|e| AdapterError::Connection(e.to_string()))?;
            l[0] as usize
        }
        _ => return Err(AdapterError::Connection("Invalid SOCKS5 address type".into())),
    };
    let mut discard = vec![0u8; addr_len + 2];
    stream
        .read_exact(&mut discard)
        .await
        .map_err(|e| AdapterError::Connection(e.to_string()))?;
    Ok(stream)
}

/// Opens a TCP connection to `target_host:target_port` via an HTTP CONNECT proxy.
pub async fn dial_http_connect_proxy(
    proxy_host: &str,
    proxy_port: u16,
    username: &str,
    password: Option<&str>,
    target_host: &str,
    target_port: u16,
) -> AdapterResult<tokio::net::TcpStream> {
    tokio::time::timeout(
        PROXY_DIAL_TIMEOUT,
        dial_http_connect_proxy_inner(
            proxy_host,
            proxy_port,
            username,
            password,
            target_host,
            target_port,
        ),
    )
    .await
    .map_err(|_| {
        AdapterError::Connection(
            tr("HTTP 代理连接超时（15 秒）", "HTTP proxy connection timed out (15s)").into(),
        )
    })?
}

async fn dial_http_connect_proxy_inner(
    proxy_host: &str,
    proxy_port: u16,
    username: &str,
    password: Option<&str>,
    target_host: &str,
    target_port: u16,
) -> AdapterResult<tokio::net::TcpStream> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let clean_target = validate_proxy_target_host(target_host)?;
    let bare_host = clean_target
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(clean_target);
    let authority = if bare_host.contains(':') {
        format!("[{bare_host}]:{target_port}")
    } else {
        format!("{bare_host}:{target_port}")
    };

    let mut stream = tokio::net::TcpStream::connect((proxy_host, proxy_port))
        .await
        .map_err(|e| AdapterError::Connection(tf!("连接 HTTP 代理失败: {e}", "Failed to connect HTTP proxy: {e}")))?;
    let _ = stream.set_nodelay(true);

    let mut req = format!(
        "CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\nProxy-Connection: Keep-Alive\r\n"
    );
    if !username.is_empty() {
        let creds = format!("{username}:{}", password.unwrap_or(""));
        req.push_str(&format!(
            "Proxy-Authorization: Basic {}\r\n",
            base64_encode_std(creds.as_bytes())
        ));
    }
    req.push_str("\r\n");
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| AdapterError::Connection(e.to_string()))?;

    let mut resp = Vec::with_capacity(256);
    let mut byte = [0u8; 1];
    while resp.len() < 8192 {
        stream
            .read_exact(&mut byte)
            .await
            .map_err(|e| AdapterError::Connection(e.to_string()))?;
        resp.push(byte[0]);
        if resp.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    if !resp.ends_with(b"\r\n\r\n") {
        return Err(AdapterError::Connection(
            "HTTP CONNECT proxy response headers exceeded 8 KiB limit".into(),
        ));
    }
    let header_str = String::from_utf8_lossy(&resp);
    let status_line = header_str.lines().next().unwrap_or("");
    let mut parts = status_line.split_whitespace();
    let proto_ok = parts.next().is_some_and(|p| p.starts_with("HTTP/1."));
    let code_ok = parts
        .next()
        .is_some_and(|code| code.len() == 3 && code.starts_with('2') && code.bytes().all(|b| b.is_ascii_digit()));
    if !proto_ok || !code_ok {
        return Err(AdapterError::Connection(format!(
            "HTTP CONNECT proxy rejected tunnel: {status_line}"
        )));
    }
    Ok(stream)
}

async fn open_proxy_tunnel_for_config(
    config: &ConnectionConfig,
    proxy: &SshTunnelConfig,
    is_socks5: bool,
) -> AdapterResult<Option<(ConnectionConfig, SshTunnelGuard)>> {
    let (target_host, target_port) = resolve_target_endpoint(config)?;
    let proxy_host = proxy.host.trim().to_string();
    let proxy_port = if proxy.port == 0 {
        if is_socks5 { 1080 } else { 8080 }
    } else {
        proxy.port
    };
    if proxy_host.is_empty() {
        return Err(AdapterError::InvalidConfig(
            tr("代理主机地址不能为空", "Proxy host cannot be empty").into(),
        ));
    }
    // Validate proxy connectivity upfront so users get immediate feedback.
    let probe = if is_socks5 {
        dial_socks5_proxy(
            &proxy_host,
            proxy_port,
            &proxy.username,
            proxy.password.as_deref(),
            &target_host,
            target_port,
        )
        .await?
    } else {
        dial_http_connect_proxy(
            &proxy_host,
            proxy_port,
            &proxy.username,
            proxy.password.as_deref(),
            &target_host,
            target_port,
        )
        .await?
    };
    drop(probe);

    let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| {
        AdapterError::Connection(tf!(
            "绑定本地代理隧道端口失败: {e}",
            "Failed to bind local proxy tunnel port: {e}"
        ))
    })?;
    let local_port = listener
        .local_addr()
        .map_err(|e| AdapterError::Connection(e.to_string()))?
        .port();
    let username = proxy.username.clone();
    let password = proxy.password.clone();
    let accept_join = tokio::spawn(async move {
        while let Ok((mut client_stream, _)) = listener.accept().await {
            let _ = client_stream.set_nodelay(true);
            let ph = proxy_host.clone();
            let u = username.clone();
            let p = password.clone();
            let th = target_host.clone();
            tokio::spawn(async move {
                let upstream = if is_socks5 {
                    dial_socks5_proxy(&ph, proxy_port, &u, p.as_deref(), &th, target_port).await
                } else {
                    dial_http_connect_proxy(&ph, proxy_port, &u, p.as_deref(), &th, target_port).await
                };
                if let Ok(mut remote) = upstream {
                    let _ = tokio::io::copy_bidirectional(&mut client_stream, &mut remote).await;
                }
            });
        }
    });

    let rewritten = rewrite_config_for_tunnel(config, local_port)?;
    Ok(Some((
        rewritten,
        SshTunnelGuard {
            local_port,
            accept_task: accept_join.abort_handle(),
            _session: None,
        },
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_and_rewrites_standard_and_uri_endpoints() {
        let mut pg = ConnectionConfig::from_uri("postgresql://u:p@10.0.1.8:5433/prod").unwrap();
        pg.ssh = Some(SshTunnelConfig {
            enabled: true,
            ..Default::default()
        });
        assert_eq!(
            resolve_target_endpoint(&pg).unwrap(),
            ("10.0.1.8".to_string(), 5433)
        );
        let rewritten_pg = rewrite_config_for_tunnel(&pg, 41234).unwrap();
        assert_eq!(rewritten_pg.host, "127.0.0.1");
        assert_eq!(rewritten_pg.port, 41234);
        assert!(rewritten_pg.ssh.is_none());

        let mut mongo =
            ConnectionConfig::from_uri("mongodb://u:p@10.0.2.9:27017/orders").unwrap();
        mongo.ssh = Some(SshTunnelConfig {
            enabled: true,
            ..Default::default()
        });
        assert_eq!(
            resolve_target_endpoint(&mongo).unwrap(),
            ("10.0.2.9".to_string(), 27017)
        );
        let rewritten_mongo = rewrite_config_for_tunnel(&mongo, 41235).unwrap();
        assert_eq!(
            rewritten_mongo.driver_uri.as_deref(),
            Some("mongodb://u:p@127.0.0.1:41235/orders?directConnection=true")
        );

        let mut srv =
            ConnectionConfig::from_uri("mongodb+srv://u:p@cluster0.example.net/orders").unwrap();
        srv.ssh = Some(SshTunnelConfig {
            enabled: true,
            ..Default::default()
        });
        assert!(resolve_target_endpoint(&srv).is_err());
    }

    #[tokio::test]
    async fn dials_socks5_and_http_connect_proxies_over_loopback() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        // Mock SOCKS5 server (no-auth -> echo "PONG")
        let socks_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let socks_port = socks_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = socks_listener.accept().await {
                let mut g = [0u8; 3];
                let _ = s.read_exact(&mut g).await;
                let _ = s.write_all(&[0x05, 0x00]).await;
                let mut hdr = [0u8; 5];
                let _ = s.read_exact(&mut hdr).await;
                let mut rest = vec![0u8; hdr[4] as usize + 2];
                let _ = s.read_exact(&mut rest).await;
                let _ = s.write_all(&[0x05, 0x00, 0x00, 0x01, 127, 0, 0, 1, 0, 80]).await;
                let _ = s.write_all(b"PONG").await;
            }
        });
        let mut s_stream = dial_socks5_proxy("127.0.0.1", socks_port, "", None, "db.local", 5432)
            .await
            .expect("socks5 connect");
        let mut buf = [0u8; 4];
        s_stream.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"PONG");

        // Mock HTTP CONNECT proxy -> echo "OKAY"
        let http_listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let http_port = http_listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            if let Ok((mut s, _)) = http_listener.accept().await {
                let mut req = Vec::new();
                let mut b = [0u8; 1];
                while !req.ends_with(b"\r\n\r\n") {
                    if s.read_exact(&mut b).await.is_err() {
                        break;
                    }
                    req.push(b[0]);
                }
                let _ = s
                    .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\nOKAY")
                    .await;
            }
        });
        let mut h_stream =
            dial_http_connect_proxy("127.0.0.1", http_port, "u", Some("p"), "db.local", 3306)
                .await
                .expect("http connect");
        let mut hbuf = [0u8; 4];
        h_stream.read_exact(&mut hbuf).await.unwrap();
        assert_eq!(&hbuf, b"OKAY");
    }

    #[test]
    fn parses_ssh_config_entries_and_wildcard_defaults() {
        let cfg = r#"
# Global defaults
Host *
    User ubuntu
    Port 2222
    IdentityFile ~/.ssh/id_ed25519

Host prod-bastion staging-bastion
    HostName 10.1.2.3
    User deploy
    Port 2200

Host analytics
    HostName=analytics.internal
    IdentityFile "~/.ssh/analytics_key"
"#;
        let entries = parse_ssh_config(cfg);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].alias, "prod-bastion");
        assert_eq!(entries[0].host_name, "10.1.2.3");
        assert_eq!(entries[0].port, 2200);
        assert_eq!(entries[0].user, "deploy");
        assert_eq!(
            entries[0].identity_file.as_deref(),
            Some("~/.ssh/id_ed25519")
        );

        assert_eq!(entries[2].alias, "analytics");
        assert_eq!(entries[2].host_name, "analytics.internal");
        assert_eq!(entries[2].port, 2222);
        assert_eq!(entries[2].user, "ubuntu");
        assert_eq!(
            entries[2].identity_file.as_deref(),
            Some("~/.ssh/analytics_key")
        );
    }

    #[test]
    fn detects_disconnect_errors() {
        assert!(is_likely_disconnect_error("server closed the connection unexpectedly"));
        assert!(is_likely_disconnect_error("IO error: Broken pipe"));
        assert!(is_likely_disconnect_error("SSH channel closed by remote"));
        assert!(!is_likely_disconnect_error("syntax error at or near SELECT"));
        assert!(!is_likely_disconnect_error("relation \"ssh_logs\" does not exist"));
    }
}
