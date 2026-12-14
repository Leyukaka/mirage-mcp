//! MCP transport adapter.
//!
//! PR3 will speak `initialize`, `tools/list`, and `tools/call` over streamable
//! HTTP and the legacy SSE endpoint, using the `rmcp` crate. This skeleton
//! only fixes the dependency direction: the adapter depends on the domain,
//! never the other way around.
//!
//! The child-process transport of `rmcp` will not be enabled. Mirage does not
//! spawn processes.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use mirage_core::limits::MAX_CONNECTIONS;

/// Placeholder for the MCP listener wired in PR3.
#[derive(Debug, Default)]
pub struct McpTransport;

impl McpTransport {
    /// Crate name, so logs can tell this skeleton from the real transport.
    #[must_use]
    pub fn name(&self) -> &'static str {
        "mirage-adapter-mcp"
    }

    /// Connection cap the real transport must enforce (task T024).
    #[must_use]
    pub fn planned_connection_limit(&self) -> usize {
        MAX_CONNECTIONS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skeleton_points_at_the_domain_limit() {
        let transport = McpTransport;
        assert_eq!(transport.name(), "mirage-adapter-mcp");
        assert_eq!(transport.planned_connection_limit(), MAX_CONNECTIONS);
    }
}
