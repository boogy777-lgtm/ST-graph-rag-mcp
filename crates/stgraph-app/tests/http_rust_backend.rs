use std::{path::Path, time::Duration};

use stgraph_app::{
    application::Application,
    http::HttpServer,
    store::{FilePublication, FileRow, PouRow},
    telemetry::{EventDraft, Telemetry},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpSocket, TcpStream},
};
use tokio_util::sync::CancellationToken;

async fn request(port: u16, method: &str, path: &str, body: &str) -> (String, serde_json::Value) {
    tokio::time::timeout(Duration::from_secs(5),async{
        let mut connection=TcpStream::connect((std::net::Ipv4Addr::LOCALHOST,port)).await.unwrap();
        connection.write_all(format!("{method} {path} HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
        let mut bytes=Vec::new();connection.read_to_end(&mut bytes).await.unwrap();
        let response=String::from_utf8(bytes).unwrap();
        let (headers,body)=response.split_once("\r\n\r\n").unwrap();
        (headers.to_owned(),serde_json::from_str(body).unwrap())
    }).await.unwrap()
}

async fn seed(application: &Application, root: &Path, id: &str, name: &str, kind: &str) {
    let token = CancellationToken::new();
    let (_, workspace) = application
        .capture(Some(root.to_str().unwrap()), &token)
        .await
        .unwrap();
    let path = root.join("main.st").to_string_lossy().into_owned();
    workspace
        .db()
        .publish_file(
            FilePublication {
                file: FileRow {
                    path: path.clone(),
                    hash: "indexed".to_owned(),
                    index_version: 1,
                    ..FileRow::default()
                },
                pous: vec![PouRow {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    pou_type: kind.to_owned(),
                    file_path: path,
                    start_line: 1,
                    ..PouRow::default()
                }],
                ..FilePublication::default()
            },
            token,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn http_analytics_capture_explicit_workspace_and_actions_use_application_errors() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    let app = Application::new(first.clone());
    seed(&app, &first, "a", "First", "PROGRAM").await;
    seed(&app, &second, "b", "Second", "FUNCTION_BLOCK").await;
    let server =
        HttpServer::start_with_app(directory.path().join("discovery/ui.port"), app.clone())
            .await
            .unwrap();
    let (_, first_graph) = request(server.port, "GET", "/api/graph/snapshot", "").await;
    assert_eq!(first_graph["nodes"][0]["id"], "a");
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("directory", second.to_str().unwrap())
        .finish();
    let (_, second_graph) = request(
        server.port,
        "GET",
        &format!("/api/graph/snapshot?{query}"),
        "",
    )
    .await;
    assert_eq!(second_graph["nodes"][0]["id"], "b");
    assert_eq!(second_graph["nodes"][0]["type"], "functionBlock");
    let (_, health) = request(
        server.port,
        "GET",
        &format!("/api/analytics/health?{query}"),
        "",
    )
    .await;
    assert_eq!(health["fbCount"], 1);
    assert_eq!(health["prgCount"], 0);
    assert_eq!(health["isolatedNodes"], 1);
    let (headers, error) = request(
        server.port,
        "POST",
        "/api/actions/index",
        "{\"mode\":\"invalid\"}",
    )
    .await;
    assert!(headers.starts_with("HTTP/1.1 500"));
    assert_eq!(error["error"], "Unsupported indexing mode");
    server.shutdown().await.unwrap();
    app.shutdown().await.unwrap();
}

async fn websocket(port: u16) -> TcpStream {
    websocket_with_receive_buffer(port, None).await
}

async fn websocket_with_receive_buffer(port: u16, bytes: Option<u32>) -> TcpStream {
    let socket = TcpSocket::new_v4().unwrap();
    if let Some(bytes) = bytes {
        socket.set_recv_buffer_size(bytes).unwrap();
    }
    let mut connection = socket
        .connect((std::net::Ipv4Addr::LOCALHOST, port).into())
        .await
        .unwrap();
    connection.write_all(b"GET /ws HTTP/1.1\r\nHost: localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").await.unwrap();
    let mut header = Vec::new();
    loop {
        header.push(connection.read_u8().await.unwrap());
        if header.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    assert!(
        String::from_utf8(header)
            .unwrap()
            .starts_with("HTTP/1.1 101")
    );
    connection
}

async fn read_frame(connection: &mut TcpStream) -> serde_json::Value {
    let (opcode, payload) = read_wire_frame(connection).await;
    assert_eq!(opcode, 1);
    serde_json::from_slice(&payload).unwrap()
}

async fn read_wire_frame(connection: &mut TcpStream) -> (u8, Vec<u8>) {
    tokio::time::timeout(Duration::from_secs(5), async {
        let first = connection.read_u8().await.unwrap();
        let second = connection.read_u8().await.unwrap();
        assert_eq!(first & 0xf0, 0x80);
        assert_eq!(second & 0x80, 0);
        let length = match second & 0x7f {
            126 => u64::from(connection.read_u16().await.unwrap()),
            127 => connection.read_u64().await.unwrap(),
            length => u64::from(length),
        };
        assert!(length <= stgraph_app::telemetry::MESSAGE_BYTES as u64);
        let mut payload = vec![0; length as usize];
        connection.read_exact(&mut payload).await.unwrap();
        (first & 0xf, payload)
    })
    .await
    .unwrap()
}

async fn send_frame(connection: &mut TcpStream, value: &serde_json::Value) {
    let payload = serde_json::to_vec(value).unwrap();
    let mut frame = vec![0x81];
    if payload.len() < 126 {
        frame.push(0x80 | payload.len() as u8);
    } else {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    }
    let mask = [1, 2, 3, 4];
    frame.extend_from_slice(&mask);
    frame.extend(
        payload
            .into_iter()
            .enumerate()
            .map(|(index, byte)| byte ^ mask[index % 4]),
    );
    connection.write_all(&frame).await.unwrap();
}

#[tokio::test]
async fn real_websocket_announces_rust_runtime_and_resets_foreign_replay_cursor() {
    let directory = tempfile::tempdir().unwrap();
    let bus = Telemetry::new().unwrap();
    let app = Application::new(directory.path().to_path_buf()).with_telemetry(bus.clone());
    let server = HttpServer::start_with_app(directory.path().join("ui.port"), app.clone())
        .await
        .unwrap();
    let mut socket = websocket(server.port).await;
    let reset = read_frame(&mut socket).await;
    assert_eq!(reset["type"], "telemetry_reset");
    assert_eq!(reset["streamId"], bus.stream_id());
    let events = read_frame(&mut socket).await;
    assert_eq!(events["type"], "events");
    assert_eq!(events["schemaVersion"], 2);
    let startup = events["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["kind"] == "server_started")
        .unwrap();
    assert_eq!(startup["runtime"]["kind"], "rust");
    assert!(startup.get("bunVersion").is_none());
    let (_, health) = request(server.port, "GET", "/healthz", "").await;
    assert_eq!(health["clients"], 1);
    send_frame(&mut socket,&serde_json::json!({"type":"replay","streamId":"00000000000000000000000000000000","sinceId":90000})).await;
    let mut saw_reset = false;
    for _ in 0..5 {
        let message = read_frame(&mut socket).await;
        if message["type"] == "telemetry_reset" {
            saw_reset = true;
            continue;
        }
        if saw_reset && message["type"] == "events" {
            assert!(
                message["events"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|event| event["id"] == 1)
            );
            break;
        }
    }
    assert!(saw_reset);
    drop(socket);
    server.shutdown().await.unwrap();
    app.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn real_slow_websocket_closes_1013_without_blocking_producer_and_replays_with_gap() {
    const EVENT_PAYLOAD: usize = 60 * 1024;
    const EVENTS_PER_BURST: usize = 16;
    const MAX_BURSTS: usize = 32;
    const MARKER: &str = "slow-client-recovery-marker";

    let directory = tempfile::tempdir().unwrap();
    let bus = Telemetry::new().unwrap();
    let app = Application::new(directory.path().to_path_buf()).with_telemetry(bus.clone());
    let server = HttpServer::start_with_app(directory.path().join("ui.port"), app.clone())
        .await
        .unwrap();
    let mut slow = websocket_with_receive_buffer(server.port, Some(128 * 1024)).await;
    assert_eq!(read_frame(&mut slow).await["type"], "telemetry_reset");
    let initial = read_frame(&mut slow).await;
    assert_eq!(initial["type"], "events");
    let cursor = initial["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|event| event["id"].as_u64().unwrap())
        .max()
        .unwrap();
    assert_eq!(bus.client_count(), 1);

    let producer_bus = bus.clone();
    let producer = tokio::spawn(async move {
        let payload = "x".repeat(EVENT_PAYLOAD);
        let mut published = 0;
        for burst in 0..MAX_BURSTS {
            for event in 0..EVENTS_PER_BURST {
                producer_bus.publish(EventDraft::ToolStarted {
                    call_id: format!("slow-{burst}-{event}"),
                    tool: "backpressure-probe".to_owned(),
                    args_preview: payload.clone(),
                });
                published += 1;
                if producer_bus.client_count() == 0 {
                    return published;
                }
            }
            let until = tokio::time::Instant::now() + Duration::from_millis(120);
            loop {
                if producer_bus.client_count() == 0 {
                    return published;
                }
                if tokio::time::Instant::now() >= until {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
        panic!("bounded burst did not disconnect the non-reading TCP client");
    });
    let published = tokio::time::timeout(Duration::from_secs(15), producer)
        .await
        .expect("producer must finish while the client performs no socket reads")
        .unwrap();
    assert!(published > EVENTS_PER_BURST);
    assert!(published <= MAX_BURSTS * EVENTS_PER_BURST);
    assert_eq!(bus.client_count(), 0);

    let close = tokio::time::timeout(Duration::from_secs(10), async {
        for _ in 0..MAX_BURSTS * 2 {
            let (opcode, payload) = read_wire_frame(&mut slow).await;
            match opcode {
                1 => {
                    let message: serde_json::Value = serde_json::from_slice(&payload).unwrap();
                    assert!(matches!(
                        message["type"].as_str(),
                        Some("events" | "telemetry_gap")
                    ));
                }
                8 => return payload,
                other => panic!("unexpected WebSocket opcode {other}"),
            }
        }
        panic!("bounded wire drain did not observe a close frame");
    })
    .await
    .unwrap();
    assert!(close.len() >= 2);
    assert_eq!(u16::from_be_bytes([close[0], close[1]]), 1013);
    assert_eq!(
        std::str::from_utf8(&close[2..]).unwrap(),
        "telemetry_backpressure"
    );
    drop(slow);

    for event in 0..128 {
        bus.publish(EventDraft::ToolStarted {
            call_id: format!("retained-{event}"),
            tool: "backpressure-recovery".to_owned(),
            args_preview: "r".repeat(EVENT_PAYLOAD),
        });
    }
    bus.publish(EventDraft::ToolCompleted {
        call_id: MARKER.to_owned(),
        tool: "backpressure-recovery".to_owned(),
        duration_ms: 0,
        ok: true,
    });

    let mut recovered = websocket(server.port).await;
    let reset = read_frame(&mut recovered).await;
    assert_eq!(reset["type"], "telemetry_reset");
    assert_eq!(reset["streamId"], bus.stream_id());
    let marker_id = tokio::time::timeout(Duration::from_secs(10), async {
        let mut saw_gap = false;
        for _ in 0..16 {
            let message = read_frame(&mut recovered).await;
            assert_eq!(message["streamId"], bus.stream_id());
            if message["type"] == "telemetry_gap" {
                assert_eq!(message["reason"], "replay_overflow");
                saw_gap = true;
            } else {
                assert_eq!(message["type"], "events");
                for event in message["events"].as_array().unwrap() {
                    if event["callId"] == MARKER {
                        assert!(saw_gap);
                        assert_eq!(event["ok"], true);
                        return event["id"].as_u64().unwrap();
                    }
                }
            }
        }
        panic!("reconnect did not replay the retained completion marker");
    })
    .await
    .unwrap();

    send_frame(
        &mut recovered,
        &serde_json::json!({"type":"replay","streamId":bus.stream_id(),"sinceId":cursor}),
    )
    .await;
    tokio::time::timeout(Duration::from_secs(10), async {
        let mut expected = None;
        for _ in 0..16 {
            let message = read_frame(&mut recovered).await;
            assert_eq!(message["streamId"], bus.stream_id());
            assert_eq!(message["schemaVersion"], 2);
            assert_ne!(message["type"], "telemetry_reset");
            if message["type"] == "telemetry_gap" {
                assert!(expected.is_none());
                assert_eq!(message["reason"], "replay_overflow");
                assert_eq!(message["firstDroppedId"], cursor + 1);
                let last = message["lastDroppedId"].as_u64().unwrap();
                assert!(last > cursor);
                assert_eq!(message["oldestAvailableId"], last + 1);
                assert!(message["newestAvailableId"].as_u64().unwrap() >= marker_id);
                expected = Some(last + 1);
            } else {
                assert_eq!(message["type"], "events");
                if let Some(next) = expected.as_mut() {
                    for event in message["events"].as_array().unwrap() {
                        assert_eq!(event["id"], *next);
                        *next += 1;
                        if event["callId"] == MARKER {
                            assert_eq!(event["id"], marker_id);
                            return;
                        }
                    }
                }
            }
        }
        panic!("same-stream cursor replay did not recover a contiguous retained suffix");
    })
    .await
    .unwrap();
    drop(recovered);
    server.shutdown().await.unwrap();
    app.shutdown().await.unwrap();
}

#[tokio::test]
async fn http_analytics_preserve_aggregate_fields_top_ten_and_tied_target_order() {
    let directory = tempfile::tempdir().unwrap();
    let app = Application::new(directory.path().to_path_buf());
    app.capture(None, &CancellationToken::new()).await.unwrap();
    let db =
        rusqlite::Connection::open(directory.path().join(".code-graph-rag/st-graph.db")).unwrap();
    db.execute_batch(
        "INSERT INTO st_pous(id,name,pou_type,file_path,start_line,created_at,updated_at) VALUES
            ('root','Main','PROGRAM','/w/main.st',1,1,1),
            ('isolated','Isolated','METHOD','/w/isolated.st',1,1,1);
         INSERT INTO st_types(id,name,type_kind,file_path,start_line,created_at)
            VALUES('unused-type','Unused','STRUCT','/w/type.st',1,1);",
    )
    .unwrap();
    for index in 0..12 {
        let id = format!("t{index:02}");
        let name = format!("Target{index:02}");
        db.execute(
            "INSERT INTO st_pous(id,name,pou_type,file_path,start_line,created_at,updated_at)
                VALUES(?1,?2,'FUNCTION_BLOCK','/w/targets.st',1,1,1)",
            rusqlite::params![id, name],
        )
        .unwrap();
        db.execute(
            "INSERT INTO st_relationships(id,from_id,to_id,type,file_path)
                VALUES(?1,'root',?1,'CALLS','/w/main.st')",
            [&id],
        )
        .unwrap();
    }
    db.execute(
        "INSERT INTO st_relationships(id,from_id,to_id,type,file_path)
            VALUES('extra','root','t11','USES_TYPE','/w/main.st')",
        [],
    )
    .unwrap();
    db.close().unwrap();
    let server = HttpServer::start_with_app(directory.path().join("ui.port"), app.clone())
        .await
        .unwrap();
    let (headers, health) = request(server.port, "GET", "/api/analytics/health", "").await;
    assert!(headers.starts_with("HTTP/1.1 200"));
    assert!(
        headers
            .to_ascii_lowercase()
            .contains("access-control-allow-origin: *")
    );
    assert_eq!(
        health,
        serde_json::json!({"score":93,"fbCount":12,"prgCount":1,"totalNodes":14,"isolatedNodes":1})
    );
    let (_, hotspots) = request(server.port, "GET", "/api/analytics/hotspots", "").await;
    let mut expected = vec![serde_json::json!({"name":"t11","dependents_count":2})];
    expected.extend(
        (0..9).map(|index| serde_json::json!({"name":format!("t{index:02}"),"dependents_count":1})),
    );
    assert_eq!(hotspots, serde_json::json!(expected));
    server.shutdown().await.unwrap();
    app.shutdown().await.unwrap();
}

#[tokio::test]
async fn shutdown_closes_every_open_websocket_before_returning() {
    let directory = tempfile::tempdir().unwrap();
    let bus = Telemetry::new().unwrap();
    let app = Application::new(directory.path().to_path_buf()).with_telemetry(bus.clone());
    let server = HttpServer::start_with_app(directory.path().join("ui.port"), app.clone())
        .await
        .unwrap();
    let mut connections = Vec::new();
    for _ in 0..4 {
        let mut connection = websocket(server.port).await;
        assert_eq!(read_frame(&mut connection).await["type"], "telemetry_reset");
        connections.push(connection);
    }
    assert_eq!(bus.client_count(), connections.len());
    server.shutdown().await.unwrap();
    assert_eq!(bus.client_count(), 0);
    assert!(!directory.path().join("ui.port").exists());
    for mut connection in connections {
        let mut bytes = Vec::new();
        tokio::time::timeout(Duration::from_secs(1), connection.read_to_end(&mut bytes))
            .await
            .expect("shutdown must already have released every socket")
            .unwrap();
        let mut frame = bytes.as_slice();
        let mut close = None;
        while !frame.is_empty() {
            assert!(frame.len() >= 2);
            let opcode = frame[0] & 15;
            let (length, header) = match frame[1] & 127 {
                126 => (
                    u16::from_be_bytes(frame[2..4].try_into().unwrap()) as usize,
                    4,
                ),
                127 => (
                    u64::from_be_bytes(frame[2..10].try_into().unwrap()) as usize,
                    10,
                ),
                length => (length as usize, 2),
            };
            assert_eq!(frame[1] & 128, 0);
            assert!(frame.len() >= header + length);
            if opcode == 8 {
                close = Some(frame[header..header + length].to_vec());
            }
            frame = &frame[header + length..];
        }
        let close = close.expect("graceful shutdown sends a close frame");
        assert_eq!(u16::from_be_bytes(close[..2].try_into().unwrap()), 1001);
        assert_eq!(&close[2..], b"server_shutdown");
    }
    app.shutdown().await.unwrap();
}
