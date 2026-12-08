use std::io::{self, Write};

use bytes::{Buf, BytesMut};
use lsp_server::{Message, Notification, Request, Response};
use serde::Serialize;
use serde_json::Value;
use thiserror::Error;
use tokio_util::codec::{Decoder, Encoder};

#[derive(Clone, Copy, Debug)]
pub struct FrameLimits {
    header_bytes: usize,
    body_bytes: usize,
}

impl FrameLimits {
    pub fn new(header_bytes: usize, body_bytes: usize) -> Result<Self, ProtocolError> {
        if header_bytes < 4 || body_bytes == 0 {
            return Err(ProtocolError::InvalidLimits);
        }
        Ok(Self {
            header_bytes,
            body_bytes,
        })
    }
}

impl Default for FrameLimits {
    fn default() -> Self {
        Self {
            header_bytes: 8 * 1024,
            body_bytes: 8 * 1024 * 1024,
        }
    }
}

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("LSP frame limits must allow a header and a nonempty body")]
    InvalidLimits,
    #[error("LSP header exceeds {limit} bytes")]
    HeaderTooLarge { limit: usize },
    #[error("LSP body exceeds {limit} bytes")]
    BodyTooLarge { limit: usize },
    #[error("invalid LSP header: {0}")]
    InvalidHeader(&'static str),
    #[error("invalid LSP JSON-RPC envelope: {0}")]
    InvalidEnvelope(&'static str),
    #[error("unexpected EOF in LSP frame")]
    UnexpectedEof,
    #[error("invalid LSP JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("LSP transport I/O: {0}")]
    Io(#[from] io::Error),
}

#[derive(Debug)]
pub struct LspCodec {
    limits: FrameLimits,
    body_length: Option<usize>,
    encode_buffer: LimitedBuffer,
}

impl LspCodec {
    pub fn new(limits: FrameLimits) -> Self {
        Self {
            limits,
            body_length: None,
            encode_buffer: LimitedBuffer::new(limits.body_bytes),
        }
    }

    fn parse_header(&self, bytes: &[u8]) -> Result<usize, ProtocolError> {
        let header = std::str::from_utf8(bytes)
            .map_err(|_| ProtocolError::InvalidHeader("header is not UTF-8"))?;
        let mut length = None;
        for line in header.split("\r\n") {
            let (name, value) = line
                .split_once(':')
                .ok_or(ProtocolError::InvalidHeader("expected name: value"))?;
            if name.is_empty()
                || !name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
            {
                return Err(ProtocolError::InvalidHeader("invalid field name"));
            }
            if name.eq_ignore_ascii_case("Content-Length") {
                if length.is_some() {
                    return Err(ProtocolError::InvalidHeader("duplicate Content-Length"));
                }
                let value = value.trim_matches([' ', '\t']);
                if value.is_empty() || !value.bytes().all(|byte| byte.is_ascii_digit()) {
                    return Err(ProtocolError::InvalidHeader("invalid Content-Length"));
                }
                let value = value
                    .parse::<usize>()
                    .map_err(|_| ProtocolError::InvalidHeader("Content-Length overflows"))?;
                if value > self.limits.body_bytes {
                    return Err(ProtocolError::BodyTooLarge {
                        limit: self.limits.body_bytes,
                    });
                }
                length = Some(value);
            }
        }
        length.ok_or(ProtocolError::InvalidHeader("missing Content-Length"))
    }

    fn parse_message(body: &[u8]) -> Result<Message, ProtocolError> {
        let value: Value = serde_json::from_slice(body)?;
        let object = value
            .as_object()
            .ok_or(ProtocolError::InvalidEnvelope("expected object"))?;
        if object.get("jsonrpc").and_then(Value::as_str) != Some("2.0") {
            return Err(ProtocolError::InvalidEnvelope("jsonrpc must be 2.0"));
        }
        let method = object.contains_key("method");
        let result = object.contains_key("result");
        let error = object.contains_key("error");
        if method && (result || error) {
            return Err(ProtocolError::InvalidEnvelope(
                "request or notification contains response fields",
            ));
        }
        if !method && result == error {
            return Err(ProtocolError::InvalidEnvelope(
                "response must contain exactly one of result and error",
            ));
        }
        if method {
            if object.contains_key("id") {
                Ok(Message::Request(serde_json::from_value::<Request>(value)?))
            } else {
                Ok(Message::Notification(
                    serde_json::from_value::<Notification>(value)?,
                ))
            }
        } else {
            Ok(Message::Response(serde_json::from_value::<Response>(
                value,
            )?))
        }
    }
}

impl Default for LspCodec {
    fn default() -> Self {
        Self::new(FrameLimits::default())
    }
}

impl Decoder for LspCodec {
    type Item = Message;
    type Error = ProtocolError;

    fn decode(&mut self, src: &mut BytesMut) -> Result<Option<Message>, ProtocolError> {
        let length = match self.body_length {
            Some(length) => length,
            None => {
                let header_end = src.len().min(self.limits.header_bytes);
                let Some(end) = memchr::memmem::find(&src[..header_end], b"\r\n\r\n") else {
                    if src.len() > self.limits.header_bytes {
                        return Err(ProtocolError::HeaderTooLarge {
                            limit: self.limits.header_bytes,
                        });
                    }
                    return Ok(None);
                };
                let header_length = end + 4;
                if header_length > self.limits.header_bytes {
                    return Err(ProtocolError::HeaderTooLarge {
                        limit: self.limits.header_bytes,
                    });
                }
                let length = self.parse_header(&src[..end])?;
                src.advance(header_length);
                self.body_length = Some(length);
                length
            }
        };
        if src.len() < length {
            return Ok(None);
        }
        let body = src.split_to(length);
        self.body_length = None;
        Self::parse_message(&body).map(Some)
    }

    fn decode_eof(&mut self, src: &mut BytesMut) -> Result<Option<Message>, ProtocolError> {
        match self.decode(src)? {
            Some(message) => Ok(Some(message)),
            None if self.body_length.is_none() && src.is_empty() => Ok(None),
            None => Err(ProtocolError::UnexpectedEof),
        }
    }
}

impl Encoder<Message> for LspCodec {
    type Error = ProtocolError;

    fn encode(&mut self, message: Message, dst: &mut BytesMut) -> Result<(), ProtocolError> {
        #[derive(Serialize)]
        struct Envelope<'a> {
            jsonrpc: &'static str,
            #[serde(flatten)]
            message: &'a Message,
        }

        let body = &mut self.encode_buffer;
        body.reset();
        if let Err(error) = serde_json::to_writer(
            &mut *body,
            &Envelope {
                jsonrpc: "2.0",
                message: &message,
            },
        ) {
            return if body.exceeded {
                Err(ProtocolError::BodyTooLarge {
                    limit: self.limits.body_bytes,
                })
            } else {
                Err(ProtocolError::Json(error))
            };
        }
        let mut header_bytes = [0_u8; 64];
        let mut header = io::Cursor::new(header_bytes.as_mut_slice());
        write!(header, "Content-Length: {}\r\n\r\n", body.bytes.len())?;
        let header_length = header.position() as usize;
        if header_length > self.limits.header_bytes {
            return Err(ProtocolError::HeaderTooLarge {
                limit: self.limits.header_bytes,
            });
        }
        dst.reserve(header_length + body.bytes.len());
        dst.extend_from_slice(&header_bytes[..header_length]);
        dst.extend_from_slice(&body.bytes);
        Ok(())
    }
}

#[derive(Debug)]
struct LimitedBuffer {
    bytes: Vec<u8>,
    limit: usize,
    exceeded: bool,
}

impl LimitedBuffer {
    fn new(limit: usize) -> Self {
        Self {
            bytes: Vec::new(),
            limit,
            exceeded: false,
        }
    }

    fn reset(&mut self) {
        self.bytes.clear();
        self.exceeded = false;
    }
}

impl Write for LimitedBuffer {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > self.limit - self.bytes.len() {
            self.exceeded = true;
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "frame too large",
            ));
        }
        let required = self.bytes.len() + bytes.len();
        if required > self.bytes.capacity() {
            let capacity = required
                .max(self.bytes.capacity().saturating_mul(2))
                .max(4096)
                .min(self.limit);
            self.bytes.reserve_exact(capacity - self.bytes.len());
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
