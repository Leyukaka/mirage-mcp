//! HTTP server. Health route, MCP transports, a small runtime, and shutdown.

use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::extract::Json;
use axum::http::StatusCode;
use axum::routing::get;
use mirage_adapter_mcp::{DomainPorts, McpEndpoint};
use mirage_core::ports::{Clock, ResponseStrategy, ToolCatalog};
use mirage_core::{FixedClock, InMemoryCatalog, SeededRng, StaticResponseStrategy};
use serde::Serialize;
use tokio::net::TcpListener;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;
use tracing_subscriber::EnvFilter;

use crate::config::{DECOY_SEED, DECOY_UNIX_MS, Limits};
use crate::listen::LimitedListener;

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

/// Binds `listen` and serves until `shutdown_signal` completes.
///
/// # Errors
///
/// Returns a bind or serve error. Accept-loop errors inside axum are retried
/// by axum itself; this function returns after the shutdown future completes.
pub(crate) async fn run(listen: SocketAddr, limits: Limits) -> Result<(), ServeError> {
    let listener = TcpListener::bind(listen)
        .await
        .map_err(|source| ServeError::Bind { listen, source })?;
    serve_listener(listener, limits, shutdown_signal()).await
}

pub(crate) async fn serve_listener(
    listener: TcpListener,
    limits: Limits,
    shutdown: impl Future<Output = ()> + Send + 'static,
) -> Result<(), ServeError> {
    let local = listener.local_addr().map_err(ServeError::LocalAddr)?;
    let endpoint = compose(limits.max_body_bytes)?;
    tracing::info!(
        %local,
        streamable_http = "POST /mcp",
        legacy_sse = "GET /mcp",
        max_connections = limits.max_connections,
        max_body_bytes = limits.max_body_bytes,
        request_timeout_secs = limits.request_timeout.as_secs(),
        idle_timeout_secs = limits.idle_timeout.as_secs(),
        "mirage listening"
    );
    let app = app(&endpoint, &limits);
    let shutdown = async move {
        shutdown.await;
        endpoint.shutdown();
    };
    axum::serve(LimitedListener::new(listener, &limits), app)
        .with_graceful_shutdown(shutdown)
        .await
        .map_err(ServeError::Serve)
}

fn compose(max_body_bytes: usize) -> Result<McpEndpoint, ServeError> {
    let catalog = InMemoryCatalog::try_new().map_err(|_| ServeError::Catalog)?;
    let catalog: Arc<dyn ToolCatalog> = Arc::new(catalog);
    let rng = Arc::new(SeededRng::from_seed(DECOY_SEED));
    let clock: Arc<dyn Clock> = Arc::new(FixedClock::new(DECOY_UNIX_MS));
    let strategy: Arc<dyn ResponseStrategy> = Arc::new(StaticResponseStrategy::new(
        Arc::clone(&catalog),
        Arc::clone(&rng),
        Arc::clone(&clock),
    ));
    Ok(McpEndpoint::new(
        DomainPorts {
            catalog,
            strategy,
            clock,
            rng,
        },
        max_body_bytes,
    ))
}

fn app(endpoint: &McpEndpoint, limits: &Limits) -> Router {
    // The body limit is the outer layer: a Content-Length past the ceiling
    // becomes 413 before the handler, and before JSON parsing. The timeout
    // bounds the request future. axum::serve does not apply either.
    Router::new()
        .route("/healthz", get(healthz))
        .merge(endpoint.router())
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
            serve_listener(listener, test_limits(), async move {
                let _ = rx.await;
            })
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
        let endpoint = compose(test_limits().max_body_bytes).unwrap();
        app(&endpoint, &test_limits())
    }
}
