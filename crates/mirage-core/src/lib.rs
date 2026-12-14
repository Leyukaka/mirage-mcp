//! Domain types and ports for Mirage, a defensive MCP honeypot.
//!
//! # Invariants
//!
//! This crate does not perform network I/O, read host secrets, execute
//! commands, or mint canary tokens. Fake tool behavior is added later, behind
//! [`ports::ToolCatalog`] and [`ports::ResponseStrategy`], and must return
//! fabricated data only.
//!
//! Adapters (MCP transport, tracing, SQLite) live in other crates and depend
//! on this one. This crate does not depend on them.
//!
//! # Canaries and randomness
//!
//! [`ports::Rng`] is for deterministic decoy data in tests. It is not a CSPRNG
//! and must not mint canaries. [`ports::CanaryIssuer`] is the only port allowed
//! to create a canary, at runtime, from operating-system entropy. Tokens are
//! never compiled into the binary.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod error;
pub mod ids;
pub mod json_blob;
pub mod limits;
pub mod model;
pub mod ports;
pub(crate) mod validate;

pub use error::Error;
pub use ids::{CanaryToken, SessionId, ToolName};
pub use json_blob::JsonBlob;
pub use model::{
    ClientInfo, PeerInfo, Session, SessionEvent, SessionEventKind, ToolCall, ToolDescriptor,
    ToolResponse,
};

/// Library result. Transport crates map this into their own protocol errors.
pub type Result<T> = std::result::Result<T, Error>;
