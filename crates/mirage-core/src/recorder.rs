//! Domain [`SessionRecorder`](crate::ports::SessionRecorder).
//!
//! Stamps each fact with a [`Clock`](crate::ports::Clock) and pushes a
//! [`SessionEvent`](crate::model::SessionEvent) to an
//! [`EventSink`](crate::ports::EventSink). This type does not write files,
//! speak MCP, or read the process environment. The transport calls it. The
//! sink decides where the event goes.

use std::sync::Arc;

use crate::error::Error;
use crate::ids::SessionId;
use crate::model::{Session, SessionEvent, ToolCall, ToolResponse};
use crate::ports::{Clock, EventSink, SessionRecorder};

/// Recorder that timestamps with `clock` and emits to `sink`.
///
/// `session_started` replaces the session's stored timestamp with a fresh
/// reading, so a caller that built the session with a placeholder still gets
/// a clock stamp. Later events use the same clock. The decoy strategy keeps
/// its own clock; this one is only for the operator log.
pub struct ClockedRecorder {
    clock: Arc<dyn Clock>,
    sink: Arc<dyn EventSink>,
}

impl ClockedRecorder {
    /// Wires the clock and the sink.
    #[must_use]
    pub fn new(clock: Arc<dyn Clock>, sink: Arc<dyn EventSink>) -> Self {
        Self { clock, sink }
    }
}

impl SessionRecorder for ClockedRecorder {
    fn session_started(&self, session: &Session) -> Result<(), Error> {
        let stamped = Session::new(
            session.id().clone(),
            self.clock.unix_ms(),
            session.client().clone(),
            session.peer().clone(),
            session.canary().cloned(),
        );
        self.sink.emit(&SessionEvent::started(&stamped))
    }

    fn tools_listed(&self, id: &SessionId) -> Result<(), Error> {
        self.sink
            .emit(&SessionEvent::tools_listed(id, self.clock.unix_ms()))
    }

    fn tool_called(&self, call: &ToolCall) -> Result<(), Error> {
        self.sink
            .emit(&SessionEvent::tool_called(call, self.clock.unix_ms()))
    }

    fn tool_responded(&self, call: &ToolCall, response: &ToolResponse) -> Result<(), Error> {
        let event = SessionEvent::tool_responded(call, response, self.clock.unix_ms())?;
        self.sink.emit(&event)
    }

    fn session_ended(&self, id: &SessionId) -> Result<(), Error> {
        self.sink
            .emit(&SessionEvent::ended(id, self.clock.unix_ms()))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Mutex;

    use super::*;
    use crate::model::{ClientInfo, PeerInfo, SessionEventKind};
    use crate::ports::EventSink;
    use crate::{FixedClock, SessionId, ToolCall, ToolName, ToolResponse};

    struct Collect(Mutex<Vec<SessionEvent>>);

    impl EventSink for Collect {
        fn emit(&self, event: &SessionEvent) -> Result<(), Error> {
            self.0
                .lock()
                .unwrap_or_else(|err| err.into_inner())
                .push(event.clone());
            Ok(())
        }
    }

    struct Boom;

    impl EventSink for Boom {
        fn emit(&self, _event: &SessionEvent) -> Result<(), Error> {
            Err(Error::Storage)
        }
    }

    fn session() -> Session {
        Session::new(
            SessionId::new("sess-1").unwrap(),
            1,
            ClientInfo::new(
                Some("probe".into()),
                Some("0".into()),
                Some("mirage-test".into()),
            )
            .unwrap(),
            PeerInfo::new(Some("203.0.113.8:40000".into())).unwrap(),
            None,
        )
    }

    #[test]
    fn records_start_call_response_and_end_in_order() {
        let clock = Arc::new(FixedClock::new(1_700_000_000_042));
        let sink = Arc::new(Collect(Mutex::new(Vec::new())));
        let recorder = ClockedRecorder::new(clock, sink.clone());
        let session = session();
        let call = ToolCall::new(
            session.id().clone(),
            ToolName::new("read_file").unwrap(),
            serde_json::json!({"path": "/etc/passwd"}),
        )
        .unwrap();
        let response = ToolResponse::new("root:x:0:0\napp:x:1:1", false).unwrap();

        recorder.session_started(&session).unwrap();
        recorder.tool_called(&call).unwrap();
        recorder.tool_responded(&call, &response).unwrap();
        recorder.session_ended(session.id()).unwrap();

        let events = sink.0.lock().unwrap_or_else(|err| err.into_inner()).clone();
        assert_eq!(events.len(), 4);
        assert!(matches!(events[0].kind(), SessionEventKind::Started { .. }));
        assert!(matches!(
            events[1].kind(),
            SessionEventKind::ToolCalled { .. }
        ));
        assert!(matches!(
            events[2].kind(),
            SessionEventKind::ToolResponded {
                is_error: false,
                ..
            }
        ));
        assert!(matches!(events[3].kind(), SessionEventKind::Ended));
        for event in &events {
            assert_eq!(event.session_id().as_str(), "sess-1");
            assert_eq!(event.at_unix_ms(), 1_700_000_000_042);
        }
        assert_ne!(session.started_unix_ms(), events[0].at_unix_ms());
    }

    #[test]
    fn tools_list_uses_the_clock_and_the_session_id() {
        let sink = Arc::new(Collect(Mutex::new(Vec::new())));
        let recorder = ClockedRecorder::new(Arc::new(FixedClock::new(9)), sink.clone());
        let id = SessionId::new("sess-list").unwrap();
        recorder.tools_listed(&id).unwrap();
        let events = sink.0.lock().unwrap_or_else(|err| err.into_inner()).clone();
        assert!(matches!(events[0].kind(), SessionEventKind::ToolsListed));
        assert_eq!(events[0].session_id().as_str(), "sess-list");
        assert_eq!(events[0].at_unix_ms(), 9);
    }

    #[test]
    fn sink_failure_is_returned_and_does_not_panic() {
        let recorder = ClockedRecorder::new(Arc::new(FixedClock::new(1)), Arc::new(Boom));
        let err = recorder.session_started(&session()).unwrap_err();
        assert!(matches!(err, Error::Storage));
    }
}
