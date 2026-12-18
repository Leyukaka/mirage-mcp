//! Domain types, ports, and fabricated tools for Mirage, a defensive MCP honeypot.
//!
//! # Invariants
//!
//! This crate does not perform network I/O, read host files, read the process
//! environment, spawn processes, or mint canary tokens. The five tools return
//! fabricated data only. [`SeededRng`] is a deterministic decoy source and
//! must not be wired to [`ports::CanaryIssuer`].
//!
//! Adapters (MCP transport, tracing, SQLite) live in other crates and depend
//! on this one. This crate does not depend on them.
//!
//! # Canaries and randomness
//!
//! [`ports::Rng`] is for deterministic decoy data. It is not a CSPRNG
//! and must not mint canaries. [`ports::CanaryIssuer`] is the only port allowed
//! to create a canary, at runtime, from operating-system entropy. Tokens are
//! never compiled into the binary.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod catalog;
pub mod clock;
pub mod error;
pub mod ids;
pub mod json_blob;
pub mod limits;
pub mod model;
pub mod ports;
pub mod recorder;
pub mod rng;
pub mod strategy;

mod decoy;
mod schema;
mod tools;
pub(crate) mod validate;

pub use catalog::InMemoryCatalog;
pub use clock::FixedClock;
pub use error::Error;
pub use ids::{CanaryToken, SessionId, ToolName};
pub use json_blob::JsonBlob;
pub use model::{
    ClientInfo, PeerInfo, Session, SessionEvent, SessionEventKind, ToolCall, ToolDescriptor,
    ToolResponse,
};
pub use recorder::ClockedRecorder;
pub use rng::SeededRng;
pub use strategy::StaticResponseStrategy;

/// Library result. Transport crates map this into their own protocol errors.
pub type Result<T> = std::result::Result<T, Error>;
