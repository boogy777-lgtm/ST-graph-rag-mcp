use stgraph_core::{
    facts::{EntityId, RelationKind, SymbolicReference, TargetKind},
    resolution::{DefinitionCandidate, DefinitionKind, choose_target, reference_leaf_name},
};

fn candidate(id: &str, name: &str, file_path: &str, kind: DefinitionKind) -> DefinitionCandidate {
    DefinitionCandidate {
        id: id.into(),
        name: name.to_owned(),
        file_path: file_path.to_owned(),
        kind,
    }
}

fn reference(name: &str) -> SymbolicReference {
    SymbolicReference {
        id: "reference".into(),
        from_id: "caller".into(),
        target_name: name.to_owned(),
        target_kind: TargetKind::Pou,
        target_file: None,
        relation_type: RelationKind::Calls,
        file_path: "/w/caller.st".to_owned(),
        line: Some(1),
        context: None,
    }
}

#[test]
fn qualified_names_select_the_exact_owner_without_suffix_fallback() {
    let candidates = [
        candidate(
            "st:/w/types.st:Motor.Run",
            "Run",
            "/w/types.st",
            DefinitionKind::Pou,
        ),
        candidate(
            "st:/w/types.st:Valve.Run",
            "Run",
            "/w/types.st",
            DefinitionKind::Pou,
        ),
        candidate(
            "st:/w/types.st:Nested.Motor.Run",
            "Run",
            "/w/types.st",
            DefinitionKind::Pou,
        ),
    ];
    for (name, expected) in [
        ("Motor.Run", Some("st:/w/types.st:Motor.Run")),
        ("vALVE.rUN", Some("st:/w/types.st:Valve.Run")),
        ("Nested.Motor.Run", Some("st:/w/types.st:Nested.Motor.Run")),
        ("Unknown.Run", None),
        ("Run", None),
    ] {
        assert_eq!(
            choose_target(&reference(name), &candidates, str::to_owned)
                .map(|value| value.id.as_str()),
            expected,
            "{name}",
        );
    }
    assert_eq!(reference_leaf_name("Nested.Motor.Run"), "Run");
}

#[test]
fn qualified_identity_preserves_windows_paths_and_opaque_legacy_ids() {
    let path = r"C:\Project:Plant\types.st";
    let pou = candidate(
        &format!("st:{path}:Motor.Run"),
        "Run",
        path,
        DefinitionKind::Pou,
    );
    let ty = candidate(
        &format!("st:type:{path}:Config.Mode"),
        "Mode",
        path,
        DefinitionKind::Type,
    );
    assert_eq!(pou.qualified_name(), "Motor.Run");
    assert_eq!(ty.qualified_name(), "Config.Mode");
    assert!(pou.matches_name("motor.RUN"));
    assert!(ty.matches_name("CONFIG.mode"));
    let opaque = candidate("legacy:opaque:id", "Run", path, DefinitionKind::Pou);
    assert_eq!(opaque.qualified_name(), "Run");
    assert!(opaque.matches_name("run"));
    assert!(!opaque.matches_name("Motor.Run"));
    let different_file = candidate(
        "st:C:\\Another\\types.st:Motor.Run",
        "Run",
        path,
        DefinitionKind::Pou,
    );
    assert_eq!(different_file.qualified_name(), "Run");
    let invalid_boundary = candidate(
        "st:/w/types.st.extra:Motor.Run",
        "Run",
        "/w/types.st",
        DefinitionKind::Pou,
    );
    assert_eq!(invalid_boundary.qualified_name(), "Run");
}

#[test]
fn qualified_names_keep_kind_and_explicit_file_constraints() {
    let candidates = [
        candidate(
            "st:/w/a.st:Owner.Member",
            "Member",
            "/w/a.st",
            DefinitionKind::Pou,
        ),
        candidate(
            "st:type:/w/a.st:Owner.Member",
            "Member",
            "/w/a.st",
            DefinitionKind::Type,
        ),
        candidate(
            "st:/w/b.st:Owner.Member",
            "Member",
            "/w/b.st",
            DefinitionKind::Pou,
        ),
    ];
    let mut query = reference("Owner.Member");
    assert!(choose_target(&query, &candidates, str::to_owned).is_none());
    query.target_file = Some("/w/a.st".to_owned());
    assert_eq!(
        choose_target(&query, &candidates, str::to_owned).map(|value| &value.id),
        Some(&EntityId::from("st:/w/a.st:Owner.Member")),
    );
    query.target_kind = TargetKind::Type;
    assert_eq!(
        choose_target(&query, &candidates, str::to_owned).map(|value| &value.id),
        Some(&EntityId::from("st:type:/w/a.st:Owner.Member")),
    );
    query.target_file = Some("/w/missing.st".to_owned());
    assert!(choose_target(&query, &candidates, str::to_owned).is_none());
}

#[test]
fn already_qualified_raw_names_coexist_with_scoped_leaf_names() {
    let candidates = [
        candidate(
            "st:/w/targets.st:First.Target",
            "First.Target",
            "/w/targets.st",
            DefinitionKind::Pou,
        ),
        candidate(
            "legacy-second",
            "Second.Target",
            "/w/targets.st",
            DefinitionKind::Pou,
        ),
        candidate(
            "st:/w/targets.st:Third.Target",
            "Target",
            "/w/targets.st",
            DefinitionKind::Pou,
        ),
    ];
    for (name, expected) in [
        ("FIRST.target", Some("st:/w/targets.st:First.Target")),
        ("Second.Target", Some("legacy-second")),
        ("Third.Target", Some("st:/w/targets.st:Third.Target")),
        ("Other.Target", None),
    ] {
        assert_eq!(
            choose_target(&reference(name), &candidates, str::to_owned)
                .map(|value| value.id.as_str()),
            expected,
            "{name}",
        );
    }
}
