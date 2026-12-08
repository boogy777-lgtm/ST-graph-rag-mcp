use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

fn publication() -> FilePublication {
    FilePublication {
        file: FileRow {
            path: "/w/references.st".to_owned(),
            hash: "unchanged-source".to_owned(),
            index_version: 2,
            ..FileRow::default()
        },
        pous: [
            ("caller", "Main", "PROGRAM"),
            ("target", "Motor", "FUNCTION_BLOCK"),
        ]
        .into_iter()
        .map(|(id, name, pou_type)| PouRow {
            id: id.to_owned(),
            name: name.to_owned(),
            pou_type: pou_type.to_owned(),
            file_path: "/w/references.st".to_owned(),
            start_line: 1,
            ..PouRow::default()
        })
        .collect(),
        symbolic_references: [
            ("st:rel:uses-type:caller:Motor", "USES_TYPE", 3),
            ("st:rel:call:caller:Motor", "CALLS", 5),
        ]
        .into_iter()
        .map(|(id, relationship_type, line)| SymbolicReferenceRow {
            id: id.to_owned(),
            from_id: "caller".to_owned(),
            target_name: "Motor".to_owned(),
            target_kind: "pou".to_owned(),
            relationship_type: relationship_type.to_owned(),
            file_path: "/w/references.st".to_owned(),
            line: Some(line),
            ..SymbolicReferenceRow::default()
        })
        .collect(),
        ..FilePublication::default()
    }
}

#[tokio::test]
async fn republication_preserves_reference_order_and_resolves_overlapping_frontier_once() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("reference-order.db"), 4)
        .await
        .unwrap();
    let db = owner.handle();
    let writes = Arc::new(AtomicUsize::new(0));
    let observed_writes = writes.clone();
    enqueue(&db, CancellationToken::new(), move |state, _| {
        state
            .connection
            .update_hook(Some(move |action, _: &str, table: &str, _: i64| {
                if table == "st_relationships"
                    && matches!(
                        action,
                        rusqlite::hooks::Action::SQLITE_INSERT
                            | rusqlite::hooks::Action::SQLITE_UPDATE
                    )
                {
                    observed_writes.fetch_add(1, Ordering::SeqCst);
                }
            }))?;
        Ok(())
    })
    .await
    .await
    .unwrap()
    .unwrap();
    db.publish_file(publication(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(writes.load(Ordering::SeqCst), 2);
    let before = db
        .references("Motor".to_owned(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        before,
        References {
            entity_name: "Motor".to_owned(),
            entity_id: Some("target".to_owned()),
            reference_count: 2,
            references: [("USES_TYPE", 3), ("CALLS", 5)]
                .into_iter()
                .map(|(relationship_type, line)| Reference {
                    relationship_type: relationship_type.to_owned(),
                    file: "/w/references.st".to_owned(),
                    line: Some(line),
                })
                .collect(),
        }
    );
    writes.store(0, Ordering::SeqCst);
    db.publish_file(publication(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(writes.load(Ordering::SeqCst), 2);
    assert_eq!(
        db.references("Motor".to_owned(), CancellationToken::new())
            .await
            .unwrap(),
        before
    );
    let snapshot = db.snapshot(CancellationToken::new()).await.unwrap();
    assert_eq!(snapshot.symbolic_references.len(), 2);
    assert_eq!(snapshot.relationships.len(), 2);
    owner.shutdown().await.unwrap();
}
