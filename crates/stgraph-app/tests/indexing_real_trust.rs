use std::{path::PathBuf, time::Duration};

#[cfg(unix)]
use std::path::Path;

use stgraph_app::{
    indexing::{IndexConfig, IndexEngine, IndexOptions},
    lsp::SessionPolicy,
    store::{DbOwner, GraphSnapshot},
};
use stgraph_core::{planning::INDEX_FORMAT_VERSION, source::SourceSnapshot};
use tokio_util::sync::CancellationToken;

fn pinned_trust() -> PathBuf {
    let path = std::env::var_os("STGRAPH_REAL_TRUST_LSP").expect(
        "build pinned trust-platform and set STGRAPH_REAL_TRUST_LSP to its trust-lsp executable",
    );
    let path = PathBuf::from(path);
    assert!(
        path.is_file(),
        "real Trust executable not found: {}",
        path.display()
    );
    path
}

fn config() -> IndexConfig {
    IndexConfig {
        lsp_path: Some(pinned_trust()),
        session: SessionPolicy {
            readiness_timeout: Duration::from_secs(15),
            diagnostics_timeout: Duration::from_secs(5),
            request_timeout: Duration::from_secs(30),
            ..SessionPolicy::default()
        },
        ..IndexConfig::default()
    }
}

fn graph(snapshot: &GraphSnapshot) -> Vec<(String, String, String, String)> {
    let mut edges = snapshot
        .relationships
        .iter()
        .map(|edge| {
            (
                edge.from_id.clone(),
                edge.to_id.clone(),
                edge.relationship_type.clone(),
                edge.file_path.clone(),
            )
        })
        .collect::<Vec<_>>();
    edges.sort();
    edges
}

#[tokio::test]
#[ignore = "requires the separately built pinned Trust LSP executable"]
async fn real_trust_reuses_a_healthy_session_across_headerless_body_fragments() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path();
    let fixture = root.join("fixture.pou");
    let body = root.join("body.st");
    let consumer = root.join("consumer.st");
    let body_source = "(* Сигнал 😀 *)\r\nIF input > 10 THEN\r\n output := TRUE;\r\nEND_IF;\r\n";
    let sources = [
        (
            &fixture,
            "FUNCTION_BLOCK Fixture\nVAR\n value : INT;\nEND_VAR\nMETHOD Write\n value := 1;\nMETHOD Read : INT\n Read := value;\n",
        ),
        (&body, body_source),
        (
            &consumer,
            "PROGRAM Consumer\nVAR\n controller : Fixture;\nEND_VAR\ncontroller();\nEND_PROGRAM\n",
        ),
    ];
    for (path, source) in sources {
        std::fs::write(path, source).unwrap();
    }
    let owner = DbOwner::open(root.join("graph.db"), 8).await.unwrap();
    let db = owner.handle();
    let mut engine = IndexEngine::new(root.to_path_buf(), db.clone(), config());
    let first = engine
        .index(
            IndexOptions {
                file_paths: Some(vec![fixture.clone()]),
                ..IndexOptions::default()
            },
            CancellationToken::new(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(first.indexed_files, 1, "{first:?}");
    assert_eq!(first.errors, 0, "{first:?}");
    let process = engine.lsp_process_id().unwrap();
    let subsequent = engine
        .index(
            IndexOptions {
                file_paths: Some(vec![body.clone(), consumer.clone()]),
                ..IndexOptions::default()
            },
            CancellationToken::new(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(subsequent.indexed_files, 2, "{subsequent:?}");
    assert_eq!(subsequent.errors, 0, "{subsequent:?}");
    assert_eq!(engine.lsp_process_id(), Some(process));
    let snapshot = db.snapshot(CancellationToken::new()).await.unwrap();
    let body_path = body.to_string_lossy();
    let stored_body = snapshot
        .files
        .iter()
        .find(|file| file.path == body_path)
        .unwrap();
    assert_eq!(
        stored_body.hash,
        SourceSnapshot::from_utf8_bytes(body_source.as_bytes().to_vec())
            .revision()
            .to_string()
    );
    assert_eq!(stored_body.index_version, i64::from(INDEX_FORMAT_VERSION));
    assert_eq!((stored_body.pou_count, stored_body.var_count), (0, 0));
    assert!(snapshot.pous.iter().all(|pou| pou.file_path != body_path));
    assert!(snapshot.types.iter().all(|ty| ty.file_path != body_path));
    assert!(
        snapshot
            .relationships
            .iter()
            .all(|edge| edge.file_path != body_path)
    );
    assert!(
        snapshot
            .diagnostics
            .iter()
            .any(|diagnostic| diagnostic.file_path == body_path)
    );
    for suffix in [":Fixture", ":Fixture.Write", ":Fixture.Read", ":Consumer"] {
        assert!(
            snapshot.pous.iter().any(|pou| pou.id.ends_with(suffix)),
            "{:?}",
            snapshot.pous
        );
    }
    assert!(
        snapshot
            .relationships
            .iter()
            .any(|edge| edge.relationship_type == "CALLS"
                && edge.from_id.ends_with(":Consumer")
                && edge.file_path == consumer.to_string_lossy()
                && edge.to_id.ends_with(":Fixture")),
        "{:?}",
        snapshot.relationships
    );
    let repeated = engine
        .index(
            IndexOptions {
                force_reindex: true,
                file_paths: Some(vec![consumer.clone(), body.clone(), fixture.clone()]),
                ..IndexOptions::default()
            },
            CancellationToken::new(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(repeated.indexed_files, 3, "{repeated:?}");
    assert_eq!(repeated.errors, 0, "{repeated:?}");
    assert_eq!(engine.lsp_process_id(), Some(process));
    assert_eq!(
        graph(&snapshot),
        graph(&db.snapshot(CancellationToken::new()).await.unwrap())
    );
    for (path, source) in sources {
        assert_eq!(std::fs::read(path).unwrap(), source.as_bytes());
    }
    engine.shutdown().await.unwrap();
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{process}")).exists());
    owner.shutdown().await.unwrap();
}

#[tokio::test]
#[ignore = "requires the separately built pinned Trust LSP executable"]
async fn real_trust_indexes_codesys_fragments_without_pou_terminators() {
    let temporary = tempfile::tempdir().unwrap();
    let files = [
        (
            "codesys_program.pou",
            "(* Насос 😀 *)\r\nPROGRAM Pump\r\nVAR\r\n enabled : BOOL;\r\nEND_VAR\r\nenabled := TRUE;\r\nACTION Start\r\n enabled := TRUE;\r\nACTION Stop\r\n enabled := FALSE;\r\n",
        ),
        (
            "codesys_fb.st",
            "FUNCTION_BLOCK FB_Counter\nVAR\n count : INT;\nEND_VAR\nMETHOD Run\n count := count + 1;\nACTION Reset\n count := 0;\n",
        ),
        (
            "codesys_function.st",
            "FUNCTION DoubleValue : INT\nVAR_INPUT\n value : INT;\nEND_VAR\nDoubleValue := value * 2;\n",
        ),
    ];
    for (name, source) in files {
        std::fs::write(temporary.path().join(name), source).unwrap();
    }
    let owner = DbOwner::open(temporary.path().join("graph.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), db.clone(), config());
    let first = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(first.indexed_files, 3, "{first:?}");
    assert_eq!(first.errors, 0, "{first:?}");
    let process = engine.lsp_process_id().unwrap();
    let snapshot = db.snapshot(CancellationToken::new()).await.unwrap();
    assert_eq!(snapshot.pous.len(), 7, "{:?}", snapshot.pous);
    assert_eq!(snapshot.variables.len(), 3, "{:?}", snapshot.variables);
    for (name, line, id_suffix) in [
        ("Pump", 2, ":Pump"),
        ("Start", 7, ":Pump.Start"),
        ("Stop", 9, ":Pump.Stop"),
        ("FB_Counter", 1, ":FB_Counter"),
        ("Run", 5, ":FB_Counter.Run"),
        ("Reset", 7, ":FB_Counter.Reset"),
        ("DoubleValue", 1, ":DoubleValue"),
    ] {
        assert!(
            snapshot.pous.iter().any(|pou| pou.name == name
                && pou.start_line == line
                && pou.id.ends_with(id_suffix)),
            "missing original scoped declaration {name}: {:?}",
            snapshot.pous
        );
    }
    for expected in [
        "expected END_PROGRAM",
        "expected END_FUNCTION_BLOCK",
        "expected END_FUNCTION",
        "expected END_ACTION",
    ] {
        assert!(
            snapshot
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.message.contains(expected)),
            "missing diagnostic {expected}: {:?}",
            snapshot.diagnostics
        );
    }
    for (name, source) in files {
        assert_eq!(
            std::fs::read(temporary.path().join(name)).unwrap(),
            source.as_bytes()
        );
    }
    let unchanged = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(unchanged.indexed_files, 0, "{unchanged:?}");
    assert_eq!(unchanged.skipped_files, 3, "{unchanged:?}");
    assert_eq!(unchanged.errors, 0, "{unchanged:?}");
    assert_eq!(engine.lsp_process_id(), Some(process));
    assert_eq!(
        db.snapshot(CancellationToken::new()).await.unwrap(),
        snapshot
    );
    std::fs::write(
        temporary.path().join(files[1].0),
        files[1].1.replace("count + 1", "count + 2"),
    )
    .unwrap();
    let edited = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(edited.indexed_files, 1, "{edited:?}");
    assert_eq!(edited.skipped_files, 2, "{edited:?}");
    assert_eq!(edited.errors, 0, "{edited:?}");
    assert_eq!(engine.lsp_process_id(), Some(process));
    assert_eq!(
        db.snapshot(CancellationToken::new())
            .await
            .unwrap()
            .pous
            .len(),
        7
    );
    engine.shutdown().await.unwrap();
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{process}")).exists());
    owner.shutdown().await.unwrap();
}

#[tokio::test]
#[ignore = "requires the separately built pinned Trust LSP executable"]
async fn real_trust_indexes_utf16_incremental_edits_rename_delete_and_relinks() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("проект😀");
    std::fs::create_dir(&root).unwrap();
    let child = root.join("_common.st");
    let child_source =
        "FUNCTION_BLOCK Child\nVAR_INPUT\n Value : INT;\nEND_VAR\nEND_FUNCTION_BLOCK\n";
    std::fs::write(&child, child_source).unwrap();
    let main = root.join("main.st");
    let main_source = "\u{feff}(* Русский 😀 *) PROGRAM Main\r\nVAR\r\n instance : Child;\r\nEND_VAR\r\ninstance(Value := 3);\r\nEND_PROGRAM\r\n";
    std::fs::write(&main, main_source).unwrap();
    let owner = DbOwner::open(root.join("graph.db"), 8).await.unwrap();
    let db = owner.handle();
    let mut engine = IndexEngine::new(root.clone(), db.clone(), config());
    let first = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(first.indexed_files, 2, "{first:?}");
    assert_eq!(first.errors, 0, "{first:?}");
    let initial = db.snapshot(CancellationToken::new()).await.unwrap();
    assert_eq!(initial.pous.len(), 2);
    assert_eq!(initial.variables.len(), 2);
    assert!(
        initial
            .pous
            .iter()
            .any(|pou| pou.name == "Main" && pou.start_line == 1 && pou.end_line == Some(6))
    );
    assert!(
        initial
            .symbolic_references
            .iter()
            .any(|reference| reference.relationship_type == "CALLS"
                && reference.target_name == "Child"
                && reference.target_file.is_some())
    );
    assert!(
        initial
            .relationships
            .iter()
            .any(|edge| edge.relationship_type == "CALLS")
    );
    let first_process = engine.lsp_process_id().unwrap();
    let unchanged = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(unchanged.skipped_files, 2);
    assert_eq!(engine.lsp_process_id(), Some(first_process));

    std::fs::write(&main, main_source.replace("3)", "4)")).unwrap();
    let edit = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(edit.indexed_files, 1, "{edit:?}");
    assert_eq!(edit.skipped_files, 1);
    assert_eq!(edit.errors, 0);
    assert_eq!(
        graph(&initial),
        graph(&db.snapshot(CancellationToken::new()).await.unwrap())
    );

    let renamed = root.join("renamed.st");
    std::fs::rename(&child, &renamed).unwrap();
    let moved = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(moved.removed_files, [child.to_string_lossy().into_owned()]);
    assert_eq!(moved.indexed_files, 2, "{moved:?}");
    assert_eq!(moved.errors, 0, "{moved:?}");
    assert_ne!(engine.lsp_process_id(), Some(first_process));
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{first_process}")).exists());
    let moved_snapshot = db.snapshot(CancellationToken::new()).await.unwrap();
    assert!(
        moved_snapshot
            .relationships
            .iter()
            .any(|edge| edge.relationship_type == "CALLS" && edge.to_id.contains("renamed.st"))
    );
    assert!(
        moved_snapshot
            .symbolic_references
            .iter()
            .filter(|reference| reference.relationship_type == "CALLS")
            .all(|reference| !reference
                .target_file
                .as_deref()
                .unwrap_or("")
                .ends_with("_common.st"))
    );

    std::fs::remove_file(&renamed).unwrap();
    let deleted = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(
        deleted.removed_files,
        [renamed.to_string_lossy().into_owned()]
    );
    assert_eq!(deleted.indexed_files, 1, "{deleted:?}");
    assert_eq!(deleted.errors, 0, "{deleted:?}");
    let deleted_snapshot = db.snapshot(CancellationToken::new()).await.unwrap();
    assert_eq!(deleted_snapshot.pous.len(), 1);
    assert!(
        deleted_snapshot
            .relationships
            .iter()
            .all(|edge| edge.relationship_type != "CALLS")
    );

    std::fs::write(&renamed, child_source).unwrap();
    let restored = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(restored.indexed_files, 1, "{restored:?}");
    assert_eq!(restored.errors, 0, "{restored:?}");
    let incremental = db.snapshot(CancellationToken::new()).await.unwrap();
    assert!(
        incremental
            .relationships
            .iter()
            .any(|edge| edge.relationship_type == "CALLS")
    );
    let rebuilt = engine
        .index(
            IndexOptions {
                force_reindex: true,
                ..IndexOptions::default()
            },
            CancellationToken::new(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(rebuilt.indexed_files, 2, "{rebuilt:?}");
    assert_eq!(rebuilt.errors, 0, "{rebuilt:?}");
    assert_eq!(
        graph(&incremental),
        graph(&db.snapshot(CancellationToken::new()).await.unwrap())
    );
    let before_cold_open = db.snapshot(CancellationToken::new()).await.unwrap();
    #[cfg(target_os = "linux")]
    let final_process = engine.lsp_process_id().unwrap();
    engine.shutdown().await.unwrap();
    #[cfg(target_os = "linux")]
    assert!(!Path::new(&format!("/proc/{final_process}")).exists());

    let mut engine = IndexEngine::new(root, db.clone(), config());
    let unchanged = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(unchanged.indexed_files, 0, "{unchanged:?}");
    assert_eq!(unchanged.skipped_files, 2, "{unchanged:?}");
    assert_eq!(unchanged.errors, 0, "{unchanged:?}");
    assert!(engine.lsp_process_id().is_none());
    let after_cold_open = db.snapshot(CancellationToken::new()).await.unwrap();
    assert_eq!(before_cold_open.files, after_cold_open.files);
    assert_eq!(before_cold_open.pous, after_cold_open.pous);
    assert_eq!(before_cold_open.variables, after_cold_open.variables);
    assert_eq!(
        before_cold_open.relationships,
        after_cold_open.relationships
    );
    assert_eq!(before_cold_open.diagnostics, after_cold_open.diagnostics);
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
#[ignore = "requires the separately built pinned Trust LSP executable"]
async fn real_trust_keeps_logical_workspace_aliases_in_definitions_and_call_targets() {
    let temporary = tempfile::tempdir().unwrap();
    let actual = temporary.path().join("physical");
    let alias = temporary.path().join("logical");
    std::fs::create_dir(&actual).unwrap();
    std::os::unix::fs::symlink(&actual, &alias).unwrap();
    std::fs::write(
        actual.join("_common.st"),
        "FUNCTION_BLOCK Child\nEND_FUNCTION_BLOCK\n",
    )
    .unwrap();
    std::fs::write(
        actual.join("main.st"),
        "PROGRAM Main\nVAR\n instance : Child;\nEND_VAR\ninstance();\nEND_PROGRAM\n",
    )
    .unwrap();
    let manager = stgraph_app::workspace::WorkspaceManager::new(temporary.path().to_path_buf());
    let workspace = manager.get(Some("logical")).await.unwrap();
    let shared = manager.get(Some("physical")).await.unwrap();
    assert!(std::sync::Arc::ptr_eq(&workspace, &shared));
    assert_eq!(workspace.root(), alias);
    let result = workspace
        .index(
            IndexOptions {
                lsp_path: Some(pinned_trust()),
                ..IndexOptions::default()
            },
            CancellationToken::new(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(result.errors, 0, "{result:?}");
    assert_eq!(result.indexed_files, 2, "{result:?}");
    let snapshot = workspace
        .db()
        .snapshot(CancellationToken::new())
        .await
        .unwrap();
    assert!(
        snapshot
            .pous
            .iter()
            .all(|pou| Path::new(&pou.file_path).starts_with(&alias))
    );
    assert!(
        snapshot
            .symbolic_references
            .iter()
            .any(|reference| reference.relationship_type == "CALLS"
                && reference.target_file.as_deref() == alias.join("_common.st").to_str())
    );
    assert!(
        snapshot
            .relationships
            .iter()
            .any(|edge| edge.relationship_type == "CALLS")
    );
    manager.shutdown().await.unwrap();
}
