use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

use async_channel::Sender;
use russh::Disconnect;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};

use velodeck_core::resource::{PortForwardRule, SshResourceConfig, TunnelKind};

use crate::ssh::{ClientHandler, SshUiEvent, connect_target_with_forwarding};

#[derive(Debug, Clone)]
pub enum TunnelEvent {
    Active(String),
    Stopped(String),
    Error(String, String),
}

pub struct TunnelHandle {
    pub rule_id: String,
    stop_tx: Option<oneshot::Sender<()>>,
}

impl TunnelHandle {
    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for TunnelHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start_tunnel(
    rule: PortForwardRule,
    host: SshResourceConfig,
    all_hosts: Vec<SshResourceConfig>,
    events: Sender<TunnelEvent>,
) -> TunnelHandle {
    let rule_id = rule.id.clone();
    let (stop_tx, stop_rx) = oneshot::channel();
    crate::runtime_handle().spawn(run_tunnel(rule, host, all_hosts, events, stop_rx));
    TunnelHandle {
        rule_id,
        stop_tx: Some(stop_tx),
    }
}

fn resolve_bind_addr(raw: &str) -> &str {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        "127.0.0.1"
    } else {
        trimmed
    }
}

async fn run_tunnel(
    rule: PortForwardRule,
    host: SshResourceConfig,
    all_hosts: Vec<SshResourceConfig>,
    events: Sender<TunnelEvent>,
    mut stop_rx: oneshot::Receiver<()>,
) {
    let id = rule.id.clone();
    let (fwd_tx, mut fwd_rx) = mpsc::unbounded_channel();
    let (ssh_tx, ssh_rx) = async_channel::unbounded::<SshUiEvent>();

    let err_events = events.clone();
    let err_id = id.clone();
    let bridge = tokio::spawn(async move {
        while let Ok(ev) = ssh_rx.recv().await {
            if let SshUiEvent::Error(err) = ev {
                let _ = err_events.send(TunnelEvent::Error(err_id.clone(), err)).await;
            }
        }
    });

    let session = match tokio::select! {
        _ = &mut stop_rx => {
            bridge.abort();
            let _ = events.send(TunnelEvent::Stopped(id)).await;
            return;
        }
        res = connect_target_with_forwarding(&host, &all_hosts, &ssh_tx, Some(fwd_tx)) => res,
    } {
        Ok(session) => {
            bridge.abort();
            Arc::new(session)
        }
        Err(err) => {
            bridge.abort();
            let _ = events.send(TunnelEvent::Error(id.clone(), err)).await;
            let _ = events.send(TunnelEvent::Stopped(id)).await;
            return;
        }
    };

    let bind_addr = resolve_bind_addr(&rule.bind_address).to_owned();

    match rule.kind {
        TunnelKind::Local => {
            let bind_ip: IpAddr = match bind_addr.parse() {
                Ok(ip) => ip,
                Err(err) => {
                    let _ = events
                        .send(TunnelEvent::Error(
                            id.clone(),
                            format!("Invalid bind address '{bind_addr}': {err}"),
                        ))
                        .await;
                    let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                    let _ = events.send(TunnelEvent::Stopped(id)).await;
                    return;
                }
            };
            let listener = match TcpListener::bind((bind_ip, rule.bind_port)).await {
                Ok(l) => l,
                Err(err) => {
                    let _ = events
                        .send(TunnelEvent::Error(
                            id.clone(),
                            format!("Bind {bind_addr}:{} failed: {err}", rule.bind_port),
                        ))
                        .await;
                    let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                    let _ = events.send(TunnelEvent::Stopped(id)).await;
                    return;
                }
            };
            let _ = events.send(TunnelEvent::Active(id.clone())).await;

            loop {
                tokio::select! {
                    _ = &mut stop_rx => break,
                    accepted = listener.accept() => {
                        let Ok((mut tcp, peer)) = accepted else { break };
                        let session = Arc::clone(&session);
                        let target_host = rule.target_host.clone();
                        let target_port = u32::from(rule.target_port);
                        tokio::spawn(async move {
                            if let Ok(ch) = session
                                .channel_open_direct_tcpip(
                                    target_host,
                                    target_port,
                                    peer.ip().to_string(),
                                    u32::from(peer.port()),
                                )
                                .await
                            {
                                let mut stream = ch.into_stream();
                                let _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
                            }
                        });
                    }
                }
            }
        }
        TunnelKind::Dynamic => {
            let bind_ip: IpAddr = match bind_addr.parse() {
                Ok(ip) => ip,
                Err(err) => {
                    let _ = events
                        .send(TunnelEvent::Error(
                            id.clone(),
                            format!("Invalid bind address '{bind_addr}': {err}"),
                        ))
                        .await;
                    let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                    let _ = events.send(TunnelEvent::Stopped(id)).await;
                    return;
                }
            };
            let listener = match TcpListener::bind((bind_ip, rule.bind_port)).await {
                Ok(l) => l,
                Err(err) => {
                    let _ = events
                        .send(TunnelEvent::Error(
                            id.clone(),
                            format!("Bind {bind_addr}:{} failed: {err}", rule.bind_port),
                        ))
                        .await;
                    let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                    let _ = events.send(TunnelEvent::Stopped(id)).await;
                    return;
                }
            };
            let _ = events.send(TunnelEvent::Active(id.clone())).await;

            loop {
                tokio::select! {
                    _ = &mut stop_rx => break,
                    accepted = listener.accept() => {
                        let Ok((tcp, peer)) = accepted else { break };
                        let session = Arc::clone(&session);
                        tokio::spawn(async move {
                            let _ = handle_socks5(tcp, peer, session).await;
                        });
                    }
                }
            }
        }
        TunnelKind::Remote => {
            if let Err(err) = session
                .tcpip_forward(bind_addr.clone(), u32::from(rule.bind_port))
                .await
            {
                let _ = events
                    .send(TunnelEvent::Error(
                        id.clone(),
                        format!("Remote forward {bind_addr}:{} failed: {err}", rule.bind_port),
                    ))
                    .await;
                let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                let _ = events.send(TunnelEvent::Stopped(id)).await;
                return;
            }
            let _ = events.send(TunnelEvent::Active(id.clone())).await;

            loop {
                tokio::select! {
                    _ = &mut stop_rx => {
                        let _ = session
                            .cancel_tcpip_forward(bind_addr.clone(), u32::from(rule.bind_port))
                            .await;
                        break;
                    }
                    maybe_ch = fwd_rx.recv() => {
                        let Some(ch) = maybe_ch else { break };
                        let target_host = rule.target_host.clone();
                        let target_port = rule.target_port;
                        tokio::spawn(async move {
                            if let Ok(mut tcp) = TcpStream::connect((target_host.as_str(), target_port)).await {
                                let mut stream = ch.into_stream();
                                let _ = tokio::io::copy_bidirectional(&mut stream, &mut tcp).await;
                            }
                        });
                    }
                }
            }
        }
    }

    let _ = session
        .disconnect(Disconnect::ByApplication, "", "en")
        .await;
    let _ = events.send(TunnelEvent::Stopped(id)).await;
}

async fn handle_socks5(
    mut tcp: TcpStream,
    peer: std::net::SocketAddr,
    session: Arc<russh::client::Handle<ClientHandler>>,
) -> Result<(), String> {
    let mut header = [0u8; 2];
    tcp.read_exact(&mut header)
        .await
        .map_err(|e| e.to_string())?;
    if header[0] != 0x05 {
        return Err("Unsupported SOCKS version".into());
    }
    let mut methods = vec![0u8; usize::from(header[1])];
    tcp.read_exact(&mut methods)
        .await
        .map_err(|e| e.to_string())?;
    tcp.write_all(&[0x05, 0x00])
        .await
        .map_err(|e| e.to_string())?;

    let mut req = [0u8; 4];
    tcp.read_exact(&mut req).await.map_err(|e| e.to_string())?;
    if req[0] != 0x05 || req[1] != 0x01 {
        let _ = tcp
            .write_all(&[0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
            .await;
        return Err("Unsupported SOCKS5 command".into());
    }
    let target_host = match req[3] {
        0x01 => {
            let mut addr = [0u8; 4];
            tcp.read_exact(&mut addr)
                .await
                .map_err(|e| e.to_string())?;
            Ipv4Addr::from(addr).to_string()
        }
        0x03 => {
            let mut len = [0u8; 1];
            tcp.read_exact(&mut len).await.map_err(|e| e.to_string())?;
            let mut domain = vec![0u8; usize::from(len[0])];
            tcp.read_exact(&mut domain)
                .await
                .map_err(|e| e.to_string())?;
            String::from_utf8(domain).map_err(|e| e.to_string())?
        }
        0x04 => {
            let mut addr = [0u8; 16];
            tcp.read_exact(&mut addr)
                .await
                .map_err(|e| e.to_string())?;
            Ipv6Addr::from(addr).to_string()
        }
        _ => return Err("Unsupported SOCKS5 address type".into()),
    };
    let mut port_buf = [0u8; 2];
    tcp.read_exact(&mut port_buf)
        .await
        .map_err(|e| e.to_string())?;
    let target_port = u16::from_be_bytes(port_buf);

    let ch = match session
        .channel_open_direct_tcpip(
            target_host,
            u32::from(target_port),
            peer.ip().to_string(),
            u32::from(peer.port()),
        )
        .await
    {
        Ok(ch) => ch,
        Err(err) => {
            let _ = tcp
                .write_all(&[0x05, 0x05, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .await;
            return Err(err.to_string());
        }
    };

    tcp.write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
        .await
        .map_err(|e| e.to_string())?;
    let mut stream = ch.into_stream();
    let _ = tokio::io::copy_bidirectional(&mut tcp, &mut stream).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_default_bind_address() {
        assert_eq!(resolve_bind_addr(""), "127.0.0.1");
        assert_eq!(resolve_bind_addr("   "), "127.0.0.1");
        assert_eq!(resolve_bind_addr("0.0.0.0"), "0.0.0.0");
    }
}
