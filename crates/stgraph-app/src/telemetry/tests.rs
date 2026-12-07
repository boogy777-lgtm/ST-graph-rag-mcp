use super::*;

fn event(index: usize) -> EventDraft {
    EventDraft::ToolStarted {
        call_id: format!("call-{index}"),
        tool: "search".to_owned(),
        args_preview: "test".to_owned(),
    }
}

fn drain(subscription: &Subscription) -> Vec<serde_json::Value> {
    let mut messages = Vec::new();
    while let Some(message) = subscription.try_next_message() {
        assert!(message.len() <= MESSAGE_BYTES);
        messages.push(serde_json::from_str(&message).unwrap());
    }
    messages
}

#[test]
fn replay_is_bounded_by_count_and_chunks_under_message_and_client_budgets() {
    let telemetry = Telemetry::new().unwrap();
    for index in 0..1100 {
        telemetry.publish(event(index));
    }
    {
        let state = telemetry.inner.state.lock().unwrap();
        assert_eq!(state.ring.len(), REPLAY_EVENTS);
        assert!(state.ring_bytes <= REPLAY_BYTES);
        assert_eq!(state.pending.len(), PENDING_EVENTS);
        assert!(state.pending_bytes <= PENDING_BYTES);
    }
    let subscription = telemetry.subscribe().unwrap();
    let messages = drain(&subscription);
    assert_eq!(messages[0]["type"], "telemetry_reset");
    assert_eq!(messages[1]["type"], "telemetry_gap");
    assert_eq!(messages[1]["firstDroppedId"], 1);
    assert_eq!(messages[1]["lastDroppedId"], 100);
    let mut ids = Vec::new();
    for message in messages
        .iter()
        .filter(|message| message["type"] == "events")
    {
        assert_eq!(message["schemaVersion"], 2);
        assert_eq!(message["streamId"], telemetry.stream_id());
        let events = message["events"].as_array().unwrap();
        assert!(events.len() <= CLIENT_EVENTS);
        ids.extend(events.iter().map(|event| event["id"].as_u64().unwrap()));
    }
    assert_eq!(ids, (101..=1100).collect::<Vec<_>>());
    assert!(!subscription.closed().is_cancelled());
}

#[test]
fn byte_limits_apply_before_large_event_allocation_and_report_gaps() {
    let telemetry = Telemetry::new().unwrap();
    let subscription = telemetry.subscribe().unwrap();
    drain(&subscription);
    telemetry.publish(EventDraft::ToolStarted {
        call_id: "huge".to_owned(),
        tool: "search".to_owned(),
        args_preview: "🦀".repeat(1_000_000),
    });
    telemetry.flush();
    let messages = drain(&subscription);
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["type"], "telemetry_gap");
    assert_eq!(messages[0]["reason"], "event_too_large");
    assert_eq!(messages[0]["firstDroppedId"], 1);
    {
        let state = telemetry.inner.state.lock().unwrap();
        assert!(state.ring.is_empty());
        assert!(state.pending.is_empty());
    }
    for index in 0..200 {
        telemetry.publish(EventDraft::ToolStarted {
            call_id: index.to_string(),
            tool: "search".to_owned(),
            args_preview: "x".repeat(60_000),
        });
    }
    let state = telemetry.inner.state.lock().unwrap();
    assert!(state.ring_bytes <= REPLAY_BYTES);
    assert!(state.ring.len() < REPLAY_EVENTS);
    assert!(state.pending_bytes <= PENDING_BYTES);
    assert!(state.pending.len() < PENDING_EVENTS);
    assert!(state.pending_gaps[GapReason::PendingOverflow.index()].is_some());
}

#[test]
fn replay_uses_stream_identity_and_never_filters_against_a_foreign_cursor() {
    let telemetry = Telemetry::new().unwrap();
    for index in 0..4 {
        telemetry.publish(event(index));
    }
    let subscription = telemetry.subscribe().unwrap();
    drain(&subscription);
    subscription.replay(Some("00000000000000000000000000000000"), 9000);
    let foreign = drain(&subscription);
    assert_eq!(foreign[0]["type"], "telemetry_reset");
    assert_eq!(foreign[1]["events"].as_array().unwrap().len(), 4);
    subscription.replay(Some(telemetry.stream_id()), 2);
    let same = drain(&subscription);
    assert_eq!(same.len(), 1);
    assert_eq!(same[0]["type"], "events");
    assert_eq!(same[0]["events"][0]["id"], 3);
    subscription.replay(None, 9000);
    let legacy = drain(&subscription);
    assert_eq!(legacy[0]["type"], "telemetry_reset");
    assert_eq!(legacy[1]["events"][0]["id"], 1);
}

#[test]
fn slow_clients_close_without_backpressuring_publishers_and_clients_are_bounded() {
    let telemetry = Telemetry::new().unwrap();
    let subscription = telemetry.subscribe().unwrap();
    drain(&subscription);
    for index in 0..CLIENT_EVENTS {
        telemetry.publish(event(index));
        telemetry.flush();
    }
    assert!(!subscription.closed().is_cancelled());
    telemetry.publish(event(CLIENT_EVENTS));
    telemetry.flush();
    assert!(subscription.closed().is_cancelled());
    assert_eq!(telemetry.client_count(), 0);
    drop(subscription);
    let mut clients = Vec::new();
    for _ in 0..MAX_CLIENTS {
        clients.push(telemetry.subscribe().unwrap());
    }
    assert!(telemetry.subscribe().is_err());
    clients.pop();
    assert!(telemetry.subscribe().is_ok());
}

#[test]
fn eviction_during_chunked_replay_reports_the_new_loss_before_later_events() {
    let telemetry = Telemetry::new().unwrap();
    for index in 0..1000 {
        telemetry.publish(event(index));
    }
    let subscription = telemetry.subscribe().unwrap();
    let _reset = subscription.try_next_message().unwrap();
    let first: serde_json::Value =
        serde_json::from_str(&subscription.try_next_message().unwrap()).unwrap();
    assert_eq!(first["events"].as_array().unwrap().len(), 256);
    for index in 1000..1800 {
        telemetry.publish(event(index));
    }
    let rest = drain(&subscription);
    assert_eq!(rest[0]["type"], "telemetry_gap");
    assert_eq!(rest[0]["firstDroppedId"], 257);
    assert_eq!(rest[0]["lastDroppedId"], 800);
}

#[test]
fn runtime_is_versioned_and_streams_are_os_random() {
    let first = Telemetry::new().unwrap();
    let second = Telemetry::new().unwrap();
    assert_eq!(first.stream_id().len(), 32);
    assert_ne!(first.stream_id(), second.stream_id());
    assert!(
        first
            .stream_id()
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    );
    first.server_started(61131);
    let subscription = first.subscribe().unwrap();
    let messages = drain(&subscription);
    let event = &messages[1]["events"][0];
    assert_eq!(event["schemaVersion"], 2);
    assert_eq!(event["runtime"]["kind"], "rust");
    assert_eq!(event["uiPort"], 61131);
    assert!(event["ts"].as_u64().unwrap() > 0);
    assert!(event.get("bunVersion").is_none());
    assert!(event["runtime"]["build"]["target"].is_string());
}
