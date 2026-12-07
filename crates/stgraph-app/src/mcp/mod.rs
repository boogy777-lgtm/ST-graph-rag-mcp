pub mod codec;
pub mod compat;
pub mod presentation;
pub mod registry;
pub mod wire;

use std::borrow::Cow;

use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CustomRequest, CustomResult, ErrorCode,
        Implementation, ListResourceTemplatesRequestMethod, ListResourceTemplatesResult,
        ListToolsResult, PaginatedRequestParams, ProgressNotificationParam, ProtocolVersion,
        ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult, ResourceContents,
        ServerCapabilities, ServerConfig,
    },
    service::RequestContext,
};
use serde_json::{Value, json};

use crate::{application::Application, buildinfo};
use codec::Invocation;
use compat::{CompatService, LegacyResources, ResourceDescription};
use registry::{TOOLS, ToolKind};

#[derive(Clone)]
pub struct McpServer {
    app: Application,
    absolute_paths: bool,
}

impl McpServer {
    pub fn new(app: Application, absolute_paths: bool) -> Self {
        Self {
            app,
            absolute_paths,
        }
    }

    pub fn service(self) -> CompatService<Self> {
        CompatService::new(self, resource_catalog())
    }

    async fn execute(
        &self,
        invocation: Invocation,
        context: &RequestContext<RoleServer>,
    ) -> Result<Value, String> {
        match invocation {
            Invocation::Version => Ok(
                json!({"version":buildinfo::VERSION,"stTools":true,"features":TOOLS.iter().map(|tool| tool.name()).collect::<Vec<_>>()}),
            ),
            Invocation::References(request) => {
                let result = self
                    .app
                    .references(request, context.ct.clone())
                    .await
                    .map_err(|error| error.to_string())?;
                presentation::present(result.value, &result.workspace, self.absolute_paths)
                    .map_err(|error| error.to_string())
            }
            Invocation::Calls(request, direction) => {
                let result = self
                    .app
                    .calls(request, direction, context.ct.clone())
                    .await
                    .map_err(|error| error.to_string())?;
                presentation::present(result.value, &result.workspace, self.absolute_paths)
                    .map_err(|error| error.to_string())
            }
            Invocation::Reset(force) => {
                let result = self
                    .app
                    .reset(force, context.ct.clone())
                    .await
                    .map_err(|error| error.to_string())?;
                serde_json::to_value(result).map_err(|error| error.to_string())
            }
        }
    }

    async fn files_resource(&self, context: &RequestContext<RoleServer>) -> Result<Value, String> {
        let rows = self
            .app
            .files(context.ct.clone())
            .await
            .map_err(|error| error.to_string())?;
        let mut files = Vec::new();
        let mut total_pous = 0i64;
        for row in rows.into_iter().take(50) {
            let timestamp = jiff::Timestamp::from_millisecond(row.last_indexed)
                .map_err(|error| error.to_string())?;
            let date = jiff::fmt::temporal::DateTimePrinter::new()
                .precision(Some(3))
                .timestamp_to_string(&timestamp);
            total_pous = total_pous
                .checked_add(row.pou_count)
                .ok_or_else(|| "POU count overflow".to_owned())?;
            files.push(json!({"path":row.path,"hash":row.hash,"lastIndexed":date,"pouCount":row.pou_count,"varCount":row.var_count}));
        }
        Ok(
            json!({"uri":"st://files/list","totalFiles":files.len(),"totalPOUs":total_pous,"files":files}),
        )
    }
}

impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .build(),
        )
        .with_server_info(Implementation::new(
            "st-only-mcp-server",
            buildinfo::VERSION,
        ))
        .with_protocol_version(ProtocolVersion::V_2025_11_25)
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        let mut versions = ProtocolVersion::known_up_to(&ProtocolVersion::V_2025_11_25).to_vec();
        versions.insert(
            0,
            serde_json::from_value(json!("2024-10-07")).expect("legacy protocol version"),
        );
        Cow::Owned(versions)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(
            TOOLS.into_iter().map(ToolKind::definition).collect(),
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let result = match ToolKind::find(&request.name) {
            None => Err(format!("Unknown ST tool: {}", request.name)),
            Some(kind) => match codec::decode(kind, request.arguments.as_ref()) {
                Ok(invocation) => self.execute(invocation, &context).await,
                Err(error) => Err(error),
            },
        };
        Ok(match result {
            Ok(value) => presentation::tool_result(value, false),
            Err(error) => presentation::tool_error(error),
        }
        .into())
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let uri = request.uri;
        let base = uri.split('?').next().unwrap_or(&uri);
        let result = match base {
            "st://files/list" => self.files_resource(&context).await,
            other => Err(format!("Unknown resource: {other}")),
        };
        let value = result.unwrap_or_else(|error| json!({"error":error}));
        Ok(ReadResourceResult::new(vec![
            ResourceContents::text(value.to_string(), uri).with_mime_type("application/json"),
        ])
        .into())
    }

    async fn list_resource_templates(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        Err(ErrorData::method_not_found::<
            ListResourceTemplatesRequestMethod,
        >())
    }

    async fn on_custom_request(
        &self,
        _: CustomRequest,
        _: RequestContext<RoleServer>,
    ) -> Result<CustomResult, ErrorData> {
        Err(ErrorData::new(
            ErrorCode::METHOD_NOT_FOUND,
            "Method not found",
            None,
        ))
    }
}

pub fn resource_catalog() -> LegacyResources {
    LegacyResources {
        resources: vec![ResourceDescription {
            uri: "st://files/list".into(),
            name: "Indexed Files List".into(),
            description: "List of all indexed ST files with metadata (hash, last indexed, POU count). Use to see what files are tracked.".into(),
            mime_type: "application/json".into(),
        }],
        resource_templates: Vec::new(),
    }
}

pub async fn report_progress(
    context: &RequestContext<RoleServer>,
    current: f64,
    total: Option<f64>,
    message: Option<String>,
) -> Result<(), rmcp::service::ServiceError> {
    if let Some(token) = context.meta.get_progress_token() {
        let mut progress = ProgressNotificationParam::new(token, current);
        progress.total = total;
        progress.message = message;
        context.peer.notify_progress(progress).await?;
    }
    Ok(())
}
