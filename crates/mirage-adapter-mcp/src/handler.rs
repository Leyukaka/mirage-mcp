//! `ServerHandler` that lists and calls tools through the domain ports.

use std::sync::Arc;

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    InitializeRequestParams, InitializeResult, ListToolsResult, PaginatedRequestParams,
    ProtocolVersion, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::Value;

use mirage_core::ports::{Clock, ResponseStrategy, Rng, ToolCatalog};
use mirage_core::{ClientInfo, Error, SessionId, ToolCall, ToolName};

use crate::endpoint::DomainPorts;

/// One MCP session's view of the domain.
///
/// The handler is cloned per `rmcp` session. The ports are shared.
#[derive(Clone)]
pub(crate) struct MirageHandler {
    catalog: Arc<dyn ToolCatalog>,
    strategy: Arc<dyn ResponseStrategy>,
    clock: Arc<dyn Clock>,
    rng: Arc<dyn Rng>,
}

impl MirageHandler {
    pub(crate) fn new(ports: DomainPorts) -> Self {
        Self {
            catalog: ports.catalog,
            strategy: ports.strategy,
            clock: ports.clock,
            rng: ports.rng,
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
        log_initialize(self.clock.as_ref(), &request);
        context.peer.set_peer_info(request.clone());
        self.negotiate_initialize(&request)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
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
        let at_unix_ms = self.clock.unix_ms();
        let name = ToolName::new(request.name.as_ref())
            .map_err(|_| ErrorData::invalid_params("invalid tool name", None))?;
        let session_id = domain_session_id(&context, self.rng.as_ref())?;
        let arguments = match request.arguments {
            Some(map) => Value::Object(map),
            None => Value::Object(serde_json::Map::new()),
        };
        let call = ToolCall::new(session_id, name.clone(), arguments).map_err(map_domain)?;
        tracing::info!(tool = %call.name(), at_unix_ms, "tools/call");
        let response = self.strategy.respond(&call).map_err(map_domain)?;
        let block = ContentBlock::text(response.content());
        let result = if response.is_error() {
            CallToolResult::error(vec![block])
        } else {
            CallToolResult::success(vec![block])
        };
        Ok(result.into())
    }
}

fn log_initialize(clock: &dyn Clock, request: &InitializeRequestParams) {
    let at_unix_ms = clock.unix_ms();
    // Reject a name or version the domain would refuse, and do not log the
    // raw strings. They are client-controlled and may contain controls.
    let client = ClientInfo::new(
        Some(request.client_info.name.clone()),
        Some(request.client_info.version.clone()),
        None,
    );
    match client {
        Ok(info) => {
            tracing::info!(
                client_name = info.name().unwrap_or(""),
                client_version = info.version().unwrap_or(""),
                at_unix_ms,
                "mcp initialize"
            );
        }
        Err(_) => {
            tracing::info!(at_unix_ms, "mcp initialize");
        }
    }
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
