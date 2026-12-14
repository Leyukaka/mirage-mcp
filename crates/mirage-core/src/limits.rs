//! Resource ceilings shared by the domain and, later, the HTTP adapter.
//!
//! The HTTP server of this revision enforces these only where it already
//! touches the data (health checks have no body worth capping). The MCP
//! adapter (PR3, task T024) must reject a request body larger than
//! [`MAX_HTTP_BODY_BYTES`] before it parses JSON, and must cap concurrent
//! connections at [`MAX_CONNECTIONS`].

/// Maximum length of a tool name, in bytes.
pub const MAX_TOOL_NAME_LEN: usize = 64;

/// Maximum length of a session id, in bytes.
pub const MAX_SESSION_ID_LEN: usize = 64;

/// Minimum length of a canary token, in bytes.
pub const MIN_CANARY_LEN: usize = 8;

/// Maximum length of a canary token, in bytes.
pub const MAX_CANARY_LEN: usize = 128;

/// Maximum length of a tool description, in bytes.
pub const MAX_DESCRIPTION_LEN: usize = 1024;

/// Maximum serialized size of a JSON blob, in bytes.
///
/// This applies to tool schemas and to tool-call arguments. Parsing a larger
/// document is the HTTP adapter's job to prevent; this limit is the second check.
pub const MAX_JSON_BYTES: usize = 64 * 1024;

/// Maximum size of a fabricated tool response, in bytes.
pub const MAX_RESPONSE_BYTES: usize = 64 * 1024;

/// Maximum length of a client name or client version, in bytes.
pub const MAX_CLIENT_FIELD_LEN: usize = 128;

/// Maximum length of a User-Agent string, in bytes.
pub const MAX_USER_AGENT_LEN: usize = 512;

/// Maximum length of a peer address rendered as text, in bytes.
pub const MAX_ADDR_LEN: usize = 128;

/// Body cap the HTTP adapter must enforce before JSON parsing.
pub const MAX_HTTP_BODY_BYTES: usize = MAX_JSON_BYTES;

/// Concurrent TCP connections the MCP listener must accept at most.
pub const MAX_CONNECTIONS: usize = 64;

/// Per-request timeout, in seconds, for the MCP listener.
pub const REQUEST_TIMEOUT_SECS: u64 = 15;

/// Worker threads of the `mirage` runtime.
///
/// Kept far under the container `pids_limit` of 128 documented in `docs/DEPLOY.md`.
pub const SERVER_WORKER_THREADS: usize = 2;

/// Maximum blocking threads of the `mirage` runtime.
pub const SERVER_MAX_BLOCKING_THREADS: usize = 8;
