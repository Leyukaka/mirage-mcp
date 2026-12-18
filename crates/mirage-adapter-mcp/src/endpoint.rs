//! Streamable HTTP service and the legacy SSE endpoint, on one router.

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use rmcp::transport::{StreamableHttpServerConfig, StreamableHttpService};
use tokio_util::sync::CancellationToken;

use mirage_core::ports::{ResponseStrategy, Rng, SessionRecorder, ToolCatalog};

use crate::handler::MirageHandler;
use crate::sessions::RecordingSessions;

/// Socket address copied onto the HTTP request by the composition root.
///
/// `rmcp` keeps the request parts, including this extension, on the handler
/// context. The adapter does not depend on the server's listener type.
#[derive(Clone, Debug)]
pub struct ObservedPeer(pub String);

/// Streamable HTTP URL path. Clients `POST` JSON-RPC here.
pub const STREAMABLE_HTTP_PATH: &str = "/mcp";

/// Legacy SSE URL path produced by `rmcp`'s `server-side-http` feature.
///
/// It is the same resource as [`STREAMABLE_HTTP_PATH`]. A client opens it with
/// `GET` and `Accept: text/event-stream` after `initialize`, and sends the
/// `Mcp-Session-Id` header the server returned. `POST` on this path is the
/// streamable transport. Both are served by one process.
pub const LEGACY_SSE_PATH: &str = "/mcp";

/// Domain ports the transport is allowed to call.
///
/// `recorder` receives session facts. It stamps them with its own clock; the
/// decoy strategy keeps a separate clock so fabricated text stays
/// deterministic. `rng` supplies a fallback session id when neither the
/// server-assigned id nor the HTTP session header is an identifier. Neither
/// value is sent back to the client. `rng` is not a canary source.
pub struct DomainPorts {
    /// Catalog advertised by `tools/list`.
    pub catalog: Arc<dyn ToolCatalog>,
    /// Fabricated `tools/call` replies.
    pub strategy: Arc<dyn ResponseStrategy>,
    /// Decoy stream. Not a CSPRNG and not a canary issuer.
    pub rng: Arc<dyn Rng>,
    /// Operator log. Events are not copied into the MCP response.
    pub recorder: Arc<dyn SessionRecorder>,
}

/// MCP routes plus the token that closes their sessions on process shutdown.
pub struct McpEndpoint {
    router: Router,
    shutdown: CancellationToken,
}

impl McpEndpoint {
    /// Mounts streamable HTTP and the legacy SSE `GET` on [`STREAMABLE_HTTP_PATH`].
    ///
    /// `max_body_bytes` is applied inside `rmcp` while the POST body is read,
    /// before JSON is parsed. The composition root also caps the body in front
    /// of the router. `rmcp` allows loopback `Host` values (`localhost`,
    /// `127.0.0.1`, `::1`) so a request that arrives through the published
    /// loopback port is accepted.
    #[must_use]
    pub fn new(ports: DomainPorts, max_body_bytes: usize) -> Self {
        let shutdown = CancellationToken::new();
        let sessions = Arc::new(RecordingSessions::new(Arc::clone(&ports.recorder)));
        let handler = MirageHandler::new(ports);
        let service = StreamableHttpService::new(
            {
                let handler = handler.clone();
                move || Ok(handler.clone())
            },
            sessions,
            StreamableHttpServerConfig::default()
                .with_legacy_session_mode(true)
                .with_json_response(true)
                .with_sse_keep_alive(Some(Duration::from_secs(15)))
                .with_max_request_body_bytes(max_body_bytes)
                .with_cancellation_token(shutdown.clone()),
        );
        let router = Router::new().route_service(STREAMABLE_HTTP_PATH, service);
        Self { router, shutdown }
    }

    /// Router to merge beside `GET /healthz`.
    pub fn router(&self) -> Router {
        self.router.clone()
    }

    /// Closes MCP sessions. Idempotent.
    pub fn shutdown(&self) {
        self.shutdown.cancel();
    }
}
