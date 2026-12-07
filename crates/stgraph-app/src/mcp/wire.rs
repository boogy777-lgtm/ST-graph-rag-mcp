use std::{io, sync::Arc, time::Duration};

use bytes::{Buf, BytesMut};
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
use tokio_util::codec::{Decoder, FramedRead, FramedWrite};

pub const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
const CLOSE_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Clone, Debug)]
pub struct WireRejection(pub ErrorData);

pub enum LegacyIncoming {
    Message(Box<ClientJsonRpcMessage>),
    Ignore,
}

impl<'de> Deserialize<'de> for LegacyIncoming {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut value = Value::deserialize(deserializer)?;
        if !normalize_legacy_envelope(&mut value) {
            return Ok(Self::Ignore);
        }
        if value.get("method").and_then(Value::as_str) == Some("tools/call")
            && let Some(arguments) = value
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
        serde_json::from_value(value)
            .map(|message| Self::Message(Box::new(message)))
            .map_err(D::Error::custom)
    }
}

fn normalize_legacy_envelope(value: &mut Value) -> bool {
    let Some(fields) = value.as_object_mut() else {
        return false;
    };
    let allowed: &[&str] = match (
        fields.contains_key("method"),
        fields.contains_key("result"),
        fields.contains_key("error"),
    ) {
        (true, false, false) => &["jsonrpc", "id", "method", "params"],
        (false, true, false) => &["jsonrpc", "id", "result"],
        (false, false, true) => &["jsonrpc", "id", "error"],
        _ => return false,
    };
    fields.keys().all(|key| allowed.contains(&key.as_str()))
        && fields.get_mut("id").is_none_or(normalize_wire_integer)
        && fields.get_mut("params").is_none_or(|params| {
            params.is_object()
                && params.get_mut("_meta").is_none_or(|meta| {
                    meta.is_object()
                        && meta
                            .get_mut("progressToken")
                            .is_none_or(normalize_wire_integer)
                        && meta
                            .get("io.modelcontextprotocol/related-task")
                            .is_none_or(|task| task.get("taskId").is_some_and(Value::is_string))
                })
        })
}

fn normalize_wire_integer(value: &mut Value) -> bool {
    if value.is_string() {
        return true;
    }
    match value.as_f64() {
        Some(number) if number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_991.0 => {
            *value = Value::from(number as i64);
            true
        }
        _ => false,
    }
}

struct LegacyFrameCodec {
    max_length: usize,
    next_index: usize,
    discarding: bool,
    reported_invalid: bool,
    reported_oversized: bool,
}

impl LegacyFrameCodec {
    fn new(max_length: usize) -> Self {
        Self {
            max_length,
            next_index: 0,
            discarding: false,
            reported_invalid: false,
            reported_oversized: false,
        }
    }

    fn oversized(&mut self) {
        if !self.reported_oversized {
            tracing::warn!(
                limit = self.max_length,
                "Discarding oversized MCP frames through the next newline"
            );
            self.reported_oversized = true;
        }
    }
}

impl Decoder for LegacyFrameCodec {
    type Item = LegacyIncoming;
    type Error = JsonRpcMessageCodecError;

    fn decode(&mut self, buffer: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        loop {
            let newline = buffer[self.next_index..]
                .iter()
                .position(|byte| *byte == b'\n')
                .map(|offset| offset + self.next_index);
            match newline {
                Some(index) if self.discarding => {
                    buffer.advance(index + 1);
                    self.next_index = 0;
                    self.discarding = false;
                }
                Some(index) if index > self.max_length => {
                    buffer.advance(index + 1);
                    self.next_index = 0;
                    self.oversized();
                    return Ok(Some(LegacyIncoming::Ignore));
                }
                Some(index) => {
                    let line = buffer.split_to(index + 1);
                    self.next_index = 0;
                    let line = &line[..index];
                    let line = line.strip_suffix(b"\r").unwrap_or(line);
                    let text = String::from_utf8_lossy(line);
                    return Ok(Some(match serde_json::from_str(&text) {
                        Ok(message) => message,
                        Err(_) => {
                            if !self.reported_invalid {
                                tracing::warn!(
                                    "Ignoring malformed MCP frames; continuing transport"
                                );
                                self.reported_invalid = true;
                            }
                            LegacyIncoming::Ignore
                        }
                    }));
                }
                None if self.discarding => {
                    buffer.clear();
                    self.next_index = 0;
                    return Ok(None);
                }
                None if buffer.len() > self.max_length => {
                    buffer.clear();
                    self.next_index = 0;
                    self.discarding = true;
                    self.oversized();
                    return Ok(Some(LegacyIncoming::Ignore));
                }
                None => {
                    self.next_index = buffer.len();
                    return Ok(None);
                }
            }
        }
    }

    fn decode_eof(&mut self, buffer: &mut BytesMut) -> Result<Option<Self::Item>, Self::Error> {
        let frame = self.decode(buffer)?;
        if frame.is_none() {
            buffer.clear();
            self.next_index = 0;
            self.discarding = false;
        }
        Ok(frame)
    }
}

pub struct LegacyTransport<R, W> {
    read: FramedRead<R, LegacyFrameCodec>,
    write: Arc<Mutex<FramedWrite<W, JsonRpcMessageCodec<ServerJsonRpcMessage>>>>,
}

async fn close_output<W: AsyncWrite + Unpin>(
    write: &Mutex<FramedWrite<W, JsonRpcMessageCodec<ServerJsonRpcMessage>>>,
    deadline: Duration,
) -> Result<(), JsonRpcMessageCodecError> {
    tokio::time::timeout(deadline, async { write.lock().await.close().await })
        .await
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::TimedOut,
                "MCP output drain exceeded shutdown deadline",
            )
        })?
}

impl<R: AsyncRead, W: AsyncWrite> LegacyTransport<R, W> {
    pub fn new(read: R, write: W) -> Self {
        Self {
            read: FramedRead::new(read, LegacyFrameCodec::new(MAX_LINE_BYTES)),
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
                    tracing::warn!(%error, "MCP read failed; closing transport");
                    return None;
                }
            }
        }
    }

    async fn close(&mut self) -> Result<(), Self::Error> {
        close_output(&self.write, CLOSE_TIMEOUT).await
    }
}

#[cfg(test)]
mod tests {
    use tokio::{io::AsyncWriteExt, time::timeout};

    use super::*;

    fn ping(id: &str) -> Vec<u8> {
        serde_json::to_vec(&json!({"jsonrpc":"2.0","id":id,"method":"ping"})).expect("ping JSON")
    }

    fn request_id(incoming: LegacyIncoming) -> Option<Value> {
        match incoming {
            LegacyIncoming::Message(message) => match *message {
                JsonRpcMessage::Request(request) => {
                    Some(serde_json::to_value(request.id).expect("request ID"))
                }
                _ => panic!("expected a request"),
            },
            LegacyIncoming::Ignore => None,
        }
    }

    #[test]
    fn captured_small_frames_keep_legacy_behavior_and_explicit_scalar_correction() {
        let corpus: Value = serde_json::from_str(include_str!(
            "../../../../test/fixtures/rust-migration/mcp-framing.json"
        ))
        .expect("framing corpus has no unpaired scalar values");
        for case in corpus["cases"].as_array().expect("cases") {
            let frame = &case["frame"];
            if frame.get("lineBytes").is_some() {
                continue;
            }
            let bytes = match frame.get("hex").and_then(Value::as_str) {
                Some(hex) => hex
                    .as_bytes()
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| {
                        u8::from_str_radix(std::str::from_utf8(pair).expect("hex text"), 16)
                            .expect("hex byte")
                    })
                    .collect::<Vec<_>>(),
                None => {
                    let mut bytes = serde_json::to_vec(&frame["json"]).expect("JSON frame");
                    bytes.push(b'\n');
                    bytes
                }
            };
            let mut codec = LegacyFrameCodec::new(MAX_LINE_BYTES);
            let mut buffer = BytesMut::from(bytes.as_slice());
            let mut ids = Vec::new();
            while let Some(message) = codec.decode(&mut buffer).expect("recoverable frame") {
                ids.extend(request_id(message));
            }
            let expected: Vec<_> = case["rustResponses"]
                .as_array()
                .expect("expected responses")
                .iter()
                .filter(|reply| reply["id"] != format!("after-{}", case["name"].as_str().unwrap()))
                .map(|reply| reply["id"].clone())
                .collect();
            assert_eq!(ids, expected, "{}", case["name"]);
            assert!(buffer.is_empty(), "{} left data buffered", case["name"]);
        }
    }

    #[test]
    fn exact_limit_is_accepted_and_one_extra_byte_is_dropped_before_next_request() {
        let bytes = ping("limit");
        let mut codec = LegacyFrameCodec::new(bytes.len());
        let mut buffer = BytesMut::new();
        for ending in [b"\n".as_slice(), b" \n", b"\n"] {
            buffer.extend_from_slice(&bytes);
            buffer.extend_from_slice(ending);
        }
        assert_eq!(
            request_id(codec.decode(&mut buffer).unwrap().unwrap()),
            Some(json!("limit"))
        );
        assert_eq!(
            request_id(codec.decode(&mut buffer).unwrap().unwrap()),
            None
        );
        assert_eq!(
            request_id(codec.decode(&mut buffer).unwrap().unwrap()),
            Some(json!("limit"))
        );
        assert!(codec.decode(&mut buffer).unwrap().is_none());
    }

    #[test]
    fn oversized_fragment_stream_is_drained_with_bounded_buffer_and_recovers() {
        let mut codec = LegacyFrameCodec::new(64);
        let mut buffer = BytesMut::with_capacity(128);
        for _ in 0..100_000 {
            buffer.extend_from_slice(&[b'x'; 37]);
            if let Some(message) = codec.decode(&mut buffer).expect("bounded discard") {
                assert!(request_id(message).is_none());
            }
            assert!(buffer.len() <= 64);
            assert!(buffer.capacity() <= 128);
        }
        buffer.extend_from_slice(b"\n");
        buffer.extend_from_slice(&ping("recovered"));
        buffer.extend_from_slice(b"\n");
        assert_eq!(
            request_id(codec.decode(&mut buffer).unwrap().unwrap()),
            Some(json!("recovered"))
        );
        assert!(buffer.is_empty());
    }

    #[test]
    fn eof_drops_unterminated_frame_and_any_oversized_tail() {
        for max_length in [8, 1024] {
            let mut codec = LegacyFrameCodec::new(max_length);
            let mut buffer = BytesMut::from(ping("unterminated").as_slice());
            while let Some(message) = codec.decode_eof(&mut buffer).expect("EOF") {
                assert!(request_id(message).is_none());
            }
            assert!(buffer.is_empty());
        }
    }

    #[tokio::test]
    async fn cancelling_partial_receive_preserves_frame_and_following_request() {
        let (mut client, server) = tokio::io::duplex(1024);
        let (read, write) = tokio::io::split(server);
        let mut transport = LegacyTransport::new(read, write);
        let bytes = ping("fragmented");
        client.write_all(&bytes[..7]).await.unwrap();
        assert!(
            timeout(Duration::from_millis(10), transport.receive())
                .await
                .is_err()
        );
        client.write_all(&bytes[7..]).await.unwrap();
        client.write_all(b"\n{\n").await.unwrap();
        client.write_all(&ping("following")).await.unwrap();
        client.write_all(b"\n").await.unwrap();
        for expected in ["fragmented", "following"] {
            let message = timeout(Duration::from_secs(2), transport.receive())
                .await
                .expect("receive deadline")
                .expect("message");
            assert_eq!(
                request_id(LegacyIncoming::Message(Box::new(message))),
                Some(json!(expected))
            );
        }
        client.shutdown().await.unwrap();
        assert!(transport.receive().await.is_none());
    }

    #[tokio::test]
    async fn output_close_deadline_covers_lock_acquisition_and_blocked_flush() {
        let (_reader, writer) = tokio::io::duplex(1);
        let output = Mutex::new(FramedWrite::new(writer, JsonRpcMessageCodec::new()));
        let deadline = Duration::from_millis(20);
        let guard = output.lock().await;
        let error = close_output(&output, deadline).await.unwrap_err();
        assert!(
            matches!(error, JsonRpcMessageCodecError::Io(error) if error.kind() == io::ErrorKind::TimedOut)
        );
        drop(guard);
        let response =
            serde_json::from_value(json!({"jsonrpc":"2.0","id":1,"result":{}})).expect("response");
        output.lock().await.feed(response).await.unwrap();
        let error = close_output(&output, deadline).await.unwrap_err();
        assert!(
            matches!(error, JsonRpcMessageCodecError::Io(error) if error.kind() == io::ErrorKind::TimedOut)
        );
    }
}
