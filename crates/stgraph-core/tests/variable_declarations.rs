use stgraph_core::extraction::{
    extract_file, extract_pou_end_lines, extract_variables_with_directions,
};
use stgraph_core::facts::{EntityKind, SourceRange, Symbol, VariableDirection};
use stgraph_core::source::{SourceSnapshot, Utf16Position};

#[test]
fn repeated_fb_initializer_arguments_are_not_variable_declarations() {
    let source = concat!(
        "FUNCTION_BLOCK Controller\n",
        "VAR_OUTPUT\nfault : BOOL;\nEND_VAR\n",
        "VAR\n",
        "first : FB_Device(\n mode := MODE_A,\n enabled := TRUE\n);\n",
        "second : FB_Device(\n mode := MODE_B,\n enabled := FALSE\n);\n",
        "options : ST_Options := (\n enabled := TRUE,\n threshold := 10\n);\n",
        "END_VAR\n",
        "fault := first.fault OR second.fault;\n",
        "first.FaultWord := 0;\nsecond.FaultWord := 0;\n",
        "END_FUNCTION_BLOCK\n",
    );
    let facts = extract_file(
        "/controller.st".to_owned(),
        SourceSnapshot::from_utf8_bytes(source.as_bytes().to_vec()),
        &[Symbol {
            name: "Controller".to_owned(),
            kind: 5,
            ..Symbol::default()
        }],
    );
    let variables: Vec<_> = facts
        .variables
        .iter()
        .map(|variable| (variable.name.as_str(), variable.direction))
        .collect();
    assert_eq!(
        variables,
        [
            ("fault", VariableDirection::Output),
            ("first", VariableDirection::Local),
            ("second", VariableDirection::Local),
            ("options", VariableDirection::Local),
        ]
    );
    assert_eq!(
        facts.variables[0].id.as_str(),
        "st:var:st:/controller.st:Controller:fault"
    );
    assert_eq!(facts.variables[0].start_line, Some(3));
    assert_eq!(facts.variables[3].var_type, "ST_Options");
}

#[test]
fn assignment_tokens_are_rejected_without_hiding_duplicate_declarations() {
    let scopes = extract_variables_with_directions(concat!(
        "PROGRAM Main\nVAR\n",
        "first, second : INT := 10;\n",
        "parameter := 20;\nparameter := 30;\n",
        "mapped AT %IX0.0: BOOL;\n",
        "duplicate : BOOL;\nduplicate : INT;\n",
        "END_VAR\n",
        "outside : Wrong;\n",
        "END_PROGRAM\n",
    ));
    assert_eq!(scopes.len(), 1);
    let variables: Vec<_> = scopes[0]
        .1
        .iter()
        .flat_map(|group| &group.variables)
        .map(|variable| (variable.name.as_str(), variable.var_type.as_str()))
        .collect();
    assert_eq!(
        variables,
        [
            ("first", "INT"),
            ("second", "INT"),
            ("mapped", "BOOL"),
            ("duplicate", "BOOL"),
            ("duplicate", "INT"),
        ]
    );
}

#[test]
fn same_named_methods_keep_their_own_variables_and_end_lines() {
    let source = concat!(
        "FUNCTION_BLOCK First\nVAR\nouter : BOOL;\nEND_VAR\n",
        "METHOD Run\nVAR_INPUT\nvalue : INT;\nEND_VAR\nEND_METHOD\n",
        "END_FUNCTION_BLOCK\n",
        "FUNCTION_BLOCK Second\nVAR\nouter : BOOL;\nEND_VAR\n",
        "METHOD Run\nVAR_INPUT\nvalue : REAL;\nEND_VAR\nEND_METHOD\n",
        "END_FUNCTION_BLOCK\n",
    );
    let symbol = |name: &str, kind, start_line, end_line, children| Symbol {
        name: name.to_owned(),
        kind,
        range: Some(SourceRange {
            start: Utf16Position {
                line: start_line,
                character: 0,
            },
            end: Utf16Position {
                line: end_line,
                character: 0,
            },
        }),
        children,
        ..Symbol::default()
    };
    let first = symbol("First", 5, 0, 9, vec![symbol("Run", 6, 4, 8, vec![])]);
    let second = symbol("Second", 5, 10, 19, vec![symbol("Run", 6, 14, 18, vec![])]);
    let facts = extract_file(
        "/methods.st".to_owned(),
        SourceSnapshot::from_utf8_bytes(source.as_bytes().to_vec()),
        &[second, first],
    );
    for (owner, start_line, end_line, var_type) in
        [("First", 5, 9, "INT"), ("Second", 15, 19, "REAL")]
    {
        let method = facts
            .pous
            .iter()
            .find(|pou| {
                pou.pou_type == EntityKind::Method && pou.namespace.as_deref() == Some(owner)
            })
            .unwrap();
        assert_eq!(method.start_line, start_line);
        assert_eq!(method.end_line, Some(end_line));
        let variables: Vec<_> = facts
            .variables
            .iter()
            .filter(|variable| variable.pou_id == method.id)
            .collect();
        assert_eq!(variables.len(), 1);
        assert_eq!(variables[0].name, "value");
        assert_eq!(variables[0].var_type, var_type);
        assert_eq!(variables[0].start_line, Some(start_line + 2));
    }
    let legacy_scopes = extract_variables_with_directions(source);
    assert_eq!(
        legacy_scopes
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["First", "Run", "Second"]
    );
    assert_eq!(legacy_scopes[1].1[0].variables[0].var_type, "REAL");
    assert_eq!(
        extract_pou_end_lines(source),
        [
            ("Run".to_owned(), 19),
            ("First".to_owned(), 10),
            ("Second".to_owned(), 20),
        ]
    );
}
