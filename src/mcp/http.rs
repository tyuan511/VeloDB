use super::{tool_catalog, McpSession};
use crate::config::AppSettings;
use axum::{
    http::{Method, StatusCode},
    middleware,
    response::Response,
    Router,
};
use rmcp::{
    model::{
        CallToolRequestParams, CallToolResponse, Implementation, ListToolsResult,
        PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerConfig,
    },
    service::RequestContext,
    transport::streamable_http_server::{
        session::local::LocalSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    },
    ErrorData, RoleServer, ServerHandler,
};
use serde_json::Value;
use std::{borrow::Cow, future::IntoFuture, net::Ipv4Addr, time::Duration};
use tokio::{
    net::TcpListener,
    runtime::Handle,
    sync::{watch, Mutex},
};

struct DatabaseSession(Mutex<McpSession>);

impl ServerHandler for DatabaseSession {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("velodb-mcp", env!("CARGO_PKG_VERSION")))
            .with_protocol_version(ProtocolVersion::LATEST_WITH_INITIALIZE)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        // The selected database lives in the client's negotiated MCP session.
        Cow::Borrowed(ProtocolVersion::known_up_to(
            &ProtocolVersion::LATEST_WITH_INITIALIZE,
        ))
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(serde_json::from_value(tool_catalog()).expect("valid tool catalog"))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let args = request.arguments.map(Value::Object).unwrap_or(Value::Null);
        self.0
            .lock()
            .await
            .invoke(&request.name, &args)
            .await
            .map(Into::into)
    }
}

pub fn endpoint(port: u16) -> String {
    format!("http://127.0.0.1:{port}/mcp")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListenerStatus {
    Stopped,
    Starting,
    Listening(u16),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ListenerConfig {
    port: u16,
    read_only: bool,
}

pub struct LocalMcpService {
    config: watch::Sender<Option<ListenerConfig>>,
    pub status: watch::Receiver<ListenerStatus>,
}

impl LocalMcpService {
    pub fn new(rt: &Handle) -> Self {
        let (config, requests) = watch::channel(None);
        let (status_tx, status) = watch::channel(ListenerStatus::Stopped);
        rt.spawn(manage_listener(requests, status_tx));
        Self { config, status }
    }

    pub fn configure(&self, settings: &AppSettings) {
        let next =
            (settings.mcp_enabled && settings.mcp_transport == "http").then_some(ListenerConfig {
                port: settings.mcp_port,
                read_only: settings.mcp_read_only,
            });
        if *self.config.borrow() != next
            || matches!(*self.status.borrow(), ListenerStatus::Failed(_))
        {
            self.config.send_replace(next);
        }
    }
}

async fn manage_listener(
    mut requests: watch::Receiver<Option<ListenerConfig>>,
    status: watch::Sender<ListenerStatus>,
) {
    loop {
        let config = *requests.borrow_and_update();
        if let Some(config) = config {
            status.send_replace(ListenerStatus::Starting);
            match serve(config, &mut requests, &status).await {
                Ok(()) if requests.has_changed().is_err() => return,
                Ok(()) => continue,
                Err(err) => {
                    status.send_replace(ListenerStatus::Failed(format!(
                        "127.0.0.1:{} · {err}",
                        config.port
                    )));
                }
            }
        } else {
            status.send_replace(ListenerStatus::Stopped);
        }
        if requests.changed().await.is_err() {
            return;
        }
    }
}

// On macOS, a concurrently spawned process can briefly retain the old listener's
// file descriptor before exec. Give a restart on the same port time to acquire it.
async fn bind_local(port: u16) -> std::io::Result<TcpListener> {
    let deadline = tokio::time::Instant::now() + Duration::from_millis(250);
    loop {
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await {
            Err(err)
                if err.kind() == std::io::ErrorKind::AddrInUse
                    && tokio::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
            result => return result,
        }
    }
}

async fn serve(
    config: ListenerConfig,
    requests: &mut watch::Receiver<Option<ListenerConfig>>,
    status: &watch::Sender<ListenerStatus>,
) -> std::io::Result<()> {
    if config.port < 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "端口必须在 1024 到 65535 之间",
        ));
    }
    let listener = tokio::select! {
        biased;
        _ = requests.changed() => return Ok(()),
        result = bind_local(config.port) => result?,
    };
    let port = listener.local_addr()?.port();
    let http = StreamableHttpServerConfig::default()
        .with_allowed_hosts([format!("127.0.0.1:{port}"), format!("localhost:{port}")])
        .with_allowed_origins([
            format!("http://127.0.0.1:{port}"),
            format!("http://localhost:{port}"),
        ]);
    let stop = http.cancellation_token.clone();
    let service = StreamableHttpService::<_, LocalSessionManager>::new(
        move || {
            Ok(DatabaseSession(Mutex::new(McpSession {
                active: None,
                pinned: false,
                read_only: config.read_only,
            })))
        },
        Default::default(),
        http,
    );
    let router = Router::new()
        .route_service("/mcp", service)
        .layer(middleware::map_response(
            |method: Method, mut response: Response| async move {
                // rmcp finishes deleting the session before replying. Clients expect 200 or 204 here.
                if method == Method::DELETE && response.status() == StatusCode::ACCEPTED {
                    *response.status_mut() = StatusCode::NO_CONTENT;
                }
                response
            },
        ));
    let server = axum::serve(listener, router)
        .with_graceful_shutdown(stop.clone().cancelled_owned())
        .into_future();
    tokio::pin!(server);
    status.send_replace(ListenerStatus::Listening(port));
    tokio::select! {
        result = &mut server => result,
        _ = requests.changed() => {
            stop.cancel();
            // Release the old listener before rebinding on a quick settings change.
            // A stalled HTTP peer must not hold up the next configuration.
            tokio::time::timeout(Duration::from_secs(1), server).await.unwrap_or(Ok(()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    async fn wait_for(
        status: &mut watch::Receiver<ListenerStatus>,
        matches: impl Fn(&ListenerStatus) -> bool,
    ) {
        tokio::time::timeout(Duration::from_secs(5), status.wait_for(matches))
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn a_brief_port_conflict_resolves_without_reconfiguring() {
        let occupied = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = occupied.local_addr().unwrap().port();
        let (listener, ()) = tokio::join!(bind_local(port), async move {
            tokio::time::sleep(Duration::from_millis(35)).await;
            drop(occupied);
        });
        assert_eq!(listener.unwrap().local_addr().unwrap().port(), port);
    }

    #[tokio::test]
    async fn listener_recovers_from_a_busy_port_and_invalidates_sessions_on_stop() {
        let occupied = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = occupied.local_addr().unwrap().port();
        let mut settings = AppSettings {
            mcp_transport: "http".into(),
            mcp_port: port,
            ..AppSettings::default()
        };
        let service = LocalMcpService::new(&Handle::current());
        let mut status = service.status.clone();
        service.configure(&settings);
        wait_for(&mut status, |s| matches!(s, ListenerStatus::Failed(_))).await;
        drop(occupied);
        service.configure(&settings);
        wait_for(&mut status, |s| *s == ListenerStatus::Listening(port)).await;

        let client = reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(3))
            .build()
            .unwrap();
        let post = |body: Value| {
            client
                .post(endpoint(port))
                .header("accept", "application/json, text/event-stream")
                .header("content-type", "application/json")
                .body(body.to_string())
        };
        let init = json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}
        }});
        assert_eq!(
            post(init.clone())
                .header("origin", "https://example.org")
                .send()
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
        let session = post(init.clone()).send().await.unwrap();
        assert_eq!(session.status(), StatusCode::OK);
        let id = session.headers()["mcp-session-id"].clone();
        assert!(session.text().await.unwrap().contains("velodb-mcp"));
        let second = post(init.clone()).send().await.unwrap();
        let second_id = second.headers()["mcp-session-id"].clone();
        assert_ne!(second_id, id);
        let _ = second.text().await.unwrap();
        let deleted = client
            .delete(endpoint(port))
            .header("mcp-session-id", second_id)
            .send()
            .await
            .unwrap();
        assert_eq!(deleted.status(), StatusCode::NO_CONTENT);

        settings.mcp_enabled = false;
        service.configure(&settings);
        wait_for(&mut status, |s| *s == ListenerStatus::Stopped).await;
        // Closing a listening socket can race a local fork. Check both that
        // MCP cannot serve a fresh handshake and that TCP stops accepting.
        assert!(post(init).send().await.is_err());
        tokio::time::timeout(Duration::from_secs(2), async {
            while tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port))
                .await
                .is_ok()
            {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("stopped listener still accepts TCP connections");
        settings.mcp_enabled = true;
        service.configure(&settings);
        wait_for(&mut status, |s| *s == ListenerStatus::Listening(port)).await;
        let old = post(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}))
            .header("mcp-session-id", id)
            .send()
            .await
            .unwrap();
        assert_eq!(old.status(), StatusCode::NOT_FOUND);
    }
}
