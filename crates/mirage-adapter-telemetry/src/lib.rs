//! Session log for Mirage (tasks T026–T029).
//!
//! [`SystemClock`] reads the wall clock for telemetry timestamps. Decoy
//! responses keep the fixed clock supplied by the composition root.
//! [`SessionLog`] is the [`EventSink`](mirage_core::ports::EventSink): one
//! JSON line per event, on stdout and on an optional file, plus a bounded
//! ring the admin listener reads. [`TracingEventSink`] stays unimplemented.
//! The tracing subscriber still belongs to the `mirage` binary.
//!
//! This crate does not depend on `rmcp`, `axum`, or `tokio`.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

mod clock;
mod log;

use mirage_core::Error;
use mirage_core::model::SessionEvent;
use mirage_core::ports::EventSink;

pub use clock::SystemClock;
pub use log::{RING_CAPACITY, SessionLog};

/// Tracing sink kept as an explicit gap. Constructing it does not install a
/// subscriber, and [`EventSink::emit`] returns
/// [`mirage_core::Error::NotImplemented`].
#[derive(Debug, Default)]
pub struct TracingEventSink;

impl TracingEventSink {
    /// Crate name.
    #[must_use]
    pub fn name(&self) -> &'static str {
        "mirage-adapter-telemetry"
    }
}

impl EventSink for TracingEventSink {
    fn emit(&self, event: &SessionEvent) -> Result<(), Error> {
        let _ = event;
        Err(Error::NotImplemented("tracing event sink"))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use mirage_core::model::{ClientInfo, PeerInfo, Session, SessionEvent};
    use mirage_core::ports::EventSink;
    use mirage_core::{Error, SessionId};

    use super::*;

    #[test]
    fn tracing_emit_is_explicitly_unimplemented() {
        let session = Session::new(
            SessionId::new("sess-1").unwrap(),
            0,
            ClientInfo::unknown(),
            PeerInfo::unknown(),
            None,
        );
        let err = TracingEventSink
            .emit(&SessionEvent::started(&session))
            .unwrap_err();
        assert!(matches!(err, Error::NotImplemented("tracing event sink")));
    }
}
