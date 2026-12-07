use std::{net::Ipv4Addr, path::PathBuf, time::Duration};

use stgraph_app::{
    application::{Application, EntityRequest},
    http::HttpServer,
    store::{CallDirection, StoreError},
    workspace::WorkspaceError,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::Mutex,
};
use tokio_util::sync::CancellationToken;

static HTTP_CASE: Mutex<()> = Mutex::const_new(());

async fn health(port: u16) -> String {
    tokio::time::timeout(Duration::from_secs(3), async move {
        let mut connection = TcpStream::connect((Ipv4Addr::LOCALHOST, port))
            .await
            .unwrap();
        connection
            .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();
        let mut bytes = Vec::new();
        connection.read_to_end(&mut bytes).await.unwrap();
        String::from_utf8(bytes).unwrap()
    })
    .await
    .unwrap()
}

fn assert_released(port: u16) {
    let listener = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).unwrap();
    assert_eq!(listener.local_addr().unwrap().port(), port);
}

#[tokio::test]
async fn http_shutdown_restores_previous_port_files_and_releases_listener() {
    let _serial = HTTP_CASE.lock().await;
    let directory = tempfile::tempdir().unwrap();
    let port_file = directory.path().join("ui.port");
    let url_file = directory.path().join("ui.url.txt");
    let previous_port = b"\x00previous port bytes\r\n";
    let previous_url = b"previous url\n";
    std::fs::write(&port_file, previous_port).unwrap();
    std::fs::write(&url_file, previous_url).unwrap();
    let server = HttpServer::start(port_file.clone()).await.unwrap();
    let port = server.port;
    assert!((61131..=61200).contains(&port));
    let published: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&port_file).unwrap()).unwrap();
    assert_eq!(published["port"].as_u64(), Some(u64::from(port)));
    assert_eq!(
        published["pid"].as_u64(),
        Some(u64::from(std::process::id()))
    );
    assert!(published["startedAt"].as_u64().unwrap() > 0);
    assert_eq!(
        std::fs::read_to_string(&url_file).unwrap(),
        format!("http://127.0.0.1:{port}\n")
    );
    server.shutdown().await.unwrap();
    assert_eq!(std::fs::read(port_file).unwrap(), previous_port);
    assert_eq!(std::fs::read(url_file).unwrap(), previous_url);
    assert_released(port);
}

#[tokio::test]
async fn http_serves_health_and_stops_cleanly_after_a_real_connection() {
    let _serial = HTTP_CASE.lock().await;
    let directory = tempfile::tempdir().unwrap();
    let port_file = directory.path().join("ui.port");
    let server = HttpServer::start(port_file.clone()).await.unwrap();
    let response = health(server.port).await;
    assert!(response.starts_with("HTTP/1.1 200 OK\r\n"));
    assert!(response.ends_with("{\"ok\":true,\"clients\":0}"));
    server.shutdown().await.unwrap();
    assert!(!port_file.exists());
    assert!(!directory.path().join("ui.url.txt").exists());
}

#[tokio::test]
async fn shutdown_preserves_foreign_replacements_of_discovery_files() {
    let _serial = HTTP_CASE.lock().await;
    let directory = tempfile::tempdir().unwrap();
    let port_file = directory.path().join("ui.port");
    let url_file = directory.path().join("ui.url.txt");
    let server = HttpServer::start(port_file.clone()).await.unwrap();
    let port = server.port;
    std::fs::write(&port_file, b"foreign port sentinel").unwrap();
    std::fs::write(&url_file, b"foreign url sentinel").unwrap();
    server.shutdown().await.unwrap();
    assert_eq!(std::fs::read(port_file).unwrap(), b"foreign port sentinel");
    assert_eq!(std::fs::read(url_file).unwrap(), b"foreign url sentinel");
    assert_released(port);
}

#[tokio::test]
async fn partial_discovery_publication_restores_previous_port_and_retains_foreign_directory() {
    let _serial = HTTP_CASE.lock().await;
    let directory = tempfile::tempdir().unwrap();
    let port_file = directory.path().join("ui.port");
    let url_file = directory.path().join("ui.url.txt");
    std::fs::write(&port_file, b"existing discovery").unwrap();
    std::fs::create_dir(&url_file).unwrap();
    std::fs::write(url_file.join("sentinel"), b"keep directory").unwrap();
    assert!(HttpServer::start(port_file.clone()).await.is_err());
    assert_eq!(std::fs::read(&port_file).unwrap(), b"existing discovery");
    assert_eq!(
        std::fs::read(url_file.join("sentinel")).unwrap(),
        b"keep directory"
    );
    std::fs::remove_file(url_file.join("sentinel")).unwrap();
    std::fs::remove_dir(url_file).unwrap();
    let recovered = HttpServer::start(port_file.clone()).await.unwrap();
    let port = recovered.port;
    recovered.shutdown().await.unwrap();
    assert_eq!(std::fs::read(port_file).unwrap(), b"existing discovery");
    assert_released(port);
}

#[tokio::test]
async fn partial_publication_removes_new_owned_port_file_and_successful_stop_removes_both() {
    let _serial = HTTP_CASE.lock().await;
    let directory = tempfile::tempdir().unwrap();
    let port_file = directory.path().join("ui.port");
    let url_file = directory.path().join("ui.url.txt");
    std::fs::create_dir(&url_file).unwrap();
    assert!(HttpServer::start(port_file.clone()).await.is_err());
    assert!(!port_file.exists());
    assert!(url_file.is_dir());
    std::fs::remove_dir(&url_file).unwrap();
    let server = HttpServer::start(port_file.clone()).await.unwrap();
    let port = server.port;
    server.shutdown().await.unwrap();
    assert!(!port_file.exists());
    assert!(!url_file.exists());
    assert_released(port);
}

#[tokio::test]
async fn cancelled_application_requests_have_no_workspace_creation_effects() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("not-created");
    let application = Application::new(root.clone());
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let request = || EntityRequest {
        entity_name: "Motor".to_owned(),
        directory: Some("not-created-either".to_owned()),
    };
    assert!(matches!(
        application.references(request(), cancelled.clone()).await,
        Err(WorkspaceError::Store(StoreError::Cancelled))
    ));
    assert!(matches!(
        application
            .calls(request(), CallDirection::Both, cancelled.clone())
            .await,
        Err(WorkspaceError::Store(StoreError::Cancelled))
    ));
    assert!(matches!(
        application.files(cancelled.clone()).await,
        Err(WorkspaceError::Store(StoreError::Cancelled))
    ));
    assert!(matches!(
        application.reset(true, cancelled).await,
        Err(WorkspaceError::Store(StoreError::Cancelled))
    ));
    assert!(!root.exists());
    application.shutdown().await.unwrap();
}

#[tokio::test]
async fn discovery_parent_file_failure_preserves_existing_bytes() {
    let _serial = HTTP_CASE.lock().await;
    let directory = tempfile::tempdir().unwrap();
    let parent = directory.path().join("parent-file");
    std::fs::write(&parent, b"keep parent").unwrap();
    let port_file: PathBuf = parent.join("ui.port");
    assert!(HttpServer::start(port_file).await.is_err());
    assert_eq!(std::fs::read(parent).unwrap(), b"keep parent");
}

#[tokio::test]
async fn cancelled_shutdown_waiter_does_not_abandon_discovery_cleanup() {
    let _serial = HTTP_CASE.lock().await;
    let directory = tempfile::tempdir().unwrap();
    let port_file = directory.path().join("ui.port");
    let url_file = directory.path().join("ui.url.txt");
    std::fs::write(&port_file, b"prior port").unwrap();
    std::fs::write(&url_file, b"prior url").unwrap();
    let server = HttpServer::start(port_file.clone()).await.unwrap();
    let port = server.port;
    let mut shutdown = Box::pin(server.shutdown());
    let observed =
        std::future::poll_fn(|context| std::task::Poll::Ready(shutdown.as_mut().poll(context)))
            .await;
    assert!(observed.is_pending());
    drop(shutdown);
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if std::fs::read(&port_file).ok().as_deref() == Some(b"prior port")
                && std::fs::read(&url_file).ok().as_deref() == Some(b"prior url")
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("cancelled shutdown waiter abandoned its owned discovery files");
    assert_released(port);
}
