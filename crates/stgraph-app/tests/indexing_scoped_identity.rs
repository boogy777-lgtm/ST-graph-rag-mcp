use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::Duration,
};

use stgraph_app::{
    indexing::{IndexConfig, IndexEngine, IndexOptions},
    lsp::SessionPolicy,
    store::{DbOwner, FilePublication, FileRow, GraphSnapshot, PouRow, RelationshipRow, TypeRow},
};
use stgraph_core::{planning::INDEX_FORMAT_VERSION, source::SourceSnapshot};
use tokio_util::sync::CancellationToken;

const SCOPED_SOURCE: &str = "TYPE E_Mode : (MANUAL, FAULT); END_TYPE
TYPE E_Phase : (IDLE, FAULT); END_TYPE
TYPE First
 xFault : BOOL;
END_TYPE
TYPE Second
 xFault : BOOL;
END_TYPE
TYPE ST_Config : STRUCT
 xFault : BOOL;
 FaultWord : WORD;
END_STRUCT END_TYPE
FUNCTION_BLOCK FB_Left
VAR
 mode : E_Mode;
 config : ST_Config := (
  xFault := FALSE,
  FaultWord := WORD#0
 );
END_VAR
METHOD Run
VAR
 state : E_Mode;
END_VAR
END_METHOD
END_FUNCTION_BLOCK
FUNCTION_BLOCK FB_Right
VAR
 mode : E_Phase;
 config : ST_Config := (
  xFault := TRUE,
  FaultWord := WORD#1
 );
END_VAR
METHOD Run
VAR
 state : E_Phase;
END_VAR
END_METHOD
END_FUNCTION_BLOCK
";

fn config() -> IndexConfig {
    let path = PathBuf::from(std::env::var_os("STGRAPH_REAL_TRUST_LSP").expect(
        "build pinned trust-platform and set STGRAPH_REAL_TRUST_LSP to its trust-lsp executable",
    ));
    assert!(path.is_file(), "real Trust not found: {}", path.display());
    IndexConfig {
        lsp_path: Some(path),
        session: SessionPolicy {
            readiness_timeout: Duration::from_secs(15),
            request_timeout: Duration::from_secs(30),
            ..SessionPolicy::default()
        },
        ..IndexConfig::default()
    }
}

fn identities(snapshot: &GraphSnapshot) -> BTreeSet<&str> {
    let ids = snapshot
        .pous
        .iter()
        .map(|row| row.id.as_str())
        .chain(snapshot.types.iter().map(|row| row.id.as_str()))
        .chain(snapshot.variables.iter().map(|row| row.id.as_str()))
        .chain(snapshot.fields.iter().map(|row| row.id.as_str()))
        .collect::<BTreeSet<_>>();
    assert_eq!(
        ids.len(),
        snapshot.pous.len()
            + snapshot.types.len()
            + snapshot.variables.len()
            + snapshot.fields.len()
    );
    for edge in &snapshot.relationships {
        assert!(ids.contains(edge.from_id.as_str()), "{edge:?}");
        assert!(ids.contains(edge.to_id.as_str()), "{edge:?}");
    }
    for reference in &snapshot.symbolic_references {
        assert!(ids.contains(reference.from_id.as_str()), "{reference:?}");
    }
    ids
}

fn semantic_snapshot(mut snapshot: GraphSnapshot) -> GraphSnapshot {
    snapshot.revision = 0;
    snapshot.metadata.remove("graph_revision");
    for file in &mut snapshot.files {
        file.last_indexed = 0;
    }
    for pou in &mut snapshot.pous {
        pou.created_at = 0;
        pou.updated_at = 0;
    }
    for ty in &mut snapshot.types {
        ty.created_at = 0;
    }
    for diagnostic in &mut snapshot.diagnostics {
        diagnostic.created_at = 0;
    }
    snapshot
}

#[tokio::test]
#[ignore = "requires the separately built pinned Trust LSP executable"]
async fn real_trust_keeps_scoped_members_methods_and_initializer_variables_distinct() {
    let temporary = tempfile::tempdir().unwrap();
    let file = temporary.path().join("scoped.st");
    std::fs::write(&file, SCOPED_SOURCE).unwrap();
    let file_path = file.to_string_lossy();
    let owner = DbOwner::open(temporary.path().join("graph.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), db.clone(), config());
    let result = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(result.indexed_files, 1, "{result:?}");
    assert_eq!(result.errors, 0, "{result:?}");
    let snapshot = db.snapshot(CancellationToken::new()).await.unwrap();
    let ids = identities(&snapshot);
    assert_eq!(snapshot.pous.len(), 8);
    assert_eq!(snapshot.types.len(), 5);
    assert_eq!(snapshot.variables.len(), 6);
    assert_eq!(
        snapshot.files[0].index_version,
        i64::from(INDEX_FORMAT_VERSION)
    );
    for (owner, members) in [
        ("E_Mode", ["MANUAL", "FAULT"]),
        ("E_Phase", ["IDLE", "FAULT"]),
    ] {
        let parent = format!("st:type:{file_path}:{owner}");
        for member in members {
            let id = format!("st:{file_path}:{owner}.{member}");
            assert!(ids.contains(id.as_str()), "missing {id}");
            assert!(snapshot.relationships.iter().any(|edge| {
                edge.relationship_type == "CONTAINS" && edge.from_id == parent && edge.to_id == id
            }));
        }
    }
    for owner in ["First", "Second"] {
        let id = format!("st:type:{file_path}:{owner}.xFault");
        assert!(
            ids.contains(id.as_str()),
            "missing recovered owner for {id}"
        );
    }
    assert!(!ids.contains(format!("st:type:{file_path}:xFault").as_str()));
    assert!(!ids.contains(format!("st:{file_path}:FAULT").as_str()));
    for (owner, enum_type) in [("FB_Left", "E_Mode"), ("FB_Right", "E_Phase")] {
        let pou_id = format!("st:{file_path}:{owner}");
        let method_id = format!("{pou_id}.Run");
        assert!(snapshot.relationships.iter().any(|edge| {
            edge.relationship_type == "CONTAINS"
                && edge.from_id == pou_id
                && edge.to_id == method_id
        }));
        let variables = snapshot
            .variables
            .iter()
            .filter(|variable| variable.pou_id == pou_id)
            .map(|variable| (variable.name.as_str(), variable.var_type.as_str()))
            .collect::<BTreeSet<_>>();
        assert_eq!(
            variables,
            BTreeSet::from([("mode", enum_type), ("config", "ST_Config")])
        );
        let method_variables = snapshot
            .variables
            .iter()
            .filter(|variable| variable.pou_id == method_id)
            .map(|variable| (variable.name.as_str(), variable.var_type.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(method_variables, [("state", enum_type)]);
        for source in [&pou_id, &method_id] {
            assert!(snapshot.relationships.iter().any(|edge| {
                edge.relationship_type == "USES_TYPE"
                    && &edge.from_id == source
                    && edge.to_id == format!("st:type:{file_path}:{enum_type}")
            }));
        }
        assert!(snapshot.relationships.iter().any(|edge| {
            edge.relationship_type == "USES_TYPE"
                && edge.from_id == pou_id
                && edge.to_id == format!("st:type:{file_path}:ST_Config")
        }));
    }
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
    assert_eq!(rebuilt.indexed_files, 1, "{rebuilt:?}");
    assert_eq!(rebuilt.errors, 0, "{rebuilt:?}");
    let after_rebuild = db.snapshot(CancellationToken::new()).await.unwrap();
    identities(&after_rebuild);
    assert_eq!(
        semantic_snapshot(snapshot),
        semantic_snapshot(after_rebuild.clone())
    );
    engine.shutdown().await.unwrap();
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), db.clone(), config());
    let unchanged = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(unchanged.indexed_files, 0, "{unchanged:?}");
    assert_eq!(unchanged.skipped_files, 1, "{unchanged:?}");
    assert_eq!(unchanged.errors, 0, "{unchanged:?}");
    assert!(engine.lsp_process_id().is_none());
    assert_eq!(
        after_rebuild,
        db.snapshot(CancellationToken::new()).await.unwrap()
    );
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
#[ignore = "requires the separately built pinned Trust LSP executable"]
async fn real_trust_upgrades_unchanged_version_one_source_and_replaces_legacy_member_edges() {
    let temporary = tempfile::tempdir().unwrap();
    let file = temporary.path().join("enum.st");
    let source = "TYPE E_Mode : (FAULT); END_TYPE\n";
    std::fs::write(&file, source).unwrap();
    let file_path = file.to_string_lossy().into_owned();
    let hash = SourceSnapshot::from_utf8_bytes(source.as_bytes().to_vec())
        .revision()
        .to_string();
    let type_id = format!("st:type:{file_path}:E_Mode");
    let legacy_id = format!("st:{file_path}:FAULT");
    let legacy_edge = format!("st:rel:{file_path}:E_Mode->{file_path}:FAULT");
    let owner = DbOwner::open(temporary.path().join("graph.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let settings = config();
    db.configure_analyzer(
        settings
            .lsp_path
            .as_ref()
            .unwrap()
            .to_string_lossy()
            .into_owned(),
        CancellationToken::new(),
    )
    .await
    .unwrap();
    db.publish_file(
        FilePublication {
            file: FileRow {
                path: file_path.clone(),
                hash: hash.clone(),
                last_indexed: 123,
                pou_count: 1,
                var_count: 0,
                index_version: 1,
            },
            pous: vec![PouRow {
                id: legacy_id.clone(),
                name: "FAULT".into(),
                pou_type: "ENUM_MEMBER".into(),
                file_path: file_path.clone(),
                start_line: 1,
                namespace: Some("E_Mode".into()),
                created_at: 123,
                updated_at: 123,
                ..PouRow::default()
            }],
            types: vec![TypeRow {
                id: type_id.clone(),
                name: "E_Mode".into(),
                type_kind: "ENUM".into(),
                file_path: file_path.clone(),
                start_line: 1,
                created_at: 123,
                ..TypeRow::default()
            }],
            relationships: vec![RelationshipRow {
                id: legacy_edge.clone(),
                from_id: type_id.clone(),
                to_id: legacy_id.clone(),
                relationship_type: "CONTAINS".into(),
                file_path: file_path.clone(),
                ..RelationshipRow::default()
            }],
            ..FilePublication::default()
        },
        CancellationToken::new(),
    )
    .await
    .unwrap();
    let before = db.snapshot(CancellationToken::new()).await.unwrap();
    assert_eq!(before.files[0].hash, hash);
    assert_eq!(before.files[0].index_version, 1);
    assert!(identities(&before).contains(legacy_id.as_str()));
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), db.clone(), settings);
    let result = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(result.indexed_files, 1, "{result:?}");
    assert_eq!(result.skipped_files, 0, "{result:?}");
    assert_eq!(result.errors, 0, "{result:?}");
    let migrated = db.snapshot(CancellationToken::new()).await.unwrap();
    assert_eq!(migrated.files[0].hash, hash);
    assert_eq!(
        migrated.files[0].index_version,
        i64::from(INDEX_FORMAT_VERSION)
    );
    assert_eq!(migrated.pous.len(), 1);
    assert_eq!(migrated.types.len(), 1);
    let scoped_id = format!("st:{file_path}:E_Mode.FAULT");
    assert!(identities(&migrated).contains(scoped_id.as_str()));
    assert!(!identities(&migrated).contains(legacy_id.as_str()));
    assert_eq!(migrated.relationships.len(), 1);
    assert_eq!(migrated.relationships[0].from_id, type_id);
    assert_eq!(migrated.relationships[0].to_id, scoped_id);
    assert_ne!(migrated.relationships[0].id, legacy_edge);
    assert_eq!(migrated.types[0].created_at, before.types[0].created_at);
    engine.shutdown().await.unwrap();
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), db.clone(), config());
    let unchanged = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(unchanged.indexed_files, 0, "{unchanged:?}");
    assert_eq!(unchanged.skipped_files, 1, "{unchanged:?}");
    assert_eq!(unchanged.errors, 0, "{unchanged:?}");
    assert!(engine.lsp_process_id().is_none());
    assert_eq!(
        migrated,
        db.snapshot(CancellationToken::new()).await.unwrap()
    );
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
#[ignore = "requires the separately built pinned Trust LSP executable"]
async fn real_trust_preserves_colliding_diagnostics_from_multiple_source_definitions() {
    let temporary = tempfile::tempdir().unwrap();
    std::fs::write(temporary.path().join("scoped.st"), SCOPED_SOURCE).unwrap();
    for name in ["fourth.st", "second.st", "third.st"] {
        std::fs::write(
            temporary.path().join(name),
            "TYPE E_Mode : (FAULT); END_TYPE\nFUNCTION_BLOCK FB_Left\nVAR\n missing : NotDefined;\nEND_VAR\nEND_FUNCTION_BLOCK\n",
        )
        .unwrap();
    }
    let owner = DbOwner::open(temporary.path().join("graph.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let mut engine = IndexEngine::new(temporary.path().to_path_buf(), db.clone(), config());
    let result = engine
        .index(IndexOptions::default(), CancellationToken::new(), None)
        .await
        .unwrap();
    assert_eq!(result.indexed_files, 4, "{result:?}");
    assert_eq!(result.errors, 0, "{result:?}");
    let snapshot = db.snapshot(CancellationToken::new()).await.unwrap();
    identities(&snapshot);
    let mut diagnostics_by_location = BTreeMap::<_, Vec<_>>::new();
    for diagnostic in &snapshot.diagnostics {
        diagnostics_by_location
            .entry((
                &diagnostic.file_path,
                diagnostic.line,
                diagnostic.column,
                &diagnostic.message,
            ))
            .or_default()
            .push(diagnostic);
    }
    let collisions = diagnostics_by_location
        .values()
        .filter(|diagnostics| diagnostics.len() > 1)
        .collect::<Vec<_>>();
    assert!(
        !collisions.is_empty(),
        "fixture must exercise colliding diagnostics"
    );
    for diagnostics in collisions {
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| diagnostic.id.contains(":sha256:"))
        );
        assert_eq!(
            diagnostics
                .iter()
                .map(|diagnostic| &diagnostic.id)
                .collect::<BTreeSet<_>>()
                .len(),
            diagnostics.len()
        );
    }
    assert_eq!(
        snapshot
            .diagnostics
            .iter()
            .map(|diagnostic| &diagnostic.id)
            .collect::<BTreeSet<_>>()
            .len(),
        snapshot.diagnostics.len()
    );
    engine.shutdown().await.unwrap();
    owner.shutdown().await.unwrap();
}
