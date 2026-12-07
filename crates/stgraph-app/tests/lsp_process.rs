use std::{
    num::NonZeroUsize,
    path::{Path, PathBuf},
    process::Command as BlockingCommand,
    sync::OnceLock,
    time::Duration,
};

use lsp_types::WorkspaceFolder;
use stgraph_app::lsp::{FrameLimits, ManagedChild, ShutdownPolicy};
use tempfile::TempDir;
use tokio::process::Command;

fn helper_path() -> &'static Path {
    static HELPER: OnceLock<(TempDir, PathBuf)> = OnceLock::new();
    &HELPER
        .get_or_init(|| {
            let temporary = tempfile::tempdir().unwrap();
            let path = temporary
                .path()
                .join(format!("lsp-test-child{}", std::env::consts::EXE_SUFFIX));
            let compiler = Path::new(env!("CARGO"))
                .with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
            let output = BlockingCommand::new(compiler)
                .args(["--edition=2024", "--crate-name", "stgraph_lsp_test_child"])
                .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/lsp_child.rs"))
                .arg("-o")
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            (temporary, path)
        })
        .1
}

async fn child(mode: &str) -> ManagedChild {
    let mut command = Command::new(helper_path());
    command.arg(mode);
    ManagedChild::spawn(
        command,
        FrameLimits::default(),
        NonZeroUsize::new(128).unwrap(),
        vec![WorkspaceFolder {
            uri: "file:///workspace".parse().unwrap(),
            name: "workspace".to_owned(),
        }],
    )
    .await
    .unwrap()
}

fn fast_policy() -> ShutdownPolicy {
    ShutdownPolicy {
        protocol_timeout: Duration::from_millis(200),
        exit_timeout: Duration::from_millis(200),
        reap_timeout: Duration::from_secs(2),
        stderr_timeout: Duration::from_secs(1),
    }
}

#[tokio::test]
async fn shutdown_handles_server_requests_and_joins_bounded_stderr() {
    let child = child("cooperate").await;
    let id = child.process_id();
    let exit = child.shutdown(ShutdownPolicy::default()).await.unwrap();
    assert!(exit.status.success());
    assert_eq!(exit.process_id, id);
    assert!(!exit.forced);
    assert!(exit.shutdown_acknowledged);
    assert!(exit.protocol_issue.is_none());
    assert_eq!(exit.stderr.bytes.len(), 128);
    assert!(exit.stderr.bytes.ends_with(b"TAIL-END"));
    assert!(exit.stderr.truncated);
    assert!(exit.stderr.complete);
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{id}")).exists());
}

#[tokio::test]
async fn unresponsive_child_is_killed_and_reaped_before_success() {
    let child = child("hang").await;
    #[cfg(target_os = "linux")]
    let id = child.process_id();
    let exit = tokio::time::timeout(Duration::from_secs(5), child.shutdown(fast_policy()))
        .await
        .unwrap()
        .unwrap();
    assert!(exit.forced);
    assert!(!exit.shutdown_acknowledged);
    assert!(exit.protocol_issue.as_deref().unwrap().contains("deadline"));
    assert!(!exit.status.success());
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{id}")).exists());
}

#[tokio::test]
async fn protocol_error_and_rejected_shutdown_still_reap_owned_child() {
    for mode in ["malformed", "reject"] {
        let child = child(mode).await;
        let id = child.process_id();
        let exit = child.shutdown(ShutdownPolicy::default()).await.unwrap();
        assert_eq!(exit.process_id, id);
        assert!(!exit.shutdown_acknowledged);
        assert!(exit.protocol_issue.is_some());
        assert!(exit.status.success());
        #[cfg(target_os = "linux")]
        assert!(!Path::new(&format!("/proc/{id}")).exists());
    }
}

#[tokio::test]
async fn already_exited_child_is_reaped_without_waiting_for_protocol_deadline() {
    let child = child("exit").await;
    let exit = tokio::time::timeout(Duration::from_secs(2), child.shutdown(fast_policy()))
        .await
        .unwrap()
        .unwrap();
    assert!(exit.status.success());
    assert!(!exit.forced);
}
