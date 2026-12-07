use std::sync::Arc;

use stgraph_app::{
    store::StoreError,
    workspace::{WorkspaceError, WorkspaceManager},
};
use tokio_util::sync::CancellationToken;

#[cfg(windows)]
#[test]
fn logical_windows_paths_do_not_gain_verbatim_or_expanded_prefixes() {
    let manager = WorkspaceManager::new(std::path::PathBuf::from(r"C:\Users\RUNNER~1\project"));
    assert_eq!(
        manager
            .resolve_directory(Some(r".\nested\..\child"))
            .unwrap(),
        std::path::PathBuf::from(r"C:\Users\RUNNER~1\project\child")
    );
    assert_eq!(
        manager.resolve_directory(Some(r"..\other")).unwrap(),
        std::path::PathBuf::from(r"C:\Users\RUNNER~1\other")
    );
    let unc = WorkspaceManager::new(std::path::PathBuf::from(r"\\server\share\project"));
    assert_eq!(
        unc.resolve_directory(Some(r"..\other")).unwrap(),
        std::path::PathBuf::from(r"\\server\share\other")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn concurrent_open_returns_one_owner_and_shutdown_closes_all_live_handles() {
    let directory = tempfile::tempdir().unwrap();
    let manager = Arc::new(WorkspaceManager::new(directory.path().to_path_buf()));
    let mut tasks = tokio::task::JoinSet::new();
    for _ in 0..16 {
        let manager = manager.clone();
        tasks.spawn(async move { manager.get(None).await.unwrap() });
    }
    let first = tasks.join_next().await.unwrap().unwrap();
    while let Some(workspace) = tasks.join_next().await {
        assert!(Arc::ptr_eq(&first, &workspace.unwrap()));
    }
    let lexical_alias = manager.get(Some("child/..")).await.unwrap();
    assert!(Arc::ptr_eq(&first, &lexical_alias));
    let (a, b) = tokio::join!(manager.shutdown(), manager.shutdown());
    a.unwrap();
    b.unwrap();
    assert!(matches!(
        first.db().info(CancellationToken::new()).await,
        Err(StoreError::Closed)
    ));
    assert!(matches!(
        first.reset(CancellationToken::new()).await,
        Err(WorkspaceError::Closed)
    ));
    assert!(matches!(
        manager.get(None).await,
        Err(WorkspaceError::Closed)
    ));
    manager.shutdown().await.unwrap();
}

#[tokio::test]
async fn failed_startups_can_retry_and_do_not_consume_workspace_capacity() {
    let directory = tempfile::tempdir().unwrap();
    let manager = WorkspaceManager::new(directory.path().to_path_buf());
    for index in 0..12 {
        let root = directory.path().join(format!("failed-{index}"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join(".code-graph-rag"), b"not a directory").unwrap();
        assert!(matches!(
            manager.get(root.to_str()).await,
            Err(WorkspaceError::Startup(_))
        ));
    }
    let repaired = directory.path().join("failed-0");
    std::fs::remove_file(repaired.join(".code-graph-rag")).unwrap();
    let workspace = manager.get(repaired.to_str()).await.unwrap();
    workspace.db().info(CancellationToken::new()).await.unwrap();
    assert!(repaired.join(".code-graph-rag/st-graph.db").is_file());
    manager.shutdown().await.unwrap();
}

#[tokio::test]
async fn logical_paths_survive_canonical_keys_and_missing_workspace_is_rejected() {
    let directory = tempfile::tempdir().unwrap();
    let manager = WorkspaceManager::new(directory.path().to_path_buf());
    let expected = directory.path().join("new");
    let logical = manager.resolve_directory(Some("unused/../new/.")).unwrap();
    assert_eq!(logical, expected);
    assert!(!expected.exists());
    assert!(
        matches!(manager.get(Some("unused/../new/.")).await, Err(WorkspaceError::Io(error)) if error.kind() == std::io::ErrorKind::NotFound)
    );
    assert!(!expected.exists());
    std::fs::create_dir(&expected).unwrap();
    let workspace = manager.get(Some("unused/../new/.")).await.unwrap();
    assert!(expected.join(".code-graph-rag/st-graph.db").is_file());
    assert_eq!(workspace.root(), expected);
    assert_eq!(manager.resolve_directory(Some("new")).unwrap(), logical);
    assert!(!directory.path().join("unused").exists());
    manager.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn symlink_aliases_share_owner_but_keep_distinct_logical_prefixes() {
    let directory = tempfile::tempdir().unwrap();
    let actual = directory.path().join("actual");
    let alias = directory.path().join("alias");
    std::fs::create_dir_all(&actual).unwrap();
    std::os::unix::fs::symlink(&actual, &alias).unwrap();
    let manager = WorkspaceManager::new(directory.path().to_path_buf());
    let first = manager.get(Some("actual")).await.unwrap();
    let second = manager.get(Some("alias")).await.unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(first.root(), actual);
    assert_eq!(manager.resolve_directory(Some("actual")).unwrap(), actual);
    assert_eq!(manager.resolve_directory(Some("alias")).unwrap(), alias);
    manager.shutdown().await.unwrap();
}

#[tokio::test]
async fn workspace_capacity_is_bounded_and_closed_manager_has_no_new_filesystem_effects() {
    let directory = tempfile::tempdir().unwrap();
    let manager = WorkspaceManager::new(directory.path().to_path_buf());
    for index in 0..8 {
        std::fs::create_dir(directory.path().join(format!("project-{index}"))).unwrap();
        manager
            .get(Some(&format!("project-{index}")))
            .await
            .unwrap();
    }
    std::fs::create_dir(directory.path().join("overflow")).unwrap();
    assert!(matches!(
        manager.get(Some("overflow")).await,
        Err(WorkspaceError::Capacity)
    ));
    manager.shutdown().await.unwrap();
    assert!(matches!(
        manager.get(Some("after-close")).await,
        Err(WorkspaceError::Closed)
    ));
    assert!(!directory.path().join("after-close").exists());
}

#[tokio::test]
async fn captured_workspace_is_not_redirected_by_a_later_active_workspace_change() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    std::fs::create_dir(&first).unwrap();
    std::fs::create_dir(&second).unwrap();
    let manager = WorkspaceManager::new(directory.path().to_path_buf());
    manager.set_active(first.clone());
    let captured = manager.resolve_directory(None).unwrap();
    manager.set_active(second.clone());
    let workspace = manager.get_captured(captured).await.unwrap();
    assert_eq!(workspace.root(), first);
    assert_eq!(manager.resolve_directory(None).unwrap(), second);
    assert!(matches!(
        manager.get_captured("relative".into()).await,
        Err(WorkspaceError::RelativeCapturedPath(_))
    ));
    let file = directory.path().join("file.st");
    std::fs::write(&file, "PROGRAM A END_PROGRAM").unwrap();
    assert!(matches!(
        manager.get_captured(file).await,
        Err(WorkspaceError::NotDirectory(_))
    ));
    manager.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn first_logical_alias_remains_the_owner_root_when_physical_key_is_shared() {
    let directory = tempfile::tempdir().unwrap();
    let actual = directory.path().join("actual");
    let alias = directory.path().join("alias");
    std::fs::create_dir(&actual).unwrap();
    std::os::unix::fs::symlink(&actual, &alias).unwrap();
    let manager = WorkspaceManager::new(directory.path().to_path_buf());
    let first = manager.get(Some("alias")).await.unwrap();
    let second = manager.get(Some("actual")).await.unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(first.root(), alias);
    assert!(actual.join(".code-graph-rag/st-graph.db").is_file());
    manager.shutdown().await.unwrap();
}

#[cfg(windows)]
#[tokio::test]
async fn canonical_registry_keys_do_not_add_verbatim_prefixes_to_owner_source_paths() {
    let directory = tempfile::tempdir().unwrap();
    let logical = directory.path().to_path_buf();
    let manager = WorkspaceManager::new(logical.clone());
    let first = manager.get(None).await.unwrap();
    let canonical = std::fs::canonicalize(&logical).unwrap();
    let second = manager.get_captured(canonical).await.unwrap();
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(first.root(), logical);
    manager.shutdown().await.unwrap();
}
