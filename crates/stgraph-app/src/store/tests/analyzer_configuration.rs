use super::*;

async fn configured_store() -> (tempfile::TempDir, DbOwner) {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("analyzer.db"), 4)
        .await
        .unwrap();
    let db = owner.handle();
    db.configure_analyzer("old-lsp".into(), CancellationToken::new())
        .await
        .unwrap();
    db.publish_file(publication_for_cancel("source"), CancellationToken::new())
        .await
        .unwrap();
    for (path, version) in [("/w/other.st", 1), ("/w/dirty.st", 0)] {
        db.publish_file(
            FilePublication {
                file: FileRow {
                    path: path.into(),
                    hash: "unchanged-source".into(),
                    index_version: version,
                    ..FileRow::default()
                },
                ..FilePublication::default()
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    }
    (directory, owner)
}

#[tokio::test]
async fn analyzer_change_invalidates_all_files_once_and_equal_path_performs_no_writes() {
    let (_directory, owner) = configured_store().await;
    let db = owner.handle();
    let before = db.snapshot(CancellationToken::new()).await.unwrap();
    db.configure_analyzer("new-lsp".into(), CancellationToken::new())
        .await
        .unwrap();
    let after = db.snapshot(CancellationToken::new()).await.unwrap();
    let mut expected = before;
    for file in &mut expected.files {
        file.index_version = 0;
    }
    expected.revision += 1;
    expected
        .metadata
        .insert("graph_revision".into(), expected.revision.to_string());
    expected.metadata.insert("lspPath".into(), "new-lsp".into());
    assert_eq!(after, expected);
    enqueue(&db, CancellationToken::new(), |state, control| {
        let writes = state.connection.total_changes();
        write::configure_analyzer(state, "new-lsp".into(), control)?;
        assert_eq!(state.connection.total_changes(), writes);
        Ok(())
    })
    .await
    .await
    .unwrap()
    .unwrap();
    assert_eq!(db.snapshot(CancellationToken::new()).await.unwrap(), after);
    db.configure_analyzer("third-lsp".into(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        db.snapshot(CancellationToken::new())
            .await
            .unwrap()
            .revision,
        after.revision
    );
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn failed_analyzer_change_rolls_back_path_dirty_flags_and_revision_together() {
    for cancel_during_update in [false, true] {
        let (_directory, owner) = configured_store().await;
        let db = owner.handle();
        let before = db.snapshot(CancellationToken::new()).await.unwrap();
        let cancellation = CancellationToken::new();
        let from_update = cancellation.clone();
        let result = enqueue(&db, cancellation, move |state, control| {
            if cancel_during_update {
                state.connection.update_hook(Some(
                    move |_: rusqlite::hooks::Action, _: &str, table: &str, _: i64| {
                        if table == "st_files" {
                            from_update.cancel();
                        }
                    },
                ))?;
            } else {
                state.connection.execute_batch(
                    "CREATE TEMP TRIGGER fail_analyzer BEFORE INSERT ON st_meta
                     WHEN NEW.key='lspPath' BEGIN SELECT RAISE(FAIL,'injected analyzer failure'); END;",
                )?;
            }
            let result = write::configure_analyzer(state, "new-lsp".into(), control);
            state.connection.update_hook(None::<fn(rusqlite::hooks::Action, &str, &str, i64)>)?;
            state.connection.execute_batch("DROP TRIGGER IF EXISTS fail_analyzer")?;
            result
        })
        .await
        .await
        .unwrap();
        if cancel_during_update {
            assert!(matches!(result, Err(StoreError::Cancelled)));
        } else {
            assert!(matches!(result, Err(StoreError::Sqlite(_))));
        }
        assert_eq!(db.snapshot(CancellationToken::new()).await.unwrap(), before);
        let pre_cancelled = CancellationToken::new();
        pre_cancelled.cancel();
        assert!(matches!(
            db.configure_analyzer("cancelled-lsp".into(), pre_cancelled)
                .await,
            Err(StoreError::Cancelled)
        ));
        assert_eq!(db.snapshot(CancellationToken::new()).await.unwrap(), before);
        db.configure_analyzer("new-lsp".into(), CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(
            db.get_meta("lspPath".into(), CancellationToken::new())
                .await
                .unwrap()
                .as_deref(),
            Some("new-lsp")
        );
        owner.shutdown().await.unwrap();
    }
}
