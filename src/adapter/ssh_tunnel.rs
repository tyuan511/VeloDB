use super::{AdapterError, AdapterResult, ConnectionConfig, SshTunnelConfig, SslMode};
use russh::client::{self, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::{
    check_known_hosts, known_hosts::learn_known_hosts, load_secret_key, PublicKeyOrCertificate,
};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;
use tokio::task::AbortHandle;
use url::Url;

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
    _session: Arc<Handle<TunnelHandler>>,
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
            "文件型数据库不支持 SSH 隧道".into(),
        ));
    }
    if config.driver.uses_uri_form() {
        let raw_uri = config
            .driver_uri
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AdapterError::InvalidConfig("缺少连接 URI".into()))?;
        let parsed = Url::parse(raw_uri)
            .map_err(|e| AdapterError::InvalidConfig(format!("URI 解析失败: {e}")))?;
        if parsed.scheme().eq_ignore_ascii_case("mongodb+srv") {
            return Err(AdapterError::InvalidConfig(
                "mongodb+srv:// 集群地址不支持 SSH 端口转发，请使用标准 mongodb://host:port 连接"
                    .into(),
            ));
        }
        let host = parsed
            .host_str()
            .filter(|h| !h.is_empty())
            .ok_or_else(|| AdapterError::InvalidConfig("连接 URI 缺少主机名".into()))?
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
            .ok_or_else(|| AdapterError::InvalidConfig("缺少连接 URI".into()))?;
        let mut parsed = Url::parse(raw_uri)
            .map_err(|e| AdapterError::InvalidConfig(format!("URI 解析失败: {e}")))?;
        parsed
            .set_host(Some("127.0.0.1"))
            .map_err(|_| AdapterError::InvalidConfig("无法重写 URI 主机地址".into()))?;
        parsed
            .set_port(Some(local_port))
            .map_err(|_| AdapterError::InvalidConfig("无法重写 URI 端口".into()))?;
        if config.driver == super::DbDriver::Mongodb {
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
        return Err(AdapterError::InvalidConfig("SSH 跳板机地址不能为空".into()));
    }
    let ssh_user = ssh.username.trim();
    if ssh_user.is_empty() {
        return Err(AdapterError::InvalidConfig("SSH 用户名不能为空".into()));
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
    .map_err(|_| AdapterError::Connection(format!("SSH 连接超时 ({ssh_host}:{ssh_port})")))?
    .map_err(|e| AdapterError::Connection(format!("SSH 连接失败 ({ssh_host}:{ssh_port}): {e}")))?;

    if ssh.auth_type.eq_ignore_ascii_case("password") {
        let password = ssh
            .password
            .as_deref()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| AdapterError::InvalidConfig("请输入 SSH 登录密码".into()))?;
        let auth = session
            .authenticate_password(ssh_user, password)
            .await
            .map_err(|e| AdapterError::Connection(format!("SSH 密码认证失败: {e}")))?;
        if !auth.success() {
            // Many bastions disable plain "password" auth in favor of PAM "keyboard-interactive".
            let mut kbi = session
                .authenticate_keyboard_interactive_start(ssh_user, None::<String>)
                .await
                .map_err(|e| AdapterError::Connection(format!("SSH 认证失败: {e}")))?;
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
                    .map_err(|e| AdapterError::Connection(format!("SSH 交互认证失败: {e}")))?;
                if matches!(kbi, KeyboardInteractiveAuthResponse::Success) {
                    authed = true;
                    break;
                }
            }
            if !authed {
                return Err(AdapterError::Connection("SSH 用户名或密码错误".into()));
            }
        }
    } else {
        let raw_key_path = ssh.private_key_path.trim();
        if raw_key_path.is_empty() {
            return Err(AdapterError::InvalidConfig("请填写 SSH 私钥路径".into()));
        }
        let key_path = expand_tilde(raw_key_path);
        let passphrase = ssh.passphrase.as_deref().filter(|s| !s.is_empty());
        let key_pair = load_secret_key(&key_path, passphrase).map_err(|e| {
            AdapterError::Connection(format!(
                "读取 SSH 私钥失败 ({}): {e}",
                key_path.display()
            ))
        })?;
        let hash_alg = session
            .best_supported_rsa_hash()
            .await
            .map_err(|e| AdapterError::Connection(format!("协商 SSH 密钥算法失败: {e}")))?
            .flatten();
        let auth = session
            .authenticate_publickey(
                ssh_user,
                russh::keys::PrivateKeyWithHashAlg::new(Arc::new(key_pair), hash_alg),
            )
            .await
            .map_err(|e| AdapterError::Connection(format!("SSH 公钥认证失败: {e}")))?;
        if !auth.success() {
            return Err(AdapterError::Connection(
                "SSH 公钥认证被跳板机拒绝，请检查用户名与公钥".into(),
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
    let (target_host, target_port) = resolve_target_endpoint(config)?;
    let session = Arc::new(establish_ssh_session(ssh).await?);

    let listener = TcpListener::bind(("127.0.0.1", 0))
        .await
        .map_err(|e| AdapterError::Connection(format!("绑定本地隧道端口失败: {e}")))?;
    let local_port = listener
        .local_addr()
        .map_err(|e| AdapterError::Connection(format!("获取本地隧道端口失败: {e}")))?
        .port();

    let session_ref = Arc::clone(&session);
    let accept_join = tokio::spawn(async move {
        while let Ok((mut stream, peer_addr)) = listener.accept().await {
            let sess = Arc::clone(&session_ref);
            let dst_host = target_host.clone();
            let dst_port = target_port as u32;
            tokio::spawn(async move {
                if let Ok(channel) = sess
                    .channel_open_direct_tcpip(
                        dst_host,
                        dst_port,
                        peer_addr.ip().to_string(),
                        peer_addr.port() as u32,
                    )
                    .await
                {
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
        _session: session,
    };
    Ok(Some((rewritten, guard)))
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
}
