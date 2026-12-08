use std::{
    num::NonZeroUsize,
    time::{Duration, Instant},
};

use bytes::BytesMut;
use lsp_server::{Message, Request, RequestId, Response};
use serde_json::{Value, json};
use stgraph_app::lsp::{
    AdmissionError, AnalyzerGeneration, FrameLimits, LspCodec, PositionError, ProtocolError,
    RequestBook, RequestOutcome, SourcePositions,
};
use tokio_util::codec::{Decoder, Encoder};

fn frame(value: Value) -> BytesMut {
    let body = serde_json::to_vec(&value).unwrap();
    let header = format!("Content-Length: {}\r\n\r\n", body.len());
    let mut frame = BytesMut::from(header.as_bytes());
    frame.extend_from_slice(&body);
    frame
}

#[test]
fn all_frame_split_points_and_coalesced_messages_decode() {
    let expected = json!({"jsonrpc":"2.0","id":0,"method":"textDocument/test","params":{"name":"Двигатель😀"}});
    let bytes = frame(expected.clone());
    for split in 0..bytes.len() {
        let mut codec = LspCodec::default();
        let mut input = BytesMut::from(&bytes[..split]);
        assert!(codec.decode(&mut input).unwrap().is_none());
        input.extend_from_slice(&bytes[split..]);
        let message = codec.decode(&mut input).unwrap().unwrap();
        match message {
            Message::Request(request) => {
                assert_eq!(request.id, RequestId::from(0));
                assert_eq!(request.params, expected["params"]);
            }
            other => panic!("expected request: {other:?}"),
        }
        assert!(input.is_empty());
        assert!(codec.decode_eof(&mut input).unwrap().is_none());
    }
    let second = frame(json!({"jsonrpc":"2.0","id":"0","result":null}));
    let mut input = bytes;
    input.extend_from_slice(&second);
    let mut codec = LspCodec::default();
    assert!(matches!(
        codec.decode(&mut input).unwrap(),
        Some(Message::Request(_))
    ));
    assert!(matches!(
        codec.decode_eof(&mut input).unwrap(),
        Some(Message::Response(_))
    ));
    assert!(codec.decode_eof(&mut input).unwrap().is_none());
}

#[test]
fn encoder_uses_utf8_bytes_and_required_jsonrpc_version() {
    let request = Request {
        id: RequestId::from("0".to_owned()),
        method: "example".to_owned(),
        params: json!({"text":"Ж😀"}),
    };
    let mut encoded = BytesMut::new();
    LspCodec::default()
        .encode(request.into(), &mut encoded)
        .unwrap();
    let boundary = encoded
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .unwrap();
    let header = std::str::from_utf8(&encoded[..boundary]).unwrap();
    let declared: usize = header.split_once(": ").unwrap().1.parse().unwrap();
    assert_eq!(declared, encoded.len() - boundary - 4);
    let body: Value = serde_json::from_slice(&encoded[boundary + 4..]).unwrap();
    assert_eq!(body["jsonrpc"], "2.0");
    assert_eq!(body["id"], "0");
    assert!(matches!(
        LspCodec::default().decode(&mut encoded).unwrap(),
        Some(Message::Request(_))
    ));
}

#[test]
fn rejects_oversized_length_before_reserving_body_memory() {
    let limits = FrameLimits::new(64, 128).unwrap();
    let mut codec = LspCodec::new(limits);
    let mut input = BytesMut::from("Content-Length: 4294967295\r\n\r\n");
    let capacity = input.capacity();
    assert!(matches!(
        codec.decode(&mut input),
        Err(ProtocolError::BodyTooLarge { limit: 128 })
    ));
    assert_eq!(input.capacity(), capacity);
    assert!(input.len() < 64);
}

#[test]
fn invalid_headers_are_rejected_without_panics_or_length_truncation() {
    for header in [
        "Content-Length: -1\r\n\r\n",
        "Content-Length: +1\r\n\r\n",
        "Content-Length: 1.0\r\n\r\n",
        "Content-Length: \r\n\r\n",
        "Content-Length: 184467440737095516160\r\n\r\n",
        "Content-Length: 1\r\ncontent-length: 1\r\n\r\n",
        "Content-Type: application/json\r\n\r\n",
        "Content-Length 1\r\n\r\n",
        "Content Length: 1\r\n\r\n",
    ] {
        let mut codec = LspCodec::default();
        assert!(
            matches!(
                codec.decode(&mut BytesMut::from(header)),
                Err(ProtocolError::InvalidHeader(_))
            ),
            "{header:?}"
        );
    }
    let mut codec = LspCodec::new(FrameLimits::new(32, 128).unwrap());
    assert!(matches!(
        codec.decode(&mut BytesMut::from(&b"x".repeat(33)[..])),
        Err(ProtocolError::HeaderTooLarge { limit: 32 })
    ));
}

#[test]
fn malformed_envelopes_do_not_become_notifications() {
    for value in [
        json!({"id":1,"method":"x"}),
        json!({"jsonrpc":"1.0","id":1,"method":"x"}),
        json!({"jsonrpc":"2.0","id":1,"method":"x","result":null}),
        json!({"jsonrpc":"2.0","id":1,"result":null,"error":{"code":1,"message":"x"}}),
        json!({"jsonrpc":"2.0","id":1}),
        json!([]),
    ] {
        assert!(matches!(
            LspCodec::default().decode(&mut frame(value)),
            Err(ProtocolError::InvalidEnvelope(_))
        ));
    }
    assert!(
        LspCodec::default()
            .decode(&mut frame(
                json!({"jsonrpc":"2.0","id":2147483648_i64,"method":"x"})
            ))
            .is_err()
    );
}

#[test]
fn eof_distinguishes_clean_close_from_partial_header_and_body() {
    for input in ["Content-Len", "Content-Length: 12\r\n\r\n{}"] {
        assert!(matches!(
            LspCodec::default().decode_eof(&mut BytesMut::from(input)),
            Err(ProtocolError::UnexpectedEof)
        ));
    }
    assert!(
        LspCodec::default()
            .decode_eof(&mut BytesMut::new())
            .unwrap()
            .is_none()
    );
}

#[test]
fn encoder_leaves_destination_unchanged_when_body_exceeds_budget() {
    let mut codec = LspCodec::new(FrameLimits::new(64, 32).unwrap());
    let mut output = BytesMut::from("sentinel");
    let request = Request {
        id: 1.into(),
        method: "test".into(),
        params: json!({"text":"x".repeat(1024)}),
    };
    assert!(matches!(
        codec.encode(request.into(), &mut output),
        Err(ProtocolError::BodyTooLarge { limit: 32 })
    ));
    assert_eq!(&output[..], b"sentinel");
}

#[test]
fn reused_encoder_preserves_frames_after_growth_and_rejected_messages() {
    let mut encoder = LspCodec::new(FrameLimits::new(64, 8192).unwrap());
    let mut decoder = LspCodec::default();
    let mut output = BytesMut::new();
    for (id, repeats) in [0, 128, 4096, 1, 160, 8192, 0].into_iter().enumerate() {
        output.clear();
        output.extend_from_slice(b"sentinel");
        let params = json!({"text": "\tДвигатель😀\\\"\n".repeat(repeats)});
        let request = Request {
            id: (id as i32).into(),
            method: "textDocument/test".into(),
            params: params.clone(),
        };
        let result = encoder.encode(request.into(), &mut output);
        if repeats >= 4096 {
            assert!(matches!(
                result,
                Err(ProtocolError::BodyTooLarge { limit: 8192 })
            ));
            assert_eq!(&output[..], b"sentinel");
        } else {
            result.unwrap();
            assert_eq!(&output.split_to(8)[..], b"sentinel");
            let Some(Message::Request(decoded)) = decoder.decode(&mut output).unwrap() else {
                panic!("expected a complete request");
            };
            assert_eq!(decoded.id, RequestId::from(id as i32));
            assert_eq!(decoded.params, params);
            assert!(output.is_empty());
        }
    }
}

#[test]
fn header_search_respects_exact_limit_and_ignores_body_delimiters() {
    let encoded = frame(json!({"jsonrpc":"2.0","id":1,"result":"\r\n\r\n"}));
    let boundary = encoded
        .windows(4)
        .position(|bytes| bytes == b"\r\n\r\n")
        .unwrap()
        + 4;
    let mut exact = LspCodec::new(FrameLimits::new(boundary, 1024).unwrap());
    assert!(matches!(
        exact.decode(&mut encoded.clone()),
        Ok(Some(Message::Response(_)))
    ));
    let mut too_small = LspCodec::new(FrameLimits::new(boundary - 1, 1024).unwrap());
    let mut partial = BytesMut::from(&encoded[..boundary - 1]);
    assert!(too_small.decode(&mut partial).unwrap().is_none());
    partial.extend_from_slice(&encoded[boundary - 1..]);
    assert!(matches!(
        too_small.decode(&mut partial),
        Err(ProtocolError::HeaderTooLarge { .. })
    ));
}

fn book<T>(generation: u64, limit: usize) -> RequestBook<T> {
    RequestBook::new(
        AnalyzerGeneration(generation),
        NonZeroUsize::new(limit).unwrap(),
        NonZeroUsize::new(limit).unwrap(),
    )
}

#[test]
fn incoming_and_outgoing_with_numeric_zero_or_string_zero_never_collide() {
    let now = Instant::now();
    let generation = AnalyzerGeneration(7);
    let mut book = book(7, 2);
    let (key, request) = book
        .register(
            "clientRequest".into(),
            Value::Null,
            now + Duration::from_secs(5),
            "outgoing",
        )
        .unwrap();
    assert_eq!(request.id, RequestId::from(0));
    book.accept_incoming(generation, 0.into()).unwrap();
    book.accept_incoming(generation, "0".to_owned().into())
        .unwrap();
    assert_eq!(book.incoming_count(), 2);
    let completed = book
        .complete(generation, Response::new_ok(request.id, "result"), now)
        .unwrap();
    assert_eq!(completed.data, "outgoing");
    assert!(matches!(completed.outcome, RequestOutcome::Reply(Ok(_))));
    assert!(book.cancel(&key).is_none());
    assert!(book.finish_incoming(generation, &0.into()));
    assert_eq!(book.incoming_count(), 1);
    let reply = book
        .cancel_incoming(generation, "0".to_owned().into())
        .unwrap();
    assert_eq!(reply.id, RequestId::from("0".to_owned()));
    assert!(reply.response_result.is_err());
    assert_eq!(book.incoming_count(), 0);
}

#[test]
fn deadlines_cancellation_late_replies_and_next_request_remain_isolated() {
    let now = Instant::now();
    let generation = AnalyzerGeneration(1);
    let mut book = book(1, 1);
    let (old_key, _) = book.register("old".into(), Value::Null, now, 10).unwrap();
    let expired = book.expire(now);
    assert_eq!(expired.len(), 1);
    assert!(matches!(expired[0].outcome, RequestOutcome::TimedOut));
    assert_eq!(
        expired[0].cancellation_notification().unwrap().params,
        json!({"id":0})
    );
    let (new_key, _) = book
        .register("new".into(), Value::Null, now + Duration::from_secs(5), 20)
        .unwrap();
    assert_ne!(old_key.id, new_key.id);
    assert!(
        book.complete(generation, Response::new_ok(old_key.id.clone(), 42), now)
            .is_none()
    );
    assert!(book.cancel(&old_key).is_none());
    assert_eq!(book.pending_count(), 1);
    let cancelled = book.cancel(&new_key).unwrap();
    assert_eq!(cancelled.data, 20);
    assert!(matches!(cancelled.outcome, RequestOutcome::Cancelled));
    assert!(
        book.complete(generation, Response::new_ok(new_key.id, 42), now)
            .is_none()
    );
    assert_eq!(book.pending_count(), 0);
}

#[test]
fn previous_generation_cannot_finish_or_cancel_new_numeric_zero() {
    let now = Instant::now();
    let mut old = book(5, 1);
    let (old_key, _) = old
        .register("old".into(), Value::Null, now + Duration::from_secs(1), ())
        .unwrap();
    let mut new = book(6, 1);
    let (_, request) = new
        .register("new".into(), Value::Null, now + Duration::from_secs(1), ())
        .unwrap();
    assert_eq!(request.id, old_key.id);
    assert!(new.cancel(&old_key).is_none());
    assert!(
        new.complete(AnalyzerGeneration(5), Response::new_ok(request.id, 0), now)
            .is_none()
    );
    assert_eq!(new.pending_count(), 1);
}

#[test]
fn bounded_admission_duplicates_and_close_are_explicit() {
    let now = Instant::now();
    let mut book = book(1, 1);
    book.register("first".into(), Value::Null, now + Duration::from_secs(1), 1)
        .unwrap();
    assert_eq!(
        book.register("second".into(), Value::Null, now, 2)
            .unwrap_err()
            .reason,
        AdmissionError::Capacity
    );
    book.accept_incoming(AnalyzerGeneration(1), 0.into())
        .unwrap();
    assert_eq!(
        book.accept_incoming(AnalyzerGeneration(1), 0.into())
            .unwrap_err(),
        AdmissionError::DuplicateIncomingId
    );
    assert_eq!(
        book.accept_incoming(AnalyzerGeneration(1), 1.into())
            .unwrap_err(),
        AdmissionError::Capacity
    );
    assert_eq!(
        book.accept_incoming(AnalyzerGeneration(0), 0.into())
            .unwrap_err(),
        AdmissionError::StaleGeneration
    );
    let completed = book.close();
    assert_eq!(completed.len(), 1);
    assert!(matches!(completed[0].outcome, RequestOutcome::Closed));
    assert_eq!(book.pending_count(), 0);
    assert_eq!(book.incoming_count(), 0);
    assert_eq!(
        book.register("again".into(), Value::Null, now, 3)
            .unwrap_err()
            .reason,
        AdmissionError::Closed
    );
    assert!(book.close().is_empty());
}

#[test]
fn response_at_deadline_is_timeout_even_before_expiry_poll() {
    let now = Instant::now();
    let mut book = book(1, 1);
    let (_, request) = book.register("query".into(), Value::Null, now, ()).unwrap();
    let completed = book
        .complete(AnalyzerGeneration(1), Response::new_ok(request.id, 0), now)
        .unwrap();
    assert!(matches!(completed.outcome, RequestOutcome::TimedOut));
    assert_eq!(book.pending_count(), 0);
}

#[test]
fn lsp_positions_cross_the_core_boundary_without_byte_or_scalar_narrowing() {
    let positions = SourcePositions::new("А😀\r\nZ");
    assert_eq!(positions.byte_offset(lsp_types::Position::new(0, 3)), Ok(6));
    assert_eq!(positions.position(8), Ok(lsp_types::Position::new(1, 0)));
    assert_eq!(
        positions.byte_offset(lsp_types::Position::new(0, 2)),
        Err(PositionError::SplitCharacter)
    );
}
