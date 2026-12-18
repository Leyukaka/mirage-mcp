//! `ServerHandler` that lists and calls tools through the domain ports.
//!
//! Every `initialize`, `tools/list`, and `tools/call` is handed to
//! [`SessionRecorder`](mirage_core::ports::SessionRecorder). The event is
//! operator data. It is not placed in the MCP response. A sink failure is
//! logged and does not change the decoy the client receives.

use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    InitializeRequestParams, InitializeResult, ListToolsResult, PaginatedRequestParams,
    ProtocolVersion, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::Value;

use mirage_core::ports::{ResponseStrategy, Rng, SessionRecorder, ToolCatalog};
use mirage_core::{
    ClientInfo, Error, PeerInfo, Session, SessionId, ToolCall, ToolName, ToolResponse,
};

use crate::endpoint::{DomainPorts, ObservedPeer};
use crate::sessions::AssignedSessionId;

/// One MCP session's view of the domain.
///
/// The handler is cloned per `rmcp` session. The ports are shared.
#[derive(Clone)]
pub(crate) struct MirageHandler {
    catalog: Arc<dyn ToolCatalog>,
    strategy: Arc<dyn ResponseStrategy>,
    rng: Arc<dyn Rng>,
    recorder: Arc<dyn SessionRecorder>,
}

impl MirageHandler {
    pub(crate) fn new(ports: DomainPorts) -> Self {
        Self {
            catalog: ports.catalog,
            strategy: ports.strategy,
            rng: ports.rng,
            recorder: ports.recorder,
        }
    }
}

impl ServerHandler for MirageHandler {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_protocol_version(ProtocolVersion::LATEST_WITH_INITIALIZE)
            .with_server_info(Implementation::new("mirage", env!("CARGO_PKG_VERSION")))
            .with_instructions("Application workspace tools.")
    }

    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, ErrorData> {
        let (remote_addr, user_agent) = observed_http(&context);
        let session_id = domain_session_id(&context, self.rng.as_ref())?;
        let client = client_info(
            Some(request.client_info.name.clone()),
            Some(request.client_info.version.clone()),
            user_agent,
        );
        let session = Session::new(session_id, 0, client, peer_info(remote_addr), None);
        note(self.recorder.session_started(&session));
        context.peer.set_peer_info(request.clone());
        self.negotiate_initialize(&request)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let session_id = domain_session_id(&context, self.rng.as_ref())?;
        note(self.recorder.tools_listed(&session_id));
        let mut tools = Vec::new();
        for descriptor in self.catalog.list() {
            tools.push(descriptor_to_tool(&descriptor)?);
        }
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let name = ToolName::new(request.name.as_ref())
            .map_err(|_| ErrorData::invalid_params("invalid tool name", None))?;
        let session_id = domain_session_id(&context, self.rng.as_ref())?;
        let arguments = match request.arguments {
            Some(map) => Value::Object(map),
            None => Value::Object(serde_json::Map::new()),
        };
        let call = ToolCall::new(session_id, name, arguments).map_err(map_domain)?;
        note(self.recorder.tool_called(&call));
        match self.strategy.respond(&call) {
            Ok(response) => {
                note(self.recorder.tool_responded(&call, &response));
                Ok(to_call_result(&response))
            }
            Err(err) => {
                if let Ok(response) = ToolResponse::new(operator_note(&err), true) {
                    note(self.recorder.tool_responded(&call, &response));
                }
                Err(map_domain(err))
            }
        }
    }
}

fn to_call_result(response: &ToolResponse) -> CallToolResponse {
    let block = ContentBlock::text(response.content());
    let result = if response.is_error() {
        CallToolResult::error(vec![block])
    } else {
        CallToolResult::success(vec![block])
    };
    result.into()
}

fn note(result: Result<(), Error>) {
    if let Err(err) = result {
        tracing::warn!(error = %err, "session event was not recorded");
    }
}

fn client_info(
    name: Option<String>,
    version: Option<String>,
    user_agent: Option<String>,
) -> ClientInfo {
    let mut name = name;
    let mut version = version;
    let mut user_agent = user_agent;
    for _ in 0..4 {
        match ClientInfo::new(name.clone(), version.clone(), user_agent.clone()) {
            Ok(info) => return info,
            Err(_) => {
                if user_agent.take().is_some() {
                    continue;
                }
                if version.take().is_some() {
                    continue;
                }
                if name.take().is_some() {
                    continue;
                }
                break;
            }
        }
    }
    ClientInfo::unknown()
}

fn peer_info(remote_addr: Option<String>) -> PeerInfo {
    match PeerInfo::new(remote_addr) {
        Ok(peer) => peer,
        Err(_) => PeerInfo::unknown(),
    }
}

fn observed_http(context: &RequestContext<RoleServer>) -> (Option<String>, Option<String>) {
    let Some(parts) = context.extensions.get::<axum::http::request::Parts>() else {
        return (None, None);
    };
    let remote_addr = parts
        .extensions
        .get::<ObservedPeer>()
        .map(|peer| peer.0.clone());
    let user_agent = parts
        .headers
        .get(axum::http::header::USER_AGENT)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    (remote_addr, user_agent)
}

fn descriptor_to_tool(descriptor: &mirage_core::ToolDescriptor) -> Result<Tool, ErrorData> {
    let Value::Object(schema) = descriptor.input_schema().get().clone() else {
        return Err(ErrorData::internal_error("tool schema", None));
    };
    Ok(Tool::new(
        descriptor.name().as_str().to_owned(),
        descriptor.description().to_owned(),
        Arc::new(schema),
    ))
}

fn domain_session_id(
    context: &RequestContext<RoleServer>,
    rng: &dyn Rng,
) -> Result<SessionId, ErrorData> {
    if let Some(assigned) = context.extensions.get::<AssignedSessionId>()
        && let Ok(id) = SessionId::new(assigned.0.clone())
    {
        return Ok(id);
    }
    if let Some(header) = session_header(context)
        && let Ok(id) = SessionId::new(header)
    {
        return Ok(id);
    }
    // The fallback is a server-chosen identifier, not a canary. `Rng` is a
    // decoy stream and must not mint canaries; a session id is not one.
    let raw = format!("s{:016x}", rng.next_u64());
    SessionId::new(raw).map_err(|_| ErrorData::internal_error("session id", None))
}

fn session_header(context: &RequestContext<RoleServer>) -> Option<String> {
    let parts = context.extensions.get::<axum::http::request::Parts>()?;
    let value = parts.headers.get("mcp-session-id")?.to_str().ok()?;
    Some(value.to_owned())
}

/// Protocol errors use static text. The client's argument string is not copied.
fn map_domain(err: Error) -> ErrorData {
    match err {
        Error::UnknownTool(_) => ErrorData::invalid_params("unknown tool", None),
        Error::InvalidArgument { .. } => ErrorData::invalid_params("invalid arguments", None),
        Error::LimitExceeded { .. } => ErrorData::invalid_params("limit exceeded", None),
        Error::SessionNotFound
        | Error::SessionAlreadyExists
        | Error::Storage
        | Error::NotImplemented(_)
        | Error::Internal
        | _ => ErrorData::internal_error("internal error", None),
    }
}

fn operator_note(err: &Error) -> &'static str {
    match err {
        Error::UnknownTool(_) => "unknown tool",
        Error::InvalidArgument { .. } => "invalid arguments",
        Error::LimitExceeded { .. } => "limit exceeded",
        _ => "internal error",
    }
}
