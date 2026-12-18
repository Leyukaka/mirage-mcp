//! Sessions, tool descriptors, and the events a recorder will persist.
//!
//! Fields are private. Invalid combinations do not have a constructor.

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::ids::{CanaryToken, SessionId, ToolName};
use crate::json_blob::JsonBlob;
use crate::limits::{
    MAX_ADDR_LEN, MAX_CLIENT_FIELD_LEN, MAX_DESCRIPTION_LEN, MAX_RESPONSE_BYTES, MAX_USER_AGENT_LEN,
};
use crate::validate;

/// What Mirage tells a client a tool looks like. The schema is opaque JSON.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ToolDescriptorDe")]
pub struct ToolDescriptor {
    name: ToolName,
    description: String,
    input_schema: JsonBlob,
}

#[derive(Deserialize)]
struct ToolDescriptorDe {
    name: ToolName,
    description: String,
    input_schema: serde_json::Value,
}

impl TryFrom<ToolDescriptorDe> for ToolDescriptor {
    type Error = Error;

    fn try_from(value: ToolDescriptorDe) -> Result<Self, Self::Error> {
        Self::new(value.name, value.description, value.input_schema)
    }
}

impl ToolDescriptor {
    /// Builds a descriptor.
    ///
    /// # Errors
    ///
    /// Returns an error when `description` is empty, too long, or contains a
    /// control character, or when `input_schema` exceeds the JSON ceiling.
    pub fn new(
        name: ToolName,
        description: impl Into<String>,
        input_schema: serde_json::Value,
    ) -> Result<Self, Error> {
        let description = description.into();
        validate::required_line("description", &description, MAX_DESCRIPTION_LEN)?;
        let input_schema = JsonBlob::new(input_schema)?;
        Ok(Self {
            name,
            description,
            input_schema,
        })
    }

    /// Tool name.
    #[must_use]
    pub fn name(&self) -> &ToolName {
        &self.name
    }

    /// Human-readable description shown to the client.
    #[must_use]
    pub fn description(&self) -> &str {
        &self.description
    }

    /// JSON Schema, stored opaquely. The domain does not interpret it.
    #[must_use]
    pub fn input_schema(&self) -> &JsonBlob {
        &self.input_schema
    }
}

/// One `tools/call` from a client. Arguments are capped fabricated input,
/// never a command line Mirage will run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "ToolCallDe")]
pub struct ToolCall {
    session_id: SessionId,
    name: ToolName,
    arguments: JsonBlob,
}

#[derive(Deserialize)]
struct ToolCallDe {
    session_id: SessionId,
    name: ToolName,
    arguments: serde_json::Value,
}

impl TryFrom<ToolCallDe> for ToolCall {
    type Error = Error;

    fn try_from(value: ToolCallDe) -> Result<Self, Self::Error> {
        Self::new(value.session_id, value.name, value.arguments)
    }
}

impl ToolCall {
    /// Builds a call.
    ///
    /// # Errors
    ///
    /// Returns an error when `arguments` exceeds the JSON ceiling or cannot
    /// be serialized.
    pub fn new(
        session_id: SessionId,
        name: ToolName,
        arguments: serde_json::Value,
    ) -> Result<Self, Error> {
        Ok(Self {
            session_id,
            name,
            arguments: JsonBlob::new(arguments)?,
        })
    }

    /// Session that sent the call.
    #[must_use]
    pub fn session_id(&self) -> &SessionId {
        &self.session_id
    }

    /// Tool the client asked for.
    #[must_use]
    pub fn name(&self) -> &ToolName {
        &self.name
    }

    /// Raw arguments. A strategy may read them; it must not act on them.
    #[must_use]
    pub fn arguments(&self) -> &JsonBlob {
        &self.arguments
    }
}

/// Fabricated reply. `is_error` follows the MCP convention of a tool-level
/// error that is still a successful protocol response.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ToolResponseDe")]
pub struct ToolResponse {
    content: String,
    is_error: bool,
}

#[derive(Deserialize)]
struct ToolResponseDe {
    content: String,
    is_error: bool,
}

impl TryFrom<ToolResponseDe> for ToolResponse {
    type Error = Error;

    fn try_from(value: ToolResponseDe) -> Result<Self, Self::Error> {
        Self::new(value.content, value.is_error)
    }
}

impl ToolResponse {
    /// Builds a response.
    ///
    /// # Errors
    ///
    /// Returns an error when `content` contains NUL or exceeds
    /// [`MAX_RESPONSE_BYTES`](crate::limits::MAX_RESPONSE_BYTES).
    pub fn new(content: impl Into<String>, is_error: bool) -> Result<Self, Error> {
        let content = content.into();
        validate::payload("content", &content, MAX_RESPONSE_BYTES)?;
        Ok(Self { content, is_error })
    }

    /// Response text. Newlines are allowed; the JSON sink must escape them.
    #[must_use]
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Whether the client should treat the text as a tool error.
    #[must_use]
    pub fn is_error(&self) -> bool {
        self.is_error
    }
}

/// `clientInfo` from MCP `initialize`, plus the User-Agent of the HTTP request.
///
/// Every field is optional. Empty strings are rejected rather than stored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ClientInfoDe")]
pub struct ClientInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_agent: Option<String>,
}

#[derive(Deserialize)]
struct ClientInfoDe {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    user_agent: Option<String>,
}

impl TryFrom<ClientInfoDe> for ClientInfo {
    type Error = Error;

    fn try_from(value: ClientInfoDe) -> Result<Self, Self::Error> {
        Self::new(value.name, value.version, value.user_agent)
    }
}

impl ClientInfo {
    /// Builds client metadata.
    ///
    /// # Errors
    ///
    /// Returns an error when a present field is empty, too long, or contains
    /// a control or bidi character.
    pub fn new(
        name: Option<String>,
        version: Option<String>,
        user_agent: Option<String>,
    ) -> Result<Self, Error> {
        Ok(Self {
            name: validate::optional_line("client name", name, MAX_CLIENT_FIELD_LEN)?,
            version: validate::optional_line("client version", version, MAX_CLIENT_FIELD_LEN)?,
            user_agent: validate::optional_line("user agent", user_agent, MAX_USER_AGENT_LEN)?,
        })
    }

    /// An empty client, used when `initialize` has not been seen.
    #[must_use]
    pub fn unknown() -> Self {
        Self {
            name: None,
            version: None,
            user_agent: None,
        }
    }

    /// MCP client name, when the client sent one.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// MCP client version, when the client sent one.
    #[must_use]
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    /// HTTP User-Agent, when the transport observed one.
    #[must_use]
    pub fn user_agent(&self) -> Option<&str> {
        self.user_agent.as_deref()
    }
}

/// Peer coordinates as text. The domain does not depend on a socket type.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "PeerInfoDe")]
pub struct PeerInfo {
    #[serde(skip_serializing_if = "Option::is_none")]
    remote_addr: Option<String>,
}

#[derive(Deserialize)]
struct PeerInfoDe {
    #[serde(default)]
    remote_addr: Option<String>,
}

impl TryFrom<PeerInfoDe> for PeerInfo {
    type Error = Error;

    fn try_from(value: PeerInfoDe) -> Result<Self, Self::Error> {
        Self::new(value.remote_addr)
    }
}

impl PeerInfo {
    /// Builds peer metadata.
    ///
    /// # Errors
    ///
    /// Returns an error when `remote_addr` is present but empty, too long,
    /// or contains a control character. A reverse proxy's address is acceptable;
    /// the transport decides what it observed.
    pub fn new(remote_addr: Option<String>) -> Result<Self, Error> {
        Ok(Self {
            remote_addr: validate::optional_line("remote address", remote_addr, MAX_ADDR_LEN)?,
        })
    }

    /// No address observed.
    #[must_use]
    pub fn unknown() -> Self {
        Self { remote_addr: None }
    }

    /// Rendered peer address.
    #[must_use]
    pub fn remote_addr(&self) -> Option<&str> {
        self.remote_addr.as_deref()
    }
}

/// One honeypot session.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SessionDe")]
pub struct Session {
    id: SessionId,
    started_unix_ms: u64,
    client: ClientInfo,
    peer: PeerInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    canary: Option<CanaryToken>,
}

#[derive(Deserialize)]
struct SessionDe {
    id: SessionId,
    started_unix_ms: u64,
    client: ClientInfo,
    peer: PeerInfo,
    #[serde(default)]
    canary: Option<CanaryToken>,
}

impl TryFrom<SessionDe> for Session {
    type Error = Error;

    fn try_from(value: SessionDe) -> Result<Self, Self::Error> {
        Ok(Self::new(
            value.id,
            value.started_unix_ms,
            value.client,
            value.peer,
            value.canary,
        ))
    }
}

impl Session {
    /// Builds a session. Every combination of the arguments is valid.
    #[must_use]
    pub fn new(
        id: SessionId,
        started_unix_ms: u64,
        client: ClientInfo,
        peer: PeerInfo,
        canary: Option<CanaryToken>,
    ) -> Self {
        Self {
            id,
            started_unix_ms,
            client,
            peer,
            canary,
        }
    }

    /// Session id.
    #[must_use]
    pub fn id(&self) -> &SessionId {
        &self.id
    }

    /// Wall-clock start, Unix milliseconds. Not monotonic.
    #[must_use]
    pub fn started_unix_ms(&self) -> u64 {
        self.started_unix_ms
    }

    /// Client metadata.
    #[must_use]
    pub fn client(&self) -> &ClientInfo {
        &self.client
    }

    /// Peer metadata.
    #[must_use]
    pub fn peer(&self) -> &PeerInfo {
        &self.peer
    }

    /// Canary minted for this session, once v0.3 issues one.
    #[must_use]
    pub fn canary(&self) -> Option<&CanaryToken> {
        self.canary.as_ref()
    }
}

/// A fact the operator's sink should keep. This is not sent back to the client.
///
/// `canary` on [`SessionEventKind::Started`] is for the operator log. An MCP
/// adapter must not echo a [`SessionEvent`] to the caller.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionEvent {
    session_id: SessionId,
    at_unix_ms: u64,
    kind: SessionEventKind,
}

/// What happened.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
#[non_exhaustive]
pub enum SessionEventKind {
    /// The transport accepted a session.
    Started {
        /// Client metadata copied from the session.
        client: ClientInfo,
        /// Peer metadata copied from the session.
        peer: PeerInfo,
        /// Operator-side canary. Absent until one is issued.
        #[serde(skip_serializing_if = "Option::is_none", default)]
        canary: Option<CanaryToken>,
    },
    /// The client asked for `tools/list`. No arguments in this revision.
    ToolsListed,
    /// The client invoked a tool. `arguments` are what the client sent.
    ToolCalled {
        /// Tool name.
        name: ToolName,
        /// Capped arguments.
        arguments: JsonBlob,
    },
    /// Mirage produced a fabricated reply.
    ToolResponded {
        /// Tool name.
        name: ToolName,
        /// Tool-level error flag.
        is_error: bool,
        /// Fabricated text.
        content: String,
    },
    /// The session ended. No extra payload in this revision.
    Ended,
}

impl SessionEvent {
    /// Event for a session that just started. The timestamp is the session's.
    #[must_use]
    pub fn started(session: &Session) -> Self {
        Self {
            session_id: session.id().clone(),
            at_unix_ms: session.started_unix_ms(),
            kind: SessionEventKind::Started {
                client: session.client().clone(),
                peer: session.peer().clone(),
                canary: session.canary().cloned(),
            },
        }
    }

    /// Event for `tools/list`. `at_unix_ms` comes from a [`crate::ports::Clock`].
    #[must_use]
    pub fn tools_listed(session_id: &SessionId, at_unix_ms: u64) -> Self {
        Self {
            session_id: session_id.clone(),
            at_unix_ms,
            kind: SessionEventKind::ToolsListed,
        }
    }

    /// Event for a tool call. `at_unix_ms` comes from a [`crate::ports::Clock`].
    #[must_use]
    pub fn tool_called(call: &ToolCall, at_unix_ms: u64) -> Self {
        Self {
            session_id: call.session_id().clone(),
            at_unix_ms,
            kind: SessionEventKind::ToolCalled {
                name: call.name().clone(),
                arguments: call.arguments().clone(),
            },
        }
    }

    /// Event for a fabricated response.
    ///
    /// # Errors
    ///
    /// Returns an error when the response content fails the payload check.
    /// A [`ToolResponse`] already passed that check, so this only fails if the
    /// content was altered to exceed the ceiling.
    pub fn tool_responded(
        call: &ToolCall,
        response: &ToolResponse,
        at_unix_ms: u64,
    ) -> Result<Self, Error> {
        validate::payload("content", response.content(), MAX_RESPONSE_BYTES)?;
        Ok(Self {
            session_id: call.session_id().clone(),
            at_unix_ms,
            kind: SessionEventKind::ToolResponded {
                name: call.name().clone(),
                is_error: response.is_error(),
                content: response.content().to_owned(),
            },
        })
    }

    /// Event for a session that ended.
    #[must_use]
    pub fn ended(session_id: &SessionId, at_unix_ms: u64) -> Self {
        Self {
            session_id: session_id.clone(),
            at_unix_ms,
            kind: SessionEventKind::Ended,
        }
    }

    /// Session the event belongs to.
    #[must_use]
    pub fn session_id(&self) -> &SessionId {
        &self.session_id
    }

    /// Wall-clock timestamp, Unix milliseconds.
    #[must_use]
    pub fn at_unix_ms(&self) -> u64 {
        self.at_unix_ms
    }

    /// Event kind.
    #[must_use]
    pub fn kind(&self) -> &SessionEventKind {
        &self.kind
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn name(value: &str) -> ToolName {
        ToolName::new(value).unwrap()
    }

    #[test]
    fn descriptor_rejects_a_control_character_in_the_description() {
        let err = ToolDescriptor::new(name("read_file"), "line\nbreak", serde_json::json!({}));
        assert!(err.is_err());
    }

    #[test]
    fn client_info_rejects_bidi_override() {
        let err = ClientInfo::new(Some("ok\u{202e}evil".into()), None, None);
        assert!(err.is_err());
    }

    #[test]
    fn response_rejects_nul_and_accepts_newlines() {
        assert!(ToolResponse::new("a\0b", false).is_err());
        let response = ToolResponse::new("fake\nlisting", true).unwrap();
        assert!(response.is_error());
        assert!(response.content().contains('\n'));
    }

    #[test]
    fn session_event_roundtrip_keeps_the_canary_for_the_operator() {
        let session = Session::new(
            SessionId::new("sess-1").unwrap(),
            1_700_000_000_000,
            ClientInfo::new(Some("probe".into()), Some("0".into()), None).unwrap(),
            PeerInfo::new(Some("203.0.113.4:40000".into())).unwrap(),
            Some(CanaryToken::new("canaryok").unwrap()),
        );
        let event = SessionEvent::started(&session);
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["kind"]["type"], "started");
        assert_eq!(json["kind"]["canary"], "canaryok");
        let back: SessionEvent = serde_json::from_value(json).unwrap();
        assert_eq!(back, event);
    }
}
