use std::{path::Path, time::Duration};

use stgraph_app::{
    application::Application,
    http::HttpServer,
    store::{FilePublication, FileRow, PouRow},
    telemetry::Telemetry,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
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

async fn websocket(port: u16) -> TcpStream {
    let mut connection = TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port))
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
    tokio::time::timeout(Duration::from_secs(5), async {
        let first = connection.read_u8().await.unwrap();
        let second = connection.read_u8().await.unwrap();
        assert_eq!(first & 0xf, 1);
        assert_eq!(second & 0x80, 0);
        let length = match second & 0x7f {
            126 => u64::from(connection.read_u16().await.unwrap()),
            127 => connection.read_u64().await.unwrap(),
            length => u64::from(length),
        };
        assert!(length <= stgraph_app::telemetry::MESSAGE_BYTES as u64);
        let mut payload = vec![0; length as usize];
        connection.read_exact(&mut payload).await.unwrap();
        serde_json::from_slice(&payload).unwrap()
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
