//! MCP surface over the operation registry: every operation is a tool. Served over
//! Streamable HTTP, stateless, in protocol revision [`SERVED`] only.

use std::borrow::Cow;
use std::sync::Arc;

use bowerbird_core::{CallContext, Caller, ErrorKind, OperationError, OperationSpec, Registry};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorCode,
    Implementation, InitializeRequestParams, InitializeResult, ListToolsResult,
    PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Value, json};

/// The specification's current revision. Any other is refused with an error naming this
/// one, `initialize` too: this revision has no handshake.
pub const SERVED: ProtocolVersion = ProtocolVersion::V_2026_07_28;

mod lean;

pub use lean::ConfigPointers;

#[derive(Debug, Clone)]
pub struct McpServer {
    registry: Arc<Registry>,
    /// Built once: `get_tool` runs on every call.
    tools: Arc<Vec<Tool>>,
}

impl McpServer {
    pub fn new(registry: Arc<Registry>, pointers: &ConfigPointers) -> Self {
        let tools = registry.iter().map(|spec| tool(spec, pointers)).collect();
        Self {
            registry,
            tools: Arc::new(tools),
        }
    }

    /// Mount under `/mcp` behind the layer that puts a [`Caller`] in request extensions.
    /// Any `Host`: a rebound page has no bearer credential to send, so the check would
    /// guard nothing.
    pub fn http_service(self) -> StreamableHttpService<Self, LocalSessionManager> {
        let mut config = StreamableHttpServerConfig::default()
            .disable_allowed_hosts()
            .with_legacy_session_mode(false)
            .with_json_response(true);
        // Otherwise a request without `MCP-Protocol-Version` is taken as 2025-03-26.
        config.stateless_protocol_metadata_required = true;
        StreamableHttpService::new(
            move || Ok(self.clone()),
            Arc::new(LocalSessionManager::default()),
            config,
        )
    }
}

/// No output schema: it was four fifths of `tools/list` (#859), and the answer's JSON
/// names its own fields. `GET /api/v1/operations/<name>` serves it.
fn tool(spec: &OperationSpec, pointers: &ConfigPointers) -> Tool {
    let mut input = (*spec.input_schema).clone();
    lean::lean(&mut input, pointers);
    Tool::new(spec.name, spec.description, Arc::new(input))
        .with_annotations(ToolAnnotations::new().read_only(spec.read_only))
}

/// The answer once, as JSON text: what clients hand the model. `structuredContent` would
/// repeat it, and without an output schema MCP does not ask for it.
fn answer(value: &Value, is_error: bool) -> CallToolResult {
    let content = vec![ContentBlock::text(value.to_string())];
    if is_error {
        CallToolResult::error(content)
    } else {
        CallToolResult::success(content)
    }
}

const INSTRUCTIONS: &str = "Every tool answers JSON text. GET /api/v1/operations/<tool name> \
     with the same Token describes an answer's fields. An id is its prefix (`want_`) and 17 \
     letters or digits. A list answers a page; `next_offset` is null on the last.";

impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "bowerbird",
                bowerbird_core::build::version(),
            ))
            .with_protocol_version(SERVED)
            .with_instructions(INSTRUCTIONS)
    }

    /// rmcp's refusal reads "unsupported protocol version" even for [`SERVED`] itself.
    async fn initialize(
        &self,
        request: InitializeRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, ErrorData> {
        Err(ErrorData::new(
            ErrorCode::UNSUPPORTED_PROTOCOL_VERSION,
            format!(
                "MCP {SERVED} has no initialize: send every request with an \
                 MCP-Protocol-Version: {SERVED} header and \
                 io.modelcontextprotocol/protocolVersion in params._meta; \
                 server/discover describes this server"
            ),
            Some(json!({
                "requested": request.protocol_version,
                "supported": [SERVED],
            })),
        ))
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&[SERVED])
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(self.tools.to_vec()))
    }

    // The HTTP transport validates `Mcp-Name`/`Mcp-Param-*` headers against this.
    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools.iter().find(|tool| tool.name == name).cloned()
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if self.registry.get(&request.name).is_none() {
            return Err(ErrorData::new(
                ErrorCode::INVALID_PARAMS,
                format!("unknown tool {}", request.name),
                None,
            ));
        }
        let caller = context
            .extensions
            .get::<http::request::Parts>()
            .and_then(|parts| parts.extensions.get::<Caller>());
        // No auth layer ran: a wiring bug, so fail closed as REST does.
        let Some(caller) = caller.cloned() else {
            let error = OperationError::new(
                ErrorKind::Unauthenticated,
                "no caller resolved for this request",
            );
            return Ok(answer(&json!(error), true).into());
        };
        let args = request.arguments.map_or(Value::Null, Value::Object);
        let result = match self
            .registry
            .reply(CallContext { caller }, &request.name, args)
            .await
        {
            Ok(reply) => answer(&reply.output, reply.refused),
            Err(error) if error.kind == ErrorKind::Internal => {
                return Err(ErrorData::internal_error(error.message, None));
            }
            // isError results, so the model can read the failure and react.
            Err(error) => answer(&json!(error), true),
        };
        Ok(result.into())
    }
}
