//! Failures the domain can name without leaking adapter internals.

/// Recoverable domain failure.
///
/// Storage and infrastructure details stay in the adapter that saw them.
/// Variants of this enum are safe to log and, later, to map onto an MCP error:
/// they do not carry filesystem paths, environment values, or raw sockets.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// The catalog has no tool with this name.
    ///
    /// The string is a copy of a [`crate::ToolName`] and therefore bounded.
    #[error("unknown tool: {0}")]
    UnknownTool(String),

    /// The operation required a session that is not in the store.
    #[error("session not found")]
    SessionNotFound,

    /// A session with this id is already stored.
    #[error("session already exists")]
    SessionAlreadyExists,

    /// A field failed validation. `field` and `reason` are static labels.
    #[error("invalid {field}: {reason}")]
    InvalidArgument {
        /// Name of the rejected field.
        field: &'static str,
        /// Static explanation, with no attacker-controlled text.
        reason: &'static str,
    },

    /// A size or count limit was exceeded. `limit` is a static label.
    #[error("limit exceeded: {limit}")]
    LimitExceeded {
        /// Which limit fired, for example `json` or `content`.
        limit: &'static str,
    },

    /// The store failed. The adapter logs the cause; this variant has none.
    #[error("storage failure")]
    Storage,

    /// The port exists, and this build does not implement it yet.
    #[error("not implemented: {0}")]
    NotImplemented(&'static str),

    /// A condition the domain does not know how to classify.
    #[error("internal error")]
    Internal,
}
