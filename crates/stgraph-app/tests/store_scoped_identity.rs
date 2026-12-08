use std::collections::BTreeSet;

use stgraph_app::store::*;
use stgraph_core::planning::INDEX_FORMAT_VERSION;
use tokio_util::sync::CancellationToken;

fn token() -> CancellationToken {
    CancellationToken::new()
}

fn publication(
    path: &str,
    hash: &str,
    pous: &[(&str, &str)],
    types: &[(&str, &str)],
) -> FilePublication {
    FilePublication {
        file: FileRow {
            path: path.to_owned(),
            hash: hash.to_owned(),
            last_indexed: 100,
            index_version: i64::from(INDEX_FORMAT_VERSION),
            ..FileRow::default()
        },
        pous: pous
            .iter()
            .map(|(id, name)| PouRow {
                id: (*id).to_owned(),
                name: (*name).to_owned(),
                pou_type: "METHOD".to_owned(),
                file_path: path.to_owned(),
                start_line: 1,
                created_at: 10,
                updated_at: 20,
                ..PouRow::default()
            })
            .collect(),
        types: types
            .iter()
            .map(|(id, name)| TypeRow {
                id: (*id).to_owned(),
                name: (*name).to_owned(),
                type_kind: "TYPE".to_owned(),
                file_path: path.to_owned(),
                start_line: 1,
                created_at: 10,
                ..TypeRow::default()
            })
            .collect(),
        ..FilePublication::default()
    }
}

fn reference(id: &str, target_name: &str, target_kind: &str) -> SymbolicReferenceRow {
    SymbolicReferenceRow {
        id: id.to_owned(),
        from_id: "st:/w/caller.st:Caller".to_owned(),
        target_name: target_name.to_owned(),
        target_kind: target_kind.to_owned(),
        relationship_type: if target_kind == "type" {
            "USES_TYPE"
        } else {
            "CALLS"
        }
        .to_owned(),
        file_path: "/w/caller.st".to_owned(),
        line: Some(2),
        ..SymbolicReferenceRow::default()
    }
}

fn caller(references: &[(&str, &str, &str)]) -> FilePublication {
    let mut facts = publication(
        "/w/caller.st",
        "caller",
        &[("st:/w/caller.st:Caller", "Caller")],
        &[],
    );
    facts.symbolic_references = references
        .iter()
        .map(|(id, target, kind)| reference(id, target, kind))
        .collect();
    facts
}

fn target(snapshot: &GraphSnapshot, id: &str) -> Option<String> {
    snapshot
        .relationships
        .iter()
        .find(|row| row.id == id)
        .map(|row| row.to_id.clone())
}

fn assert_no_dangling(snapshot: &GraphSnapshot) {
    let ids: BTreeSet<_> = snapshot
        .pous
        .iter()
        .map(|row| row.id.as_str())
        .chain(snapshot.types.iter().map(|row| row.id.as_str()))
        .collect();
    for edge in &snapshot.relationships {
        assert!(
            ids.contains(edge.from_id.as_str()),
            "missing source: {edge:?}"
        );
        assert!(
            ids.contains(edge.to_id.as_str()),
            "missing target: {edge:?}"
        );
    }
}

#[tokio::test]
async fn scoped_targets_relink_after_legacy_replacement_rename_deletion_and_restart() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("scope.db");
    let owner = DbOwner::open(path.clone(), 8).await.unwrap();
    let db = owner.handle();
    db.publish_file(
        caller(&[
            ("motor", "Motor.Run", "pou"),
            ("engine", "Engine.Run", "pou"),
            ("bare", "Run", "pou"),
            ("wrong-owner", "Unknown.Run", "pou"),
            ("mode", "Config.Mode", "type"),
        ]),
        token(),
    )
    .await
    .unwrap();
    let mut legacy = publication(
        "/w/targets.st",
        "unchanged-source",
        &[("st:/w/targets.st:Run", "Run")],
        &[("st:type:/w/targets.st:Mode", "Mode")],
    );
    legacy.file.index_version = 1;
    db.publish_file(legacy, token()).await.unwrap();
    let old = db.snapshot(token()).await.unwrap();
    assert_eq!(
        target(&old, "bare").as_deref(),
        Some("st:/w/targets.st:Run")
    );
    assert!(target(&old, "motor").is_none());
    assert!(target(&old, "mode").is_none());

    let mut scoped = publication(
        "/w/targets.st",
        "unchanged-source",
        &[
            ("st:/w/targets.st:Motor", "Motor"),
            ("st:/w/targets.st:Motor.Run", "Run"),
            ("st:/w/targets.st:Valve.Run", "Run"),
        ],
        &[("st:type:/w/targets.st:Config.Mode", "Mode")],
    );
    scoped.relationships.push(RelationshipRow {
        id: "contains-motor".to_owned(),
        from_id: "st:/w/targets.st:Motor".to_owned(),
        to_id: "st:/w/targets.st:Motor.Run".to_owned(),
        relationship_type: "CONTAINS".to_owned(),
        file_path: "/w/targets.st".to_owned(),
        ..RelationshipRow::default()
    });
    db.publish_file(scoped.clone(), token()).await.unwrap();
    let migrated = db.snapshot(token()).await.unwrap();
    assert_eq!(
        target(&migrated, "motor").as_deref(),
        Some("st:/w/targets.st:Motor.Run")
    );
    assert_eq!(
        target(&migrated, "mode").as_deref(),
        Some("st:type:/w/targets.st:Config.Mode")
    );
    assert_eq!(
        target(&migrated, "contains-motor").as_deref(),
        Some("st:/w/targets.st:Motor.Run")
    );
    assert!(target(&migrated, "bare").is_none());
    assert!(target(&migrated, "wrong-owner").is_none());
    assert!(
        migrated
            .pous
            .iter()
            .all(|row| row.id != "st:/w/targets.st:Run")
    );
    assert!(
        migrated
            .types
            .iter()
            .all(|row| row.id != "st:type:/w/targets.st:Mode")
    );
    assert_eq!(migrated.symbolic_references.len(), 5);
    assert_no_dangling(&migrated);

    let renamed = publication(
        "/w/targets.st",
        "renamed",
        &[
            ("st:/w/targets.st:Engine.Run", "Run"),
            ("st:/w/targets.st:Valve.Run", "Run"),
        ],
        &[("st:type:/w/targets.st:Config.Mode", "Mode")],
    );
    db.publish_file(renamed, token()).await.unwrap();
    let renamed = db.snapshot(token()).await.unwrap();
    assert!(target(&renamed, "motor").is_none());
    assert!(target(&renamed, "contains-motor").is_none());
    assert_eq!(
        target(&renamed, "engine").as_deref(),
        Some("st:/w/targets.st:Engine.Run")
    );
    assert_eq!(
        target(&renamed, "mode").as_deref(),
        Some("st:type:/w/targets.st:Config.Mode")
    );
    assert_no_dangling(&renamed);

    db.remove_files(vec!["/w/targets.st".to_owned()], token())
        .await
        .unwrap();
    let deleted = db.snapshot(token()).await.unwrap();
    assert!(deleted.relationships.is_empty());
    assert_eq!(deleted.symbolic_references.len(), 5);
    owner.shutdown().await.unwrap();

    let owner = DbOwner::open(path, 8).await.unwrap();
    let db = owner.handle();
    scoped.pous.reverse();
    db.publish_file(scoped, token()).await.unwrap();
    let restored = db.snapshot(token()).await.unwrap();
    assert_eq!(
        target(&restored, "motor").as_deref(),
        Some("st:/w/targets.st:Motor.Run")
    );
    assert_eq!(
        target(&restored, "mode").as_deref(),
        Some("st:type:/w/targets.st:Config.Mode")
    );
    assert!(target(&restored, "engine").is_none());
    assert!(target(&restored, "bare").is_none());
    assert_no_dangling(&restored);
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn duplicate_enum_members_resolve_only_the_requested_qualified_owner() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("enum.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let mut definitions = publication(
        "/w/enums.st",
        "enums",
        &[
            ("st:/w/enums.st:E_Motor.FAULT", "FAULT"),
            ("st:/w/enums.st:E_Valve.FAULT", "FAULT"),
        ],
        &[],
    );
    for row in &mut definitions.pous {
        row.pou_type = "ENUM_MEMBER".to_owned();
    }
    db.publish_file(definitions, token()).await.unwrap();
    let mut facts = caller(&[
        ("motor", "e_motor.FAULT", "pou"),
        ("valve", "E_Valve.fault", "pou"),
        ("bare", "FAULT", "pou"),
        ("wrong", "E_Other.FAULT", "pou"),
    ]);
    for row in &mut facts.symbolic_references {
        row.relationship_type = "REFERENCES".to_owned();
    }
    db.publish_file(facts, token()).await.unwrap();
    let snapshot = db.snapshot(token()).await.unwrap();
    assert_eq!(
        target(&snapshot, "motor").as_deref(),
        Some("st:/w/enums.st:E_Motor.FAULT")
    );
    assert_eq!(
        target(&snapshot, "valve").as_deref(),
        Some("st:/w/enums.st:E_Valve.FAULT")
    );
    assert!(target(&snapshot, "bare").is_none());
    assert!(target(&snapshot, "wrong").is_none());
    assert_no_dangling(&snapshot);
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn qualified_lookup_keeps_windows_drive_colons_and_strict_target_files() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("windows.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let path = r"C:\Project\types.st";
    let method_id = format!("st:{path}:Owner.Run");
    let type_id = format!("st:type:{path}:Owner.Mode");
    let definitions = publication(
        path,
        "windows",
        &[(&method_id, "Run")],
        &[(&type_id, "Mode")],
    );
    let mut facts = caller(&[
        ("call", "OWNER.run", "pou"),
        ("type", "Owner.Mode", "type"),
        ("other-file", "Owner.Run", "pou"),
    ]);
    facts.symbolic_references[0].target_file = Some(path.to_owned());
    facts.symbolic_references[1].target_file = Some(path.to_owned());
    facts.symbolic_references[2].target_file = Some(r"D:\Project\types.st".to_owned());
    db.publish_file(facts, token()).await.unwrap();
    db.publish_file(definitions, token()).await.unwrap();
    let snapshot = db.snapshot(token()).await.unwrap();
    assert_eq!(
        target(&snapshot, "call").as_deref(),
        Some(method_id.as_str())
    );
    assert_eq!(target(&snapshot, "type").as_deref(), Some(type_id.as_str()));
    assert!(target(&snapshot, "other-file").is_none());
    assert_no_dangling(&snapshot);
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn already_qualified_raw_names_relink_independently_for_the_same_leaf() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("raw-qualified.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    db.publish_file(
        caller(&[
            ("a-first", "First.Target", "pou"),
            ("b-second", "SECOND.target", "pou"),
            ("c-third", "Third.Target", "pou"),
            ("d-other", "Other.Target", "pou"),
            ("e-type-first", "First.Mode", "type"),
            ("f-type-second", "Second.Mode", "type"),
        ]),
        token(),
    )
    .await
    .unwrap();
    let definitions = publication(
        "/w/targets.st",
        "legacy-and-scoped",
        &[
            ("st:/w/targets.st:First.Target", "First.Target"),
            ("legacy-second", "Second.Target"),
            ("st:/w/targets.st:Third.Target", "Target"),
        ],
        &[
            ("st:type:/w/targets.st:First.Mode", "First.Mode"),
            ("legacy-second-type", "Second.Mode"),
        ],
    );
    db.publish_file(definitions.clone(), token()).await.unwrap();
    let snapshot = db.snapshot(token()).await.unwrap();
    for (id, expected) in [
        ("a-first", "st:/w/targets.st:First.Target"),
        ("b-second", "legacy-second"),
        ("c-third", "st:/w/targets.st:Third.Target"),
        ("e-type-first", "st:type:/w/targets.st:First.Mode"),
        ("f-type-second", "legacy-second-type"),
    ] {
        assert_eq!(target(&snapshot, id).as_deref(), Some(expected), "{id}");
    }
    assert!(target(&snapshot, "d-other").is_none());
    assert_no_dangling(&snapshot);

    db.remove_files(vec!["/w/targets.st".to_owned()], token())
        .await
        .unwrap();
    assert!(db.snapshot(token()).await.unwrap().relationships.is_empty());
    db.publish_file(definitions, token()).await.unwrap();
    let restored = db.snapshot(token()).await.unwrap();
    assert_eq!(restored.relationships, snapshot.relationships);
    assert_eq!(restored.symbolic_references, snapshot.symbolic_references);
    assert_no_dangling(&restored);
    owner.shutdown().await.unwrap();
}
