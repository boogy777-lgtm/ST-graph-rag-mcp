use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};

use stgraph_app::{
    application::batch::BatchSessions,
    indexing::{IndexConfig, IndexEngine, IndexEvent, IndexOptions},
    lsp::{AnalyzerGeneration, LspSession, SessionPolicy, ShutdownPolicy},
    store::DbOwner,
    workspace::WorkspaceManager,
};
use stgraph_core::{planning::INDEX_FORMAT_VERSION, source::SourceSnapshot};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

const SOURCE: &str = "PROGRAM Main\nVAR\n instance : Child;\nEND_VAR\nChild();\nEND_PROGRAM\n\nFUNCTION_BLOCK Child\nEND_FUNCTION_BLOCK\n";

fn helper_path() -> &'static Path {
    static HELPER: OnceLock<(TempDir, PathBuf)> = OnceLock::new();
    &HELPER
        .get_or_init(|| {
            let temporary = tempfile::tempdir().unwrap();
            let path = temporary
                .path()
                .join(format!("indexing-child{}", std::env::consts::EXE_SUFFIX));
            let compiler = Path::new(env!("CARGO"))
                .with_file_name(format!("rustc{}", std::env::consts::EXE_SUFFIX));
            let result = Command::new(compiler)
                .args(["--edition=2024", "--crate-name", "indexing_child"])
                .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/indexing_child.rs"))
                .arg("-o")
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            (temporary, path)
        })
        .1
}

fn policy() -> SessionPolicy {
    SessionPolicy {
        request_timeout: Duration::from_secs(2),
        readiness_timeout: Duration::from_millis(300),
        diagnostics_timeout: Duration::from_millis(100),
        initial_poll_delay: Duration::from_millis(5),
        max_poll_delay: Duration::from_millis(10),
        shutdown: ShutdownPolicy {
            protocol_timeout: Duration::from_millis(200),
            exit_timeout: Duration::from_millis(200),
            ..ShutdownPolicy::default()
        },
        ..SessionPolicy::default()
    }
}

fn config(root: &Path) -> IndexConfig {
    IndexConfig {
        lsp_path: Some(helper_path().to_path_buf()),
        lsp_arguments: vec![
            "--stdio".into(),
            root.join("lsp.log").to_string_lossy().into_owned(),
        ],
        session: policy(),
        ..IndexConfig::default()
    }
}

fn source(root: &Path, marker: &str) -> PathBuf {
    let path = root.join("main.st");
    std::fs::write(&path, format!("{SOURCE}(* {marker} *)\n")).unwrap();
    path
}

async fn setup() -> (TempDir, DbOwner, IndexEngine) {
    let temporary = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(temporary.path().join("graph.db"), 8)
        .await
        .unwrap();
    let engine = IndexEngine::new(
        temporary.path().to_path_buf(),
        owner.handle(),
        config(temporary.path()),
    );
    (temporary, owner, engine)
}

#[tokio::test]
async fn symbols_calls_diagnostics_and_hash_publish_once_then_skip_without_analyzer() {
    let (temporary, owner, mut engine) = setup().await;
    source(temporary.path(), "TRANSIENT_EMPTY");
    assert!(engine.lsp_process_id().is_none());
    let stats = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(stats.indexed_files, 1, "{stats:?}");
    assert_eq!(stats.errors, 0, "{stats:?}");
    assert_eq!(stats.total_entities, 3);
    assert_eq!(stats.total_edges, 2);
    let snapshot = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(snapshot.pous.len(), 2);
    assert_eq!(snapshot.variables.len(), 1);
    assert_eq!(snapshot.diagnostics.len(), 1);
    assert!(
        snapshot
            .symbolic_references
            .iter()
            .any(|reference| reference.relationship_type == "CALLS"
                && reference.metadata.as_deref() == Some("{\"context\":\"lsp_callHierarchy\"}"))
    );
    assert_eq!(
        snapshot.files[0].index_version,
        i64::from(INDEX_FORMAT_VERSION)
    );
    #[cfg(target_os = "linux")]
    let process = engine.lsp_process_id().unwrap();
    engine.shutdown().await.unwrap();
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{process}")).exists());
    let log = std::fs::read_to_string(temporary.path().join("lsp.log")).unwrap();
    assert_eq!(log.matches("textDocument/documentSymbol").count(), 3);
    assert_eq!(log.matches("textDocument/didClose").count(), 1);
    let mut engine = IndexEngine::new(
        temporary.path().to_path_buf(),
        owner.handle(),
        config(temporary.path()),
    );
    let stats = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(stats.skipped_files, 1);
    assert!(engine.lsp_process_id().is_none());
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn run_catalog_checks_content_and_dirty_versions_across_repeated_passes() {
    let (temporary, owner, mut engine) = setup().await;
    for index in 0..40 {
        std::fs::write(
            temporary.path().join(format!("file{index:02}.st")),
            format!("{SOURCE}(* MARKER_A EMPTY_DIAGNOSTICS *)\n"),
        )
        .unwrap();
    }
    let first = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(first.indexed_files, 40, "{first:?}");
    assert_eq!(first.errors, 0, "{first:?}");
    engine.shutdown().await.unwrap();
    let db = owner.handle();
    let before = db.snapshot(CancellationToken::new()).await.unwrap();
    let mut engine = IndexEngine::new(
        temporary.path().to_path_buf(),
        db.clone(),
        config(temporary.path()),
    );
    let unchanged = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(unchanged.skipped_files, 40);
    assert_eq!(unchanged.indexed_files, 0);
    assert!(engine.lsp_process_id().is_none());
    assert_eq!(db.snapshot(CancellationToken::new()).await.unwrap(), before);

    let edited = temporary.path().join("file17.st");
    let metadata = std::fs::metadata(&edited).unwrap();
    std::fs::write(
        &edited,
        format!("{SOURCE}(* MARKER_B EMPTY_DIAGNOSTICS *)\n"),
    )
    .unwrap();
    std::fs::File::options()
        .write(true)
        .open(&edited)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(metadata.modified().unwrap()))
        .unwrap();
    assert_eq!(std::fs::metadata(&edited).unwrap().len(), metadata.len());
    let dirty = temporary.path().join("file18.st");
    db.mark_file_dirty(dirty.to_str().unwrap().to_owned(), CancellationToken::new())
        .await
        .unwrap();
    let changed = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(changed.indexed_files, 2, "{changed:?}");
    assert_eq!(changed.skipped_files, 38, "{changed:?}");
    assert_eq!(changed.errors, 0, "{changed:?}");
    let after = db.snapshot(CancellationToken::new()).await.unwrap();
    assert!(
        after
            .files
            .iter()
            .all(|file| file.index_version == i64::from(INDEX_FORMAT_VERSION))
    );
    for previous in &before.files {
        let current = after
            .files
            .iter()
            .find(|file| file.path == previous.path)
            .unwrap();
        if previous.path == edited.to_str().unwrap() {
            assert_ne!(current.hash, previous.hash);
        } else if previous.path != dirty.to_str().unwrap() {
            assert_eq!(current, previous);
        }
    }
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn missing_or_stale_diagnostics_preserve_previous_snapshot_and_empty_clears_it() {
    let (temporary, owner, mut engine) = setup().await;
    source(temporary.path(), "");
    engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    let before = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    for marker in ["NO_DIAGNOSTICS", "STALE_DIAGNOSTICS", "SEMANTIC_FAILURE"] {
        #[cfg(target_os = "linux")]
        let previous_process = engine.lsp_process_id();
        source(temporary.path(), marker);
        let stats = engine
            .index(IndexOptions::default(), CancellationToken::new(), None)
            .await
            .unwrap();
        assert_eq!(stats.errors, 1, "{marker}: {stats:?}");
        assert_eq!(stats.indexed_files, 0);
        if marker != "SEMANTIC_FAILURE" {
            assert!(
                stats.failed_files[0]
                    .error
                    .contains("diagnostics were not published")
            );
            assert!(engine.lsp_process_id().is_none());
            #[cfg(target_os = "linux")]
            if let Some(process) = previous_process {
                assert!(!Path::new(&format!("/proc/{process}")).exists());
            }
        }
        let after = owner
            .handle()
            .snapshot(CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(after.files[0].hash, before.files[0].hash);
        assert_eq!(after.files[0].index_version, 0);
        assert_eq!(after.pous, before.pous);
        assert_eq!(after.diagnostics, before.diagnostics);
    }
    source(temporary.path(), "EMPTY_DIAGNOSTICS VERSIONLESS");
    let stats = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(stats.indexed_files, 1, "{stats:?}");
    assert_eq!(stats.errors, 0);
    assert!(
        owner
            .handle()
            .snapshot(CancellationToken::new())
            .await
            .unwrap()
            .diagnostics
            .is_empty()
    );
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    let log = std::fs::read_to_string(temporary.path().join("lsp.log")).unwrap();
    assert_eq!(log.matches("spawn ").count(), 3);
}

#[tokio::test]
async fn negotiated_pull_diagnostics_proves_current_semantics_without_accepting_unknown_cache() {
    let temporary = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(temporary.path().join("graph.db"), 8)
        .await
        .unwrap();
    let mut settings = config(temporary.path());
    settings.lsp_arguments.push("--pull".into());
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), owner.handle(), settings);
    source(temporary.path(), "NO_DIAGNOSTICS");
    let first = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(first.indexed_files, 1, "{first:?}");
    let before = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(before.diagnostics.len(), 1);
    assert_eq!(before.diagnostics[0].message, "owned pull diagnostic");
    source(temporary.path(), "PULL_UNCHANGED");
    let failed = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(failed.errors, 1, "{failed:?}");
    let after = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(after.files[0].hash, before.files[0].hash);
    assert_eq!(after.diagnostics, before.diagnostics);
    source(
        temporary.path(),
        "EMPTY_SYMBOLS EMPTY_DIAGNOSTICS NO_DIAGNOSTICS",
    );
    let empty = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(empty.indexed_files, 1, "{empty:?}");
    assert!(
        owner
            .handle()
            .snapshot(CancellationToken::new())
            .await
            .unwrap()
            .diagnostics
            .is_empty()
    );
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn pull_diagnostics_can_outlast_the_passive_publication_budget() {
    let temporary = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(temporary.path().join("graph.db"), 8)
        .await
        .unwrap();
    let mut settings = config(temporary.path());
    settings.lsp_arguments.push("--pull".into());
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), owner.handle(), settings);
    source(temporary.path(), "NO_DIAGNOSTICS SLOW_PULL_DIAGNOSTICS");
    let stats = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(stats.indexed_files, 1, "{stats:?}");
    assert_eq!(stats.errors, 0, "{stats:?}");
    let snapshot = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(snapshot.pous.len(), 2);
    assert_eq!(snapshot.variables.len(), 1);
    assert_eq!(snapshot.diagnostics.len(), 1);
    assert_eq!(snapshot.diagnostics[0].message, "owned pull diagnostic");
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn empty_symbols_pull_diagnostics_share_the_readiness_deadline() {
    let temporary = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(temporary.path().join("graph.db"), 8)
        .await
        .unwrap();
    let mut settings = config(temporary.path());
    settings.lsp_arguments.push("--pull".into());
    settings.session.readiness_timeout = Duration::from_millis(250);
    settings.session.request_timeout = Duration::from_secs(4);
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), owner.handle(), settings);
    source(
        temporary.path(),
        "EMPTY_SYMBOLS NO_DIAGNOSTICS HANG_PULL_DIAGNOSTICS",
    );
    let stats = tokio::time::timeout(
        Duration::from_secs(2),
        engine.index(IndexOptions::default(), CancellationToken::new(), None),
    )
    .await
    .expect("pull diagnostics must not extend the enclosing symbol readiness deadline")
    .unwrap();
    assert_eq!(stats.errors, 1, "{stats:?}");
    assert_eq!(stats.indexed_files, 0);
    assert!(
        stats.failed_files[0]
            .error
            .contains("textDocument/diagnostic timed out")
    );
    assert!(engine.lsp_process_id().is_none());
    assert!(
        owner
            .handle()
            .files(CancellationToken::new())
            .await
            .unwrap()
            .is_empty()
    );
    source(
        temporary.path(),
        "EMPTY_SYMBOLS EMPTY_DIAGNOSTICS NO_DIAGNOSTICS",
    );
    let retry = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(retry.indexed_files, 1, "{retry:?}");
    assert_eq!(retry.total_entities, 0);
    assert_eq!(retry.errors, 0);
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    let log = std::fs::read_to_string(temporary.path().join("lsp.log")).unwrap();
    assert_eq!(log.matches("spawn ").count(), 2);
    assert_eq!(log.matches("$/cancelRequest").count(), 1);
}

#[tokio::test]
async fn pull_diagnostic_timeout_preserves_snapshot_and_allows_retry() {
    let temporary = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(temporary.path().join("graph.db"), 8)
        .await
        .unwrap();
    let mut settings = config(temporary.path());
    settings.lsp_arguments.push("--pull".into());
    settings.session.request_timeout = Duration::from_millis(500);
    settings.session.diagnostics_timeout = Duration::from_secs(5);
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), owner.handle(), settings);
    source(temporary.path(), "NO_DIAGNOSTICS");
    let first = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(first.indexed_files, 1, "{first:?}");
    let first_process = engine.lsp_process_id().unwrap();
    let before = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    source(temporary.path(), "NO_DIAGNOSTICS HANG_PULL_DIAGNOSTICS");
    let failed = tokio::time::timeout(
        Duration::from_secs(2),
        engine.index(IndexOptions::default(), CancellationToken::new(), None),
    )
    .await
    .expect("semantic request must finish before the passive diagnostics deadline")
    .unwrap();
    assert_eq!(failed.errors, 1, "{failed:?}");
    assert_eq!(failed.indexed_files, 0);
    assert!(engine.lsp_process_id().is_none());
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{first_process}")).exists());
    assert!(
        failed.failed_files[0]
            .error
            .contains("LSP textDocument/diagnostic timed out")
    );
    let after = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(after.files[0].hash, before.files[0].hash);
    assert_eq!(after.files[0].index_version, 0);
    assert_eq!(after.pous, before.pous);
    assert_eq!(after.variables, before.variables);
    assert_eq!(after.relationships, before.relationships);
    assert_eq!(after.diagnostics, before.diagnostics);
    source(temporary.path(), "NO_DIAGNOSTICS EMPTY_DIAGNOSTICS");
    let retry = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(retry.indexed_files, 1, "{retry:?}");
    assert_eq!(retry.errors, 0);
    assert_ne!(engine.lsp_process_id(), Some(first_process));
    assert!(
        owner
            .handle()
            .snapshot(CancellationToken::new())
            .await
            .unwrap()
            .diagnostics
            .is_empty()
    );
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    let log = std::fs::read_to_string(temporary.path().join("lsp.log")).unwrap();
    assert_eq!(log.matches("$/cancelRequest").count(), 1);
    assert_eq!(log.matches("textDocument/didClose").count(), 3);
    assert_eq!(log.matches("spawn ").count(), 2);
}

#[tokio::test]
async fn unresponsive_symbols_are_killed_before_indexing_the_next_file() {
    let (temporary, owner, mut engine) = setup().await;
    let main = source(temporary.path(), "");
    let first = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(first.indexed_files, 1, "{first:?}");
    let first_process = engine.lsp_process_id().unwrap();
    let before = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    source(temporary.path(), "UNRESPONSIVE_SYMBOLS");
    let next = temporary.path().join("next.st");
    std::fs::write(&next, SOURCE).unwrap();
    let stats = tokio::time::timeout(
        Duration::from_secs(5),
        engine.index(
            IndexOptions {
                file_paths: Some(vec![main.clone(), next.clone()]),
                ..IndexOptions::default()
            },
            CancellationToken::new(),
            None,
        ),
    )
    .await
    .expect("timeout must retire the child before continuing the batch")
    .unwrap();
    assert_eq!(stats.errors, 1, "{stats:?}");
    assert_eq!(stats.indexed_files, 1, "{stats:?}");
    assert!(
        stats.failed_files[0]
            .error
            .contains("documentSymbol timed out")
    );
    assert_ne!(engine.lsp_process_id(), Some(first_process));
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{first_process}")).exists());
    let after = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    let main_path = main.to_string_lossy();
    let retained = after
        .files
        .iter()
        .find(|file| file.path == main_path)
        .unwrap();
    assert_eq!(retained.hash, before.files[0].hash);
    assert_eq!(retained.index_version, 0);
    for pou in &before.pous {
        assert!(after.pous.contains(pou));
    }
    for variable in &before.variables {
        assert!(after.variables.contains(variable));
    }
    for diagnostic in &before.diagnostics {
        assert!(after.diagnostics.contains(diagnostic));
    }
    assert!(
        after
            .files
            .iter()
            .any(|file| file.path == next.to_string_lossy()
                && file.index_version == i64::from(INDEX_FORMAT_VERSION))
    );
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    let log = std::fs::read_to_string(temporary.path().join("lsp.log")).unwrap();
    assert_eq!(log.matches("spawn ").count(), 2);
    let second_spawn = log.rfind("spawn ").unwrap();
    assert_eq!(
        log[..second_spawn].matches("textDocument/didOpen").count(),
        2
    );
    assert_eq!(
        log[second_spawn..].matches("textDocument/didOpen").count(),
        1
    );
}

#[tokio::test]
async fn pull_diagnostic_cancellation_removes_pending_and_ignores_late_reply() {
    let temporary = tempfile::tempdir().unwrap();
    let mut args = config(temporary.path()).lsp_arguments;
    args.push("--pull".into());
    let mut session = LspSession::start(
        temporary.path(),
        helper_path(),
        &args,
        AnalyzerGeneration(7),
        policy(),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    let source = SourceSnapshot::from_utf8_bytes(
        format!("{SOURCE}(* NO_DIAGNOSTICS HANG_PULL_DIAGNOSTICS *)").into_bytes(),
    );
    let ticket = session
        .open_document(
            &temporary.path().join("main.st"),
            &source,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let cancel = CancellationToken::new();
    let cancel_task = tokio::spawn({
        let cancel = cancel.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            cancel.cancel();
        }
    });
    let error = session.diagnostics(&ticket, &cancel).await.unwrap_err();
    cancel_task.await.unwrap();
    assert!(error.is_cancelled());
    assert_eq!(session.pending_count(), 0);
    session.close_document(&ticket).await.unwrap();
    let fresh = SourceSnapshot::from_utf8_bytes(SOURCE.as_bytes().to_vec());
    let ticket = session
        .open_document(
            &temporary.path().join("main.st"),
            &fresh,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let diagnostics = session
        .diagnostics(&ticket, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(diagnostics.items().len(), 1);
    assert_eq!(diagnostics.items()[0].message, "owned pull diagnostic");
    assert_eq!(session.pending_count(), 0);
    session.close_document(&ticket).await.unwrap();
    assert!(session.shutdown().await.unwrap().status.success());
    let log = std::fs::read_to_string(temporary.path().join("lsp.log")).unwrap();
    assert_eq!(log.matches("$/cancelRequest").count(), 1);
    assert_eq!(log.matches("textDocument/didClose").count(), 2);
}

#[tokio::test]
async fn unconfirmed_empty_symbols_are_not_a_successful_empty_file() {
    let (temporary, owner, mut engine) = setup().await;
    source(temporary.path(), "EMPTY_SYMBOLS NO_DIAGNOSTICS");
    let stats = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(stats.errors, 1);
    assert!(stats.failed_files[0].error.contains("did not stabilize"));
    assert!(
        owner
            .handle()
            .files(CancellationToken::new())
            .await
            .unwrap()
            .is_empty()
    );
    source(temporary.path(), "EMPTY_SYMBOLS EMPTY_DIAGNOSTICS");
    let stats = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(stats.indexed_files, 1);
    assert_eq!(stats.total_entities, 0);
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn unconfirmed_empty_symbols_retire_the_session_before_the_next_file() {
    let temporary = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(temporary.path().join("graph.db"), 8)
        .await
        .unwrap();
    let mut settings = config(temporary.path());
    settings.session.readiness_timeout = Duration::from_millis(500);
    settings.session.initial_poll_delay = Duration::from_millis(200);
    settings.session.max_poll_delay = Duration::from_millis(200);
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), owner.handle(), settings);
    let main = source(temporary.path(), "");
    let first = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(first.indexed_files, 1, "{first:?}");
    let first_process = engine.lsp_process_id().unwrap();
    let before = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    source(temporary.path(), "EMPTY_SYMBOLS NO_DIAGNOSTICS");
    let next = temporary.path().join("next.st");
    std::fs::write(&next, SOURCE).unwrap();
    let stats = tokio::time::timeout(
        Duration::from_secs(3),
        engine.index(
            IndexOptions {
                file_paths: Some(vec![main.clone(), next.clone()]),
                ..IndexOptions::default()
            },
            CancellationToken::new(),
            None,
        ),
    )
    .await
    .expect("an unconfirmed snapshot must retire the child after readiness expires")
    .unwrap();
    assert_eq!(stats.errors, 1, "{stats:?}");
    assert_eq!(stats.indexed_files, 1, "{stats:?}");
    assert!(stats.failed_files[0].error.contains("did not stabilize"));
    assert!(
        stats.failed_files[0]
            .error
            .contains("no confirmed symbol snapshot")
    );
    assert_ne!(engine.lsp_process_id(), Some(first_process));
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{first_process}")).exists());
    let after = owner
        .handle()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    let retained = after
        .files
        .iter()
        .find(|file| file.path == main.to_string_lossy())
        .unwrap();
    assert_eq!(retained.hash, before.files[0].hash);
    assert_eq!(retained.index_version, 0);
    assert!(before.pous.iter().all(|pou| after.pous.contains(pou)));
    assert!(
        before
            .variables
            .iter()
            .all(|variable| after.variables.contains(variable))
    );
    assert!(
        before
            .diagnostics
            .iter()
            .all(|diagnostic| after.diagnostics.contains(diagnostic))
    );
    assert!(
        after
            .files
            .iter()
            .any(|file| file.path == next.to_string_lossy()
                && file.index_version == i64::from(INDEX_FORMAT_VERSION))
    );
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
    let log = std::fs::read_to_string(temporary.path().join("lsp.log")).unwrap();
    assert_eq!(log.matches("spawn ").count(), 2);
    assert_eq!(log.matches("$/cancelRequest").count(), 0);
    assert_eq!(log.matches("textDocument/didClose").count(), 3);
}

#[tokio::test]
async fn cancellation_removes_pending_closes_document_and_late_reply_is_ignored() {
    let temporary = tempfile::tempdir().unwrap();
    let args = config(temporary.path()).lsp_arguments;
    let mut session = LspSession::start(
        temporary.path(),
        helper_path(),
        &args,
        AnalyzerGeneration(7),
        policy(),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    let source =
        SourceSnapshot::from_utf8_bytes(format!("{SOURCE}(* HANG_SYMBOLS *)").into_bytes());
    let ticket = session
        .open_document(
            &temporary.path().join("main.st"),
            &source,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let cancel = CancellationToken::new();
    let cancel_task = tokio::spawn({
        let cancel = cancel.clone();
        async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            cancel.cancel();
        }
    });
    let error = session.stable_symbols(&ticket, &cancel).await.unwrap_err();
    cancel_task.await.unwrap();
    assert!(error.is_cancelled());
    assert_eq!(session.pending_count(), 0);
    session.close_document(&ticket).await.unwrap();
    let fresh = SourceSnapshot::from_utf8_bytes(SOURCE.as_bytes().to_vec());
    let ticket = session
        .open_document(
            &temporary.path().join("main.st"),
            &fresh,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    let symbols = session
        .stable_symbols(&ticket, &CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(symbols.symbols().len(), 2);
    assert_eq!(ticket.version(), 2);
    assert_eq!(
        session
            .diagnostics(&ticket, &CancellationToken::new())
            .await
            .unwrap()
            .version(),
        Some(2)
    );
    session.close_document(&ticket).await.unwrap();
    let exit = session.shutdown().await.unwrap();
    assert!(exit.status.success());
    let log = std::fs::read_to_string(temporary.path().join("lsp.log")).unwrap();
    assert_eq!(log.matches("$/cancelRequest").count(), 1);
    assert_eq!(log.matches("textDocument/didClose").count(), 2);
}

#[tokio::test]
async fn cancellation_before_commit_publishes_no_file_and_cleanup_finishes() {
    let (temporary, owner, mut engine) = setup().await;
    source(temporary.path(), "");
    let cancel = CancellationToken::new();
    let progress = Arc::new({
        let cancel = cancel.clone();
        move |event| {
            if matches!(event, IndexEvent::Stage { stage, .. } if stage == "persisting") {
                cancel.cancel();
            }
        }
    });
    let stats = engine
        .index(IndexOptions::default(), cancel, Some(progress))
        .await
        .unwrap();
    assert!(stats.aborted);
    assert_eq!(stats.indexed_files, 0);
    assert!(
        owner
            .handle()
            .files(CancellationToken::new())
            .await
            .unwrap()
            .is_empty()
    );
    engine.shutdown().await.unwrap();
    let log = std::fs::read_to_string(temporary.path().join("lsp.log")).unwrap();
    assert_eq!(log.matches("textDocument/didClose").count(), 1);
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn scans_exclusions_selects_paths_and_cleans_only_missing_files() {
    let (temporary, owner, mut engine) = setup().await;
    let main = source(temporary.path(), "EMPTY_DIAGNOSTICS");
    std::fs::create_dir(temporary.path().join("_common")).unwrap();
    std::fs::write(temporary.path().join("_common/first.POU"), SOURCE).unwrap();
    std::fs::create_dir(temporary.path().join("build")).unwrap();
    std::fs::write(temporary.path().join("build/ignored.st"), SOURCE).unwrap();
    let events = Arc::new(Mutex::new(Vec::new()));
    let progress = Arc::new({
        let events = events.clone();
        move |event| {
            if let IndexEvent::FileDone { file, .. } = event {
                events.lock().unwrap().push(file);
            }
        }
    });
    let stats = engine
        .index(
            IndexOptions::default(),
            CancellationToken::new(),
            Some(progress),
        )
        .await
        .unwrap();
    assert_eq!(stats.indexed_files, 2, "{stats:?}");
    assert!(events.lock().unwrap()[0].starts_with("_common"));
    #[cfg(target_os = "linux")]
    let process = engine.lsp_process_id().unwrap();
    let stats = engine
        .index(
            IndexOptions {
                exclude_patterns: Some(vec!["_common".into(), "build".into()]),
                ..IndexOptions::default()
            },
            CancellationToken::new(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(stats.skipped_files, 1);
    assert!(stats.removed_files.is_empty());
    std::fs::remove_file(&main).unwrap();
    let stats = engine
        .index(
            IndexOptions {
                file_paths: Some(vec![
                    PathBuf::from("_common/../_common/first.POU"),
                    PathBuf::from("_common/first.POU"),
                ]),
                ..IndexOptions::default()
            },
            CancellationToken::new(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(stats.total_files, 1);
    let removed = main.to_string_lossy().into_owned();
    assert_eq!(
        stats.removed_files.as_slice(),
        std::slice::from_ref(&removed)
    );
    let public = stgraph_app::mcp::presentation::present_response(
        stgraph_app::application::response::Response::Index(stats),
        temporary.path(),
        false,
    );
    assert_eq!(
        public["stats"]["removedFiles"],
        serde_json::json!([removed])
    );
    assert!(engine.lsp_process_id().is_none());
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{process}")).exists());
    let reset = engine.reset(CancellationToken::new()).await.unwrap();
    assert!(reset.deleted_entities > 0);
    assert!(
        owner
            .handle()
            .files(CancellationToken::new())
            .await
            .unwrap()
            .is_empty()
    );
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn method_not_found_is_the_only_successful_semantic_fallback() {
    let (temporary, owner, mut engine) = setup().await;
    for (marker, expect_reference, expect_context) in [
        ("METHOD_NOT_FOUND", true, "source_candidate"),
        ("BAD_FILE_URI", false, ""),
        ("NON_FILE_URI", true, "lsp_callHierarchy"),
    ] {
        source(temporary.path(), marker);
        let stats = engine
            .index(IndexOptions::default(), CancellationToken::new(), None)
            .await
            .unwrap();
        assert_eq!(stats.indexed_files, 1, "{marker}: {stats:?}");
        assert_eq!(stats.errors, 0, "{marker}: {stats:?}");
        let snapshot = owner
            .handle()
            .snapshot(CancellationToken::new())
            .await
            .unwrap();
        let calls: Vec<_> = snapshot
            .symbolic_references
            .iter()
            .filter(|reference| reference.relationship_type == "CALLS")
            .collect();
        assert_eq!(!calls.is_empty(), expect_reference, "{marker}");
        if expect_reference {
            assert!(
                calls[0]
                    .metadata
                    .as_deref()
                    .unwrap()
                    .contains(expect_context)
            );
        }
    }
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[derive(Default)]
struct CommitGate {
    entered: tokio::sync::Notify,
    released: Mutex<bool>,
    condition: std::sync::Condvar,
}

impl CommitGate {
    fn release(&self) {
        *self.released.lock().unwrap() = true;
        self.condition.notify_all();
    }

    fn sink(self: &Arc<Self>) -> stgraph_app::indexing::ProgressSink {
        let gate = self.clone();
        Arc::new(move |event| {
            if matches!(event, IndexEvent::Stage { stage, .. } if stage == "persisting") {
                gate.entered.notify_one();
                let mut released = gate.released.lock().unwrap();
                while !*released {
                    released = gate.condition.wait(released).unwrap();
                }
            }
        })
    }
}

struct ReleaseGate(Arc<CommitGate>);

impl Drop for ReleaseGate {
    fn drop(&mut self) {
        self.0.release();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn batch_abort_waits_for_cleanup_and_survives_a_cancelled_abort_waiter() {
    let temporary = tempfile::tempdir().unwrap();
    source(temporary.path(), "");
    let manager = WorkspaceManager::new(temporary.path().to_path_buf());
    let workspace = manager.get(None).await.unwrap();
    let batches = Arc::new(BatchSessions::default());
    let gate = Arc::new(CommitGate::default());
    let _release = ReleaseGate(gate.clone());
    let options = IndexOptions {
        lsp_path: Some(helper_path().to_path_buf()),
        ..IndexOptions::default()
    };
    batches
        .start(
            workspace.clone(),
            Some("active".into()),
            options.clone(),
            Some(gate.sink()),
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), gate.entered.notified())
        .await
        .unwrap();
    let reused = batches
        .start(workspace.clone(), Some("active".into()), options, None)
        .await
        .unwrap();
    assert!(reused.error.unwrap().contains("still active"));
    let foreign_workspace = temporary.path().join("foreign");
    assert!(batches.status_in("active", &foreign_workspace).is_err());
    assert!(
        batches
            .abort_in("active", &foreign_workspace)
            .await
            .is_err()
    );
    assert_eq!(
        batches
            .status_in("active", workspace.root())
            .unwrap()
            .status,
        "running"
    );
    let aborting = tokio::spawn({
        let batches = batches.clone();
        async move { batches.abort("active").await }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!aborting.is_finished());
    assert_eq!(batches.status("active").unwrap().status, "running");
    aborting.abort();
    assert!(aborting.await.unwrap_err().is_cancelled());
    gate.release();
    let finished = batches.abort_in("active", workspace.root()).await.unwrap();
    assert_eq!(finished.status, "aborted");
    assert_eq!(
        serde_json::to_value(&finished.result).unwrap()["indexedFiles"],
        0
    );
    assert!(
        workspace
            .db()
            .files(CancellationToken::new())
            .await
            .unwrap()
            .is_empty()
    );
    batches.shutdown().await.unwrap();
    manager.shutdown().await.unwrap();
    let log = std::fs::read_to_string(temporary.path().join("lsp.log")).unwrap();
    assert_eq!(log.matches("textDocument/didClose").count(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn batch_shutdown_is_shared_and_waits_after_the_first_waiter_is_cancelled() {
    let temporary = tempfile::tempdir().unwrap();
    source(temporary.path(), "");
    let manager = WorkspaceManager::new(temporary.path().to_path_buf());
    let workspace = manager.get(None).await.unwrap();
    let batches = Arc::new(BatchSessions::default());
    let gate = Arc::new(CommitGate::default());
    let _release = ReleaseGate(gate.clone());
    batches
        .start(
            workspace.clone(),
            Some("closing".into()),
            IndexOptions {
                lsp_path: Some(helper_path().to_path_buf()),
                ..IndexOptions::default()
            },
            Some(gate.sink()),
        )
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(5), gate.entered.notified())
        .await
        .unwrap();
    let first = tokio::spawn({
        let batches = batches.clone();
        async move { batches.shutdown().await }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(
        batches
            .start(workspace.clone(), None, IndexOptions::default(), None)
            .await
            .unwrap_err()
            .contains("shutting down")
    );
    let second = tokio::spawn({
        let batches = batches.clone();
        async move { batches.shutdown().await }
    });
    assert!(!first.is_finished());
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    gate.release();
    second.await.unwrap().unwrap();
    batches.shutdown().await.unwrap();
    assert_eq!(batches.status("closing").unwrap().status, "aborted");
    assert!(
        workspace
            .db()
            .files(CancellationToken::new())
            .await
            .unwrap()
            .is_empty()
    );
    manager.shutdown().await.unwrap();
}

#[tokio::test]
async fn completed_batch_sessions_are_joined_before_bounded_retirement_and_id_reuse() {
    let temporary = tempfile::tempdir().unwrap();
    let manager = WorkspaceManager::new(temporary.path().to_path_buf());
    let workspace = manager.get(None).await.unwrap();
    let batches = BatchSessions::default();
    for index in 0..70 {
        let id = format!("session-{index}");
        batches
            .start(
                workspace.clone(),
                Some(id.clone()),
                IndexOptions::default(),
                None,
            )
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(3), async {
            while batches.status(&id).unwrap().status == "running" {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(batches.abort(&id).await.unwrap().status, "completed");
    }
    assert_eq!(batches.list(workspace.root()).len(), 64);
    assert!(batches.status("session-0").is_err());
    batches
        .start(
            workspace.clone(),
            Some("session-69".into()),
            IndexOptions::default(),
            None,
        )
        .await
        .unwrap();
    batches.abort("session-69").await.unwrap();
    assert_eq!(batches.list(workspace.root()).len(), 64);
    let other = temporary.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let other = manager.get(other.to_str()).await.unwrap();
    assert!(
        batches
            .start(
                other,
                Some("session-69".into()),
                IndexOptions::default(),
                None
            )
            .await
            .unwrap_err()
            .contains("workspace mismatch")
    );
    batches.shutdown().await.unwrap();
    manager.shutdown().await.unwrap();
}
