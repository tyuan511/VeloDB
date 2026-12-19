use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// Maximum time an MCP write request waits for manual approval in the VeloDB desktop app.
pub const APPROVAL_TIMEOUT_SECS: u64 = 180;

const CLIENT_READ_TIMEOUT: Duration = Duration::from_secs(APPROVAL_TIMEOUT_SECS + 15);
const SERVER_IO_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct McpApprovalRequest {
    #[serde(default)]
    pub id: u64,
    pub client: String,
    pub conn_id: String,
    pub conn_name: String,
    pub driver: String,
    pub database: String,
    pub tool: String,
    pub sql: String,
    pub summary: String,
    pub time: String,
}

// One request per user action; boxing the payload would add an allocation for no memory win.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug)]
pub enum McpApprovalEvent {
    Requested(McpApprovalRequest),
    Resolved { id: u64, approved: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalOutcome {
    Approved,
    Denied,
    TimedOut,
}

#[derive(Default)]
struct MonitorInner {
    next_id: u64,
    pending: Vec<PendingEntry>,
}

struct PendingEntry {
    request: McpApprovalRequest,
    responder: Option<mpsc::Sender<bool>>,
}

/// App-global registry & IPC listener for MCP write approval requests.
pub struct McpApprovalMonitor {
    inner: Mutex<MonitorInner>,
    events: Option<UnboundedSender<McpApprovalEvent>>,
}

impl McpApprovalMonitor {
    pub fn new(events: Option<UnboundedSender<McpApprovalEvent>>) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(MonitorInner::default()),
            events,
        })
    }

    pub fn start_default() -> (Arc<Self>, UnboundedReceiver<McpApprovalEvent>) {
        let (tx, rx) = unbounded_channel();
        let monitor = Self::new(Some(tx));
        let path = default_approval_socket_path();
        let bg = Arc::clone(&monitor);
        std::thread::Builder::new()
            .name("velodb-mcp-approval".into())
            .spawn(move || bg.serve(&path))
            .ok();
        (monitor, rx)
    }

    pub fn pending_approvals(&self) -> Vec<McpApprovalRequest> {
        self.lock()
            .pending
            .iter()
            .map(|p| p.request.clone())
            .collect()
    }

    pub fn pending_count(&self) -> usize {
        self.lock().pending.len()
    }

    pub fn get_pending(&self, id: u64) -> Option<McpApprovalRequest> {
        self.lock()
            .pending
            .iter()
            .find(|p| p.request.id == id)
            .map(|p| p.request.clone())
    }

    pub fn resolve_approval(&self, id: u64, approved: bool) -> Option<McpApprovalRequest> {
        let entry = {
            let mut inner = self.lock();
            let pos = inner.pending.iter().position(|p| p.request.id == id)?;
            inner.pending.remove(pos)
        };
        if let Some(tx) = entry.responder {
            let _ = tx.send(approved);
        }
        self.emit(McpApprovalEvent::Resolved { id, approved });
        Some(entry.request)
    }

    pub fn handle_request_json(&self, line: &str) -> Value {
        let val: Value = match serde_json::from_str(line.trim()) {
            Ok(v) => v,
            Err(err) => return json!({ "ok": false, "error": format!("Invalid JSON: {err}") }),
        };
        match val.get("op").and_then(Value::as_str) {
            Some("approval_request") => self.handle_approval_request(
                &val["request"],
                Duration::from_secs(APPROVAL_TIMEOUT_SECS),
            ),
            Some("ping") => json!({ "ok": true }),
            Some(other) => json!({ "ok": false, "error": format!("Unknown op: {other}") }),
            None => json!({ "ok": false, "error": "Missing op" }),
        }
    }

    pub(crate) fn handle_approval_request(&self, payload: &Value, timeout: Duration) -> Value {
        let mut req: McpApprovalRequest = match serde_json::from_value(payload.clone()) {
            Ok(r) => r,
            Err(err) => return json!({ "ok": false, "error": format!("Invalid approval request: {err}") }),
        };
        let (tx, rx) = mpsc::channel();
        let id = {
            let mut inner = self.lock();
            inner.next_id += 1;
            req.id = inner.next_id;
            let id = req.id;
            inner.pending.insert(
                0,
                PendingEntry {
                    request: req.clone(),
                    responder: Some(tx),
                },
            );
            id
        };
        self.emit(McpApprovalEvent::Requested(req));

        match rx.recv_timeout(timeout) {
            Ok(true) => json!({ "ok": true, "approved": true, "status": "approved" }),
            Ok(false) => json!({ "ok": true, "approved": false, "status": "denied" }),
            Err(_) => {
                let mut inner = self.lock();
                let before = inner.pending.len();
                inner.pending.retain(|p| p.request.id != id);
                let removed = inner.pending.len() != before;
                drop(inner);
                if removed {
                    self.emit(McpApprovalEvent::Resolved {
                        id,
                        approved: false,
                    });
                }
                json!({ "ok": true, "approved": false, "status": "timed_out" })
            }
        }
    }

    #[cfg(unix)]
    pub fn serve(self: Arc<Self>, path: &Path) {
        use std::io::{BufRead, BufReader, Write};
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::net::UnixListener;

        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::remove_file(path);
        let Ok(listener) = UnixListener::bind(path) else {
            return;
        };
        let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));

        for stream in listener.incoming().flatten() {
            let monitor = Arc::clone(&self);
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(SERVER_IO_TIMEOUT));
                let _ = stream.set_write_timeout(Some(SERVER_IO_TIMEOUT));
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let reply = monitor.handle_request_json(&line);
                let mut writer = &stream;
                let _ = writeln!(writer, "{reply}");
            });
        }
    }

    #[cfg(not(unix))]
    pub fn serve(self: Arc<Self>, path: &Path) {
        use std::io::{BufRead, BufReader, Write};
        use std::net::TcpListener;

        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let Ok(listener) = TcpListener::bind("127.0.0.1:0") else {
            return;
        };
        if let Ok(addr) = listener.local_addr() {
            let _ = std::fs::write(path, addr.to_string());
        }
        for stream in listener.incoming().flatten() {
            let monitor = Arc::clone(&self);
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(SERVER_IO_TIMEOUT));
                let _ = stream.set_write_timeout(Some(SERVER_IO_TIMEOUT));
                let mut reader = BufReader::new(&stream);
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    return;
                }
                let reply = monitor.handle_request_json(&line);
                let mut writer = &stream;
                let _ = writeln!(writer, "{reply}");
            });
        }
    }

    fn lock(&self) -> MutexGuard<'_, MonitorInner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn emit(&self, ev: McpApprovalEvent) {
        if let Some(tx) = &self.events {
            let _ = tx.send(ev);
        }
    }
}

pub fn default_approval_socket_path() -> PathBuf {
    if let Ok(override_path) = std::env::var("VELODB_MCP_SOCKET") {
        if !override_path.trim().is_empty() {
            return PathBuf::from(override_path);
        }
    }
    #[cfg(unix)]
    {
        velodb_core::config_dir().join("mcp-approval.sock")
    }
    #[cfg(not(unix))]
    {
        velodb_core::config_dir().join("mcp-approval.addr")
    }
}

/// Sends a write-approval request from the stdio MCP process to the running VeloDB desktop app.
pub fn request_write_approval(
    socket_path: &Path,
    request: &McpApprovalRequest,
) -> Result<ApprovalOutcome, String> {
    let payload = json!({
        "op": "approval_request",
        "request": request,
    });
    let reply_raw = send_socket_request(socket_path, &payload, Some(CLIENT_READ_TIMEOUT))?;
    let reply: Value =
        serde_json::from_str(&reply_raw).map_err(|e| format!("Invalid approval reply: {e}"))?;
    if reply["ok"].as_bool() != Some(true) {
        return Err(reply["error"]
            .as_str()
            .unwrap_or("Approval request failed")
            .to_owned());
    }
    if reply["approved"].as_bool() == Some(true) {
        return Ok(ApprovalOutcome::Approved);
    }
    if reply["status"].as_str() == Some("timed_out") {
        return Ok(ApprovalOutcome::TimedOut);
    }
    Ok(ApprovalOutcome::Denied)
}

#[cfg(unix)]
fn send_socket_request(
    socket_path: &Path,
    payload: &Value,
    timeout: Option<Duration>,
) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::os::unix::net::UnixStream;

    let mut stream = UnixStream::connect(socket_path)
        .map_err(|e| format!("Could not connect to {}: {e}", socket_path.display()))?;
    stream.set_read_timeout(timeout).map_err(|e| e.to_string())?;
    let serialized = serde_json::to_string(payload).map_err(|e| e.to_string())?;
    writeln!(stream, "{serialized}").map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    if line.trim().is_empty() {
        return Err("Approval connection closed without a response".to_owned());
    }
    Ok(line.trim().to_owned())
}

#[cfg(not(unix))]
fn send_socket_request(
    socket_path: &Path,
    payload: &Value,
    timeout: Option<Duration>,
) -> Result<String, String> {
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpStream;

    let addr = std::fs::read_to_string(socket_path)
        .map_err(|e| format!("Could not read {}: {e}", socket_path.display()))?;
    let mut stream = TcpStream::connect(addr.trim())
        .map_err(|e| format!("Could not connect to {}: {e}", addr.trim()))?;
    stream.set_read_timeout(timeout).map_err(|e| e.to_string())?;
    let serialized = serde_json::to_string(payload).map_err(|e| e.to_string())?;
    writeln!(stream, "{serialized}").map_err(|e| e.to_string())?;
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    reader.read_line(&mut line).map_err(|e| e.to_string())?;
    if line.trim().is_empty() {
        return Err("Approval connection closed without a response".to_owned());
    }
    Ok(line.trim().to_owned())
}
