use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use serde::Serialize;
use serde_json::{Value, json};

use super::super::*;
use super::enqueue;

#[derive(Clone, Debug, Serialize)]
struct Change {
    action: String,
    table: String,
    row_id: i64,
}

type RowKeys = BTreeMap<(String, i64), String>;

struct Trace {
    before: u64,
    keys: RowKeys,
    changes: Arc<Mutex<Vec<Change>>>,
    start: Instant,
}

fn row_keys(state: &mut DbState) -> StoreResult<RowKeys> {
    let mut keys = BTreeMap::new();
    for (table, key) in [
        ("st_pous", "id"),
        ("st_types", "id"),
        ("st_variables", "id"),
        ("st_variable_lists", "id"),
        ("st_fields", "id"),
        ("st_relationships", "id"),
        ("st_symbolic_references", "id"),
        ("st_diagnostics", "id"),
        ("st_files", "path"),
        ("st_meta", "key"),
    ] {
        let rows = state
            .connection
            .prepare(&format!("SELECT rowid,{key} FROM {table}"))?
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        for (row_id, id) in rows {
            keys.insert((table.to_owned(), row_id), id);
        }
    }
    Ok(keys)
}

impl Trace {
    async fn start(db: &DbHandle) -> Self {
        let changes = Arc::new(Mutex::new(Vec::new()));
        let hook_changes = changes.clone();
        let (send, receive) = oneshot::channel();
        enqueue(db, CancellationToken::new(), move |state, _| {
            let keys = row_keys(state)?;
            let total = state.connection.total_changes();
            state.connection.update_hook(Some(
                move |action: rusqlite::hooks::Action, database: &str, table: &str, row_id| {
                    assert_eq!(database, "main");
                    hook_changes.lock().unwrap().push(Change {
                        action: format!("{action:?}"),
                        table: table.to_owned(),
                        row_id,
                    });
                },
            ))?;
            assert!(send.send((total, keys)).is_ok());
            Ok(())
        })
        .await
        .await
        .unwrap()
        .unwrap();
        let (before, keys) = receive.await.unwrap();
        Self {
            before,
            keys,
            changes,
            start: Instant::now(),
        }
    }

    async fn finish(self, db: &DbHandle, owner_prefix: Option<&str>) -> Value {
        let elapsed_ms = self.start.elapsed().as_secs_f64() * 1_000.0;
        let (send, receive) = oneshot::channel();
        enqueue(db, CancellationToken::new(), move |state, _| {
            state
                .connection
                .update_hook(None::<fn(rusqlite::hooks::Action, &str, &str, i64)>)?;
            assert!(
                send.send((state.connection.total_changes(), row_keys(state)?))
                    .is_ok()
            );
            Ok(())
        })
        .await
        .await
        .unwrap()
        .unwrap();
        let (after, after_keys) = receive.await.unwrap();
        let changes = self.changes.lock().unwrap();
        assert_eq!(after - self.before, changes.len() as u64);
        let mut counts = BTreeMap::<String, BTreeMap<String, u64>>::new();
        for change in changes.iter() {
            *counts
                .entry(change.table.clone())
                .or_default()
                .entry(change.action.clone())
                .or_default() += 1;
            if let Some(prefix) = owner_prefix {
                let keys = if change.action == "SQLITE_DELETE" {
                    &self.keys
                } else {
                    &after_keys
                };
                let id = &keys[&(change.table.clone(), change.row_id)];
                match change.table.as_str() {
                    "st_meta" => assert_eq!(id, "graph_revision"),
                    "st_files" => assert_eq!(id, &format!("/publication/{prefix}.st")),
                    _ => assert!(
                        id.starts_with(&format!("{prefix}-")),
                        "unexpected changed row: {change:?} {id}"
                    ),
                }
            }
        }
        json!({
            "elapsed_ms": elapsed_ms,
            "sqlite_total_changes_delta": after - self.before,
            "update_hook_events": changes.len(),
            "rows_by_table_and_operation": counts,
            "all_writes_within_file_and_revision": owner_prefix.is_some(),
        })
    }
}

fn publication(index: usize, hash: &str) -> FilePublication {
    let prefix = format!("f{index:04}");
    let path = format!("/publication/{prefix}.st");
    let mut references = vec![SymbolicReferenceRow {
        id: format!("{prefix}-local-ref"),
        from_id: format!("{prefix}-main"),
        target_name: format!("{prefix}-target"),
        target_kind: "pou".to_owned(),
        relationship_type: "CALLS".to_owned(),
        file_path: path.clone(),
        line: Some(3),
        ..SymbolicReferenceRow::default()
    }];
    if index > 0 {
        references.push(SymbolicReferenceRow {
            id: format!("{prefix}-external-ref"),
            target_name: format!("f{:04}-target", index - 1),
            ..references[0].clone()
        });
    }
    FilePublication {
        file: FileRow {
            path: path.clone(),
            hash: hash.to_owned(),
            index_version: 1,
            last_indexed: 1_000,
            ..FileRow::default()
        },
        pous: ["main", "target"]
            .map(|suffix| PouRow {
                id: format!("{prefix}-{suffix}"),
                name: format!("{prefix}-{suffix}"),
                file_path: path.clone(),
                pou_type: "FUNCTION_BLOCK".to_owned(),
                start_line: 1,
                ..PouRow::default()
            })
            .into(),
        variables: (0..8)
            .map(|offset| VariableRow {
                id: format!("{prefix}-v{offset}"),
                pou_id: format!("{prefix}-{}", if offset < 4 { "main" } else { "target" }),
                name: format!("v{offset}"),
                direction: "VAR".to_owned(),
                var_type: "BOOL".to_owned(),
                ..VariableRow::default()
            })
            .collect(),
        types: vec![TypeRow {
            id: format!("{prefix}-type"),
            name: format!("{prefix}-type"),
            file_path: path.clone(),
            type_kind: "STRUCT".to_owned(),
            start_line: 1,
            ..TypeRow::default()
        }],
        variable_lists: vec![VariableListRow {
            id: format!("{prefix}-list"),
            name: "Globals".to_owned(),
            file_path: path.clone(),
            direction: "VAR_GLOBAL".to_owned(),
            ..VariableListRow::default()
        }],
        fields: (0..2)
            .map(|offset| FieldRow {
                id: format!("{prefix}-field{offset}"),
                parent_type_id: format!("{prefix}-type"),
                name: format!("field{offset}"),
                field_type: "BOOL".to_owned(),
                file_path: path.clone(),
                ..FieldRow::default()
            })
            .collect(),
        relationships: vec![RelationshipRow {
            id: format!("{prefix}-uses"),
            from_id: format!("{prefix}-main"),
            to_id: format!("{prefix}-type"),
            relationship_type: "USES_TYPE".to_owned(),
            file_path: path.clone(),
            ..RelationshipRow::default()
        }],
        symbolic_references: references,
        diagnostics: vec![DiagnosticRow {
            id: format!("{prefix}-diagnostic"),
            file_path: path,
            line: 1,
            message: "fixture warning".to_owned(),
            ..DiagnosticRow::default()
        }],
    }
}

fn exclude_file(mut snapshot: GraphSnapshot, file: &str, prefix: &str) -> GraphSnapshot {
    snapshot.revision = 0;
    snapshot.metadata.remove("graph_revision");
    snapshot.files.retain(|row| row.path != file);
    snapshot.pous.retain(|row| row.file_path != file);
    snapshot.types.retain(|row| row.file_path != file);
    snapshot.variables.retain(|row| !row.id.starts_with(prefix));
    snapshot.variable_lists.retain(|row| row.file_path != file);
    snapshot.fields.retain(|row| row.file_path != file);
    snapshot.relationships.retain(|row| row.file_path != file);
    snapshot
        .symbolic_references
        .retain(|row| row.file_path != file);
    snapshot.diagnostics.retain(|row| row.file_path != file);
    snapshot
}

#[tokio::test]
async fn publication_cost_is_confined_to_changed_file_and_dependency_frontier() {
    let mut reports = Vec::new();
    for files in [16, 512] {
        let directory = tempfile::tempdir().unwrap();
        let owner = DbOwner::open(directory.path().join("publication.db"), 8)
            .await
            .unwrap();
        let db = owner.handle();
        let trace = Trace::start(&db).await;
        for index in 0..files {
            db.publish_file(publication(index, "initial"), CancellationToken::new())
                .await
                .unwrap();
        }
        let full = trace.finish(&db, None).await;
        assert_eq!(full["sqlite_total_changes_delta"], 22 * files - 2);
        let before = db.snapshot(CancellationToken::new()).await.unwrap();
        let trace = Trace::start(&db).await;
        for file in db.files(CancellationToken::new()).await.unwrap() {
            let stored = db
                .file(file.path, CancellationToken::new())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(stored.hash, "initial");
            assert_eq!(stored.index_version, 1);
        }
        let unchanged_checks = trace.finish(&db, None).await;
        assert_eq!(unchanged_checks["sqlite_total_changes_delta"], 0);
        assert_eq!(unchanged_checks["update_hook_events"], 0);
        let edited = files / 2;
        let prefix = format!("f{edited:04}");
        let mut next = publication(edited, "body-edit");
        next.pous[0].signature = Some("changed body snapshot".to_owned());
        let path = next.file.path.clone();
        let trace = Trace::start(&db).await;
        db.publish_file(next, CancellationToken::new())
            .await
            .unwrap();
        let edit = trace.finish(&db, Some(&prefix)).await;
        assert_eq!(edit["sqlite_total_changes_delta"], 39);
        let after = db.snapshot(CancellationToken::new()).await.unwrap();
        assert_eq!(after.revision, before.revision + 1);
        assert_eq!(
            exclude_file(after, &path, &format!("{prefix}-")),
            exclude_file(before, &path, &format!("{prefix}-"))
        );
        reports.push(json!({"files": files, "pous": files * 2, "types": files, "variables": files * 8, "full_publication": full, "unchanged_file_checks": unchanged_checks, "single_body_edit": edit, "foreign_facts_hashes_diagnostics_and_incoming_edges_unchanged": true}));
        owner.shutdown().await.unwrap();
    }
    if let Some(output) = std::env::var_os("STGRAPH_WRITE_EVIDENCE") {
        let path = std::path::PathBuf::from(output);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let report = json!({
            "scope": "Store publication write amplification; normal typed DbHandle APIs; SQLite owner test-only update_hook and total_changes; no public raw SQL endpoint",
            "qualification": "Unchanged-file checks are store reads, not a complete indexing run. Product no-op scanning/hash/LSP-skip proof belongs to paired product evidence. Row changes include trigger writes, not disk bytes or SQL statement counts. Unchanged identities/names keep external incoming edges outside the changed definition frontier.",
            "expected_full_row_changes": "22*files-2: first file has one local reference; subsequent files also call previous file",
            "expected_single_body_edit_row_changes": 39,
            "corpora": reports,
        });
        std::fs::write(path, serde_json::to_string_pretty(&report).unwrap() + "\n").unwrap();
    }
}
