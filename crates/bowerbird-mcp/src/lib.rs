//! MCP surface over the operation registry: every operation is a tool. Served over
//! Streamable HTTP (stateless, JSON responses) and stdio.

use std::sync::Arc;

use bowerbird_core::{CallContext, Caller, ErrorKind, OperationError, OperationSpec, Registry};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ErrorCode, Implementation,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};

#[derive(Debug, Clone)]
pub struct McpServer {
    registry: Arc<Registry>,
}

impl McpServer {
    pub fn new(registry: Arc<Registry>) -> Self {
        Self { registry }
    }

    /// Mount under `/mcp` behind the layer that puts a [`Caller`] in request extensions.
    /// Accepts loopback `Host` headers and `allowed_hosts` (`host` or `host:port`); the
    /// check stops DNS rebinding from reaching a server that trusts loopback.
    pub fn http_service(
        self,
        allowed_hosts: &[String],
    ) -> StreamableHttpService<Self, LocalSessionManager> {
        let mut config = StreamableHttpServerConfig::default();
        config.allowed_hosts.extend_from_slice(allowed_hosts);
        StreamableHttpService::new(
            move || Ok(self.clone()),
            Arc::new(LocalSessionManager::default()),
            // 2026-07-28 has no sessions; stateless serves legacy clients one-shot too.
            config
                .with_legacy_session_mode(false)
                .with_json_response(true),
        )
    }

    pub async fn serve_stdio(self) -> Result<(), std::io::Error> {
        let running = self
            .serve(rmcp::transport::stdio())
            .await
            .map_err(std::io::Error::other)?;
        running.waiting().await.map_err(std::io::Error::other)?;
        Ok(())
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
        // rmcp hands over the HTTP request parts; none means stdio.
        let caller = match context.extensions.get::<http::request::Parts>() {
            Some(parts) => match parts.extensions.get::<Caller>() {
                Some(caller) => caller.clone(),
                // No auth layer ran: a wiring bug, so fail closed as REST does.
                None => {
                    let error = OperationError::new(
                        ErrorKind::Unauthenticated,
                        "no caller resolved for this request",
                    );
                    return Ok(CallToolResult::structured_error(json!(error)).into());
                }
            },
            None => Caller::Local,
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
