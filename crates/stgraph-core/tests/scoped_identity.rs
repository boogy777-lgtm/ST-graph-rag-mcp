use std::collections::BTreeSet;

use stgraph_core::{
    extraction::extract_file,
    facts::{EntityKind, RelationKind, SourceRange, Symbol},
    source::{SourceSnapshot, Utf16Position},
};

fn symbol(name: &str, kind: u32, line: u32, children: Vec<Symbol>) -> Symbol {
    Symbol {
        name: name.into(),
        kind,
        selection_range: Some(SourceRange {
            start: Utf16Position { line, character: 0 },
            end: Utf16Position {
                line,
                character: name.len() as u32,
            },
        }),
        children,
        ..Symbol::default()
    }
}

#[test]
fn duplicate_enum_members_keep_their_owners_in_ids_and_structural_edges() {
    let path = "C:\\Codesys\\проект\\types.st";
    let source = "TYPE E_Mode : (AUTO, FAULT); END_TYPE\nTYPE E_Phase : (IDLE, FAULT); END_TYPE\n";
    let symbols = [
        symbol("E_Mode", 10, 0, vec![symbol("FAULT", 22, 0, vec![])]),
        symbol("E_Phase", 10, 1, vec![symbol("FAULT", 22, 1, vec![])]),
    ];
    let facts = extract_file(
        path.into(),
        SourceSnapshot::from_utf8_bytes(source.as_bytes().to_vec()),
        &symbols,
    );
    assert_eq!(facts.pous.len(), 2);
    assert_eq!(facts.types.len(), 2);
    assert_eq!(facts.pous[0].id.as_str(), format!("st:{path}:E_Mode.FAULT"));
    assert_eq!(
        facts.pous[1].id.as_str(),
        format!("st:{path}:E_Phase.FAULT")
    );
    for (owner, member) in facts.types.iter().zip(&facts.pous) {
        assert_eq!(member.name, "FAULT");
        assert_eq!(member.pou_type, EntityKind::EnumMember);
        assert!(facts.relationships.iter().any(|edge| {
            edge.from_id == owner.id
                && edge.to_id == member.id
                && edge.relation_type == RelationKind::Contains
        }));
    }
    assert_eq!(facts.relationships.len(), 2);
    let reversed = extract_file(
        path.into(),
        SourceSnapshot::from_utf8_bytes(source.as_bytes().to_vec()),
        &[symbols[1].clone(), symbols[0].clone()],
    );
    assert_eq!(
        facts
            .pous
            .iter()
            .map(|pou| &pou.id)
            .collect::<BTreeSet<_>>(),
        reversed.pous.iter().map(|pou| &pou.id).collect()
    );
}

#[test]
fn flattened_recovery_symbols_use_their_source_type_owner_without_inventing_definitions() {
    let source = concat!(
        "(* TYPE Fake\nxFault : BOOL;\nEND_TYPE *)\n",
        "TYPE First\nxFault : BOOL;\nEND_TYPE\n",
        "TYPE Second\nxFault : BOOL;\nEND_TYPE\n",
        "TYPE Alias : INT; END_TYPE\n",
    );
    let facts = extract_file(
        "/types.st".into(),
        SourceSnapshot::from_utf8_bytes(source.as_bytes().to_vec()),
        &[
            symbol("xFault", 23, 4, vec![]),
            symbol("xFault", 23, 7, vec![]),
            symbol("Alias", 23, 9, vec![]),
        ],
    );
    assert_eq!(
        facts
            .types
            .iter()
            .map(|ty| ty.id.as_str())
            .collect::<Vec<_>>(),
        [
            "st:type:/types.st:First.xFault",
            "st:type:/types.st:Second.xFault",
            "st:type:/types.st:Alias"
        ]
    );
    assert!(facts.relationships.is_empty());
    assert!(facts.pous.is_empty());
}

#[test]
fn repeated_leaf_type_names_keep_nested_owner_chains() {
    let symbols = [
        symbol("First", 23, 0, vec![symbol("Entry", 23, 1, vec![])]),
        symbol("Second", 23, 2, vec![symbol("Entry", 23, 3, vec![])]),
    ];
    let facts = extract_file(
        "/types.st".into(),
        SourceSnapshot::from_utf8_bytes(Vec::new()),
        &symbols,
    );
    assert_eq!(facts.types.len(), 4);
    assert_eq!(facts.types[1].id.as_str(), "st:type:/types.st:First.Entry");
    assert_eq!(facts.types[3].id.as_str(), "st:type:/types.st:Second.Entry");
    assert_eq!(facts.relationships.len(), 2);
    assert_eq!(facts.relationships[0].from_id, facts.types[0].id);
    assert_eq!(facts.relationships[0].to_id, facts.types[1].id);
    assert_eq!(facts.relationships[1].from_id, facts.types[2].id);
    assert_eq!(facts.relationships[1].to_id, facts.types[3].id);
}

#[test]
fn recovered_enum_owners_propagate_to_members_and_variable_type_copies_are_ignored() {
    let source = "TYPE First\nValue : (INIT, FAULT);\nEND_TYPE\nTYPE Second\nValue : (INIT, FAULT);\nEND_TYPE\n";
    let symbols = [
        symbol("Value", 10, 1, vec![symbol("FAULT", 22, 1, vec![])]),
        symbol("Value", 10, 4, vec![symbol("FAULT", 22, 4, vec![])]),
        symbol("instance", 13, 6, vec![symbol("FAULT", 22, 0, vec![])]),
    ];
    let facts = extract_file(
        "/types.st".into(),
        SourceSnapshot::from_utf8_bytes(source.as_bytes().to_vec()),
        &symbols,
    );
    assert_eq!(facts.types.len(), 2);
    assert_eq!(facts.pous.len(), 2);
    assert_eq!(facts.types[0].id.as_str(), "st:type:/types.st:First.Value");
    assert_eq!(facts.types[1].id.as_str(), "st:type:/types.st:Second.Value");
    assert_eq!(facts.pous[0].id.as_str(), "st:/types.st:First.Value.FAULT");
    assert_eq!(facts.pous[1].id.as_str(), "st:/types.st:Second.Value.FAULT");
    assert_eq!(facts.relationships.len(), 2);
    for (index, edge) in facts.relationships.iter().enumerate() {
        assert_eq!(edge.from_id, facts.types[index].id);
        assert_eq!(edge.to_id, facts.pous[index].id);
    }
}
