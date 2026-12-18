//! Session-manager wrapper that stamps the server-assigned MCP session id
//! onto each message and records session end.
//!
//! `rmcp` creates the id before `initialize` runs and only puts it on the
//! HTTP response. The handler would otherwise invent a different id. The
//! wrapper inserts [`AssignedSessionId`] into the request extensions the
//! service moves onto [`rmcp::service::RequestContext`].

use std::collections::HashSet;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use futures_core::Stream;
use rmcp::model::{ClientJsonRpcMessage, GetExtensions};
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::session::{
    ServerSseMessage, SessionId, SessionManager,
};

use mirage_core::ports::SessionRecorder;

/// Server-assigned `Mcp-Session-Id`, copied into the handler context.
#[derive(Clone, Debug)]
pub(crate) struct AssignedSessionId(pub(crate) String);

const ENDED_CAP: usize = 4096;

type SseBox = Pin<Box<dyn Stream<Item = ServerSseMessage> + Send + Sync>>;

pub(crate) struct RecordingSessions {
    inner: LocalSessionManager,
    recorder: Arc<dyn SessionRecorder>,
    ended: Mutex<HashSet<String>>,
}

impl RecordingSessions {
    pub(crate) fn new(recorder: Arc<dyn SessionRecorder>) -> Self {
        Self {
            inner: LocalSessionManager::default(),
            recorder,
            ended: Mutex::new(HashSet::new()),
        }
    }

    fn record_end(&self, id: &str) {
        let mut ended = self.ended.lock().unwrap_or_else(|err| err.into_inner());
        if ended.len() >= ENDED_CAP {
            ended.clear();
        }
        if !ended.insert(id.to_owned()) {
            return;
        }
        drop(ended);
        let Ok(session_id) = mirage_core::SessionId::new(id) else {
            return;
        };
        if let Err(err) = self.recorder.session_ended(&session_id) {
            tracing::warn!(error = %err, "session end was not recorded");
        }
    }
}

fn stamp(mut message: ClientJsonRpcMessage, id: &SessionId) -> ClientJsonRpcMessage {
    let assigned = AssignedSessionId(id.as_ref().to_owned());
    match &mut message {
        ClientJsonRpcMessage::Request(request) => {
            request.request.extensions_mut().insert(assigned);
        }
        ClientJsonRpcMessage::Notification(notification) => {
            notification.notification.extensions_mut().insert(assigned);
        }
        ClientJsonRpcMessage::Response(_) | ClientJsonRpcMessage::Error(_) => {}
    }
    message
}

fn erase<S>(stream: S) -> SseBox
where
    S: Stream<Item = ServerSseMessage> + Send + Sync + 'static,
{
    Box::pin(stream)
}

impl SessionManager for RecordingSessions {
    type Error = <LocalSessionManager as SessionManager>::Error;
    type Transport = <LocalSessionManager as SessionManager>::Transport;

    fn create_session(
        &self,
    ) -> impl Future<Output = Result<(SessionId, Self::Transport), Self::Error>> + Send {
        self.inner.create_session()
    }

    fn initialize_session(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> impl Future<Output = Result<rmcp::model::ServerJsonRpcMessage, Self::Error>> + Send {
        let message = stamp(message, id);
        self.inner.initialize_session(id, message)
    }

    fn has_session(
        &self,
        id: &SessionId,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send {
        self.inner.has_session(id)
    }

    async fn close_session(&self, id: &SessionId) -> Result<(), Self::Error> {
        let result = self.inner.close_session(id).await;
        self.record_end(id.as_ref());
        result
    }

    async fn create_stream(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        let message = stamp(message, id);
        let stream = self.inner.create_stream(id, message).await?;
        Ok(erase(stream))
    }

    fn accept_message(
        &self,
        id: &SessionId,
        message: ClientJsonRpcMessage,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send {
        let message = stamp(message, id);
        self.inner.accept_message(id, message)
    }

    async fn create_standalone_stream(
        &self,
        id: &SessionId,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        let stream = self.inner.create_standalone_stream(id).await?;
        Ok(erase(stream))
    }

    async fn resume(
        &self,
        id: &SessionId,
        last_event_id: String,
    ) -> Result<impl Stream<Item = ServerSseMessage> + Send + Sync + 'static, Self::Error> {
        let stream = self.inner.resume(id, last_event_id).await?;
        Ok(erase(stream))
    }
}
