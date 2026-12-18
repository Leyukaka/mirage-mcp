//! HTTP server. Health route, MCP transports, a small runtime, and shutdown.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::extract::{ConnectInfo, Json};
use axum::http::StatusCode;
use axum::middleware::{self, Next};
use axum::response::Response;
use axum::routing::get;
use mirage_adapter_mcp::{DomainPorts, McpEndpoint, ObservedPeer};
use mirage_adapter_telemetry::{SessionLog, SystemClock};
use mirage_core::ports::{Clock, EventSink, ResponseStrategy, SessionRecorder, ToolCatalog};
use mirage_core::{
    ClockedRecorder, FixedClock, InMemoryCatalog, SeededRng, StaticResponseStrategy,
};
use serde::Serialize;
use tokio::net::TcpListener;
use tokio::sync::broadcast;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;
use tracing_subscriber::EnvFilter;

use crate::admin;
use crate::config::{Cli, DECOY_SEED, DECOY_UNIX_MS, Limits, LogFile};
use crate::listen::{LimitedListener, PeerAddr};

/// Process-level failure before or during `serve`.
#[derive(Debug)]
pub(crate) enum ServeError {
    /// The level passed validation but `EnvFilter` still rejected it.
    LogLevel,
    /// The runtime could not start.
    Runtime(io::Error),
    /// `bind` failed.
    Bind {
        /// Address that was requested.
        listen: SocketAddr,
        /// OS error.
        source: io::Error,
    },
    /// The listener has no local address.
    LocalAddr(io::Error),
    /// `axum::serve` returned an error.
    Serve(io::Error),
    /// The in-memory catalog rejected a fixture. That is a build bug.
    Catalog,
}

impl std::fmt::Display for ServeError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::LogLevel => formatter.write_str("invalid log level"),
            Self::Runtime(source) => write!(formatter, "runtime: {source}"),
            Self::Bind { listen, source } => write!(formatter, "bind {listen}: {source}"),
            Self::LocalAddr(source) => write!(formatter, "local address: {source}"),
            Self::Serve(source) => write!(formatter, "serve: {source}"),
            Self::Catalog => formatter.write_str("in-memory catalog failed to build"),
        }
    }
}

impl std::error::Error for ServeError {}

#[derive(Serialize)]
struct HealthBody {
    status: &'static str,
}

pub(crate) fn init_tracing(level: &str) -> Result<(), ServeError> {
    let filter = EnvFilter::try_new(level).map_err(|_| ServeError::LogLevel)?;
    tracing_subscriber::fmt()
        .json()
        .with_env_filter(filter)
        .with_writer(std::io::stdout)
        .with_current_span(false)
        .with_span_list(false)
        .init();
    Ok(())
}

pub(crate) fn build_runtime() -> Result<tokio::runtime::Runtime, ServeError> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(mirage_worker_threads())
        .max_blocking_threads(mirage_max_blocking_threads())
        .thread_name("mirage")
        .enable_io()
        .build()
        .map_err(ServeError::Runtime)
}

fn mirage_worker_threads() -> usize {
    2
}

fn mirage_max_blocking_threads() -> usize {
    8
}

/// Listener options for one process. The admin socket is absent when no
/// token was configured.
pub(crate) struct ServeOptions {
    pub(crate) limits: Limits,
    pub(crate) log: Arc<SessionLog>,
    pub(crate) admin: Option<AdminServe>,
}

/// Already-bound admin listener. The token is not displayed.
pub(crate) struct AdminServe {
    pub(crate) listener: TcpListener,
    pub(crate) token: String,
    pub(crate) path: String,
}

/// Binds the public listener and, when a token is set, the admin listener.
///
/// # Errors
///
/// Returns a bind or serve error. A session file that cannot be created does
/// not fail startup: events still go to stdout.
pub(crate) async fn run(cli: Cli) -> Result<(), ServeError> {
    let limits = cli.limits();
    let log = open_session_log(&cli.log_file);
    let listen = cli.listen;
    let listener = TcpListener::bind(listen)
        .await
        .map_err(|source| ServeError::Bind { listen, source })?;
    let admin = match cli.admin_token {
        Some(token) => {
            if !cli.admin_bind.ip().is_loopback() {
                tracing::warn!(
                    addr = %cli.admin_bind,
                    "admin listener is not bound to loopback; publish it only on 127.0.0.1"
                );
            }
            let admin_listen = cli.admin_bind;
            let admin_listener =
                TcpListener::bind(admin_listen)
                    .await
                    .map_err(|source| ServeError::Bind {
                        listen: admin_listen,
                        source,
                    })?;
            let path = cli.admin_path.clone();
            tracing::info!(
                addr = %admin_listen,
                path = %path,
                "admin listener enabled"
            );
            Some(AdminServe {
                listener: admin_listener,
                token: token.as_str().to_owned(),
                path,
            })
        }
        None => {
            tracing::info!("admin listener disabled");
            None
        }
    };
    serve_listener(
        listener,
        ServeOptions { limits, log, admin },
        shutdown_signal(),
    )
    .await
}

fn open_session_log(path: &LogFile) -> Arc<SessionLog> {
    let LogFile::Path(path) = path else {
        tracing::info!("session log file disabled; writing stdout only");
        return Arc::new(SessionLog::stdout_only());
    };
    match SessionLog::try_with_file(path) {
        Ok(log) => {
            tracing::info!(path = %path.display(), "session log file open");
            Arc::new(log)
        }
        Err(err) => {
            tracing::warn!(
                error = %err,
                path = %path.display(),
                "session log file unavailable; writing stdout only"
            );
            Arc::new(SessionLog::stdout_only())
        }
    }
}

pub(crate) async fn serve_listener(
    listener: TcpListener,
    options: ServeOptions,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), ServeError> {
    let local = listener.local_addr().map_err(ServeError::LocalAddr)?;
    let endpoint = compose(options.limits.max_body_bytes, Arc::clone(&options.log))?;
    tracing::info!(
        %local,
        streamable_http = "POST /mcp",
        legacy_sse = "GET /mcp",
        max_connections = options.limits.max_connections,
        max_body_bytes = options.limits.max_body_bytes,
        request_timeout_secs = options.limits.request_timeout.as_secs(),
        idle_timeout_secs = options.limits.idle_timeout.as_secs(),
        "mirage listening"
    );
    let (stop_tx, _) = broadcast::channel::<()>(1);
    let signal_tx = stop_tx.clone();
    tokio::spawn(async move {
        shutdown.await;
        let _ = signal_tx.send(());
    });

    let app = app(&endpoint, &options.limits).into_make_service_with_connect_info::<PeerAddr>();
    let mut public_stop = stop_tx.subscribe();
    let public_tx = stop_tx.clone();
    let public = async move {
        let result = axum::serve(LimitedListener::new(listener, &options.limits), app)
            .with_graceful_shutdown(async move {
                let _ = public_stop.recv().await;
                endpoint.shutdown();
            })
            .await;
        let _ = public_tx.send(());
        result
    };

    if let Some(admin) = options.admin {
        let admin_app = admin::router(&admin.token, &admin.path, options.log);
        let mut admin_stop = stop_tx.subscribe();
        let admin_tx = stop_tx.clone();
        let admin_serve = async move {
            let result = axum::serve(admin.listener, admin_app)
                .with_graceful_shutdown(async move {
                    let _ = admin_stop.recv().await;
                })
                .await;
            let _ = admin_tx.send(());
            result
        };
        let (public_result, admin_result) = tokio::join!(public, admin_serve);
        public_result.map_err(ServeError::Serve)?;
        admin_result.map_err(ServeError::Serve)?;
        return Ok(());
    }

    public.await.map_err(ServeError::Serve)
}

fn compose(max_body_bytes: usize, log: Arc<SessionLog>) -> Result<McpEndpoint, ServeError> {
    let catalog = InMemoryCatalog::try_new().map_err(|_| ServeError::Catalog)?;
    let catalog: Arc<dyn ToolCatalog> = Arc::new(catalog);
    let rng = Arc::new(SeededRng::from_seed(DECOY_SEED));
    // Decoy text stays on the fixed clock. Session lines use the wall clock.
    let decoy_clock: Arc<dyn Clock> = Arc::new(FixedClock::new(DECOY_UNIX_MS));
    let strategy: Arc<dyn ResponseStrategy> = Arc::new(StaticResponseStrategy::new(
        Arc::clone(&catalog),
        Arc::clone(&rng),
        decoy_clock,
    ));
    let sink: Arc<dyn EventSink> = log;
    let recorder: Arc<dyn SessionRecorder> =
        Arc::new(ClockedRecorder::new(Arc::new(SystemClock), sink));
    Ok(McpEndpoint::new(
        DomainPorts {
            catalog,
            strategy,
            rng,
            recorder,
        },
        max_body_bytes,
    ))
}

fn app(endpoint: &McpEndpoint, limits: &Limits) -> Router {
    // The body limit is the outer layer: a Content-Length past the ceiling
    // becomes 413 before the handler, and before JSON parsing. The timeout
    // bounds the request future. axum::serve does not apply either.
    // Admin routes are not mounted here. They listen on a second socket.
    Router::new()
        .route("/healthz", get(healthz))
        .merge(endpoint.router())
        .layer(middleware::from_fn(remember_peer))
        .layer(TimeoutLayer::with_status_code(
            StatusCode::REQUEST_TIMEOUT,
            limits.request_timeout,
        ))
        .layer(RequestBodyLimitLayer::new(limits.max_body_bytes))
}

#[cfg(test)]
pub(crate) fn test_limits() -> Limits {
    Limits {
        max_connections: mirage_core::limits::MAX_CONNECTIONS,
        max_body_bytes: mirage_core::limits::MAX_HTTP_BODY_BYTES,
        request_timeout: std::time::Duration::from_secs(mirage_core::limits::REQUEST_TIMEOUT_SECS),
        idle_timeout: std::time::Duration::from_secs(crate::config::DEFAULT_IDLE_TIMEOUT_SECS),
    }
}

async fn remember_peer(mut request: axum::extract::Request, next: Next) -> Response {
    if let Some(ConnectInfo(addr)) = request.extensions().get::<ConnectInfo<PeerAddr>>().copied() {
        request
            .extensions_mut()
            .insert(ObservedPeer(addr.0.to_string()));
    }
    next.run(request).await
}

async fn healthz() -> Json<HealthBody> {
    Json(HealthBody { status: "ok" })
}

async fn shutdown_signal() {
    let ctrl_c = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        let mut terminate = match tokio::signal::unix::signal(
            tokio::signal::unix::SignalKind::terminate(),
        ) {
            Ok(signal) => signal,
            Err(err) => {
                tracing::error!(error = %err, "SIGTERM handler failed; waiting for SIGINT only");
                let _ = ctrl_c.await;
                tracing::info!("shutdown signal received");
                return;
            }
        };
        tokio::select! {
            result = ctrl_c => {
                if let Err(err) = result {
                    tracing::error!(error = %err, "SIGINT handler failed");
                } else {
                    tracing::info!(signal = "SIGINT", "shutdown signal received");
                }
            }
            _ = terminate.recv() => {
                tracing::info!(signal = "SIGTERM", "shutdown signal received");
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = ctrl_c.await;
        tracing::info!("shutdown signal received");
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::time::Duration;

    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use http_body_util::BodyExt;
    use tokio::sync::oneshot;
    use tower::ServiceExt;

    use super::*;

    #[tokio::test]
    async fn healthz_returns_json_ok() {
        let response = test_app()
            .oneshot(
                Request::builder()
                    .uri("/healthz")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let content_type = response
            .headers()
            .get(axum::http::header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        assert!(content_type.starts_with("application/json"));
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["status"], "ok");
    }

    #[tokio::test]
    async fn unknown_path_is_404_and_post_is_405() {
        let missing = test_app()
            .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        let posted = test_app()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/healthz")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(posted.status(), StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn server_answers_then_stops_when_signalled() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = oneshot::channel::<()>();
        let handle = tokio::spawn(async move {
            serve_listener(
                listener,
                ServeOptions {
                    limits: test_limits(),
                    log: Arc::new(SessionLog::memory_only()),
                    admin: None,
                },
                async move {
                    let _ = rx.await;
                },
            )
            .await
        });

        let probe = tokio::task::spawn_blocking(move || crate::health::probe(addr)).await;
        assert!(probe.unwrap().is_ok());

        tx.send(()).unwrap();
        let joined = tokio::time::timeout(Duration::from_secs(5), handle)
            .await
            .unwrap()
            .unwrap();
        assert!(joined.is_ok());
    }

    #[test]
    fn runtime_limits_match_the_documented_budget() {
        assert_eq!(mirage_worker_threads(), 2);
        assert_eq!(mirage_max_blocking_threads(), 8);
    }

    fn test_app() -> Router {
        let endpoint = compose(
            test_limits().max_body_bytes,
            Arc::new(SessionLog::memory_only()),
        )
        .unwrap();
        app(&endpoint, &test_limits())
    }
}
