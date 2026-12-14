//! Event sink that will forward [`mirage_core::SessionEvent`] through `tracing`.
//!
//! The tracing *subscriber* (JSON on stdout) belongs to the `mirage` binary,
//! not to this crate. This skeleton implements the port and returns
//! [`mirage_core::Error::NotImplemented`] so a premature wire-up fails loudly
//! instead of dropping events.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use mirage_core::Error;
use mirage_core::model::SessionEvent;
use mirage_core::ports::EventSink;

/// Future tracing sink. Constructing it does not install a subscriber.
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
    fn emit_is_explicitly_unimplemented() {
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
