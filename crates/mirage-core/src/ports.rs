//! Hexagonal ports. Adapters implement these traits; the domain does not
//! know whether the other side is memory, a file, tracing, or MCP.
//!
//! Every trait takes `&self` and is [`Send`] + [`Sync`], so the server can
//! hold it in an `Arc`. Mutation uses interior mutability in the adapter.
//!
//! # Randomness
//!
//! [`Rng`] is a deterministic hook for decoy bytes. The v0.1 implementation
//! is [`crate::SeededRng`]. A canary must be minted by [`CanaryIssuer`] from
//! operating-system entropy. Wiring a seeded [`Rng`] into [`CanaryIssuer`]
//! would make the tripwire predictable.

use crate::error::Error;
use crate::ids::{CanaryToken, SessionId, ToolName};
use crate::model::{Session, SessionEvent, ToolCall, ToolDescriptor, ToolResponse};

/// Lists the fake tools advertised to a client.
pub trait ToolCatalog: Send + Sync {
    /// Every tool the client is allowed to see, in a stable order.
    fn list(&self) -> Vec<ToolDescriptor>;

    /// One tool, or `None` when the name is not in the catalog.
    fn get(&self, name: &ToolName) -> Option<ToolDescriptor>;
}

/// Turns a tool call into a fabricated response.
///
/// Implementations must not touch the host: no files, no environment, no
/// processes, no cloud APIs, no outbound connections. A static strategy
/// returns fixed text. Later strategies (slow replies, endless pages) stay
/// behind this trait so the transport does not grow a special case.
pub trait ResponseStrategy: Send + Sync {
    /// Builds the reply for `call`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::UnknownTool`] when the strategy has no script for
    /// that name, or [`Error::InvalidArgument`] when it refuses the arguments.
    fn respond(&self, call: &ToolCall) -> Result<ToolResponse, Error>;
}

/// Mints one canary token for one session, at runtime.
///
/// The token must come from operating-system entropy. It must not be a
/// constant, a value read from the repository, or the output of [`Rng`].
/// This revision does not ship an implementation.
pub trait CanaryIssuer: Send + Sync {
    /// Returns a new token bound, by the caller, to `session_id`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::NotImplemented`] until v0.3, or an error when the
    /// entropy source fails.
    fn issue(&self, session_id: &SessionId) -> Result<CanaryToken, Error>;
}

/// Wall clock used for log timestamps.
///
/// Values are Unix milliseconds and may go backwards. This is not a
/// monotonic timer; request deadlines belong to the transport.
pub trait Clock: Send + Sync {
    /// Current Unix time in milliseconds.
    fn unix_ms(&self) -> u64;
}

/// Deterministic byte source for decoy data.
///
/// Not a cryptographic generator. Do not use it to mint canaries.
/// [`crate::SeededRng::MAY_MINT_CANARIES`] is `false`.
pub trait Rng: Send + Sync {
    /// Next `u64` from the sequence.
    fn next_u64(&self) -> u64;

    /// Fills `dest` completely.
    fn fill_bytes(&self, dest: &mut [u8]);
}

/// Remembers sessions. The MCP adapter and the recorder both read it.
///
/// `get` and `remove` return `Ok(None)` when the id is absent. They do not
/// return [`Error::SessionNotFound`]; that variant is for callers that
/// required the session to exist.
pub trait SessionStore: Send + Sync {
    /// Inserts `session`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::SessionAlreadyExists`] when the id is already stored,
    /// or [`Error::Storage`] when the adapter cannot persist it.
    fn insert(&self, session: Session) -> Result<(), Error>;

    /// Fetches a session.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when the adapter cannot read.
    fn get(&self, id: &SessionId) -> Result<Option<Session>, Error>;

    /// Removes a session and returns it when it was present.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when the adapter cannot update.
    fn remove(&self, id: &SessionId) -> Result<Option<Session>, Error>;
}

/// Domain-facing log of a session. Implementations stamp the time with a
/// [`Clock`] and hand a [`SessionEvent`] to an [`EventSink`].
///
/// The MCP transport calls this port. It does not write files itself.
pub trait SessionRecorder: Send + Sync {
    /// Records that `session` started.
    ///
    /// # Errors
    ///
    /// Returns the sink's error when the event cannot be written.
    fn session_started(&self, session: &Session) -> Result<(), Error>;

    /// Records `tools/list`.
    ///
    /// # Errors
    ///
    /// Returns the sink's error when the event cannot be written.
    fn tools_listed(&self, id: &SessionId) -> Result<(), Error>;

    /// Records a tool call.
    ///
    /// # Errors
    ///
    /// Returns the sink's error when the event cannot be written.
    fn tool_called(&self, call: &ToolCall) -> Result<(), Error>;

    /// Records a fabricated response.
    ///
    /// # Errors
    ///
    /// Returns the sink's error, or a validation error when the response
    /// cannot be stored.
    fn tool_responded(&self, call: &ToolCall, response: &ToolResponse) -> Result<(), Error>;

    /// Records that the session ended.
    ///
    /// # Errors
    ///
    /// Returns [`Error::SessionNotFound`] when the implementation requires a
    /// known session, or the sink's error.
    fn session_ended(&self, id: &SessionId) -> Result<(), Error>;
}

/// Outbound port for an already built [`SessionEvent`].
///
/// Stdout, a JSON-lines file, and tracing are adapters of this trait. None of
/// them are implemented in the domain crate. Events are operator data: an
/// adapter must not write them back to the MCP client.
pub trait EventSink: Send + Sync {
    /// Emits `event`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Storage`] when the destination cannot accept it, or
    /// [`Error::NotImplemented`] in a skeleton adapter.
    fn emit(&self, event: &SessionEvent) -> Result<(), Error>;
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use crate::ids::ToolName;
    use crate::model::{ClientInfo, PeerInfo, Session, ToolDescriptor};

    struct EmptyCatalog;

    impl ToolCatalog for EmptyCatalog {
        fn list(&self) -> Vec<ToolDescriptor> {
            Vec::new()
        }

        fn get(&self, _name: &ToolName) -> Option<ToolDescriptor> {
            None
        }
    }

    struct FixedClock;

    impl Clock for FixedClock {
        fn unix_ms(&self) -> u64 {
            1_700_000_000_000
        }
    }

    struct ZeroRng;

    impl Rng for ZeroRng {
        fn next_u64(&self) -> u64 {
            0
        }

        fn fill_bytes(&self, dest: &mut [u8]) {
            dest.fill(0);
        }
    }

    #[test]
    fn traits_are_object_safe() {
        fn assert_shared<T: ?Sized + Send + Sync>() {}
        assert_shared::<dyn ToolCatalog>();
        assert_shared::<dyn ResponseStrategy>();
        assert_shared::<dyn CanaryIssuer>();
        assert_shared::<dyn Clock>();
        assert_shared::<dyn Rng>();
        assert_shared::<dyn SessionStore>();
        assert_shared::<dyn SessionRecorder>();
        assert_shared::<dyn EventSink>();

        let catalog: &dyn ToolCatalog = &EmptyCatalog;
        assert!(catalog.list().is_empty());
        assert_eq!(FixedClock.unix_ms(), 1_700_000_000_000);
        let mut buf = [1u8; 4];
        ZeroRng.fill_bytes(&mut buf);
        assert_eq!(buf, [0, 0, 0, 0]);
    }

    #[test]
    fn session_can_be_built_without_a_canary() {
        let session = Session::new(
            crate::SessionId::new("sess-1").unwrap(),
            FixedClock.unix_ms(),
            ClientInfo::unknown(),
            PeerInfo::unknown(),
            None,
        );
        assert!(session.canary().is_none());
    }
}
