//! MCP surface over the operation registry: every operation is a tool. Served over
//! Streamable HTTP, stateless, in protocol revision [`SERVED`] only.

use std::borrow::Cow;
use std::sync::Arc;

use bowerbird_core::{CallContext, Caller, ErrorKind, OperationError, OperationSpec, Registry};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ErrorCode, Implementation,
    ListToolsResult, PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerConfig,
    Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};
use serde_json::{Value, json};

/// The specification's current revision. Any other is refused with an error naming this
/// one, `initialize` too: this revision has no handshake.
pub const SERVED: ProtocolVersion = ProtocolVersion::V_2026_07_28;

#[derive(Debug, Clone)]
pub struct McpServer {
    registry: Arc<Registry>,
}

impl McpServer {
    pub fn new(registry: Arc<Registry>) -> Self {
        Self { registry }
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

fn tool(spec: &OperationSpec) -> Tool {
    Tool::new(spec.name, spec.description, Arc::clone(&spec.input_schema))
        .with_raw_output_schema(Arc::clone(&spec.output_schema))
        .with_annotations(ToolAnnotations::new().read_only(spec.read_only))
}

impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("bowerbird", env!("CARGO_PKG_VERSION")))
            .with_protocol_version(SERVED)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&[SERVED])
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(
            self.registry.iter().map(tool).collect(),
        ))
    }

    // The HTTP transport validates `Mcp-Name`/`Mcp-Param-*` headers against this.
    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.registry.get(name).map(tool)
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
            return Ok(CallToolResult::structured_error(json!(error)).into());
        };
        let args = request.arguments.map_or(Value::Null, Value::Object);
        let result = match self
            .registry
            .call(CallContext { caller }, &request.name, args)
            .await
        {
            Ok(output) => CallToolResult::structured(output),
            Err(error) if error.kind == ErrorKind::Internal => {
                return Err(ErrorData::internal_error(error.message, None));
            }
            // isError results, so the model can read the failure and react.
            Err(error) => CallToolResult::structured_error(json!(error)),
        };
        Ok(result.into())
    }
}
