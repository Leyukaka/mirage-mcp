//! MCP transport for Mirage (tasks T020, T021, T022).
//!
//! This crate is the only place that speaks MCP. It depends on `mirage-core`
//! and calls [`ToolCatalog`], [`ResponseStrategy`], [`Clock`], and [`Rng`].
//! The domain crate does not depend on `rmcp`, `axum`, or `tokio`.
//!
//! Two HTTP paths share one process:
//!
//! * streamable HTTP, `POST /mcp` ([`STREAMABLE_HTTP_PATH`])
//! * the legacy SSE endpoint still produced by `rmcp`'s `server-side-http`
//!   feature, `GET /mcp` with `Accept: text/event-stream` ([`LEGACY_SSE_PATH`])
//!
//! The child-process transport of `rmcp` is not enabled. Mirage does not spawn
//! processes. Session events are operator data and are not written back to the
//! client. This adapter calls [`SessionRecorder`](mirage_core::ports::SessionRecorder);
//! it does not mint canaries.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod endpoint;
mod handler;
mod sessions;

pub use endpoint::{DomainPorts, LEGACY_SSE_PATH, McpEndpoint, ObservedPeer, STREAMABLE_HTTP_PATH};

#[cfg(test)]
mod tests {
    #[test]
    fn child_process_transport_is_not_enabled() {
        let manifest = include_str!("../Cargo.toml");
        assert!(
            !manifest.contains("transport-child-process"),
            "Mirage must not enable the rmcp child-process transport"
        );
    }
}
