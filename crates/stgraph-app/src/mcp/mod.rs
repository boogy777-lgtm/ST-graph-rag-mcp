pub mod codec;
pub mod compat;
pub mod presentation;
pub mod registry;
pub mod resources;
mod results;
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
        let result = if let Some(token) = context.meta.get_progress_token() {
            let (send, mut receive) = tokio::sync::mpsc::channel::<crate::indexing::IndexEvent>(64);
            let peer = context.peer.clone();
            let delivery = async move {
                while let Some(event) = receive.recv().await {
                    let (current, total, message) = match event {
                        crate::indexing::IndexEvent::Started { total_files } => {
                            (0, total_files, Some("indexing".to_owned()))
                        }
                        crate::indexing::IndexEvent::Progress {
                            processed_files,
                            total_files,
                            current_file,
                            ..
                        } => (
                            processed_files,
                            total_files,
                            Some(format!("indexing: {current_file}")),
                        ),
                        _ => continue,
                    };
                    let mut progress =
                        ProgressNotificationParam::new(token.clone(), current as f64);
                    progress.total = Some(total as f64);
                    progress.message = message;
                    if peer.notify_progress(progress).await.is_err() {
                        break;
                    }
                }
            };
            let progress: crate::indexing::ProgressSink = std::sync::Arc::new(move |event| {
                let _ = send.try_send(event);
            });
            let operation = self
                .app
                .execute(invocation, context.ct.clone(), Some(progress));
            tokio::pin!(operation, delivery);
            let (result, delivered) = tokio::select! {
                result = &mut operation => (result, false),
                () = &mut delivery => (operation.await, true),
            };
            if !delivered {
                let _ = tokio::time::timeout(std::time::Duration::from_millis(250), &mut delivery)
                    .await;
            }
            result
        } else {
            self.app.execute(invocation, context.ct.clone(), None).await
        };
        let result = result.map_err(|error| error.to_string())?;
        Ok(presentation::present_response_roots(
            result.value,
            result
                .source_workspace
                .as_deref()
                .unwrap_or(&result.workspace),
            &result.workspace,
            self.absolute_paths,
        ))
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
        .with_instructions(registry::instructions())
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
        let started = std::time::Instant::now();
        let call_id = context.id.to_string();
        let tool = request.name.to_string();
        if let Some(bus) = self.app.telemetry() {
            let args_preview = request
                .arguments
                .as_ref()
                .map(|args| args.keys().take(32).cloned().collect::<Vec<_>>().join(", "))
                .unwrap_or_default();
            bus.publish(crate::telemetry::EventDraft::ToolStarted {
                call_id: call_id.clone(),
                tool: tool.clone(),
                args_preview,
            });
        }
        let result = match ToolKind::find(&request.name) {
            None => Err(format!("Unknown ST tool: {}", request.name)),
            Some(kind) => match codec::decode(kind, request.arguments.as_ref()) {
                Ok(invocation) => self.execute(invocation, &context).await,
                Err(error) => Err(error),
            },
        };
        if let Some(bus) = self.app.telemetry() {
            let duration_ms = started.elapsed().as_millis() as u64;
            let error = match &result {
                Err(error) => Some(error.clone()),
                Ok(value) => value
                    .get("error")
                    .and_then(Value::as_str)
                    .filter(|text| !text.is_empty())
                    .map(str::to_owned),
            };
            if let Some(error) = error {
                bus.publish(crate::telemetry::EventDraft::ToolFailed {
                    call_id,
                    tool,
                    duration_ms,
                    ok: false,
                    error,
                });
            } else {
                bus.publish(crate::telemetry::EventDraft::ToolCompleted {
                    call_id,
                    tool,
                    duration_ms,
                    ok: true,
                });
            }
        }
        Ok(match result {
            Ok(value) => {
                let error = value
                    .get("error")
                    .is_some_and(|error| error.as_str().is_some_and(|text| !text.is_empty()));
                presentation::tool_result(value, error)
            }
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
        let result = match resources::parse(&uri) {
            Ok(query) => self
                .app
                .read_resource(query, context.ct.clone())
                .await
                .map_err(|error| error.to_string())
                .and_then(resources::render),
            Err(error) if error == "URI malformed" => {
                return Err(ErrorData::internal_error("URI error", None));
            }
            Err(error) => Err(error),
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
        resources: vec![
            ResourceDescription{uri:"st://files/list".into(),name:"Indexed Files List".into(),description:"List of all indexed ST files with metadata (hash, last indexed, POU count). Use to see what files are tracked.".into(),mime_type:"application/json".into()},
            ResourceDescription{uri:"st://globals".into(),name:"Global Variables".into(),description:"All VAR_GLOBAL declarations with their types and locations. Use to understand shared state.".into(),mime_type:"application/json".into()},
        ],
        resource_templates: vec![
            compat::TemplateDescription{uri_template:"st://entity/{name}".into(),name:"Entity Info".into(),description:"Detailed information about a specific ST entity (POU or type). Includes variables, calls, and calledBy relationships. Example: st://entity/FB_Motor".into(),mime_type:"application/json".into()},
            compat::TemplateDescription{uri_template:"st://calls/{pouName}".into(),name:"Call Hierarchy".into(),description:"Call hierarchy for a specific POU showing incoming and outgoing calls with depth. Example: st://calls/PLC_PRG".into(),mime_type:"application/json".into()},
            compat::TemplateDescription{uri_template:"st://statechart/{pouName}".into(),name:"Statechart".into(),description:"State-machine candidates. full returns source locations; state extraction views return explicit errors.".into(),mime_type:"application/json".into()},
        ],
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
