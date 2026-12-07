use std::{
    io::{self, Write},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Router,
    body::{Body, Bytes},
    extract::{
        State,
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
    },
    http::{Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::{any, get},
};
use futures_util::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio::{net::TcpListener, task::JoinHandle};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

use crate::{
    application::{
        Application,
        dashboard::{DashboardData, DashboardQuery},
        requests::{ExportArgs, ExportMode},
        response::Response as AppResponse,
    },
    assets,
    telemetry::{ClientMessage, EventDraft, MESSAGE_BYTES, Subscription, Telemetry},
};

struct OwnedFile {
    path: PathBuf,
    content: Vec<u8>,
    previous: Option<Vec<u8>>,
}

struct PortFiles(Vec<OwnedFile>);

impl PortFiles {
    fn publish(path: PathBuf, port: u16) -> io::Result<Self> {
        let parent = path
            .parent()
            .ok_or_else(|| io::Error::other("Port file has no parent"))?;
        std::fs::create_dir_all(parent)
            .map_err(|error| discovery_error("create directory", parent, error))?;
        let started_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_millis();
        let outputs = [
            (
                path.clone(),
                serde_json::to_vec(
                    &json!({"port":port,"pid":std::process::id(),"startedAt":started_at}),
                )?,
            ),
            (
                parent.join("ui.url.txt"),
                format!("http://127.0.0.1:{port}\n").into_bytes(),
            ),
        ];
        let mut files = Self(Vec::new());
        for (path, content) in outputs {
            let previous = match std::fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(error) if error.kind() == io::ErrorKind::NotFound => None,
                Err(error) => return Err(discovery_error("read", &path, error)),
            };
            publish_file(&path, &content)?;
            files.0.push(OwnedFile {
                path,
                content,
                previous,
            });
        }
        Ok(files)
    }

    fn restore(&mut self) -> io::Result<()> {
        let mut failure = None;
        for file in self.0.drain(..).rev() {
            match std::fs::read(&file.path) {
                Ok(current) if current == file.content => {}
                Ok(_) => continue,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => {
                    failure.get_or_insert(error);
                    continue;
                }
            }
            let result = match file.previous {
                Some(previous) => publish_file(&file.path, &previous),
                None => std::fs::remove_file(&file.path),
            };
            if let Err(error) = result {
                failure.get_or_insert(error);
            }
        }
        failure.map_or(Ok(()), Err)
    }
}

impl Drop for PortFiles {
    fn drop(&mut self) {
        if let Err(error) = self.restore() {
            tracing::warn!(%error, "Port file cleanup failed");
        }
    }
}

fn publish_file(path: &std::path::Path, content: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| io::Error::other("Port file has no parent"))?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)
        .map_err(|error| discovery_error("stage", path, error))?;
    staged
        .write_all(content)
        .map_err(|error| discovery_error("write staged", path, error))?;
    staged
        .as_file()
        .sync_all()
        .map_err(|error| discovery_error("sync staged", path, error))?;
    staged
        .persist(path)
        .map_err(|error| discovery_error("publish", path, error.error))?;
    Ok(())
}

fn discovery_error(operation: &str, path: &std::path::Path, error: io::Error) -> io::Error {
    io::Error::new(
        error.kind(),
        format!(
            "Cannot {operation} discovery file '{}': {error}",
            path.display()
        ),
    )
}

pub struct HttpServer {
    pub port: u16,
    token: CancellationToken,
    task: Option<JoinHandle<io::Result<()>>>,
    files: Option<PortFiles>,
    telemetry_task: Option<JoinHandle<()>>,
    sockets: TaskTracker,
}

impl HttpServer {
    pub async fn start(port_file: PathBuf) -> io::Result<Self> {
        Self::start_with_app(port_file, Application::new(std::env::current_dir()?)).await
    }

    pub async fn start_with_app(port_file: PathBuf, application: Application) -> io::Result<Self> {
        let telemetry = match application.telemetry() {
            Some(bus) => bus,
            None => Telemetry::new()?,
        };
        let application = application.with_telemetry(telemetry.clone());
        let mut bound = None;
        for port in 61131..=61200 {
            match TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port)).await {
                Ok(listener) => {
                    bound = Some(listener);
                    break;
                }
                Err(error) if error.kind() == io::ErrorKind::AddrInUse => {}
                Err(error) => return Err(error),
            }
        }
        let listener = bound.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::AddrInUse,
                "Failed to start telemetry server: all ports from 61131 to 61200 are in use.",
            )
        })?;
        let port = listener.local_addr()?.port();
        let files = tokio::task::spawn_blocking(move || PortFiles::publish(port_file, port))
            .await
            .map_err(io::Error::other)??;
        let token = CancellationToken::new();
        let sockets = TaskTracker::new();
        let stopped = token.clone();
        let telemetry_task = tokio::spawn(telemetry.clone().run(token.clone()));
        let routes = router_with_state(HttpState {
            application: Some(application),
            telemetry: Some(telemetry.clone()),
            stopped: token.clone(),
            sockets: sockets.clone(),
        });
        let task = tokio::spawn(async move {
            axum::serve(listener, routes)
                .with_graceful_shutdown(stopped.cancelled_owned())
                .await
        });
        telemetry.server_started(port);
        Ok(Self {
            port,
            token,
            task: Some(task),
            files: Some(files),
            telemetry_task: Some(telemetry_task),
            sockets,
        })
    }

    pub fn shutdown(mut self) -> impl Future<Output = io::Result<()>> + Send + 'static {
        self.token.cancel();
        self.sockets.close();
        let sockets = self.sockets.clone();
        let mut task = self.task.take().expect("HTTP task owned until shutdown");
        let mut files = self.files.take().expect("Port files owned until shutdown");
        let telemetry_task = self.telemetry_task.take();
        let cleanup = tokio::spawn(async move {
            if let Some(task) = telemetry_task {
                let _ = task.await;
            }
            let (http, websocket) = tokio::join!(
                tokio::time::timeout(Duration::from_secs(5), &mut task),
                tokio::time::timeout(Duration::from_secs(5), sockets.wait()),
            );
            let result = match http {
                Ok(result) => result.map_err(io::Error::other).and_then(|result| result),
                Err(_) => {
                    task.abort();
                    let _ = task.await;
                    Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "HTTP shutdown deadline exceeded",
                    ))
                }
            };
            let websocket = websocket.map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "WebSocket shutdown deadline exceeded",
                )
            });
            let restored = tokio::task::spawn_blocking(move || files.restore())
                .await
                .map_err(io::Error::other)
                .and_then(|result| result);
            if let Err(error) = &result {
                tracing::warn!(%error, "Owned HTTP shutdown failed");
            }
            if let Err(error) = &restored {
                tracing::warn!(%error, "Owned discovery cleanup failed");
            }
            if let Err(error) = &websocket {
                tracing::warn!(%error, "Owned WebSocket shutdown failed");
            }
            result.and(websocket).and(restored)
        });
        async move { cleanup.await.map_err(io::Error::other)? }
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.token.cancel();
        self.sockets.close();
        if let Some(task) = &self.task {
            task.abort();
        }
        if let Some(task) = &self.telemetry_task {
            task.abort();
        }
    }
}

pub fn router() -> Router {
    router_with_state(HttpState {
        application: None,
        telemetry: None,
        stopped: CancellationToken::new(),
        sockets: TaskTracker::new(),
    })
}

#[derive(Clone)]
struct HttpState {
    application: Option<Application>,
    telemetry: Option<Telemetry>,
    stopped: CancellationToken,
    sockets: TaskTracker,
}

fn router_with_state(state: HttpState) -> Router {
    Router::new()
        .route("/ws", get(upgrade))
        .fallback(any(respond))
        .with_state(state)
}

#[derive(Serialize)]
struct ErrorBody {
    error: String,
}

fn error_response(status: StatusCode, error: impl ToString) -> Response {
    json_response(
        status,
        &ErrorBody {
            error: error.to_string(),
        },
    )
}

fn json_response(status: StatusCode, value: &impl Serialize) -> Response {
    match serde_json::to_vec(value) {
        Ok(bytes) => (
            status,
            [
                (header::CONTENT_TYPE, "application/json"),
                (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
            ],
            bytes,
        )
            .into_response(),
        Err(error) => (StatusCode::INTERNAL_SERVER_ERROR, error.to_string()).into_response(),
    }
}

#[derive(Default)]
struct HttpQuery {
    directory: Option<String>,
    vault_path: Option<String>,
}

impl HttpQuery {
    fn parse(uri: &Uri) -> Self {
        let mut query = Self::default();
        for (key, value) in url::form_urlencoded::parse(uri.query().unwrap_or_default().as_bytes())
        {
            match key.as_ref() {
                "directory" | "workspace" => query.directory = Some(value.into_owned()),
                "vaultPath" => query.vault_path = Some(value.into_owned()),
                _ => {}
            }
        }
        query
    }
}

#[derive(Deserialize)]
struct IndexAction {
    mode: Option<String>,
}

#[derive(Serialize)]
struct ActionOk {
    ok: bool,
}

async fn respond(
    State(state): State<HttpState>,
    method: Method,
    uri: Uri,
    body: Bytes,
) -> Response {
    let path = uri.path();
    match (&method, path) {
        (_, "/healthz") => {
            #[derive(Serialize)]
            struct Health {
                ok: bool,
                clients: usize,
            }
            return json_response(
                StatusCode::OK,
                &Health {
                    ok: true,
                    clients: state.telemetry.as_ref().map_or(0, Telemetry::client_count),
                },
            );
        }
        (_, "/api/analytics/hotspots" | "/api/analytics/health" | "/api/graph/snapshot")
        | (&Method::POST, "/api/actions/index" | "/api/actions/obsidian") => {
            let Some(application) = state.application else {
                return error_response(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Application is not configured",
                );
            };
            let query = HttpQuery::parse(&uri);
            let logical = match query
                .directory
                .as_deref()
                .filter(|directory| !directory.is_empty())
            {
                Some(directory) => {
                    let path = PathBuf::from(directory);
                    if path.is_absolute() {
                        path
                    } else {
                        application.root().join(path)
                    }
                }
                None => match application.active_workspace() {
                    Ok(path) => path,
                    Err(error) => return error_response(StatusCode::BAD_REQUEST, error),
                },
            };
            let directory = logical.to_string_lossy().into_owned();
            let token = CancellationToken::new();
            let _guard = token.clone().drop_guard();
            if path == "/api/actions/index" {
                let mode = serde_json::from_slice::<IndexAction>(&body)
                    .ok()
                    .and_then(|action| action.mode)
                    .filter(|mode| !mode.is_empty())
                    .unwrap_or_else(|| "incremental".to_owned());
                return match application
                    .index_action(Some(directory), &mode, token)
                    .await
                {
                    Ok(_) => json_response(StatusCode::OK, &ActionOk { ok: true }),
                    Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, error),
                };
            }
            if path == "/api/actions/obsidian" {
                let vault_path = query.vault_path.unwrap_or_else(|| {
                    logical
                        .join("obsidian-vault")
                        .to_string_lossy()
                        .into_owned()
                });
                let args = ExportArgs {
                    vault_path,
                    mode: ExportMode::Incremental,
                    include_mermaid: true,
                };
                return match application
                    .export_action(Some(directory), args, token)
                    .await
                {
                    Ok(result) => match result.value {
                        AppResponse::Export(stats) => {
                            #[derive(Serialize)]
                            struct ExportOk {
                                ok: bool,
                                #[serde(flatten)]
                                stats: crate::export::ExportStats,
                            }
                            json_response(StatusCode::OK, &ExportOk { ok: true, stats })
                        }
                        _ => error_response(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "Unexpected export response",
                        ),
                    },
                    Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, error),
                };
            }
            let query = match path {
                "/api/analytics/hotspots" => DashboardQuery::Hotspots,
                "/api/analytics/health" => DashboardQuery::Health,
                _ => DashboardQuery::Graph,
            };
            return match application.dashboard(Some(&directory), query, token).await {
                Ok(data) => dashboard_response(data),
                Err(error) => error_response(StatusCode::INTERNAL_SERVER_ERROR, error),
            };
        }
        _ => {}
    }
    let asset_path = if path == "/" { "/index.html" } else { path };
    let asset = assets::lookup(asset_path).or_else(|| {
        assets::is_spa_path(path)
            .then(|| assets::lookup("/index.html"))
            .flatten()
    });
    match asset {
        Some((bytes, mime)) => ([(header::CONTENT_TYPE, mime)], Body::from(bytes)).into_response(),
        None => (StatusCode::NOT_FOUND, "Not found").into_response(),
    }
}

fn dashboard_response(data: DashboardData) -> Response {
    let snapshot = match data {
        DashboardData::Hotspots(rows) => return json_response(StatusCode::OK, &rows),
        DashboardData::Health(health) => return json_response(StatusCode::OK, &health),
        DashboardData::Graph(snapshot) => *snapshot,
    };
    #[derive(Serialize)]
    struct Position {
        x: u8,
        y: u8,
    }
    #[derive(Serialize)]
    struct Data {
        label: String,
        #[serde(rename = "type")]
        node_type: String,
    }
    #[derive(Serialize)]
    struct Node {
        id: String,
        #[serde(rename = "type")]
        node_type: &'static str,
        position: Position,
        data: Data,
    }
    #[derive(Serialize)]
    struct Edge {
        id: String,
        source: String,
        target: String,
        label: String,
    }
    #[derive(Serialize)]
    struct Graph {
        nodes: Vec<Node>,
        edges: Vec<Edge>,
    }
    let nodes = snapshot
        .pous
        .into_iter()
        .map(|pou| Node {
            id: pou.id,
            node_type: if pou.pou_type == "FUNCTION_BLOCK" {
                "functionBlock"
            } else {
                "program"
            },
            position: Position { x: 0, y: 0 },
            data: Data {
                label: pou.name,
                node_type: pou.pou_type,
            },
        })
        .collect();
    let edges = snapshot
        .relationships
        .into_iter()
        .map(|edge| Edge {
            id: edge.id,
            source: edge.from_id,
            target: edge.to_id,
            label: edge.relationship_type,
        })
        .collect();
    json_response(StatusCode::OK, &Graph { nodes, edges })
}

async fn upgrade(State(state): State<HttpState>, upgrade: WebSocketUpgrade) -> Response {
    let registration = state.sockets.token();
    if state.stopped.is_cancelled() {
        return error_response(StatusCode::SERVICE_UNAVAILABLE, "Server is shutting down");
    }
    let Some(bus) = state.telemetry else {
        return error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "Telemetry is not configured",
        );
    };
    let subscription = match bus.subscribe() {
        Ok(subscription) => subscription,
        Err(error) => return error_response(StatusCode::TOO_MANY_REQUESTS, error),
    };
    upgrade
        .max_message_size(MESSAGE_BYTES)
        .max_frame_size(MESSAGE_BYTES)
        .write_buffer_size(0)
        .max_write_buffer_size(MESSAGE_BYTES + 16)
        .on_upgrade(move |socket| async move {
            let _registration = registration;
            serve_socket(socket, subscription, bus, state.stopped).await;
        })
}

async fn serve_socket(
    socket: WebSocket,
    subscription: Subscription,
    bus: Telemetry,
    stopped: CancellationToken,
) {
    bus.publish(EventDraft::WsClientConnected {
        remote: "127.0.0.1".to_owned(),
    });
    let (mut output, mut input) = socket.split();
    let closed = subscription.closed();
    let close = loop {
        tokio::select! {biased;
            ()=stopped.cancelled()=>break Some((1001, "server_shutdown")),
            ()=closed.cancelled()=>break Some((1013, "telemetry_backpressure")),
            message=input.next()=>match message{
                Some(Ok(Message::Text(text)))=>if let Ok(ClientMessage::Replay{stream_id,since_id})=serde_json::from_str::<ClientMessage>(&text){subscription.replay(stream_id.as_deref(),since_id);},
                Some(Ok(Message::Binary(bytes)))=>if let Ok(ClientMessage::Replay{stream_id,since_id})=serde_json::from_slice::<ClientMessage>(&bytes){subscription.replay(stream_id.as_deref(),since_id);},
                Some(Ok(Message::Close(_)))|None|Some(Err(_))=>break None,
                _=>{},
            },
            message=subscription.next_message()=>{
                let Some(message)=message else{break Some((1013, "telemetry_backpressure"));};
                let sent=tokio::select!{biased;()=stopped.cancelled()=>break Some((1001, "server_shutdown")),()=closed.cancelled()=>false,result=tokio::time::timeout(Duration::from_secs(5),output.send(Message::Text(message.into())))=>matches!(result,Ok(Ok(())))};
                if !sent{break Some((1013, "telemetry_backpressure"));}
            }
        }
    };
    if let Some((code, reason)) = close {
        let _ = tokio::time::timeout(
            Duration::from_millis(250),
            output.send(Message::Close(Some(CloseFrame {
                code,
                reason: reason.into(),
            }))),
        )
        .await;
    }
    drop(subscription);
    bus.publish(EventDraft::WsClientDisconnected {
        remote: "127.0.0.1".to_owned(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn startup_failure_restores_previous_discovery_file() {
        let directory = tempfile::tempdir().unwrap();
        let port_file = directory.path().join("ui.port");
        let url_file = directory.path().join("ui.url.txt");
        let previous = b"previous owner: port\r\n";
        std::fs::write(&port_file, previous).unwrap();
        std::fs::create_dir(&url_file).unwrap();
        let error = HttpServer::start(port_file.clone())
            .await
            .err()
            .expect("a directory cannot be read as a discovery file");
        let message = error.to_string();
        assert!(message.contains("Cannot read discovery file"), "{message}");
        assert!(
            message.contains(&url_file.display().to_string()),
            "{message}"
        );
        assert_eq!(std::fs::read(&port_file).unwrap(), previous);
        assert!(url_file.is_dir());
    }

    #[tokio::test]
    async fn shutdown_waits_for_an_admitted_upgrade_before_discovery_cleanup() {
        let directory = tempfile::tempdir().unwrap();
        let port_file = directory.path().join("ui.port");
        let server = HttpServer::start(port_file.clone()).await.unwrap();
        let sockets = server.sockets.clone();
        let registration = sockets.token();
        let mut shutdown = Box::pin(server.shutdown());
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut shutdown)
                .await
                .is_err()
        );
        assert!(port_file.exists());
        assert_eq!(sockets.len(), 1);
        drop(registration);
        shutdown.await.unwrap();
        assert!(sockets.is_empty());
        assert!(!port_file.exists());
    }
}
