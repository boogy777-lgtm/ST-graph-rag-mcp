use std::{
    io::{self, Write},
    path::PathBuf,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
    Router,
    body::Body,
    http::{Method, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::any,
};
use serde_json::json;
use tokio::{net::TcpListener, task::JoinHandle};
use tokio_util::sync::CancellationToken;

use crate::assets;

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
        std::fs::create_dir_all(parent)?;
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
                Err(error) => return Err(error),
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
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(content)?;
    staged.as_file().sync_all()?;
    staged.persist(path).map_err(|error| error.error)?;
    Ok(())
}

pub struct HttpServer {
    pub port: u16,
    token: CancellationToken,
    task: Option<JoinHandle<io::Result<()>>>,
    files: Option<PortFiles>,
}

impl HttpServer {
    pub async fn start(port_file: PathBuf) -> io::Result<Self> {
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
        let stopped = token.clone();
        let task = tokio::spawn(async move {
            axum::serve(listener, router())
                .with_graceful_shutdown(stopped.cancelled_owned())
                .await
        });
        Ok(Self {
            port,
            token,
            task: Some(task),
            files: Some(files),
        })
    }

    pub fn shutdown(mut self) -> impl Future<Output = io::Result<()>> + Send + 'static {
        self.token.cancel();
        let mut task = self.task.take().expect("HTTP task owned until shutdown");
        let mut files = self.files.take().expect("Port files owned until shutdown");
        let cleanup = tokio::spawn(async move {
            let result = match tokio::time::timeout(Duration::from_secs(5), &mut task).await {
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
            result.and(restored)
        });
        async move { cleanup.await.map_err(io::Error::other)? }
    }
}

impl Drop for HttpServer {
    fn drop(&mut self) {
        self.token.cancel();
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

pub fn router() -> Router {
    Router::new().fallback(any(respond))
}

async fn respond(method: Method, uri: Uri) -> Response {
    let path = uri.path();
    match (method, path) {
        (_, "/healthz") => {
            return (
                [(header::CONTENT_TYPE, "application/json")],
                "{\"ok\":true,\"clients\":0}",
            )
                .into_response();
        }
        (Method::POST, "/api/actions/index" | "/api/actions/obsidian") => {
            return (
                StatusCode::NOT_IMPLEMENTED,
                [
                    (header::CONTENT_TYPE, "application/json"),
                    (header::ACCESS_CONTROL_ALLOW_ORIGIN, "*"),
                ],
                "{\"error\":\"This action is not implemented in the Rust R1 development slice\"}",
            )
                .into_response();
        }
        (_, "/ws") => {
            return (
                StatusCode::NOT_IMPLEMENTED,
                "WebSocket telemetry is pending in the Rust migration",
            )
                .into_response();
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
