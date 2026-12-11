use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_channel::Sender;
use base64::Engine as _;
use gpui_terminal::{ExitReport, GridSize, TerminalSink, Transport};
use rand::Rng as _;
use russh::keys::{
    HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKeyOrCertificate,
    agent::AgentIdentity,
    known_hosts::{check_known_hosts, learn_known_hosts},
    load_secret_key,
};
use russh::{
    Channel, ChannelMsg, Disconnect, MethodKind,
    client::{self, AuthResult, Config, KeyboardInteractiveAuthResponse, Msg},
};
use russh_sftp::client::SftpSession;
use tokio::sync::{Notify, mpsc, oneshot, watch};

use velodeck_core::resource::{SshAuthMode, SshResourceConfig};
use velodeck_core::storage::{StorageEntry, join_storage_path};

use crate::sftp::{SftpFileProvider, read_remote_dir};

#[derive(Debug, Clone)]
pub enum SshPromptKind {
    HostKey {
        host: String,
        port: u16,
        fingerprint: String,
        key_type: String,
    },
    Password {
        username: String,
        endpoint: String,
    },
    KeyPassphrase {
        key_path: String,
        endpoint: String,
    },
    KeyboardInteractive {
        prompt: String,
        echo: bool,
        endpoint: String,
    },
    RelayPassword {
        command: String,
        endpoint: String,
    },
}

#[derive(Clone)]
pub struct SshPrompt {
    pub kind: SshPromptKind,
    reply: Arc<Mutex<Option<oneshot::Sender<Option<String>>>>>,
}

impl fmt::Debug for SshPrompt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SshPrompt")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl SshPrompt {
    pub fn respond(&self, answer: Option<String>) {
        if let Ok(mut guard) = self.reply.lock()
            && let Some(tx) = guard.take()
        {
            let _ = tx.send(answer);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ServerTelemetry {
    pub cpu_pct: u8,
    pub mem_used_mb: u64,
    pub mem_total_mb: u64,
    pub disk_pct: u8,
    pub disk_used: String,
    pub load_avg: String,
    pub uptime: String,
    pub latency_ms: u32,
}

#[derive(Debug, Clone)]
pub enum SshUiEvent {
    Connecting(String),
    Connected,
    Telemetry(ServerTelemetry),
    Prompt(SshPrompt),
    Error(String),
}

enum SshCommand {
    Data(Vec<u8>),
    Resize(GridSize),
    Terminate,
}

struct CommandState {
    data: Vec<u8>,
    resize: Option<GridSize>,
    terminate: bool,
}

struct CommandQueue {
    state: Mutex<CommandState>,
    notify: Notify,
    closed: AtomicBool,
}

impl CommandQueue {
    fn new() -> Self {
        Self {
            state: Mutex::new(CommandState {
                data: Vec::with_capacity(4096),
                resize: None,
                terminate: false,
            }),
            notify: Notify::new(),
            closed: AtomicBool::new(false),
        }
    }

    fn push_data(&self, bytes: &[u8]) -> bool {
        if bytes.is_empty() {
            return true;
        }
        if self.closed.load(Ordering::Acquire) {
            return false;
        }
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        if state.terminate {
            return false;
        }
        state.data.extend_from_slice(bytes);
        drop(state);
        self.notify.notify_one();
        true
    }

    fn push_resize(&self, size: GridSize) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        if let Ok(mut state) = self.state.lock()
            && !state.terminate
        {
            state.resize = Some(size);
        }
        self.notify.notify_one();
    }

    fn terminate(&self) {
        self.closed.store(true, Ordering::Release);
        if let Ok(mut state) = self.state.lock() {
            state.terminate = true;
            state.data.clear();
            state.resize = None;
        }
        self.notify.notify_one();
    }

    async fn recv(&self) -> Option<SshCommand> {
        loop {
            if let Ok(mut state) = self.state.lock() {
                if !state.data.is_empty() {
                    let data = std::mem::take(&mut state.data);
                    return Some(SshCommand::Data(data));
                }
                if let Some(size) = state.resize.take() {
                    return Some(SshCommand::Resize(size));
                }
                if state.terminate || self.closed.load(Ordering::Acquire) {
                    return Some(SshCommand::Terminate);
                }
            }
            self.notify.notified().await;
        }
    }

    fn close(&self) {
        self.terminate();
    }
}

pub struct ExecCommandRequest {
    pub command: String,
    pub reply: oneshot::Sender<Result<String, String>>,
}

pub struct UploadBytesRequest {
    pub remote_path: String,
    pub data: Vec<u8>,
    pub reply: oneshot::Sender<Result<String, String>>,
}

pub enum SshControlRequest {
    ExecCommand(ExecCommandRequest),
    UploadBytes(UploadBytesRequest),
    OpenSftp(oneshot::Sender<Result<SftpSession, String>>),
}

#[derive(Clone)]
pub struct SshControl {
    req_tx: mpsc::UnboundedSender<SshControlRequest>,
    telemetry_active: watch::Sender<bool>,
}

impl SshControl {
    pub async fn exec_command(&self, command: String) -> Result<String, String> {
        let (tx, rx) = oneshot::channel();
        self.req_tx
            .send(SshControlRequest::ExecCommand(ExecCommandRequest {
                command,
                reply: tx,
            }))
            .map_err(|_| "SSH session is not connected.".to_owned())?;
        rx.await
            .map_err(|_| "SSH session closed before returning command output.".to_owned())?
    }

    pub async fn upload_bytes(&self, remote_path: String, data: Vec<u8>) -> Result<String, String> {
        let (tx, rx) = oneshot::channel();
        self.req_tx
            .send(SshControlRequest::UploadBytes(UploadBytesRequest {
                remote_path,
                data,
                reply: tx,
            }))
            .map_err(|_| "SSH session is not connected.".to_owned())?;
        rx.await
            .map_err(|_| "SSH session closed before completing upload.".to_owned())?
    }

    pub async fn open_sftp(&self) -> Result<SftpSession, String> {
        let (tx, rx) = oneshot::channel();
        self.req_tx
            .send(SshControlRequest::OpenSftp(tx))
            .map_err(|_| "SSH session is not connected.".to_owned())?;
        rx.await
            .map_err(|_| "SSH session closed before opening SFTP.".to_owned())?
    }

    pub fn set_telemetry_active(&self, active: bool) {
        let _ = self.telemetry_active.send(active);
    }

    pub async fn closed(&self) {
        self.req_tx.closed().await;
    }
}

pub struct SshTransport {
    queue: Arc<CommandQueue>,
    clean_exit: Arc<AtomicBool>,
}

impl SshTransport {
    pub fn connect(
        host: SshResourceConfig,
        all_hosts: Vec<SshResourceConfig>,
        sink: TerminalSink,
        events: Sender<SshUiEvent>,
    ) -> gpui_terminal::Result<(Self, SshControl)> {
        let (prepared_host, route) = SshRoute::prepare(&host, &all_hosts);
        let queue = Arc::new(CommandQueue::new());
        let (control_tx, control_rx) = mpsc::unbounded_channel();
        let (telemetry_active_tx, telemetry_active_rx) = watch::channel(false);
        let clean_exit = Arc::new(AtomicBool::new(false));
        let control = SshControl {
            req_tx: control_tx,
            telemetry_active: telemetry_active_tx,
        };

        let task_queue = Arc::clone(&queue);
        let task_clean_exit = Arc::clone(&clean_exit);
        crate::runtime_handle().spawn(run_ssh_session(
            prepared_host,
            route,
            sink,
            events,
            task_queue,
            control_rx,
            telemetry_active_rx,
            task_clean_exit,
        ));

        Ok((
            Self {
                queue,
                clean_exit,
            },
            control,
        ))
    }

    pub fn cleanly_exited(&self) -> bool {
        self.clean_exit.load(Ordering::Acquire)
    }
}

impl Drop for SshTransport {
    fn drop(&mut self) {
        self.queue.close();
    }
}

impl Transport for SshTransport {
    fn write(&mut self, bytes: &[u8]) -> gpui_terminal::Result<()> {
        if !self.queue.push_data(bytes) {
            return Err(gpui_terminal::Error::Closed);
        }
        Ok(())
    }

    fn resize(&mut self, size: GridSize) -> gpui_terminal::Result<()> {
        self.queue.push_resize(size);
        Ok(())
    }

    fn terminate(&mut self) -> gpui_terminal::Result<()> {
        self.queue.terminate();
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct JumpTarget {
    username: String,
    host: String,
    port: u16,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct JumpHop {
    username: String,
    host: String,
    port: u16,
    auth_mode: SshAuthMode,
    identity_file: String,
    passphrase: Option<String>,
    password: Option<String>,
}

#[derive(Clone)]
pub struct SshRoute(Arc<[JumpHop]>);

impl SshRoute {
    pub fn prepare(host: &SshResourceConfig, all_hosts: &[SshResourceConfig]) -> (SshResourceConfig, Self) {
        let hops = resolve_jump_chain(host, all_hosts);
        (host.clone(), Self(Arc::from(hops)))
    }
}

fn resolve_jump_chain(host: &SshResourceConfig, all_hosts: &[SshResourceConfig]) -> Vec<JumpHop> {
    let mut visited = HashSet::new();
    visited.insert(host.id.clone());
    let mut out = Vec::new();
    collect_jump_hops(host, all_hosts, &mut visited, &mut out);
    out
}

fn collect_jump_hops(
    current: &SshResourceConfig,
    all_hosts: &[SshResourceConfig],
    visited: &mut HashSet<String>,
    out: &mut Vec<JumpHop>,
) {
    if let Some(jump_id) = current.jump_host_id.as_deref()
        && !jump_id.trim().is_empty()
        && visited.insert(jump_id.to_owned())
        && let Some(jump_host) = all_hosts.iter().find(|h| h.id == jump_id)
    {
        collect_jump_hops(jump_host, all_hosts, visited, out);
        out.push(JumpHop {
            username: if jump_host.username.trim().is_empty() {
                current.username.clone()
            } else {
                jump_host.username.clone()
            },
            host: jump_host.address.trim().to_owned(),
            port: if jump_host.port == 0 {
                22
            } else {
                jump_host.port
            },
            auth_mode: jump_host.auth_mode,
            identity_file: jump_host.identity_file.clone(),
            passphrase: (!jump_host.passphrase.is_empty()).then(|| jump_host.passphrase.clone()),
            password: (!jump_host.password.is_empty()).then(|| jump_host.password.clone()),
        });
    }

    if !current.jump_host.trim().is_empty() {
        for target in parse_jump_targets(&current.jump_host, &current.username) {
            out.push(JumpHop {
                username: target.username,
                host: target.host,
                port: target.port,
                auth_mode: current.auth_mode,
                identity_file: current.identity_file.clone(),
                passphrase: (!current.passphrase.is_empty()).then(|| current.passphrase.clone()),
                password: None,
            });
        }
    }
}

fn non_empty(s: &str) -> Option<&str> {
    (!s.is_empty()).then_some(s)
}

fn relay_command_lines(raw: &str) -> impl Iterator<Item = &str> {
    raw.split(['\n', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

pub fn supports_sftp(host: &SshResourceConfig, _all_hosts: &[SshResourceConfig]) -> bool {
    relay_command_lines(&host.jump_relay_command)
        .next()
        .is_none()
}

fn strip_ansi(bytes: &[u8]) -> Cow<'_, str> {
    let text = String::from_utf8_lossy(bytes);
    if !text.as_bytes().contains(&0x1b) {
        return text;
    }
    Cow::Owned(strip_ansi_text(&text))
}

fn strip_ansi_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    while let Some(ch) = chars.next() {
                        if ('@'..='~').contains(&ch) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    while let Some(ch) = chars.next() {
                        if ch == '\x07' {
                            break;
                        }
                        if ch == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn trailing_line(text: &str) -> &str {
    text.rsplit_once('\n')
        .map(|(_, tail)| tail)
        .unwrap_or(text)
        .trim_end_matches('\r')
}

fn is_password_prompt(text: &str) -> bool {
    let line = trailing_line(text).trim();
    if line.is_empty() {
        return false;
    }
    let lower = line.to_ascii_lowercase();
    if lower.contains("passphrase") || lower.contains("verification code") {
        return false;
    }
    if !(line.ends_with(':') || line.ends_with('：')) {
        return false;
    }
    lower.contains("password") || line.contains("密码")
}

fn is_host_key_prompt(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("yes/no") && lower.contains("authenticity of host")
}

fn is_ssh_connect_failure(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("connection refused")
        || lower.contains("connection timed out")
        || lower.contains("could not resolve hostname")
        || lower.contains("no route to host")
        || lower.contains("network is unreachable")
        || lower.contains("host key verification failed")
        || lower.contains("permission denied (")
}

fn is_relay_auth_failure(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    lower.contains("authentication failure")
        || lower.contains("sorry, try again")
        || lower.contains("permission denied")
        || lower.contains("incorrect password")
        || text.contains("认证失败")
        || text.contains("密码错误")
}

fn is_shell_prompt(text: &str) -> bool {
    let line = trailing_line(text).trim_end();
    if line.is_empty() || is_password_prompt(line) || is_host_key_prompt(line) {
        return false;
    }
    matches!(
        line.chars().last(),
        Some('$' | '#' | '%' | '>' | '❯')
    )
}

fn strip_echoed_command<'a>(text: &'a str, command: &str) -> &'a str {
    let trimmed_cmd = command.trim();
    if trimmed_cmd.is_empty() {
        return text;
    }
    if let Some(nl_idx) = text.find('\n') {
        let first_line = text[..nl_idx].trim();
        if first_line.contains(trimmed_cmd) {
            return text[nl_idx + 1..].trim_start_matches(['\r', '\n']);
        }
    }
    text
}

fn build_target_ssh_command(host: &SshResourceConfig) -> String {
    let port = if host.port == 0 { 22 } else { host.port };
    let mut args = vec!["ssh".to_owned(), "-tt".to_owned()];
    if port != 22 {
        args.push("-p".to_owned());
        args.push(port.to_string());
    }
    let user = host.username.trim();
    let addr = host.address.trim();
    if user.is_empty() {
        args.push(addr.to_owned());
    } else {
        args.push(format!("{user}@{addr}"));
    }
    args.into_iter()
        .map(|part| shell_words::quote(&part).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

fn append_tail(buf: &mut String, chunk: &str, max_bytes: usize) {
    buf.push_str(chunk);
    if buf.len() > max_bytes {
        let mut cut = buf.len() - max_bytes;
        while cut < buf.len() && !buf.is_char_boundary(cut) {
            cut += 1;
        }
        buf.drain(..cut);
    }
}

fn parse_jump_targets(jump_host: &str, default_user: &str) -> Vec<JumpTarget> {
    let mut out = Vec::new();
    for raw in jump_host.split(',') {
        let entry = raw.trim();
        if entry.is_empty() {
            continue;
        }
        let (username, host_port) = match entry.split_once('@') {
            Some((u, rest)) if !u.trim().is_empty() => (u.trim().to_owned(), rest.trim()),
            _ => (default_user.trim().to_owned(), entry),
        };
        let (host, port) = if let Some(rest) = host_port.strip_prefix('[') {
            if let Some((addr, after)) = rest.split_once(']') {
                let port = after
                    .strip_prefix(':')
                    .and_then(|p| p.trim().parse::<u16>().ok())
                    .unwrap_or(22);
                (addr.to_owned(), port)
            } else {
                (host_port.to_owned(), 22)
            }
        } else if let Some((addr, port_str)) = host_port.rsplit_once(':')
            && let Ok(port) = port_str.trim().parse::<u16>()
        {
            (addr.trim().to_owned(), port)
        } else {
            (host_port.to_owned(), 22)
        };
        if !host.is_empty() {
            out.push(JumpTarget {
                username,
                host,
                port,
            });
        }
    }
    out
}

pub fn expand_tilde(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("~/")
        && let Some(home) = dirs::home_dir()
    {
        return home.join(rest);
    }
    if trimmed == "~"
        && let Some(home) = dirs::home_dir()
    {
        return home;
    }
    PathBuf::from(trimmed)
}

async fn request_prompt(events: &Sender<SshUiEvent>, kind: SshPromptKind) -> Option<String> {
    if events.is_closed() {
        return None;
    }
    let (tx, rx) = oneshot::channel();
    let prompt = SshPrompt {
        kind,
        reply: Arc::new(Mutex::new(Some(tx))),
    };
    if events.send(SshUiEvent::Prompt(prompt)).await.is_err() {
        return None;
    }
    rx.await.ok().flatten()
}

pub struct ClientHandler {
    host: String,
    port: u16,
    events: Sender<SshUiEvent>,
    forwarded_tcpip: Option<mpsc::UnboundedSender<Channel<Msg>>>,
}

impl ClientHandler {
    fn new(
        host: impl Into<String>,
        port: u16,
        events: Sender<SshUiEvent>,
        forwarded_tcpip: Option<mpsc::UnboundedSender<Channel<Msg>>>,
    ) -> Self {
        Self {
            host: host.into(),
            port,
            events,
            forwarded_tcpip,
        }
    }
}

impl client::Handler for ClientHandler {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        server_public_key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let pubkey = server_public_key.public_key();
        match check_known_hosts(&self.host, self.port, &pubkey) {
            Ok(true) => Ok(true),
            Ok(false) => {
                let fingerprint = pubkey.fingerprint(HashAlg::Sha256).to_string();
                let key_type = pubkey.algorithm().to_string();
                let answer = request_prompt(
                    &self.events,
                    SshPromptKind::HostKey {
                        host: self.host.clone(),
                        port: self.port,
                        fingerprint,
                        key_type,
                    },
                )
                .await;
                let accepted = answer
                    .as_deref()
                    .map(|s| {
                        let v = s.trim().to_ascii_lowercase();
                        matches!(v.as_str(), "yes" | "y" | "true" | "1")
                    })
                    .unwrap_or(false);
                if accepted {
                    let _ = learn_known_hosts(&self.host, self.port, &pubkey);
                }
                Ok(accepted)
            }
            Err(err) => {
                let _ = self
                    .events
                    .send(SshUiEvent::Error(format!(
                        "Host key verification failed for {}:{}: {err}",
                        self.host, self.port
                    )))
                    .await;
                Ok(false)
            }
        }
    }

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: Channel<Msg>,
        _connected_address: &str,
        _connected_port: u32,
        _originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<(), Self::Error> {
        if let Some(tx) = &self.forwarded_tcpip
            && tx.send(channel).is_ok()
        {
            reply.accept().await;
        }
        Ok(())
    }
}

fn client_config() -> Arc<Config> {
    let mut cfg = Config::default();
    cfg.inactivity_timeout = Some(Duration::from_secs(300));
    cfg.keepalive_interval = Some(Duration::from_secs(20));
    cfg.keepalive_max = 3;
    Arc::new(cfg)
}

async fn load_key_with_prompt(
    key_path: &Path,
    saved_passphrase: Option<&str>,
    endpoint: &str,
    events: &Sender<SshUiEvent>,
) -> Option<PrivateKey> {
    if let Ok(key) = load_secret_key(key_path, saved_passphrase.filter(|p| !p.is_empty())) {
        return Some(key);
    }
    if saved_passphrase.is_some()
        && let Ok(key) = load_secret_key(key_path, None)
    {
        return Some(key);
    }

    for _ in 0..2 {
        let Some(pass) = request_prompt(
            events,
            SshPromptKind::KeyPassphrase {
                key_path: key_path.display().to_string(),
                endpoint: endpoint.to_owned(),
            },
        )
        .await
        else {
            return None;
        };
        if let Ok(key) = load_secret_key(key_path, Some(&pass)) {
            return Some(key);
        }
    }
    None
}

fn candidate_identity_paths(explicit: &str) -> Vec<PathBuf> {
    let trimmed = explicit.trim();
    if !trimmed.is_empty() {
        let path = expand_tilde(trimmed);
        return if path.exists() { vec![path] } else { Vec::new() };
    }
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    ["id_ed25519", "id_ecdsa", "id_rsa"]
        .into_iter()
        .map(|name| home.join(".ssh").join(name))
        .filter(|path| path.exists())
        .collect()
}

async fn try_key_file_auth(
    session: &mut client::Handle<ClientHandler>,
    username: &str,
    identity_file: &str,
    saved_passphrase: Option<&str>,
    endpoint: &str,
    events: &Sender<SshUiEvent>,
) -> Result<bool, String> {
    let paths = candidate_identity_paths(identity_file);
    if paths.is_empty() {
        return Ok(false);
    }
    let rsa_hash = session
        .best_supported_rsa_hash()
        .await
        .ok()
        .flatten()
        .flatten();
    for path in paths {
        let Some(key) = load_key_with_prompt(&path, saved_passphrase, endpoint, events).await
        else {
            continue;
        };
        let hash = if key.algorithm().is_rsa() {
            rsa_hash.or(Some(HashAlg::Sha256))
        } else {
            None
        };
        match session
            .authenticate_publickey(username, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
            .await
        {
            Ok(AuthResult::Success) => return Ok(true),
            Ok(AuthResult::Failure { .. }) => continue,
            Err(err) => return Err(format!("Public-key authentication error: {err}")),
        }
    }
    Ok(false)
}

#[cfg(unix)]
async fn try_agent_auth(
    session: &mut client::Handle<ClientHandler>,
    username: &str,
) -> Result<bool, String> {
    let Ok(mut agent) = russh::keys::agent::client::AgentClient::connect_env().await else {
        return Ok(false);
    };
    let Ok(identities) = agent.request_identities().await else {
        return Ok(false);
    };
    if identities.is_empty() {
        return Ok(false);
    }
    let rsa_hash = session
        .best_supported_rsa_hash()
        .await
        .ok()
        .flatten()
        .flatten();
    for identity in identities {
        match identity {
            AgentIdentity::PublicKey { key, .. } => {
                let hash = if key.algorithm().is_rsa() {
                    rsa_hash.or(Some(HashAlg::Sha256))
                } else {
                    None
                };
                if let Ok(AuthResult::Success) = session
                    .authenticate_publickey_with(username, key, hash, &mut agent)
                    .await
                {
                    return Ok(true);
                }
            }
            AgentIdentity::Certificate { certificate, .. } => {
                let hash = if certificate.public_key().algorithm().is_rsa() {
                    rsa_hash.or(Some(HashAlg::Sha256))
                } else {
                    None
                };
                if let Ok(AuthResult::Success) = session
                    .authenticate_certificate_with(username, certificate, hash, &mut agent)
                    .await
                {
                    return Ok(true);
                }
            }
        }
    }
    Ok(false)
}

#[cfg(not(unix))]
async fn try_agent_auth(
    _session: &mut client::Handle<ClientHandler>,
    _username: &str,
) -> Result<bool, String> {
    Ok(false)
}

async fn try_keyboard_interactive_once(
    session: &mut client::Handle<ClientHandler>,
    username: &str,
    saved_password: Option<&str>,
    endpoint: &str,
    events: &Sender<SshUiEvent>,
    allow_prompt: bool,
) -> Result<bool, String> {
    let mut response = session
        .authenticate_keyboard_interactive_start(username, None)
        .await
        .map_err(|e| format!("Keyboard-interactive auth failed: {e}"))?;

    loop {
        match response {
            KeyboardInteractiveAuthResponse::Success => return Ok(true),
            KeyboardInteractiveAuthResponse::Failure { .. } => return Ok(false),
            KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. } => {
                let mut answers = Vec::with_capacity(prompts.len());
                if prompts.len() == 1
                    && !prompts[0].echo
                    && !allow_prompt
                    && let Some(pw) = saved_password.filter(|p| !p.is_empty())
                {
                    answers.push(pw.to_owned());
                } else if !allow_prompt {
                    return Ok(false);
                } else {
                    for prompt in prompts {
                        let answer = request_prompt(
                            events,
                            SshPromptKind::KeyboardInteractive {
                                prompt: prompt.prompt,
                                echo: prompt.echo,
                                endpoint: endpoint.to_owned(),
                            },
                        )
                        .await
                        .ok_or_else(|| "Authentication canceled.".to_owned())?;
                        answers.push(answer);
                    }
                }
                response = session
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                    .map_err(|e| format!("Keyboard-interactive response failed: {e}"))?;
            }
        }
    }
}

async fn try_password_auth(
    session: &mut client::Handle<ClientHandler>,
    username: &str,
    saved_password: Option<&str>,
    endpoint: &str,
    events: &Sender<SshUiEvent>,
    remaining_hint: &mut Vec<MethodKind>,
) -> Result<bool, String> {
    if let Some(pw) = saved_password.filter(|p| !p.is_empty()) {
        match session.authenticate_password(username, pw).await {
            Ok(AuthResult::Success) => return Ok(true),
            Ok(AuthResult::Failure { remaining_methods, .. }) => {
                *remaining_hint = remaining_methods.to_vec();
            }
            Err(err) => return Err(format!("Password auth error: {err}")),
        }
        if (remaining_hint.is_empty()
            || remaining_hint.contains(&MethodKind::KeyboardInteractive))
            && try_keyboard_interactive_once(session, username, Some(pw), endpoint, events, false)
                .await?
        {
            return Ok(true);
        }
    }

    for _ in 0..3 {
        if remaining_hint.contains(&MethodKind::KeyboardInteractive)
            && !remaining_hint.contains(&MethodKind::Password)
        {
            if try_keyboard_interactive_once(session, username, None, endpoint, events, true)
                .await?
            {
                return Ok(true);
            }
            continue;
        }

        let answer = request_prompt(
            events,
            SshPromptKind::Password {
                username: username.to_owned(),
                endpoint: endpoint.to_owned(),
            },
        )
        .await
        .ok_or_else(|| "Authentication canceled.".to_owned())?;

        match session.authenticate_password(username, &answer).await {
            Ok(AuthResult::Success) => return Ok(true),
            Ok(AuthResult::Failure { remaining_methods, .. }) => {
                *remaining_hint = remaining_methods.to_vec();
            }
            Err(err) => return Err(format!("Password auth error: {err}")),
        }
    }

    Ok(false)
}

async fn authenticate_session(
    session: &mut client::Handle<ClientHandler>,
    username: &str,
    auth_mode: SshAuthMode,
    identity_file: &str,
    saved_passphrase: Option<&str>,
    saved_password: Option<&str>,
    endpoint: &str,
    events: &Sender<SshUiEvent>,
) -> Result<(), String> {
    let mut remaining_hint = Vec::new();
    match session.authenticate_none(username).await {
        Ok(AuthResult::Success) => return Ok(()),
        Ok(AuthResult::Failure { remaining_methods, .. }) => {
            remaining_hint = remaining_methods.to_vec();
        }
        Err(_) => {}
    }

    match auth_mode {
        SshAuthMode::Key => {
            if try_key_file_auth(
                session,
                username,
                identity_file,
                saved_passphrase,
                endpoint,
                events,
            )
            .await?
            {
                return Ok(());
            }
            if try_agent_auth(session, username).await? {
                return Ok(());
            }
            if try_password_auth(
                session,
                username,
                saved_password,
                endpoint,
                events,
                &mut remaining_hint,
            )
            .await?
            {
                return Ok(());
            }
        }
        SshAuthMode::Agent => {
            if try_agent_auth(session, username).await? {
                return Ok(());
            }
            if !identity_file.trim().is_empty()
                && try_key_file_auth(
                    session,
                    username,
                    identity_file,
                    saved_passphrase,
                    endpoint,
                    events,
                )
                .await?
            {
                return Ok(());
            }
            if try_password_auth(
                session,
                username,
                saved_password,
                endpoint,
                events,
                &mut remaining_hint,
            )
            .await?
            {
                return Ok(());
            }
        }
        SshAuthMode::Password => {
            if try_password_auth(
                session,
                username,
                saved_password,
                endpoint,
                events,
                &mut remaining_hint,
            )
            .await?
            {
                return Ok(());
            }
            if !identity_file.trim().is_empty()
                && try_key_file_auth(
                    session,
                    username,
                    identity_file,
                    saved_passphrase,
                    endpoint,
                    events,
                )
                .await?
            {
                return Ok(());
            }
            if try_agent_auth(session, username).await? {
                return Ok(());
            }
        }
    }

    Err(format!("SSH authentication failed for {username}@{endpoint}"))
}

async fn connect_jump_chain(
    jumps: &[JumpHop],
    fallback_identity: &str,
    fallback_passphrase: Option<&str>,
    config: &Arc<Config>,
    events: &Sender<SshUiEvent>,
) -> Result<Option<(client::Handle<ClientHandler>, String)>, String> {
    let mut current: Option<(client::Handle<ClientHandler>, String)> = None;
    for hop in jumps {
        let ep = format!("{}:{}", hop.host, hop.port);
        let _ = events
            .send(SshUiEvent::Connecting(format!("Jump {}@{ep}", hop.username)))
            .await;

        let handler = ClientHandler::new(&hop.host, hop.port, events.clone(), None);
        let mut session = if let Some((prev, _)) = current.take() {
            let ch = prev
                .channel_open_direct_tcpip(&hop.host, u32::from(hop.port), "127.0.0.1", 0)
                .await
                .map_err(|e| format!("Jump tunnel to {ep} failed: {e}"))?;
            client::connect_stream(Arc::clone(config), ch.into_stream(), handler)
                .await
                .map_err(|e| format!("SSH handshake with jump {ep} failed: {e}"))?
        } else {
            client::connect(Arc::clone(config), (&*hop.host, hop.port), handler)
                .await
                .map_err(|e| format!("Could not connect to jump {ep}: {e}"))?
        };

        let key_path = if hop.identity_file.trim().is_empty() {
            fallback_identity
        } else {
            hop.identity_file.as_str()
        };
        let passphrase = hop.passphrase.as_deref().or(fallback_passphrase);
        authenticate_session(
            &mut session,
            &hop.username,
            hop.auth_mode,
            key_path,
            passphrase,
            hop.password.as_deref(),
            &ep,
            events,
        )
        .await?;

        current = Some((session, ep));
    }
    Ok(current)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayExecOutput {
    pub exit_code: Option<u32>,
    pub output: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayDirEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    pub permissions: Option<u32>,
}

pub struct RelaySession {
    jump_ssh: client::Handle<ClientHandler>,
    relay_commands: Vec<String>,
    relay_password: Option<String>,
    target_cmd: String,
    target_password: Option<String>,
    channel: tokio::sync::Mutex<Option<Channel<Msg>>>,
}

pub enum McpSshSession {
    Direct(Arc<client::Handle<ClientHandler>>),
    Relay(Arc<RelaySession>),
}

impl McpSshSession {
    pub async fn exec(
        &self,
        command: &str,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<RelayExecOutput, String> {
        match self {
            Self::Direct(session) => exec_remote_output(session, command, max_bytes, timeout).await,
            Self::Relay(relay) => relay.exec_command(command, max_bytes, timeout).await,
        }
    }

    pub async fn sftp_list(
        &self,
        path: &str,
        timeout: Duration,
    ) -> Result<Vec<StorageEntry>, String> {
        match self {
            Self::Direct(session) => {
                let sftp = tokio::time::timeout(timeout, open_sftp_session(session))
                    .await
                    .map_err(|_| "Timed out opening SFTP session.".to_owned())??;
                let entries = tokio::time::timeout(timeout, read_remote_dir(&sftp, path))
                    .await
                    .map_err(|_| "Timed out listing directory via SFTP.".to_owned())?
                    .map_err(|e| e.to_string())?;
                let _ = sftp.close().await;
                Ok(entries)
            }
            Self::Relay(relay) => {
                let raw = relay.list_dir(path, timeout).await?;
                let mut entries: Vec<StorageEntry> = raw
                    .into_iter()
                    .map(|e| StorageEntry {
                        path: join_storage_path(path, &e.name),
                        name: e.name,
                        is_dir: e.is_dir,
                        size: e.size,
                        modified_at: None,
                        permissions: e.permissions.map(|p| format!("{:04o}", p & 0o7777)),
                        etag: None,
                    })
                    .collect();
                StorageEntry::sort(&mut entries);
                Ok(entries)
            }
        }
    }

    pub async fn sftp_read(
        &self,
        path: &str,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        match self {
            Self::Direct(session) => {
                let sftp = tokio::time::timeout(timeout, open_sftp_session(session))
                    .await
                    .map_err(|_| "Timed out opening SFTP session.".to_owned())??;
                let provider = SftpFileProvider::new(Arc::new(sftp), false);
                let data = tokio::time::timeout(
                    timeout,
                    velodeck_core::storage::FileResourceProvider::read_bytes(
                        &provider, path, max_bytes,
                    ),
                )
                .await
                .map_err(|_| "Timed out reading file via SFTP.".to_owned())?
                .map_err(|e| e.to_string())?;
                let _ = provider.session().close().await;
                Ok(data)
            }
            Self::Relay(relay) => relay.read_file(path, max_bytes, timeout).await,
        }
    }

    pub async fn sftp_write(
        &self,
        path: &str,
        content: &[u8],
        timeout: Duration,
    ) -> Result<(), String> {
        match self {
            Self::Direct(session) => {
                let sftp = tokio::time::timeout(timeout, open_sftp_session(session))
                    .await
                    .map_err(|_| "Timed out opening SFTP session.".to_owned())??;
                let provider = SftpFileProvider::new(Arc::new(sftp), false);
                tokio::time::timeout(
                    timeout,
                    velodeck_core::storage::FileResourceProvider::write_bytes(
                        &provider, path, content,
                    ),
                )
                .await
                .map_err(|_| "Timed out writing file via SFTP.".to_owned())?
                .map_err(|e| e.to_string())?;
                let _ = provider.session().close().await;
                Ok(())
            }
            Self::Relay(relay) => relay.write_file(path, content, timeout).await,
        }
    }

    pub async fn disconnect(&self) {
        match self {
            Self::Direct(session) => {
                let _ = session
                    .disconnect(Disconnect::ByApplication, "", "en")
                    .await;
            }
            Self::Relay(relay) => relay.disconnect().await,
        }
    }
}

pub async fn connect_mcp_target(
    host: &SshResourceConfig,
    all_hosts: &[SshResourceConfig],
) -> Result<McpSshSession, String> {
    let (prepared, route) = SshRoute::prepare(host, all_hosts);
    let (events, _rx) = async_channel::unbounded();
    let jumps = &route.0;
    let relay_commands: Vec<String> = relay_command_lines(&prepared.jump_relay_command)
        .map(str::to_owned)
        .collect();

    if !jumps.is_empty() && !relay_commands.is_empty() {
        let config = client_config();
        let (jump_ssh, _) = connect_jump_chain(
            jumps,
            &prepared.identity_file,
            non_empty(&prepared.passphrase),
            &config,
            &events,
        )
        .await?
        .ok_or_else(|| "No jump host configured for relay.".to_owned())?;
        let relay = RelaySession {
            jump_ssh,
            relay_commands,
            relay_password: non_empty(&prepared.jump_relay_password).map(str::to_owned),
            target_cmd: build_target_ssh_command(&prepared),
            target_password: non_empty(&prepared.password).map(str::to_owned),
            channel: tokio::sync::Mutex::new(None),
        };
        let ch = relay.open_shell().await?;
        if let Some(dir) = prepared
            .default_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            let _ = ch
                .data_bytes(format!("cd {}\r", shell_words::quote(dir)).into_bytes())
                .await;
        }
        *relay.channel.lock().await = Some(ch);
        return Ok(McpSshSession::Relay(Arc::new(relay)));
    }

    let session = connect_target_through(&prepared, jumps, &events, None).await?;
    Ok(McpSshSession::Direct(Arc::new(session)))
}

pub async fn connect_target(
    host: &SshResourceConfig,
    all_hosts: &[SshResourceConfig],
    events: &Sender<SshUiEvent>,
) -> Result<client::Handle<ClientHandler>, String> {
    connect_target_with_forwarding(host, all_hosts, events, None).await
}

pub async fn connect_target_with_forwarding(
    host: &SshResourceConfig,
    all_hosts: &[SshResourceConfig],
    events: &Sender<SshUiEvent>,
    forwarded_tcpip: Option<mpsc::UnboundedSender<Channel<Msg>>>,
) -> Result<client::Handle<ClientHandler>, String> {
    let (prepared, route) = SshRoute::prepare(host, all_hosts);
    connect_target_through(&prepared, &route.0, events, forwarded_tcpip).await
}

async fn connect_target_through(
    host: &SshResourceConfig,
    jumps: &[JumpHop],
    events: &Sender<SshUiEvent>,
    forwarded_tcpip: Option<mpsc::UnboundedSender<Channel<Msg>>>,
) -> Result<client::Handle<ClientHandler>, String> {
    let addr = host.address.trim();
    if addr.is_empty() {
        return Err("Host address is empty.".to_owned());
    }
    let port = if host.port == 0 { 22 } else { host.port };
    let endpoint = format!("{addr}:{port}");
    let config = client_config();

    let jump = connect_jump_chain(
        jumps,
        &host.identity_file,
        non_empty(&host.passphrase),
        &config,
        events,
    )
    .await?;
    let _ = events
        .send(SshUiEvent::Connecting(format!("{}@{endpoint}", host.username)))
        .await;

    let handler = ClientHandler::new(addr, port, events.clone(), forwarded_tcpip);
    let mut session = if let Some((jump_session, jump_ep)) = jump {
        let ch = jump_session
            .channel_open_direct_tcpip(addr, u32::from(port), "127.0.0.1", 0)
            .await
            .map_err(|e| format!("Jump tunnel via {jump_ep} to {endpoint} failed: {e}"))?;
        client::connect_stream(config, ch.into_stream(), handler)
            .await
            .map_err(|e| format!("SSH handshake with {endpoint} via {jump_ep} failed: {e}"))?
    } else {
        client::connect(config, (addr, port), handler)
            .await
            .map_err(|e| format!("Could not connect to {endpoint}: {e}"))?
    };

    authenticate_session(
        &mut session,
        host.username.trim(),
        host.auth_mode,
        &host.identity_file,
        non_empty(&host.passphrase),
        non_empty(&host.password),
        &endpoint,
        events,
    )
    .await?;

    Ok(session)
}

enum RelayOutcome {
    Completed,
    UserTakeover,
    Closed(Option<i32>),
    Terminated,
}

enum TargetHandoff {
    Ready { remaining_pw: Option<String> },
    Closed(Option<i32>),
    Terminated,
}

async fn wait_for_target_handoff(
    target_cmd: &str,
    saved_target_pw: Option<&str>,
    channel: &mut Channel<Msg>,
    sink: &TerminalSink,
    rx: &CommandQueue,
) -> TargetHandoff {
    let mut raw_buf = Vec::new();
    let mut text_buf = String::new();
    let mut echo_skipped = false;
    let mut pw_to_send = saved_target_pw.map(str::to_owned);
    let mut waiting_after_pw = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(8);

    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                if !raw_buf.is_empty() {
                    sink.output(&raw_buf);
                }
                return TargetHandoff::Ready { remaining_pw: pw_to_send };
            }
            cmd = rx.recv() => {
                match cmd {
                    Some(SshCommand::Data(bytes)) => {
                        if !raw_buf.is_empty() {
                            sink.output(&raw_buf);
                        }
                        if channel.data_bytes(bytes).await.is_err() {
                            return TargetHandoff::Closed(None);
                        }
                        return TargetHandoff::Ready { remaining_pw: None };
                    }
                    Some(SshCommand::Resize(size)) => {
                        let _ = channel
                            .window_change(
                                u32::try_from(size.columns.max(1)).unwrap_or(u32::MAX),
                                u32::try_from(size.rows.max(1)).unwrap_or(u32::MAX),
                                0,
                                0,
                            )
                            .await;
                    }
                    Some(SshCommand::Terminate) | None => {
                        return TargetHandoff::Terminated;
                    }
                }
            }
            msg = channel.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        raw_buf.extend_from_slice(&data);
                        append_tail(&mut text_buf, &strip_ansi(&data), 4096);

                        if !echo_skipped {
                            if let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                                raw_buf.drain(..=nl);
                                text_buf = strip_echoed_command(&text_buf, target_cmd).to_owned();
                                echo_skipped = true;
                            } else {
                                continue;
                            }
                        }

                        if waiting_after_pw {
                            if let Some(nl) = raw_buf.iter().position(|&b| b == b'\n') {
                                raw_buf.drain(..=nl);
                                text_buf.clear();
                                waiting_after_pw = false;
                            } else {
                                continue;
                            }
                        }

                        if is_password_prompt(&text_buf) {
                            if let Some(pw) = pw_to_send.take() {
                                let payload = format!("{pw}\r");
                                if channel.data_bytes(payload.into_bytes()).await.is_err() {
                                    return TargetHandoff::Closed(None);
                                }
                                raw_buf.clear();
                                text_buf.clear();
                                waiting_after_pw = true;
                                continue;
                            } else {
                                if !raw_buf.is_empty() {
                                    sink.output(&raw_buf);
                                }
                                return TargetHandoff::Ready { remaining_pw: None };
                            }
                        }

                        let has_visible = !text_buf.trim().is_empty();
                        if echo_skipped && has_visible {
                            if pw_to_send.is_some()
                                && !is_shell_prompt(&text_buf)
                                && !text_buf.to_ascii_lowercase().contains("yes/no")
                                && !text_buf.contains("Last login")
                            {
                                continue;
                            }
                            if !raw_buf.is_empty() {
                                sink.output(&raw_buf);
                            }
                            return TargetHandoff::Ready { remaining_pw: pw_to_send };
                        }
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        if !raw_buf.is_empty() {
                            sink.output(&raw_buf);
                        }
                        return TargetHandoff::Closed(i32::try_from(exit_status).ok());
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        if !raw_buf.is_empty() {
                            sink.output(&raw_buf);
                        }
                        return TargetHandoff::Closed(None);
                    }
                    _ => {}
                }
            }
        }
    }
}

const MAX_MUTED_BUF: usize = 65_536;

fn push_muted(buf: &mut Vec<u8>, data: &[u8]) {
    if buf.len() + data.len() > MAX_MUTED_BUF {
        let excess = (buf.len() + data.len()).saturating_sub(MAX_MUTED_BUF);
        let drain = excess.min(buf.len());
        buf.drain(..drain);
    }
    buf.extend_from_slice(data);
}

async fn wait_for_initial_shell(
    channel: &mut Channel<Msg>,
    muted_buf: &mut Vec<u8>,
    rx: &CommandQueue,
) -> RelayOutcome {
    let mut buf = String::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    let mut saw_output = false;

    loop {
        let idle_duration = if is_shell_prompt(&buf) {
            Duration::from_millis(180)
        } else if saw_output {
            Duration::from_millis(900)
        } else {
            Duration::from_secs(4)
        };
        let sleep_until = (tokio::time::Instant::now() + idle_duration).min(deadline);

        tokio::select! {
            _ = tokio::time::sleep_until(sleep_until) => {
                return RelayOutcome::Completed;
            }
            cmd = rx.recv() => {
                match cmd {
                    Some(SshCommand::Data(bytes)) => {
                        if channel.data_bytes(bytes).await.is_err() {
                            return RelayOutcome::Closed(None);
                        }
                        return RelayOutcome::UserTakeover;
                    }
                    Some(SshCommand::Resize(size)) => {
                        let _ = channel
                            .window_change(
                                u32::try_from(size.columns.max(1)).unwrap_or(u32::MAX),
                                u32::try_from(size.rows.max(1)).unwrap_or(u32::MAX),
                                0,
                                0,
                            )
                            .await;
                    }
                    Some(SshCommand::Terminate) | None => {
                        return RelayOutcome::Terminated;
                    }
                }
            }
            msg = channel.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        saw_output = true;
                        push_muted(muted_buf, &data);
                        append_tail(&mut buf, &strip_ansi(&data), 4096);
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        return RelayOutcome::Closed(i32::try_from(exit_status).ok());
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        return RelayOutcome::Closed(None);
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn run_relay_step(
    command: &str,
    jump_endpoint: &str,
    saved_relay_password: Option<&str>,
    saved_pw_used: &mut bool,
    resolved_relay_pw: &mut Option<String>,
    channel: &mut Channel<Msg>,
    muted_buf: &mut Vec<u8>,
    events: &Sender<SshUiEvent>,
    rx: &CommandQueue,
) -> RelayOutcome {
    let _ = events
        .send(SshUiEvent::Connecting(format!("Relay: {command}")))
        .await;
    let line = format!("{command}\r");
    if channel.data_bytes(line.into_bytes()).await.is_err() {
        return RelayOutcome::Closed(None);
    }

    let mut step_buf = String::new();
    let mut awaiting_post_auth = false;
    let mut prompt_attempts = 0u8;
    let mut deadline = tokio::time::Instant::now() + Duration::from_secs(12);

    loop {
        let effective = strip_echoed_command(&step_buf, command);

        if is_password_prompt(effective) {
            if prompt_attempts >= 3 {
                return RelayOutcome::UserTakeover;
            }
            prompt_attempts += 1;

            let password = if !*saved_pw_used
                && let Some(saved) = saved_relay_password.filter(|pw| !pw.is_empty())
            {
                *saved_pw_used = true;
                saved.to_owned()
            } else {
                let Some(pw) = request_prompt(
                    events,
                    SshPromptKind::RelayPassword {
                        command: command.to_owned(),
                        endpoint: jump_endpoint.to_owned(),
                    },
                )
                .await
                else {
                    return RelayOutcome::UserTakeover;
                };
                pw
            };
            *resolved_relay_pw = Some(password.clone());

            let payload = format!("{password}\r");
            if channel.data_bytes(payload.into_bytes()).await.is_err() {
                return RelayOutcome::Closed(None);
            }
            step_buf.clear();
            awaiting_post_auth = true;
            deadline = tokio::time::Instant::now() + Duration::from_secs(12);
            continue;
        }

        if awaiting_post_auth && is_relay_auth_failure(effective) {
            return RelayOutcome::UserTakeover;
        }

        let ready_to_settle = is_shell_prompt(effective);
        let sleep_until = if ready_to_settle {
            (tokio::time::Instant::now() + Duration::from_millis(200)).min(deadline)
        } else {
            deadline
        };

        tokio::select! {
            _ = tokio::time::sleep_until(sleep_until) => {
                if ready_to_settle {
                    return RelayOutcome::Completed;
                }
                return RelayOutcome::UserTakeover;
            }
            cmd = rx.recv() => {
                match cmd {
                    Some(SshCommand::Data(bytes)) => {
                        if channel.data_bytes(bytes).await.is_err() {
                            return RelayOutcome::Closed(None);
                        }
                        return RelayOutcome::UserTakeover;
                    }
                    Some(SshCommand::Resize(size)) => {
                        let _ = channel
                            .window_change(
                                u32::try_from(size.columns.max(1)).unwrap_or(u32::MAX),
                                u32::try_from(size.rows.max(1)).unwrap_or(u32::MAX),
                                0,
                                0,
                            )
                            .await;
                    }
                    Some(SshCommand::Terminate) | None => {
                        return RelayOutcome::Terminated;
                    }
                }
            }
            msg = channel.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        push_muted(muted_buf, &data);
                        append_tail(&mut step_buf, &strip_ansi(&data), 8192);
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        return RelayOutcome::Closed(i32::try_from(exit_status).ok());
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        return RelayOutcome::Closed(None);
                    }
                    _ => {}
                }
            }
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChannelLoopStep {
    Continue,
    WaitForClose,
    Break,
}

#[derive(Default)]
struct ChannelExitTracker {
    exit_code: Option<i32>,
    remote_closed: bool,
    terminated_locally: bool,
}

impl ChannelExitTracker {
    fn on_channel_msg(&mut self, msg: Option<&ChannelMsg>) -> ChannelLoopStep {
        match msg {
            Some(ChannelMsg::ExitStatus { exit_status }) => {
                self.exit_code = i32::try_from(*exit_status).ok();
                self.remote_closed = true;
                ChannelLoopStep::Continue
            }
            Some(ChannelMsg::ExitSignal { .. }) => {
                self.remote_closed = true;
                ChannelLoopStep::Continue
            }
            Some(ChannelMsg::Eof) => {
                self.remote_closed = true;
                ChannelLoopStep::WaitForClose
            }
            Some(ChannelMsg::Close) => {
                self.remote_closed = true;
                ChannelLoopStep::Break
            }
            None => ChannelLoopStep::Break,
            Some(_) => ChannelLoopStep::Continue,
        }
    }

    fn mark_terminated(&mut self) {
        self.terminated_locally = true;
    }

    fn is_clean_remote_exit(&self) -> bool {
        self.remote_closed && !self.terminated_locally
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_ssh_session(
    host: SshResourceConfig,
    route: SshRoute,
    sink: TerminalSink,
    events: Sender<SshUiEvent>,
    rx: Arc<CommandQueue>,
    mut control_rx: mpsc::UnboundedReceiver<SshControlRequest>,
    telemetry_active: watch::Receiver<bool>,
    clean_exit: Arc<AtomicBool>,
) {
    let jumps = &route.0;
    let relay_commands: Vec<String> = relay_command_lines(&host.jump_relay_command)
        .map(str::to_owned)
        .collect();
    let use_relay = !jumps.is_empty() && !relay_commands.is_empty();

    let (session, jump_endpoint) = if use_relay {
        let config = client_config();
        match connect_jump_chain(
            jumps,
            &host.identity_file,
            non_empty(&host.passphrase),
            &config,
            &events,
        )
        .await
        {
            Ok(Some((session, endpoint))) => (session, Some(endpoint)),
            Ok(None) => {
                let _ = events
                    .send(SshUiEvent::Error("No jump host configured for relay.".into()))
                    .await;
                sink.exited(ExitReport::new(None));
                return;
            }
            Err(error) => {
                let _ = events.send(SshUiEvent::Error(error)).await;
                sink.exited(ExitReport::new(None));
                return;
            }
        }
    } else {
        match connect_target_through(&host, jumps, &events, None).await {
            Ok(session) => (session, None),
            Err(error) => {
                let _ = events.send(SshUiEvent::Error(error)).await;
                sink.exited(ExitReport::new(None));
                return;
            }
        }
    };

    let mut channel = match session.channel_open_session().await {
        Ok(channel) => channel,
        Err(error) => {
            let _ = events
                .send(SshUiEvent::Error(format!("Could not open SSH channel: {error}")))
                .await;
            sink.exited(ExitReport::new(None));
            return;
        }
    };

    let size = sink.size();
    if let Err(error) = channel
        .request_pty(
            true,
            "xterm-256color",
            u32::try_from(size.columns.max(1)).unwrap_or(u32::MAX),
            u32::try_from(size.rows.max(1)).unwrap_or(u32::MAX),
            0,
            0,
            &[],
        )
        .await
    {
        let _ = events
            .send(SshUiEvent::Error(format!("PTY request failed: {error}")))
            .await;
        sink.exited(ExitReport::new(None));
        return;
    }

    if let Err(error) = channel.request_shell(true).await {
        let _ = events
            .send(SshUiEvent::Error(format!("Shell request failed: {error}")))
            .await;
        sink.exited(ExitReport::new(None));
        return;
    }

    let mut pending_target_password: Option<(String, Instant)> = None;
    let mut target_tail = String::new();
    let mut relay_ok = false;
    let mut resolved_relay_pw: Option<String> = None;
    let mut relay_target_cmd = String::new();
    let mut relay_target_pw: Option<String> = None;

    if use_relay {
        let jump_ep = jump_endpoint.unwrap_or_default();
        let saved_relay_pw = non_empty(&host.jump_relay_password).map(str::to_owned);
        resolved_relay_pw = saved_relay_pw.clone();
        let mut saved_pw_used = false;
        relay_ok = true;
        let mut muted_buf = Vec::new();

        match wait_for_initial_shell(&mut channel, &mut muted_buf, &rx).await {
            RelayOutcome::Completed => {}
            RelayOutcome::UserTakeover => {
                relay_ok = false;
            }
            RelayOutcome::Closed(code) => {
                if !muted_buf.is_empty() {
                    sink.output(&muted_buf);
                }
                sink.exited(ExitReport::new(code));
                return;
            }
            RelayOutcome::Terminated => {
                let _ = channel.eof().await;
                let _ = channel.close().await;
                let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                sink.exited(ExitReport::new(None));
                return;
            }
        }

        if relay_ok {
            for cmd in &relay_commands {
                match run_relay_step(
                    cmd,
                    &jump_ep,
                    saved_relay_pw.as_deref(),
                    &mut saved_pw_used,
                    &mut resolved_relay_pw,
                    &mut channel,
                    &mut muted_buf,
                    &events,
                    &rx,
                )
                .await
                {
                    RelayOutcome::Completed => {}
                    RelayOutcome::UserTakeover => {
                        relay_ok = false;
                        break;
                    }
                    RelayOutcome::Closed(code) => {
                        if !muted_buf.is_empty() {
                            sink.output(&muted_buf);
                        }
                        sink.exited(ExitReport::new(code));
                        return;
                    }
                    RelayOutcome::Terminated => {
                        let _ = channel.eof().await;
                        let _ = channel.close().await;
                        let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                        sink.exited(ExitReport::new(None));
                        return;
                    }
                }
            }
        }

        if !relay_ok && !muted_buf.is_empty() {
            sink.output(&muted_buf);
        }

        if relay_ok {
            let target_cmd = build_target_ssh_command(&host);
            relay_target_cmd = target_cmd.clone();
            let _ = events
                .send(SshUiEvent::Connecting(host.endpoint()))
                .await;
            let payload = format!("{target_cmd}\r");
            if channel.data_bytes(payload.into_bytes()).await.is_err() {
                sink.exited(ExitReport::new(None));
                return;
            }
            let saved_target_pw = non_empty(&host.password).map(str::to_owned);
            relay_target_pw = saved_target_pw.clone();
            match wait_for_target_handoff(
                &target_cmd,
                saved_target_pw.as_deref(),
                &mut channel,
                &sink,
                &rx,
            )
            .await
            {
                TargetHandoff::Ready { remaining_pw } => {
                    if let Some(pw) = remaining_pw {
                        pending_target_password =
                            Some((pw, Instant::now() + Duration::from_secs(12)));
                    }
                }
                TargetHandoff::Closed(code) => {
                    sink.exited(ExitReport::new(code));
                    return;
                }
                TargetHandoff::Terminated => {
                    let _ = channel.eof().await;
                    let _ = channel.close().await;
                    let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                    sink.exited(ExitReport::new(None));
                    return;
                }
            }
        }
    }

    if (!use_relay || relay_ok)
        && let Some(dir) = host
            .default_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
    {
        let _ = channel
            .data_bytes(format!("cd {}\r", shell_words::quote(dir)).into_bytes())
            .await;
    }

    let _ = events.send(SshUiEvent::Connected).await;

    let (mut channel_read, channel_write) = channel.split();
    let (write_tx, mut write_rx) = mpsc::channel::<SshCommand>(8);
    let mut writer_task = tokio::spawn(async move {
        while let Some(command) = write_rx.recv().await {
            let result = match command {
                SshCommand::Data(bytes) => channel_write.data_bytes(bytes).await,
                SshCommand::Resize(size) => {
                    channel_write
                        .window_change(
                            u32::try_from(size.columns.max(1)).unwrap_or(u32::MAX),
                            u32::try_from(size.rows.max(1)).unwrap_or(u32::MAX),
                            0,
                            0,
                        )
                        .await
                }
                SshCommand::Terminate => {
                    let _ = channel_write.eof().await;
                    let _ = channel_write.close().await;
                    break;
                }
            };
            if result.is_err() {
                break;
            }
        }
    });

    let session = Arc::new(session);
    let mut control_task = None;
    let telemetry_task = if !use_relay {
        let ctrl_session = Arc::clone(&session);
        control_task = Some(tokio::spawn(async move {
            while let Some(req) = control_rx.recv().await {
                match req {
                    SshControlRequest::ExecCommand(exec_req) => {
                        let s = Arc::clone(&ctrl_session);
                        tokio::spawn(async move {
                            let res = exec_remote_command(&s, &exec_req.command).await;
                            let _ = exec_req.reply.send(res);
                        });
                    }
                    SshControlRequest::UploadBytes(up_req) => {
                        let s = Arc::clone(&ctrl_session);
                        tokio::spawn(async move {
                            let res =
                                upload_remote_bytes(&s, &up_req.remote_path, &up_req.data).await;
                            let _ = up_req.reply.send(res);
                        });
                    }
                    SshControlRequest::OpenSftp(reply) => {
                        if !reply.is_closed() {
                            let session = Arc::clone(&ctrl_session);
                            tokio::spawn(async move {
                                let _ = reply.send(open_sftp_session(&session).await);
                            });
                        }
                    }
                }
            }
        }));
        let tele_session = Arc::clone(&session);
        let tele_events = events.clone();
        Some(tokio::spawn(async move {
            poll_telemetry_loop(tele_session, tele_events, telemetry_active).await;
        }))
    } else if relay_ok && !relay_target_cmd.is_empty() {
        let tele_session = Arc::clone(&session);
        let tele_events = events.clone();
        Some(tokio::spawn(async move {
            poll_relay_telemetry_loop(
                tele_session,
                relay_commands,
                resolved_relay_pw,
                relay_target_cmd,
                relay_target_pw,
                tele_events,
                control_rx,
                telemetry_active,
            )
            .await;
        }))
    } else {
        control_task = Some(tokio::spawn(async move {
            while let Some(req) = control_rx.recv().await {
                match req {
                    SshControlRequest::ExecCommand(exec_req) => {
                        let _ = exec_req.reply.send(Err(
                            "Remote command execution is unavailable on relay sessions."
                                .to_owned(),
                        ));
                    }
                    SshControlRequest::UploadBytes(up_req) => {
                        let _ = up_req.reply.send(Err(
                            "Remote file upload is unavailable on relay sessions.".to_owned(),
                        ));
                    }
                    SshControlRequest::OpenSftp(reply) => {
                        let _ = reply.send(Err("SFTP is unavailable on relay sessions.".to_owned()));
                    }
                }
            }
        }));
        None
    };

    let mut exit_tracker = ChannelExitTracker::default();
    let mut writer_done = false;
    let mut close_deadline: Option<tokio::time::Instant> = None;
    let arm_close_deadline = |deadline: &mut Option<tokio::time::Instant>| {
        deadline.get_or_insert_with(|| tokio::time::Instant::now() + Duration::from_millis(250));
    };

    loop {
        tokio::select! {
            _ = async {
                match close_deadline {
                    Some(deadline) => tokio::time::sleep_until(deadline).await,
                    None => std::future::pending().await,
                }
            } => {
                break;
            }
            result = &mut writer_task, if !writer_done => {
                let _ = result;
                writer_done = true;
                arm_close_deadline(&mut close_deadline);
            }
            cmd = rx.recv() => {
                match cmd {
                    Some(SshCommand::Data(bytes)) => {
                        pending_target_password = None;
                        if write_tx.send(SshCommand::Data(bytes)).await.is_err() {
                            writer_done = true;
                            arm_close_deadline(&mut close_deadline);
                        }
                    }
                    Some(SshCommand::Resize(size)) => {
                        if write_tx.send(SshCommand::Resize(size)).await.is_err() {
                            writer_done = true;
                            arm_close_deadline(&mut close_deadline);
                        }
                    }
                    Some(SshCommand::Terminate) | None => {
                        exit_tracker.mark_terminated();
                        if let Some(task) = telemetry_task.as_ref() {
                            task.abort();
                        }
                        if let Some(task) = control_task.as_ref() {
                            task.abort();
                        }
                        let _ = write_tx.try_send(SshCommand::Terminate);
                        let _ = session.disconnect(Disconnect::ByApplication, "", "en").await;
                        break;
                    }
                }
            }
            msg = channel_read.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) |
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        sink.output(&data);
                        if let Some((pw, deadline)) = pending_target_password.take()
                            && Instant::now() <= deadline
                        {
                            append_tail(&mut target_tail, &strip_ansi(&data), 2048);
                            if is_password_prompt(&target_tail) {
                                let payload = format!("{pw}\r");
                                if write_tx
                                    .send(SshCommand::Data(payload.into_bytes()))
                                    .await
                                    .is_err()
                                {
                                    writer_done = true;
                                    arm_close_deadline(&mut close_deadline);
                                }
                                target_tail.clear();
                            } else {
                                pending_target_password = Some((pw, deadline));
                            }
                        }
                    }
                    other => match exit_tracker.on_channel_msg(other.as_ref()) {
                        ChannelLoopStep::Continue => {}
                        ChannelLoopStep::WaitForClose => arm_close_deadline(&mut close_deadline),
                        ChannelLoopStep::Break => break,
                    }
                }
            }
        }
    }

    if let Some(task) = telemetry_task {
        task.abort();
    }
    if let Some(task) = control_task {
        task.abort();
    }
    writer_task.abort();
    if exit_tracker.is_clean_remote_exit() {
        clean_exit.store(true, Ordering::Release);
    }
    sink.exited(ExitReport::new(exit_tracker.exit_code));
}

const TELEMETRY_PROBE_CMD: &str = "L=$(cut -d' ' -f1-3 /proc/loadavg 2>/dev/null); \
    M=$(free -m 2>/dev/null | awk 'NR==2 {print $3, $2}'); \
    D=$(df -h / 2>/dev/null | awk 'NR==2 {print $5, $3}'); \
    U=$(uptime -p 2>/dev/null | sed 's/^up //'); \
    C=$(awk '/^cpu / {u=$2+$4; t=u+$5; if(t>0) printf \"%d\", (u*100)/t}' /proc/stat 2>/dev/null); \
    printf '%s|%s|%s|%s|%s\\n' \"$C\" \"$M\" \"$D\" \"$L\" \"$U\"";

const TELEMETRY_FRAME_BEGIN: &str = "__VELODECK_TELE_B__";
const TELEMETRY_FRAME_END: &str = "__VELODECK_TELE_E__";

async fn exec_remote_output(
    session: &client::Handle<ClientHandler>,
    command: &str,
    max_bytes: usize,
    timeout: Duration,
) -> Result<RelayExecOutput, String> {
    let mut ch = session
        .channel_open_session()
        .await
        .map_err(|e| format!("Failed to open SSH channel: {e}"))?;
    ch.exec(true, command)
        .await
        .map_err(|e| format!("Failed to execute remote command: {e}"))?;

    let mut out = Vec::with_capacity(max_bytes.min(16384));
    let mut exit_code = None;
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                return Err("Timed out running remote command.".to_owned());
            }
            msg = ch.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        if out.len() < max_bytes {
                            let remaining = max_bytes - out.len();
                            out.extend_from_slice(&data[..data.len().min(remaining)]);
                        }
                    }
                    Some(ChannelMsg::ExitStatus { exit_status }) => {
                        exit_code = Some(exit_status);
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => break,
                    _ => {}
                }
            }
        }
    }
    Ok(RelayExecOutput {
        exit_code,
        output: String::from_utf8_lossy(&out).into_owned(),
    })
}

async fn exec_remote_command(
    session: &client::Handle<ClientHandler>,
    command: &str,
) -> Result<String, String> {
    const MAX_EXEC_OUTPUT_BYTES: usize = 512 * 1024;
    let res = exec_remote_output(session, command, MAX_EXEC_OUTPUT_BYTES, Duration::from_secs(12)).await?;
    Ok(res.output)
}

pub async fn open_sftp_session(
    session: &client::Handle<ClientHandler>,
) -> Result<SftpSession, String> {
    let channel = session
        .channel_open_session()
        .await
        .map_err(|err| format!("Open channel failed: {err}"))?;
    if let Err(err) = channel.request_subsystem(true, "sftp").await {
        let _ = channel.close().await;
        return Err(format!("SFTP subsystem failed: {err}"));
    }

    SftpSession::new(channel.into_stream())
        .await
        .map_err(|err| format!("SFTP init failed: {err}"))
}

async fn upload_remote_bytes(
    session: &client::Handle<ClientHandler>,
    remote_path: &str,
    data: &[u8],
) -> Result<String, String> {
    let mut ch = session
        .channel_open_session()
        .await
        .map_err(|e| format!("Failed to open SSH channel for upload: {e}"))?;
    let parent = remote_path
        .rsplit_once('/')
        .map(|(dir, _)| if dir.is_empty() { "/" } else { dir })
        .unwrap_or("/tmp");
    let cmd = format!(
        "mkdir -p -- {} && cat > {}",
        shell_words::quote(parent),
        shell_words::quote(remote_path),
    );
    ch.exec(true, cmd)
        .await
        .map_err(|e| format!("Failed to start remote upload: {e}"))?;

    for chunk in data.chunks(32 * 1024) {
        ch.data(chunk)
            .await
            .map_err(|e| format!("Failed writing upload payload: {e}"))?;
    }
    ch.eof()
        .await
        .map_err(|e| format!("Failed finalizing upload: {e}"))?;

    let mut exit_status: Option<u32> = None;
    let mut err_buf = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                return Err("Timed out uploading file over SSH.".to_owned());
            }
            msg = ch.wait() => {
                match msg {
                    Some(ChannelMsg::ExitStatus { exit_status: code }) => {
                        exit_status = Some(code);
                    }
                    Some(ChannelMsg::ExtendedData { data, .. }) => {
                        if err_buf.len() < 4096 {
                            err_buf.extend_from_slice(&data);
                        }
                    }
                    Some(ChannelMsg::Close) | None => break,
                    _ => {}
                }
            }
        }
    }

    if exit_status.unwrap_or(0) != 0 {
        let msg = String::from_utf8_lossy(&err_buf).trim().to_owned();
        return Err(if msg.is_empty() {
            format!("Remote upload failed with exit code {}", exit_status.unwrap_or(1))
        } else {
            msg
        });
    }
    Ok(remote_path.to_owned())
}

async fn next_telemetry_probe(
    visible: &mut watch::Receiver<bool>,
    cadence: &mut tokio::time::Interval,
) -> bool {
    while visible.wait_for(|active| *active).await.is_ok() {
        tokio::select! {
            biased;
            changed = visible.changed() => {
                if changed.is_err() {
                    return false;
                }
            }
            _ = cadence.tick() => {
                if *visible.borrow() {
                    return true;
                }
            }
        }
    }
    false
}

async fn poll_telemetry_loop(
    session: Arc<client::Handle<ClientHandler>>,
    events: Sender<SshUiEvent>,
    mut telemetry_active: watch::Receiver<bool>,
) {
    const MAX_PROBE_BYTES: usize = 8192;
    const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
    let cadence = Duration::from_secs(6);
    let mut interval = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(1),
        cadence,
    );
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut out = Vec::new();
    while next_telemetry_probe(&mut telemetry_active, &mut interval).await {
        let started = Instant::now();
        let Ok(mut ch) = session.channel_open_session().await else {
            break;
        };
        if ch.exec(true, TELEMETRY_PROBE_CMD).await.is_err() {
            break;
        }
        out.clear();
        let read_res = tokio::time::timeout(PROBE_TIMEOUT, async {
            while let Some(msg) = ch.wait().await {
                match msg {
                    ChannelMsg::Data { data } => {
                        if out.len() < MAX_PROBE_BYTES {
                            let remaining = MAX_PROBE_BYTES - out.len();
                            out.extend_from_slice(&data[..data.len().min(remaining)]);
                        }
                    }
                    ChannelMsg::Eof | ChannelMsg::Close => break,
                    _ => {}
                }
            }
        })
        .await;
        if read_res.is_err() {
            let _ = ch.close().await;
            continue;
        }
        let latency_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        if let Ok(text) = std::str::from_utf8(&out)
            && let Some(tele) = parse_telemetry(text.trim(), latency_ms)
            && events.send(SshUiEvent::Telemetry(tele)).await.is_err()
        {
            break;
        }
    }
}

async fn run_framed_relay_cmd(
    ch: &mut Channel<Msg>,
    cmd: &str,
    begin_marker: &str,
    end_marker: &str,
    max_bytes: usize,
    timeout: Duration,
) -> Result<Option<String>, ()> {
    let framed = format!("printf '{begin_marker}\\n'; {cmd}; printf '{end_marker}\\n'\r");
    if ch.data_bytes(framed.into_bytes()).await.is_err() {
        return Err(());
    }
    let mut text_buf = String::with_capacity(max_bytes.min(16384));
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        if tokio::time::Instant::now() >= deadline {
            return Ok(None);
        }
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => {
                return Ok(None);
            }
            msg = ch.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        append_tail(&mut text_buf, &strip_ansi(&data), max_bytes);
                        if let Some(payload) = extract_framed_block(&text_buf, begin_marker, end_marker) {
                            return Ok(Some(payload.to_owned()));
                        }
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        return Err(());
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn open_relay_target_shell(
    session: &client::Handle<ClientHandler>,
    relay_commands: &[String],
    relay_password: Option<&str>,
    target_cmd: &str,
    target_password: Option<&str>,
) -> Result<Channel<Msg>, String> {
    let mut ch = session
        .channel_open_session()
        .await
        .map_err(|error| format!("Failed to open relay SSH channel: {error}"))?;
    ch.request_pty(true, "dumb", 200, 40, 0, 0, &[])
        .await
        .map_err(|error| format!("Failed to request relay PTY: {error}"))?;
    ch.request_shell(true)
        .await
        .map_err(|error| format!("Failed to open relay shell: {error}"))?;

    wait_headless_prompt_result(&mut ch, None, None, Duration::from_secs(5))
        .await
        .map_err(|reason| format!("Relay shell did not become ready: {reason}"))?;
    for command in relay_commands {
        let line = format!("{command}\r");
        ch.data_bytes(line.into_bytes())
            .await
            .map_err(|error| format!("Failed to run relay command: {error}"))?;
        wait_headless_prompt_result(
            &mut ch,
            Some(command),
            relay_password,
            Duration::from_secs(10),
        )
        .await
        .map_err(|reason| format!("Relay command '{command}' failed: {reason}"))?;
    }

    let line = format!("{target_cmd}\r");
    ch.data_bytes(line.into_bytes())
        .await
        .map_err(|error| format!("Failed to connect to target host: {error}"))?;
    wait_headless_prompt_result(
        &mut ch,
        Some(target_cmd),
        target_password,
        Duration::from_secs(12),
    )
    .await
    .map_err(|reason| format!("Target shell did not become ready through the relay: {reason}"))?;

    let _ = ch.data_bytes(b"stty -echo 2>/dev/null\r".to_vec()).await;
    drain_headless_briefly(&mut ch, Duration::from_millis(250)).await;
    Ok(ch)
}

enum RelayExecError {
    ChannelClosed,
    Message(String),
}

impl RelayExecError {
    fn into_message(self) -> String {
        match self {
            Self::ChannelClosed => "Relay SSH channel closed unexpectedly.".to_owned(),
            Self::Message(msg) => msg,
        }
    }
}

struct RelayFrameParser {
    begin_marker: String,
    end_prefix: String,
    max_bytes: usize,
    started: bool,
    pending_line: String,
    body: String,
    truncated: bool,
}

impl RelayFrameParser {
    fn new(nonce: &str, max_bytes: usize) -> Self {
        Self {
            begin_marker: format!("__VELODECK_BEGIN_{nonce}__"),
            end_prefix: format!("__VELODECK_END_{nonce}__:"),
            max_bytes,
            started: false,
            pending_line: String::new(),
            body: String::with_capacity(max_bytes.min(16384)),
            truncated: false,
        }
    }

    fn push(&mut self, chunk: &str) -> Option<RelayExecOutput> {
        self.pending_line.push_str(chunk);
        while let Some(nl_idx) = self.pending_line.find('\n') {
            let line = self.pending_line[..nl_idx]
                .strip_suffix('\r')
                .unwrap_or(&self.pending_line[..nl_idx])
                .to_owned();
            self.pending_line.drain(..=nl_idx);

            if !self.started {
                let trimmed = line.trim();
                if trimmed == self.begin_marker || trimmed.ends_with(&self.begin_marker) {
                    self.started = true;
                }
                continue;
            }

            if let Some(rc_str) = line.trim().strip_prefix(&self.end_prefix) {
                let exit_code = rc_str.trim().parse::<u32>().ok();
                let mut output = std::mem::take(&mut self.body);
                if !self.truncated && output.ends_with('\n') {
                    output.pop();
                }
                return Some(RelayExecOutput { exit_code, output });
            }

            self.append_body_line(&line);
        }

        if !self.started {
            if self.pending_line.len() > 8192 {
                let mut cut = self.pending_line.len() - 4096;
                while cut < self.pending_line.len() && !self.pending_line.is_char_boundary(cut) {
                    cut += 1;
                }
                self.pending_line.drain(..cut);
            }
        } else if self.pending_line.len() > 8192
            && !self.pending_line.trim_start().starts_with(&self.end_prefix)
            && !self.end_prefix.starts_with(self.pending_line.trim_start())
        {
            let flushed = std::mem::take(&mut self.pending_line);
            self.append_body_fragment(&flushed);
        }

        None
    }

    fn append_body_line(&mut self, line: &str) {
        if self.truncated {
            return;
        }
        self.append_body_fragment(line);
        if !self.truncated {
            if self.body.len() < self.max_bytes {
                self.body.push('\n');
            } else {
                self.truncated = true;
            }
        }
    }

    fn append_body_fragment(&mut self, fragment: &str) {
        if self.truncated || fragment.is_empty() {
            return;
        }
        let remaining = self.max_bytes.saturating_sub(self.body.len());
        if remaining == 0 {
            self.truncated = true;
            return;
        }
        if fragment.len() <= remaining {
            self.body.push_str(fragment);
        } else {
            let mut end = remaining;
            while end > 0 && !fragment.is_char_boundary(end) {
                end -= 1;
            }
            self.body.push_str(&fragment[..end]);
            self.truncated = true;
        }
    }
}

fn gen_relay_nonce() -> String {
    let mut bytes = [0u8; 8];
    rand::rng().fill_bytes(&mut bytes);
    hex::encode(bytes)
}

const MAX_RELAY_WRITE_BYTES: usize = 2 * 1024 * 1024;

fn build_relay_exec_payload(command: &str, nonce: &str) -> String {
    let b64 = base64::engine::general_purpose::STANDARD.encode(command.as_bytes());
    if b64.len() <= 2048 {
        format!(
            "printf '\\n__VELODECK_BEGIN_%s__\\n' '{nonce}'; ( eval \"$(printf '%s' '{b64}' | (base64 -d 2>/dev/null || base64 -D 2>/dev/null))\" ) </dev/null 2>&1; __vdk_rc=$?; printf '\\n__VELODECK_END_%s__:%d\\n' '{nonce}' \"$__vdk_rc\"\r"
        )
    } else {
        let eof = format!("__VELODECK_EOF_{nonce}__");
        let mut wrapped = String::with_capacity(b64.len() + b64.len() / 76 + 16);
        for chunk in b64.as_bytes().chunks(76) {
            if let Ok(line) = std::str::from_utf8(chunk) {
                wrapped.push_str(line);
                wrapped.push('\r');
            }
        }
        format!(
            "__vdk_cmd=$( (base64 -d 2>/dev/null || base64 -D 2>/dev/null) <<'{eof}'\r{wrapped}{eof}\r)\rprintf '\\n__VELODECK_BEGIN_%s__\\n' '{nonce}'; ( eval \"$__vdk_cmd\" ) </dev/null 2>&1; __vdk_rc=$?; unset __vdk_cmd; printf '\\n__VELODECK_END_%s__:%d\\n' '{nonce}' \"$__vdk_rc\"\r"
        )
    }
}

fn build_relay_list_dir_command(path: &str) -> String {
    let quoted = shell_words::quote(path);
    let script = r#"
if [ ! -e "$p" ]; then echo "No such file or directory: $p" >&2; exit 2; fi
if [ ! -d "$p" ]; then echo "Not a directory: $p" >&2; exit 20; fi
if command -v python3 >/dev/null 2>&1; then
  python3 - "$p" <<'__VELODECK_PY__'
import json, os, stat, sys
p = sys.argv[1]
out = []
for name in sorted(os.listdir(p)):
    full = os.path.join(p, name)
    try:
        st = os.stat(full)
    except OSError:
        st = os.lstat(full)
    out.append({"name": name, "is_dir": stat.S_ISDIR(st.st_mode), "size": st.st_size, "permissions": st.st_mode})
print("JSON:" + json.dumps(out))
__VELODECK_PY__
else
  ls -A -- "$p" | while IFS= read -r name; do
    [ -z "$name" ] && continue
    full="$p/$name"
    is_dir=0
    [ -d "$full" ] && is_dir=1
    meta=$(stat -L -c '%f %s' -- "$full" 2>/dev/null || stat -c '%f %s' -- "$full" 2>/dev/null || stat -L -f '%Xp %z' "$full" 2>/dev/null || stat -f '%Xp %z' "$full" 2>/dev/null || printf 'none 0')
    mode_hex=$(printf '%s' "$meta" | awk '{print $1}')
    size=$(printf '%s' "$meta" | awk '{print $2}')
    [ -z "$size" ] && size=0
    printf 'TSV:%s\t%s\t%s\t%s\n' "$is_dir" "$size" "$mode_hex" "$name"
  done
fi"#;
    format!("p={quoted}{script}")
}

fn parse_relay_dir_listing(raw: &str) -> Result<Vec<RelayDirEntry>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if let Some(json_str) = trimmed.strip_prefix("JSON:") {
        let items: Vec<serde_json::Value> = serde_json::from_str(json_str)
            .map_err(|e| format!("Failed to parse relay directory listing: {e}"))?;
        let entries = items
            .into_iter()
            .filter_map(|item| {
                let name = item.get("name")?.as_str()?.to_owned();
                if name == "." || name == ".." {
                    return None;
                }
                let is_dir = item.get("is_dir").and_then(|v| v.as_bool()).unwrap_or(false);
                let size = item.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                let permissions = item
                    .get("permissions")
                    .and_then(|v| v.as_u64())
                    .and_then(|v| u32::try_from(v).ok());
                Some(RelayDirEntry {
                    name,
                    is_dir,
                    size,
                    permissions,
                })
            })
            .collect();
        return Ok(entries);
    }

    let mut entries = Vec::new();
    for line in raw.lines() {
        let Some(rest) = line.strip_prefix("TSV:") else {
            continue;
        };
        let mut parts = rest.splitn(4, '\t');
        let Some(is_dir_str) = parts.next() else {
            continue;
        };
        let Some(size_str) = parts.next() else {
            continue;
        };
        let Some(mode_hex) = parts.next() else {
            continue;
        };
        let Some(name) = parts.next() else {
            continue;
        };
        if name == "." || name == ".." || name.is_empty() {
            continue;
        }
        let permissions = u32::from_str_radix(mode_hex.trim(), 16).ok();
        entries.push(RelayDirEntry {
            name: name.to_owned(),
            is_dir: is_dir_str.trim() == "1",
            size: size_str.trim().parse::<u64>().unwrap_or(0),
            permissions,
        });
    }
    Ok(entries)
}

fn build_relay_read_file_command(path: &str, max_bytes: usize) -> String {
    let safe_path = if path.starts_with('-') {
        format!("./{path}")
    } else {
        path.to_owned()
    };
    let quoted = shell_words::quote(&safe_path);
    let blocks = max_bytes.div_ceil(8192).max(1);
    format!(
        "p={quoted}\n\
         if [ ! -e \"$p\" ]; then echo \"No such file or directory: $p\" >&2; exit 2; fi\n\
         if [ -d \"$p\" ]; then echo \"Is a directory: $p\" >&2; exit 21; fi\n\
         if [ ! -r \"$p\" ]; then echo \"Permission denied: $p\" >&2; exit 13; fi\n\
         if head -c 0 /dev/null >/dev/null 2>&1; then\n\
           head -c {max_bytes} \"$p\" | base64\n\
         else\n\
           dd if=\"$p\" bs=8192 count={blocks} 2>/dev/null | base64\n\
         fi"
    )
}

fn build_relay_write_file_payload(path: &str, content: &[u8], nonce: &str) -> String {
    let quoted = shell_words::quote(path);
    if content.is_empty() {
        return format!(
            "printf '\\n__VELODECK_BEGIN_%s__\\n' '{nonce}'; ( : > {quoted} ) </dev/null 2>&1; __vdk_rc=$?; printf '\\n__VELODECK_END_%s__:%d\\n' '{nonce}' \"$__vdk_rc\"\r"
        );
    }
    let b64 = base64::engine::general_purpose::STANDARD.encode(content);
    let eof = format!("__VELODECK_WEOF_{nonce}__");
    let mut wrapped = String::with_capacity(b64.len() + b64.len() / 76 + 16);
    for chunk in b64.as_bytes().chunks(76) {
        if let Ok(line) = std::str::from_utf8(chunk) {
            wrapped.push_str(line);
            wrapped.push('\r');
        }
    }
    format!(
        "printf '\\n__VELODECK_BEGIN_%s__\\n' '{nonce}'\r( (base64 -d 2>/dev/null || base64 -D 2>/dev/null) > {quoted} <<'{eof}'\r{wrapped}{eof}\r) 2>&1; __vdk_rc=$?; printf '\\n__VELODECK_END_%s__:%d\\n' '{nonce}' \"$__vdk_rc\"\r"
    )
}

impl RelaySession {
    async fn open_shell(&self) -> Result<Channel<Msg>, String> {
        open_relay_target_shell(
            &self.jump_ssh,
            &self.relay_commands,
            self.relay_password.as_deref(),
            &self.target_cmd,
            self.target_password.as_deref(),
        )
        .await
    }

    pub async fn exec_command(
        &self,
        command: &str,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<RelayExecOutput, String> {
        self.exec_framed_with(
            |nonce| build_relay_exec_payload(command, nonce),
            max_bytes,
            timeout,
        )
        .await
    }

    pub async fn list_dir(
        &self,
        path: &str,
        timeout: Duration,
    ) -> Result<Vec<RelayDirEntry>, String> {
        let cmd = build_relay_list_dir_command(path);
        let res = self.exec_command(&cmd, 512 * 1024, timeout).await?;
        if res.exit_code != Some(0) {
            let detail = res.output.trim();
            return Err(if detail.is_empty() {
                format!("sftp_list failed (exit {:?})", res.exit_code)
            } else {
                format!("sftp_list failed: {detail}")
            });
        }
        parse_relay_dir_listing(&res.output)
    }

    pub async fn read_file(
        &self,
        path: &str,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>, String> {
        let cmd = build_relay_read_file_command(path, max_bytes);
        let b64_budget = (max_bytes * 4 / 3) + (max_bytes / 40) + 4096;
        let res = self.exec_command(&cmd, b64_budget, timeout).await?;
        if res.exit_code != Some(0) {
            let detail = res.output.trim();
            return Err(if detail.is_empty() {
                format!("sftp_read failed (exit {:?})", res.exit_code)
            } else {
                format!("sftp_read failed: {detail}")
            });
        }
        let cleaned: String = res
            .output
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        let mut bytes = base64::engine::general_purpose::STANDARD
            .decode(cleaned.as_bytes())
            .map_err(|e| format!("sftp_read failed to decode remote file payload: {e}"))?;
        if bytes.len() > max_bytes {
            bytes.truncate(max_bytes);
        }
        Ok(bytes)
    }

    pub async fn write_file(
        &self,
        path: &str,
        content: &[u8],
        timeout: Duration,
    ) -> Result<(), String> {
        if content.len() > MAX_RELAY_WRITE_BYTES {
            return Err(format!(
                "sftp_write failed: payload exceeds {} bytes relay limit",
                MAX_RELAY_WRITE_BYTES
            ));
        }
        let res = self
            .exec_framed_with(
                |nonce| build_relay_write_file_payload(path, content, nonce),
                16 * 1024,
                timeout,
            )
            .await?;
        if res.exit_code != Some(0) {
            let detail = res.output.trim();
            return Err(if detail.is_empty() {
                format!("sftp_write failed (exit {:?})", res.exit_code)
            } else {
                format!("sftp_write failed: {detail}")
            });
        }
        Ok(())
    }

    async fn exec_framed_with(
        &self,
        build_payload: impl Fn(&str) -> String,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<RelayExecOutput, String> {
        let mut guard = self.channel.lock().await;
        let had_existing = guard.is_some();
        if guard.is_none() {
            let ch = self.open_shell().await?;
            *guard = Some(ch);
        }

        match self
            .exec_on_locked(&mut guard, &build_payload, max_bytes, timeout)
            .await
        {
            Ok(output) => Ok(output),
            Err(RelayExecError::ChannelClosed) if had_existing => {
                let ch = self.open_shell().await?;
                *guard = Some(ch);
                self.exec_on_locked(&mut guard, &build_payload, max_bytes, timeout)
                    .await
                    .map_err(RelayExecError::into_message)
            }
            Err(err) => Err(err.into_message()),
        }
    }

    async fn exec_on_locked(
        &self,
        guard: &mut Option<Channel<Msg>>,
        build_payload: &impl Fn(&str) -> String,
        max_bytes: usize,
        timeout: Duration,
    ) -> Result<RelayExecOutput, RelayExecError> {
        let ch = guard.as_mut().ok_or(RelayExecError::ChannelClosed)?;
        let nonce = gen_relay_nonce();
        let payload = build_payload(&nonce);

        for chunk in payload.as_bytes().chunks(4096) {
            if ch.data_bytes(chunk.to_vec()).await.is_err() {
                if let Some(old) = guard.take() {
                    let _ = old.close().await;
                }
                return Err(RelayExecError::ChannelClosed);
            }
        }

        let mut parser = RelayFrameParser::new(&nonce, max_bytes);
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if tokio::time::Instant::now() >= deadline {
                if let Some(old) = guard.take() {
                    let _ = old.close().await;
                }
                return Err(RelayExecError::Message(format!(
                    "Command timed out after {}s on relay session (channel reset for subsequent commands).",
                    timeout.as_secs()
                )));
            }
            tokio::select! {
                _ = tokio::time::sleep_until(deadline) => {
                    if let Some(old) = guard.take() {
                        let _ = old.close().await;
                    }
                    return Err(RelayExecError::Message(format!(
                        "Command timed out after {}s on relay session (channel reset for subsequent commands).",
                        timeout.as_secs()
                    )));
                }
                msg = ch.wait() => {
                    match msg {
                        Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                            let stripped = strip_ansi(&data);
                            if let Some(result) = parser.push(&stripped) {
                                return Ok(result);
                            }
                        }
                        Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                            let _ = guard.take();
                            return Err(RelayExecError::ChannelClosed);
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    pub async fn disconnect(&self) {
        let mut guard = self.channel.lock().await;
        if let Some(ch) = guard.take() {
            let _ = ch.eof().await;
            let _ = ch.close().await;
        }
        drop(guard);
        let _ = self
            .jump_ssh
            .disconnect(Disconnect::ByApplication, "", "en")
            .await;
    }
}

#[allow(clippy::too_many_arguments)]
async fn poll_relay_telemetry_loop(
    session: Arc<client::Handle<ClientHandler>>,
    relay_commands: Vec<String>,
    relay_password: Option<String>,
    target_cmd: String,
    target_password: Option<String>,
    events: Sender<SshUiEvent>,
    mut control_rx: mpsc::UnboundedReceiver<SshControlRequest>,
    mut telemetry_active: watch::Receiver<bool>,
) {
    let monitor = async {
        if telemetry_active.wait_for(|active| *active).await.is_err() {
            return;
        }
        let Ok(mut ch) = open_relay_target_shell(
            &session,
            &relay_commands,
            relay_password.as_deref(),
            &target_cmd,
            target_password.as_deref(),
        )
        .await
        else {
            return;
        };

        let mut interval = tokio::time::interval(Duration::from_secs(6));
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        while next_telemetry_probe(&mut telemetry_active, &mut interval).await {
            let started = Instant::now();
            match run_framed_relay_cmd(
                &mut ch,
                TELEMETRY_PROBE_CMD,
                TELEMETRY_FRAME_BEGIN,
                TELEMETRY_FRAME_END,
                16384,
                Duration::from_secs(10),
            )
            .await
            {
                Ok(Some(payload)) => {
                    let latency_ms =
                        u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
                    if let Some(tele) = parse_telemetry(&payload, latency_ms)
                        && events.send(SshUiEvent::Telemetry(tele)).await.is_err()
                    {
                        break;
                    }
                }
                Ok(None) => {}
                Err(()) => break,
            }
        }
        let _ = ch.close().await;
    };

    let controls = async {
        while let Some(req) = control_rx.recv().await {
            match req {
                SshControlRequest::ExecCommand(exec_req) => {
                    let _ = exec_req.reply.send(Err(
                        "Remote command execution is unavailable on relay sessions.".to_owned(),
                    ));
                }
                SshControlRequest::UploadBytes(up_req) => {
                    let _ = up_req.reply.send(Err(
                        "Remote file upload is unavailable on relay sessions.".to_owned(),
                    ));
                }
                SshControlRequest::OpenSftp(reply) => {
                    let _ = reply.send(Err("SFTP is unavailable on relay sessions.".to_owned()));
                }
            }
        }
    };
    tokio::join!(monitor, controls);
}

async fn wait_headless_prompt_result(
    ch: &mut Channel<Msg>,
    sent_cmd: Option<&str>,
    password: Option<&str>,
    timeout: Duration,
) -> Result<(), String> {
    let mut buf = String::new();
    let mut pw_sent = false;
    let mut saw_output = false;
    let deadline = tokio::time::Instant::now() + timeout;

    loop {
        let effective = match sent_cmd {
            Some(cmd) => strip_echoed_command(&buf, cmd),
            None => buf.as_str(),
        };

        if sent_cmd.is_some() && is_host_key_prompt(effective) {
            return Err(
                "remote host key is not yet trusted on the jump host; connect once in an interactive VeloDeck terminal to trust it, then retry"
                    .to_owned(),
            );
        }

        if is_password_prompt(effective) {
            if pw_sent {
                return Err("authentication failed (saved password was rejected)".to_owned());
            }
            let Some(pw) = password.filter(|p| !p.is_empty()) else {
                return Err(
                    "password prompt encountered, but no saved password is configured".to_owned(),
                );
            };
            pw_sent = true;
            let payload = format!("{pw}\r");
            if ch.data_bytes(payload.into_bytes()).await.is_err() {
                return Err("relay channel closed while sending password".to_owned());
            }
            buf.clear();
            continue;
        }

        if sent_cmd.is_some() && is_relay_auth_failure(effective) {
            return Err(
                "authentication failed (check saved relay/target credentials or key permissions)"
                    .to_owned(),
            );
        }

        if sent_cmd.is_some() && is_ssh_connect_failure(effective) {
            let detail = effective
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty() && is_ssh_connect_failure(line))
                .unwrap_or("SSH connection failed");
            return Err(detail.to_owned());
        }

        let prompt_ready = is_shell_prompt(effective);
        let idle = if prompt_ready {
            Duration::from_millis(200)
        } else if saw_output && sent_cmd.is_none() {
            Duration::from_millis(900)
        } else {
            timeout
        };
        let sleep_until = (tokio::time::Instant::now() + idle).min(deadline);

        tokio::select! {
            _ = tokio::time::sleep_until(sleep_until) => {
                if prompt_ready || (sent_cmd.is_none() && saw_output) {
                    return Ok(());
                }
                return Err(format!("timed out after {}s waiting for shell prompt", timeout.as_secs()));
            }
            msg = ch.wait() => {
                match msg {
                    Some(ChannelMsg::Data { data }) | Some(ChannelMsg::ExtendedData { data, .. }) => {
                        saw_output = true;
                        append_tail(&mut buf, &strip_ansi(&data), 4096);
                    }
                    Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None => {
                        return Err("relay SSH channel closed unexpectedly".to_owned());
                    }
                    _ => {}
                }
            }
        }
    }
}

async fn drain_headless_briefly(ch: &mut Channel<Msg>, duration: Duration) {
    let deadline = tokio::time::Instant::now() + duration;
    loop {
        tokio::select! {
            _ = tokio::time::sleep_until(deadline) => break,
            msg = ch.wait() => {
                if matches!(msg, Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) | None) {
                    break;
                }
            }
        }
    }
}

fn extract_framed_block<'a>(
    raw: &'a str,
    begin_marker: &str,
    end_marker: &str,
) -> Option<&'a str> {
    let mut start_offset = None;
    let mut offset = 0;
    for line in raw.split_inclusive('\n') {
        let trimmed = line.trim();
        if start_offset.is_none() {
            if trimmed == begin_marker {
                start_offset = Some(offset + line.len());
            }
        } else if trimmed == end_marker {
            let start = start_offset?;
            if offset >= start {
                return Some(raw[start..offset].trim());
            }
        }
        offset += line.len();
    }
    None
}

fn parse_telemetry(text: &str, latency_ms: u32) -> Option<ServerTelemetry> {
    let line = text.lines().next()?;
    let (cpu, rest) = line.split_once('|')?;
    let (memory, rest) = rest.split_once('|')?;
    let (disk, rest) = rest.split_once('|')?;
    let (load, uptime) = rest.split_once('|')?;

    let cpu_pct = cpu.trim().parse::<u8>().unwrap_or(0).min(100);
    let mut mem_parts = memory.split_whitespace();
    let mem_used_mb = mem_parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mem_total_mb = mem_parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut disk_parts = disk.split_whitespace();
    let disk_pct = disk_parts
        .next()
        .and_then(|s| s.trim_end_matches('%').parse::<u8>().ok())
        .unwrap_or(0)
        .min(100);
    let disk_used = disk_parts.next().unwrap_or("—").to_owned();
    let load_avg = load.trim().to_owned();
    let uptime = uptime.trim().to_owned();
    if mem_total_mb == 0 && load_avg.is_empty() && disk_pct == 0 {
        return None;
    }

    Some(ServerTelemetry {
        cpu_pct,
        mem_used_mb,
        mem_total_mb,
        disk_pct,
        disk_used,
        load_avg,
        uptime,
        latency_ms,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_host(id: &str, name: &str, address: &str, user: &str, port: u16) -> SshResourceConfig {
        SshResourceConfig {
            id: id.into(),
            name: name.into(),
            address: address.into(),
            port,
            username: user.into(),
            ..SshResourceConfig::default()
        }
    }

    #[test]
    fn telemetry_waits_for_visibility_and_resumes_after_an_idle_interval() {
        crate::runtime_handle().block_on(async {
            let (visibility, mut active) = watch::channel(false);
            let mut cadence = tokio::time::interval(Duration::from_millis(10));
            cadence.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let pause = Duration::from_millis(30);
            let resume = Duration::from_secs(2);

            for _ in 0..2 {
                assert!(
                    tokio::time::timeout(pause, next_telemetry_probe(&mut active, &mut cadence))
                        .await
                        .is_err()
                );
                visibility.send_replace(true);
                assert!(
                    tokio::time::timeout(resume, next_telemetry_probe(&mut active, &mut cadence))
                        .await
                        .unwrap()
                );
                visibility.send_replace(false);
            }

            visibility.send_replace(true);
            drop(visibility);
            assert!(!next_telemetry_probe(&mut active, &mut cadence).await);
        });
    }

    #[test]
    fn command_queue_coalesces_input_and_keeps_latest_resize() {
        let queue = CommandQueue::new();
        assert!(queue.push_data(b"printf "));
        assert!(queue.push_data(b"ready\n"));
        queue.push_resize(GridSize {
            columns: 80,
            rows: 24,
        });
        queue.push_resize(GridSize {
            columns: 120,
            rows: 40,
        });

        let rt = crate::runtime_handle();
        assert!(matches!(
            rt.block_on(queue.recv()),
            Some(SshCommand::Data(bytes)) if bytes == b"printf ready\n"
        ));
        assert!(matches!(
            rt.block_on(queue.recv()),
            Some(SshCommand::Resize(GridSize { columns: 120, rows: 40 }))
        ));
    }

    #[test]
    fn parses_single_and_chained_jump_targets() {
        assert_eq!(
            parse_jump_targets("bastion.example.com", "deploy"),
            vec![JumpTarget {
                username: "deploy".into(),
                host: "bastion.example.com".into(),
                port: 22,
            }]
        );
        assert_eq!(
            parse_jump_targets("ops@jump1:2222, [2001:db8::1]:2200", "root"),
            vec![
                JumpTarget {
                    username: "ops".into(),
                    host: "jump1".into(),
                    port: 2222,
                },
                JumpTarget {
                    username: "root".into(),
                    host: "2001:db8::1".into(),
                    port: 2200,
                },
            ]
        );
    }

    #[test]
    fn route_resolves_jump_chain_with_cycle_guard() {
        let mut jump1 = sample_host("j1", "Outer", "outer.example.com", "ops", 2222);
        jump1.password = "pw-outer".into();
        jump1.identity_file = "~/.ssh/outer".into();

        let mut jump2 = sample_host("j2", "Inner", "inner.example.com", "bastion", 22);
        jump2.jump_host_id = Some("j1".into());
        jump2.password = "pw-inner".into();

        let mut target = sample_host("t1", "App", "10.0.0.10", "admin", 22);
        target.jump_host_id = Some("j2".into());

        let chain = resolve_jump_chain(&target, &[jump1.clone(), jump2.clone(), target.clone()]);
        assert_eq!(chain.len(), 2);
        assert_eq!(chain[0].host, "outer.example.com");
        assert_eq!(chain[0].port, 2222);
        assert_eq!(chain[0].password.as_deref(), Some("pw-outer"));
        assert_eq!(chain[1].host, "inner.example.com");
        assert_eq!(chain[1].password.as_deref(), Some("pw-inner"));

        let mut cyc1 = jump1;
        cyc1.jump_host_id = Some("j2".into());
        let cyc_chain = resolve_jump_chain(&target, &[cyc1, jump2, target.clone()]);
        assert_eq!(cyc_chain.len(), 2);
    }

    #[test]
    fn sftp_requires_no_interactive_jump_relay() {
        let mut host = sample_host("t1", "Target", "target.example", "deploy", 22);
        assert!(supports_sftp(&host, &[]));
        host.jump_relay_command = " ;; \n ".into();
        assert!(supports_sftp(&host, &[]));
        host.jump_relay_command = "su - admin".into();
        assert!(!supports_sftp(&host, &[]));
    }

    #[test]
    fn detects_prompts_and_parses_telemetry() {
        assert!(is_password_prompt("Password: "));
        assert!(is_password_prompt("[sudo] password for deploy: "));
        assert!(is_password_prompt("密码："));
        assert!(!is_password_prompt("Enter passphrase for key '/home/a/.ssh/id_ed25519': "));
        assert!(!is_password_prompt("user@host:~$ "));

        assert!(is_shell_prompt("user@bastion:~$ "));
        assert!(is_shell_prompt("root@bastion:/# "));
        assert!(is_relay_auth_failure("su: Authentication failure\r\n"));
        assert_eq!(
            strip_ansi(b"\x1b[32madmin@jump\x1b[0m:\x1b[34m~\x1b[0m$ "),
            "admin@jump:~$ "
        );

        let raw = concat!(
            "printf '__VELODECK_TELE_B__\\n'; probe; printf '__VELODECK_TELE_E__\\n'\r\n",
            "__VELODECK_TELE_B__\r\n",
            "18|4096 16384|55% 110G|0.31 0.28 0.25|3 days\r\n",
            "__VELODECK_TELE_E__\r\n",
            "root@prod:~# "
        );
        let payload = extract_framed_block(raw, TELEMETRY_FRAME_BEGIN, TELEMETRY_FRAME_END)
            .expect("framed telemetry");
        let tele = parse_telemetry(payload, 22).expect("parsed telemetry");
        assert_eq!(tele.cpu_pct, 18);
        assert_eq!(tele.mem_used_mb, 4096);
        assert_eq!(tele.mem_total_mb, 16384);
        assert_eq!(tele.disk_pct, 55);
        assert_eq!(tele.disk_used, "110G");
        assert_eq!(tele.latency_ms, 22);
    }

    #[test]
    fn relay_frame_parser_extracts_output_and_exit_code() {
        let mut parser = RelayFrameParser::new("abc123", 1024);
        assert!(parser.push("noise before\r\n__VELODECK_BEGIN_abc123__\r\n").is_none());
        assert!(parser.push("hello world\r\n").is_none());
        let out = parser
            .push("__VELODECK_END_abc123__:0\r\n")
            .expect("frame complete");
        assert_eq!(out.exit_code, Some(0));
        assert_eq!(out.output, "hello world");
    }

    #[test]
    fn loads_pem_rsa_private_key() {
        let dir = tempfile::tempdir().expect("tempdir");
        let key_path = dir.path().join("id_rsa.pem");
        let status = std::process::Command::new("ssh-keygen")
            .args(["-t", "rsa", "-b", "2048", "-m", "PEM", "-N", "", "-q", "-f"])
            .arg(&key_path)
            .status()
            .expect("run ssh-keygen");
        assert!(status.success(), "ssh-keygen failed");
        let pem = std::fs::read_to_string(&key_path).expect("read pem");
        assert!(pem.starts_with("-----BEGIN RSA PRIVATE KEY-----"));
        let key = load_secret_key(&key_path, None).expect("load PEM RSA key");
        assert!(key.algorithm().is_rsa());
    }

    #[test]
    fn channel_exit_tracker_distinguishes_clean_exit_from_drop_and_terminate() {
        let mut eof_first = ChannelExitTracker::default();
        assert!(eof_first.on_channel_msg(Some(&ChannelMsg::Eof)) == ChannelLoopStep::WaitForClose);
        assert!(
            eof_first.on_channel_msg(Some(&ChannelMsg::ExitStatus { exit_status: 0 }))
                == ChannelLoopStep::Continue
        );
        assert!(eof_first.on_channel_msg(Some(&ChannelMsg::Close)) == ChannelLoopStep::Break);
        assert_eq!(eof_first.exit_code, Some(0));
        assert!(eof_first.is_clean_remote_exit());

        let mut abrupt_drop = ChannelExitTracker::default();
        assert!(abrupt_drop.on_channel_msg(None) == ChannelLoopStep::Break);
        assert!(!abrupt_drop.is_clean_remote_exit());

        let mut local_terminate = ChannelExitTracker::default();
        local_terminate.mark_terminated();
        let _ = local_terminate.on_channel_msg(Some(&ChannelMsg::Close));
        assert!(!local_terminate.is_clean_remote_exit());
    }
}
