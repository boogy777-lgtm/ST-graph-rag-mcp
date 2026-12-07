use std::borrow::Cow;

use rmcp::{
    ErrorData, RoleServer, Service,
    model::{
        ClientNotification, ClientRequest, CustomResult, ProtocolVersion, ServerConfig,
        ServerResult,
    },
    service::{NotificationContext, RequestContext},
};
use serde::Serialize;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyResources {
    pub resources: Vec<ResourceDescription>,
    pub resource_templates: Vec<TemplateDescription>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceDescription {
    pub uri: String,
    pub name: String,
    pub description: String,
    pub mime_type: String,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateDescription {
    pub uri_template: String,
    pub name: String,
    pub description: String,
    pub mime_type: String,
}

pub struct CompatService<S> {
    inner: S,
    resources: LegacyResources,
}

impl<S> CompatService<S> {
    pub fn new(inner: S, resources: LegacyResources) -> Self {
        Self { inner, resources }
    }
}

impl<S: Service<RoleServer>> Service<RoleServer> for CompatService<S> {
    async fn handle_request(
        &self,
        request: ClientRequest,
        context: RequestContext<RoleServer>,
    ) -> Result<ServerResult, ErrorData> {
        if let Some(error) = context.extensions.get::<super::wire::WireRejection>() {
            return Err(error.0.clone());
        }
        match request {
            ClientRequest::ListResourcesRequest(_) => {
                let result = serde_json::to_value(&self.resources)
                    .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
                Ok(ServerResult::CustomResult(CustomResult(result)))
            }
            request => self.inner.handle_request(request, context).await,
        }
    }

    async fn handle_notification(
        &self,
        notification: ClientNotification,
        context: NotificationContext<RoleServer>,
    ) -> Result<(), ErrorData> {
        self.inner.handle_notification(notification, context).await
    }

    fn get_info(&self) -> ServerConfig {
        self.inner.get_info()
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        self.inner.supported_protocol_versions()
    }
}
