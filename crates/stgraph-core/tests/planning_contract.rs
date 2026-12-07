use stgraph_core::facts::{EntityId, RelationKind, SymbolicReference, TargetKind};
use stgraph_core::planning::{
    INDEX_FORMAT_VERSION, IndexPolicy, IndexedRevision, definition_delta, needs_indexing,
};
use stgraph_core::resolution::{DefinitionCandidate, DefinitionKind, choose_target};
use stgraph_core::source::SourceSnapshot;

fn candidate(id: &str, name: &str, file_path: &str, kind: DefinitionKind) -> DefinitionCandidate {
    DefinitionCandidate {
        id: EntityId::from(id),
        name: name.to_owned(),
        file_path: file_path.to_owned(),
        kind,
    }
}

fn reference() -> SymbolicReference {
    SymbolicReference {
        id: EntityId::from("ref"),
        from_id: EntityId::from("caller"),
        target_name: "Target".to_owned(),
        target_kind: TargetKind::Any,
        target_file: None,
        relation_type: RelationKind::UsesType,
        file_path: "/caller.st".to_owned(),
        line: Some(3),
        context: None,
    }
}

#[test]
fn target_resolution_applies_kind_then_explicit_or_local_file_then_pou_preference() {
    let candidates = [
        candidate("remote-pou", "Target", "/target.st", DefinitionKind::Pou),
        candidate("local-type", "TARGET", "/caller.st", DefinitionKind::Type),
        candidate("local-pou", "target", "/caller.st", DefinitionKind::Pou),
        candidate("unrelated", "NotTarget", "/caller.st", DefinitionKind::Pou),
    ];
    let mut reference = reference();
    assert_eq!(
        choose_target(&reference, &candidates, str::to_owned).map(|value| value.id.as_str()),
        Some("local-pou")
    );
    reference.target_kind = TargetKind::Type;
    assert_eq!(
        choose_target(&reference, &candidates, str::to_owned).map(|value| value.id.as_str()),
        Some("local-type")
    );
    reference.target_kind = TargetKind::Any;
    reference.target_file = Some("/target.st".to_owned());
    assert_eq!(
        choose_target(&reference, &candidates, str::to_owned).map(|value| value.id.as_str()),
        Some("remote-pou")
    );
    reference.target_file = Some("/missing.st".to_owned());
    assert_eq!(choose_target(&reference, &candidates, str::to_owned), None);
    reference.target_file = None;
    let without_local_pou = &candidates[..2];
    assert_eq!(
        choose_target(&reference, without_local_pou, str::to_owned).map(|value| value.id.as_str()),
        Some("local-type")
    );
}

#[test]
fn ambiguous_or_non_ascii_casefolded_names_remain_unresolved() {
    let mut reference = reference();
    let candidates = [
        candidate("first", "Target", "/a.st", DefinitionKind::Pou),
        candidate("second", "Target", "/b.st", DefinitionKind::Pou),
    ];
    assert_eq!(choose_target(&reference, &candidates, str::to_owned), None);
    reference.target_name = "МОТОР".to_owned();
    assert_eq!(
        choose_target(
            &reference,
            &[candidate(
                "unicode",
                "мотор",
                "/caller.st",
                DefinitionKind::Pou
            )],
            str::to_owned
        ),
        None
    );
    reference.target_name = "мотор".to_owned();
    assert!(
        choose_target(
            &reference,
            &[candidate(
                "unicode",
                "мотор",
                "/caller.st",
                DefinitionKind::Pou
            )],
            str::to_owned
        )
        .is_some()
    );
}

#[test]
fn target_file_identity_is_supplied_explicitly_by_the_platform_boundary() {
    let candidates = [candidate(
        "windows",
        "Target",
        "C:\\Project\\main.st",
        DefinitionKind::Pou,
    )];
    let mut reference = reference();
    reference.target_file = Some("c:/project/main.st".to_owned());
    let key = |value: &str| value.replace('\\', "/").to_lowercase();
    assert_eq!(
        choose_target(&reference, &candidates, key).map(|value| value.id.as_str()),
        Some("windows")
    );
    assert_eq!(choose_target(&reference, &candidates, str::to_owned), None);
}

#[test]
fn definition_delta_keeps_survivors_and_all_affected_names_for_relinking() {
    let previous = [
        candidate("keep", "Before", "/same.st", DefinitionKind::Pou),
        candidate("remove", "Removed", "/same.st", DefinitionKind::Type),
    ];
    let next = [
        candidate("keep", "Renamed", "/same.st", DefinitionKind::Pou),
        candidate("add", "REMOVED", "/same.st", DefinitionKind::Type),
    ];
    let delta = definition_delta(&previous, &next);
    assert_eq!(delta.removed, [EntityId::from("remove")]);
    assert_eq!(delta.surviving, [EntityId::from("keep")]);
    assert_eq!(delta.added, [EntityId::from("add")]);
    assert_eq!(delta.affected_names, ["Before", "Removed", "Renamed"]);
}

#[test]
fn skip_requires_matching_decoded_source_hash_and_extraction_version() {
    let source =
        SourceSnapshot::from_utf8_bytes(b"PROGRAM Main\nEND_PROGRAM\n".to_vec()).revision();
    let different =
        SourceSnapshot::from_utf8_bytes(b"PROGRAM Changed\nEND_PROGRAM\n".to_vec()).revision();
    let current = IndexedRevision {
        source,
        format_version: INDEX_FORMAT_VERSION,
    };
    assert!(!needs_indexing(
        source,
        Some(current),
        IndexPolicy::Incremental
    ));
    assert!(needs_indexing(source, Some(current), IndexPolicy::Rebuild));
    assert!(needs_indexing(source, None, IndexPolicy::Incremental));
    assert!(needs_indexing(
        source,
        Some(IndexedRevision {
            source,
            format_version: 0
        }),
        IndexPolicy::Incremental
    ));
    assert!(needs_indexing(
        different,
        Some(current),
        IndexPolicy::Incremental
    ));
}
