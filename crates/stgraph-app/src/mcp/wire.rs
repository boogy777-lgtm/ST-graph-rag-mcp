use std::sync::Arc;

use futures_util::{SinkExt, StreamExt};
use rmcp::{
    ErrorData, RoleServer,
    model::{
        ClientJsonRpcMessage, ClientRequest, CustomRequest, JsonRpcMessage, JsonRpcRequest,
        ServerJsonRpcMessage,
    },
    transport::{
        Transport,
        async_rw::{JsonRpcMessageCodec, JsonRpcMessageCodecError},
    },
};
use serde::{Deserialize, Deserializer, de::Error as _};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    sync::Mutex,
};
use tokio_util::codec::{FramedRead, FramedWrite};

const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug)]
pub struct WireRejection(pub ErrorData);

pub enum LegacyIncoming {
    Message(Box<ClientJsonRpcMessage>),
    Ignore,
}

impl<'de> Deserialize<'de> for LegacyIncoming {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        if value.get("method").and_then(Value::as_str) == Some("tools/call") {
            if value
                .get("params")
                .is_some_and(|params| !params.is_object())
            {
                return Ok(Self::Ignore);
            }
            if let Some(arguments) = value
                .get("params")
                .and_then(|params| params.get("arguments"))
                && !arguments.is_object()
            {
                let received = match arguments {
                    Value::Null => "null",
                    Value::Array(_) => "array",
                    Value::String(_) => "string",
                    Value::Bool(_) => "boolean",
                    Value::Number(_) => "number",
                    Value::Object(_) => unreachable!(),
                };
                let issue = json!([{"expected":"record","code":"invalid_type","path":["params","arguments"],"message":format!("Invalid input: expected record, received {received}")}]);
                let error = ErrorData::internal_error(
                    serde_json::to_string_pretty(&issue).map_err(D::Error::custom)?,
                    None,
                );
                let mut request: JsonRpcRequest<CustomRequest> =
                    serde_json::from_value(value).map_err(D::Error::custom)?;
                request.request.extensions.insert(WireRejection(error));
                return Ok(Self::Message(Box::new(JsonRpcMessage::Request(
                    JsonRpcRequest::new(request.id, ClientRequest::CustomRequest(request.request)),
                ))));
            }
        }
        serde_json::from_value(value)
            .map(|message| Self::Message(Box::new(message)))
            .map_err(D::Error::custom)
    }
}

pub struct LegacyTransport<R, W> {
    read: FramedRead<R, JsonRpcMessageCodec<LegacyIncoming>>,
    write: Arc<Mutex<FramedWrite<W, JsonRpcMessageCodec<ServerJsonRpcMessage>>>>,
}

impl<R: AsyncRead, W: AsyncWrite> LegacyTransport<R, W> {
    pub fn new(read: R, write: W) -> Self {
        Self {
            read: FramedRead::new(
                read,
                JsonRpcMessageCodec::new_with_max_length(MAX_LINE_BYTES),
            ),
            write: Arc::new(Mutex::new(FramedWrite::new(
                write,
                JsonRpcMessageCodec::new(),
            ))),
        }
    }
}

impl<R, W> Transport<RoleServer> for LegacyTransport<R, W>
where
    R: AsyncRead + Send + Unpin,
    W: AsyncWrite + Send + Unpin + 'static,
{
    type Error = JsonRpcMessageCodecError;

    fn send(
        &mut self,
        message: ServerJsonRpcMessage,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send + 'static {
        let write = self.write.clone();
        async move { write.lock().await.send(message).await }
    }

    async fn receive(&mut self) -> Option<ClientJsonRpcMessage> {
        loop {
            match self.read.next().await? {
                Ok(LegacyIncoming::Message(message)) => return Some(*message),
                Ok(LegacyIncoming::Ignore) => {}
                Err(error) => {
                    tracing::warn!(%error, "Invalid MCP frame; closing transport");
                    return None;
                }
            }
        }
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        self.write.lock().await.close().await
    }
}
