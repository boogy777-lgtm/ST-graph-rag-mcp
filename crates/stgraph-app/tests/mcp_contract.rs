use std::time::Duration;

use rmcp::{
    ErrorData, RoleServer, ServerHandler, Service, ServiceExt,
    model::{
        CallToolRequestParams, CallToolResponse, Implementation, ServerCapabilities, ServerConfig,
    },
    service::RequestContext,
};
use serde_json::{Value, json};
use stgraph_app::{
    application::Application,
    mcp::{
        McpServer,
        compat::{CompatService, LegacyResources, ResourceDescription, TemplateDescription},
        presentation, report_progress,
        wire::LegacyTransport,
    },
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, ReadHalf, WriteHalf},
    task::JoinHandle,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

const DEADLINE: Duration = Duration::from_secs(5);
const PROTOCOL: &str = include_str!("../../../test/fixtures/rust-migration/protocol.json");
const RESOURCES: &str = include_str!("../../../test/fixtures/rust-migration/resources-list.json");

struct Wire {
    read: BufReader<ReadHalf<DuplexStream>>,
    write: WriteHalf<DuplexStream>,
    stop: CancellationToken,
    server: JoinHandle<()>,
}

impl Wire {
    async fn start<S: Service<RoleServer> + 'static>(service: S, version: &str) -> Self {
        let (client_io, server_io) = tokio::io::duplex(16 * 1024);
        let (read, write) = tokio::io::split(server_io);
        let stop = CancellationToken::new();
        let server_stop = stop.clone();
        let server = tokio::spawn(async move {
            let running = service
                .serve_with_ct(LegacyTransport::new(read, write), server_stop)
                .await
                .expect("SDK initialization must finish");
            running.waiting().await.expect("SDK server must shut down");
        });
        let (read, write) = tokio::io::split(client_io);
        let mut wire = Self {
            read: BufReader::new(read),
            write,
            stop,
            server,
        };
        wire.send(json!({
            "jsonrpc":"2.0", "id":"initialize", "method":"initialize",
            "params": {"protocolVersion":version,"capabilities":{},"clientInfo":{"name":"r1-sdk-contract","version":"1"}}
        })).await;
        let initialized = wire.receive().await;
        assert_eq!(initialized["id"], "initialize");
        assert_eq!(initialized["result"]["protocolVersion"], version);
        wire.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
            .await;
        wire
    }

    async fn send(&mut self, value: Value) {
        let mut bytes = serde_json::to_vec(&value).expect("test request is JSON");
        bytes.push(b'\n');
        timeout(DEADLINE, self.write.write_all(&bytes))
            .await
            .expect("request write deadline")
            .expect("request write");
    }

    async fn receive(&mut self) -> Value {
        let mut line = String::new();
        let read = timeout(DEADLINE, self.read.read_line(&mut line))
            .await
            .expect("response deadline")
            .expect("response read");
        assert!(read > 0, "unexpected server EOF");
        serde_json::from_str(&line).expect("stdout contains only JSON-RPC")
    }

    async fn exchange(&mut self, request: Value) -> Value {
        self.send(request).await;
        self.receive().await
    }

    async fn finish(mut self) {
        self.write
            .shutdown()
            .await
            .expect("close client write half");
        let joined = timeout(DEADLINE, &mut self.server).await;
        if joined.is_err() {
            self.stop.cancel();
            timeout(DEADLINE, &mut self.server)
                .await
                .expect("cancelled server must finish")
                .expect("cancelled server task");
            panic!("SDK server did not finish on client EOF");
        }
        joined.expect("checked timeout").expect("server task");
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

fn baseline(id: &str) -> Value {
    serde_json::from_str::<Vec<Value>>(PROTOCOL)
        .expect("baseline corpus")
        .into_iter()
        .find(|entry| entry["id"] == id)
        .unwrap_or_else(|| panic!("missing baseline case {id}"))
}

fn request_from(entry: &Value) -> Value {
    let mut request = json!({"jsonrpc":"2.0","id":entry["id"],"method":entry["method"]});
    if let Some(params) = entry.get("params") {
        request["params"] = params.clone();
    }
    request
}

#[tokio::test]
async fn sdk_keeps_nonempty_legacy_resource_templates_in_the_same_list_result() {
    let directory = tempfile::tempdir().expect("workspace");
    let app = Application::new(directory.path().to_owned());
    let expected: Value = serde_json::from_str(RESOURCES).expect("resource baseline");
    let text = |value: &Value, key: &str| value[key].as_str().expect("catalog text").to_owned();
    let catalog = LegacyResources {
        resources: expected["resources"]
            .as_array()
            .expect("resources")
            .iter()
            .map(|value| ResourceDescription {
                uri: text(value, "uri"),
                name: text(value, "name"),
                description: text(value, "description"),
                mime_type: text(value, "mimeType"),
            })
            .collect(),
        resource_templates: expected["resourceTemplates"]
            .as_array()
            .expect("resource templates")
            .iter()
            .map(|value| TemplateDescription {
                uri_template: text(value, "uriTemplate"),
                name: text(value, "name"),
                description: text(value, "description"),
                mime_type: text(value, "mimeType"),
            })
            .collect(),
    };
    assert_eq!(catalog.resource_templates.len(), 3);
    let service = CompatService::new(McpServer::new(app.clone(), false), catalog);
    let mut wire = Wire::start(service, "2024-11-05").await;
    let actual = wire
        .exchange(json!({"jsonrpc":"2.0","id":1,"method":"resources/list"}))
        .await;
    assert_eq!(actual, json!({"jsonrpc":"2.0","id":1,"result":expected}));
    wire.finish().await;
    app.shutdown().await.expect("workspace shutdown");
}

struct ProgressProbe;

impl ServerHandler for ProgressProbe {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("progress-probe", "1"))
    }

    async fn call_tool(
        &self,
        _: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        report_progress(
            &context,
            2.0,
            Some(3.0),
            Some("indexing: Fixture.st".into()),
        )
        .await
        .map_err(|error| ErrorData::internal_error(error.to_string(), None))?;
        Ok(presentation::tool_result(json!({"ok":true}), false).into())
    }
}

#[tokio::test]
async fn sdk_preserves_progress_zero_and_string_and_omits_progress_without_token() {
    let service = CompatService::new(
        ProgressProbe,
        LegacyResources {
            resources: Vec::new(),
            resource_templates: Vec::new(),
        },
    );
    let mut wire = Wire::start(service, "2024-11-05").await;
    for (index, token) in [Some(json!(0)), Some(json!("session-progress")), None]
        .into_iter()
        .enumerate()
    {
        let id = format!("progress-{index}");
        let mut params = json!({"name":"probe","arguments":{}});
        if let Some(token) = &token {
            params["_meta"] = json!({"progressToken":token});
        }
        wire.send(json!({"jsonrpc":"2.0","id":id,"method":"tools/call","params":params}))
            .await;
        let mut notifications = Vec::new();
        loop {
            let message = wire.receive().await;
            if message.get("id") == Some(&json!(id)) {
                assert_eq!(
                    message,
                    json!({"jsonrpc":"2.0","id":id,"result":{"content":[{"type":"text","text":"{\"ok\":true}"}]}})
                );
                break;
            }
            notifications.push(message);
        }
        let barrier_id = format!("barrier-{index}");
        wire.send(json!({"jsonrpc":"2.0","id":barrier_id,"method":"ping"}))
            .await;
        loop {
            let message = wire.receive().await;
            if message.get("id") == Some(&json!(barrier_id)) {
                assert_eq!(message["result"], json!({}));
                break;
            }
            notifications.push(message);
        }
        match token {
            Some(token) => {
                assert_eq!(notifications.len(), 1);
                assert_eq!(
                    notifications[0],
                    json!({"jsonrpc":"2.0","method":"notifications/progress","params":{"progressToken":token,"progress":2.0,"total":3.0,"message":"indexing: Fixture.st"}})
                );
            }
            None => assert!(
                notifications.is_empty(),
                "no token must produce no progress: {notifications:?}"
            ),
        }
    }
    wire.finish().await;
}

#[tokio::test]
async fn real_handler_keeps_legacy_result_envelope_on_old_and_current_protocols() {
    for version in ["2024-11-05", "2025-11-25"] {
        let directory = tempfile::tempdir().expect("workspace");
        let app = Application::new(directory.path().to_owned());
        let mut wire = Wire::start(McpServer::new(app.clone(), false).service(), version).await;
        let entry = baseline("version");
        let mut expected = entry["response"].clone();
        let mut payload: Value = serde_json::from_str(
            expected["result"]["content"][0]["text"]
                .as_str()
                .expect("inner JSON"),
        )
        .expect("version payload");
        payload["features"]
            .as_array_mut()
            .expect("features")
            .retain(|name| {
                matches!(
                    name.as_str(),
                    Some("references" | "call_hierarchy" | "get_version" | "reset_graph")
                )
            });
        expected["result"]["content"][0]["text"] = json!(payload.to_string());
        let actual = wire.exchange(request_from(&entry)).await;
        assert_eq!(actual, expected);
        assert_eq!(actual["result"].as_object().expect("result").len(), 1);
        assert!(actual["result"].get("structuredContent").is_none());
        assert!(actual["result"].get("type").is_none());
        assert!(actual["result"].get("isError").is_none());
        wire.finish().await;
        app.shutdown().await.expect("workspace shutdown");
    }
}

#[tokio::test]
async fn legacy_transport_distinguishes_omitted_and_malformed_arguments_and_recovers() {
    let directory = tempfile::tempdir().expect("workspace");
    let app = Application::new(directory.path().to_owned());
    let mut wire = Wire::start(McpServer::new(app.clone(), false).service(), "2024-11-05").await;
    for id in [
        "reset_graph-arguments-null",
        "reset_graph-arguments-string",
        "reset_graph-arguments-array",
        "reset_graph-arguments-omitted",
        "unknown-method",
    ] {
        let entry = baseline(id);
        let actual = wire.exchange(request_from(&entry)).await;
        assert_eq!(actual, entry["response"], "baseline wire case {id}");
    }
    let actual = wire.exchange(json!({"jsonrpc":"2.0","id":"after-errors","method":"tools/call","params":{"name":"references","arguments":{"entityName":"Missing"}}})).await;
    assert_eq!(
        actual,
        json!({"jsonrpc":"2.0","id":"after-errors","result":{"content":[{"type":"text","text":"{\"entityName\":\"Missing\",\"referenceCount\":0,\"references\":[]}"}]}})
    );
    wire.finish().await;
    app.shutdown().await.expect("workspace shutdown");
    let database = directory.path().join(".code-graph-rag/st-graph.db");
    let renamed = directory.path().join("closed.db");
    std::fs::rename(database, renamed).expect("real handler released SQLite file");
}
