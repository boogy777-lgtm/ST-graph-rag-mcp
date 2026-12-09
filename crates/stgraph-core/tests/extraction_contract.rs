use stgraph_core::extraction::{
    collect_call_references, extract_call_candidates, extract_comments, extract_extends_implements,
    extract_file, extract_pou_end_lines, extract_variables_with_directions, is_standard_call_name,
    mask_non_code, named_type, strip_comments, symbols_to_entities,
};
use stgraph_core::facts::{
    EntityId, EntityKind, ReferenceContext, RelationKind, SemanticCall, SourceRange, Symbol,
    TargetKind, VariableDirection,
};
use stgraph_core::source::{SourceSnapshot, Utf16Position};

mod baseline {
    include!("fixtures/baseline_extraction.rs");
}

fn range(line: u32, start: u32, end: u32) -> SourceRange {
    SourceRange {
        start: Utf16Position {
            line,
            character: start,
        },
        end: Utf16Position {
            line,
            character: end,
        },
    }
}

fn symbol(name: &str, kind: u32, line: u32) -> Symbol {
    Symbol {
        name: name.to_owned(),
        kind,
        range: Some(range(line, 0, 20)),
        ..Symbol::default()
    }
}

fn snapshot(source: &str) -> SourceSnapshot {
    SourceSnapshot::from_utf8_bytes(source.as_bytes().to_vec())
}

#[test]
fn pure_source_extraction_matches_the_captured_bun_corpus() {
    for (index, (source, expected)) in baseline::CASES.iter().enumerate() {
        let mut records = vec![
            ["mask", &mask_non_code(source)].join("\u{1f}"),
            ["strip", &strip_comments(source)].join("\u{1f}"),
        ];
        for comment in extract_comments(source) {
            records.push(["comment", &comment].join("\u{1f}"));
        }
        for (name, groups) in extract_variables_with_directions(source) {
            records.push(["scope", &name].join("\u{1f}"));
            for group in groups {
                records.push(["group", group.direction.as_str()].join("\u{1f}"));
                for variable in group.variables {
                    records.push(
                        [
                            "var",
                            &variable.name,
                            &variable.var_type,
                            &variable.line.to_string(),
                            named_type(&variable.var_type)
                                .as_deref()
                                .unwrap_or("<none>"),
                        ]
                        .join("\u{1f}"),
                    );
                }
            }
        }
        for (name, inherited) in extract_extends_implements(source) {
            let mut values = vec![
                "inherit",
                &name,
                inherited.extends.as_deref().unwrap_or("<none>"),
            ];
            values.extend(inherited.implements.iter().map(String::as_str));
            records.push(values.join("\u{1f}"));
        }
        for (name, line) in extract_pou_end_lines(source) {
            records.push(["end", &name, &line.to_string()].join("\u{1f}"));
        }
        for call in extract_call_candidates(source) {
            records.push(
                [
                    "call",
                    &call.callee_name,
                    &call.line.to_string(),
                    &call.character.to_string(),
                ]
                .join("\u{1f}"),
            );
        }
        assert_eq!(
            &records,
            expected,
            "{}; case {index}: {source:?}",
            baseline::BASELINE
        );
    }
}

#[test]
fn unusable_semantic_targets_suppress_only_their_ranges_and_standard_names_do_not() {
    let source = "PROGRAM Main\ninstance.Run(); Keep();\nEND_PROGRAM";
    let facts = extract_file(
        "/main.st".to_owned(),
        snapshot(source),
        &[symbol("Main", 2, 0)],
    );
    let calls = collect_call_references(
        &facts,
        &[
            SemanticCall {
                caller_id: facts.pous[0].id.clone(),
                target_name: None,
                target_file: None,
                ranges: vec![range(1, 9, 12)],
            },
            SemanticCall {
                caller_id: facts.pous[0].id.clone(),
                target_name: Some("TON".to_owned()),
                target_file: None,
                ranges: vec![range(1, 16, 20)],
            },
        ],
    );
    assert_eq!(
        calls
            .iter()
            .map(|reference| reference.target_name.as_str())
            .collect::<Vec<_>>(),
        ["Keep"]
    );
}

#[test]
fn masking_preserves_utf16_coordinates_nested_comments_and_line_endings() {
    let source = concat!(
        "\u{feff}(* кириллица 😀\r\n (* nested *) block *)\r\n",
        "PROGRAM Real\r\nVAR\r\n",
        " text : STRING := 'http://host/$'quoted(*x*)';\r\nEND_VAR\r\n",
        "text := 'FakeCall()'; // CommentCall() 😀\r\n",
        "{other FakePragma()}\r\n",
        "'😀'; RealCall();\r\nEND_PROGRAM\r\n",
    );
    let stripped = strip_comments(source);
    let masked = mask_non_code(source);
    assert_eq!(
        stripped.encode_utf16().count(),
        source.encode_utf16().count()
    );
    assert_eq!(masked.encode_utf16().count(), source.encode_utf16().count());
    let endings = |text: &str| {
        text.encode_utf16()
            .enumerate()
            .filter(|(_, unit)| *unit == u16::from(b'\r') || *unit == u16::from(b'\n'))
            .collect::<Vec<_>>()
    };
    assert_eq!(endings(source), endings(&stripped));
    assert_eq!(endings(source), endings(&masked));
    assert!(stripped.contains("'http://host/$'quoted(*x*)'"));
    assert_eq!(
        extract_comments(source),
        ["кириллица 😀\r\n (* nested *) block", "CommentCall() 😀"]
    );
    let calls = extract_call_candidates(source);
    assert_eq!(calls.len(), 1);
    assert_eq!(
        (&*calls[0].callee_name, calls[0].line, calls[0].character),
        ("RealCall", 9, 6)
    );
}

#[test]
fn attributes_and_escaped_or_unterminated_literals_follow_source_scanner_rules() {
    let source = "{ attribute 'qualified_only' }\n{other Fake()}\n'a''b'; \"a$\"b\"; Real();\n(* open (* nested *)";
    assert!(strip_comments(source).starts_with("{ attribute 'qualified_only' }"));
    assert!(!mask_non_code(source).contains("qualified_only"));
    assert_eq!(extract_comments(source), ["open (* nested *)"]);
    assert_eq!(
        extract_call_candidates(source)
            .iter()
            .map(|call| call.callee_name.as_str())
            .collect::<Vec<_>>(),
        ["Real"]
    );
    for source in [
        "'unfinished $",
        "\"unfinished😀",
        "{unfinished",
        "(* unfinished😀",
        "//unfinished\r",
    ] {
        let masked = mask_non_code(source);
        assert_eq!(masked.encode_utf16().count(), source.encode_utf16().count());
        assert!(
            masked
                .chars()
                .all(|value| matches!(value, ' ' | '\r' | '\n'))
        );
    }
    assert!(strip_comments("{attributeX Hide()}").trim().is_empty());
    assert!(strip_comments("{ATTRIBUTE😀 Keep()}").contains("Keep()"));
}

#[test]
fn symbol_kind_mapping_position_precedence_and_recursive_ownership_are_preserved() {
    let mut parent = symbol("FB_Motor (FUNCTION_BLOCK)", 5, 1);
    parent.selection_range = Some(range(2, 4, 12));
    parent.location_range = Some(range(3, 5, 13));
    parent.detail = Some("FUNCTION_BLOCK FB_Motor".to_owned());
    let mut method = symbol("Run (METHOD)", 6, 8);
    method.children = vec![symbol("InvisibleGrandchild", 6, 9)];
    parent.children = vec![method, symbol("field", 8, 4)];
    let mut ignored = symbol("Unknown (FUNCTION)", 1, 0);
    ignored.children = vec![symbol("InvisibleChild", 6, 5)];
    let mut global = symbol("Outside", 12, 12);
    global.container_name = Some("FB_Motor".to_owned());
    let entities = symbols_to_entities(
        &[
            parent,
            ignored,
            global,
            Symbol {
                name: "E_Mode".to_owned(),
                kind: 1,
                ..Symbol::default()
            },
        ],
        "C:\\Работа\\motor.st",
    );
    assert_eq!(
        entities
            .iter()
            .map(|entity| entity.name.as_str())
            .collect::<Vec<_>>(),
        [
            "FB_Motor",
            "Run",
            "InvisibleGrandchild",
            "field",
            "Outside",
            "E_Mode"
        ]
    );
    assert_eq!((entities[0].line, entities[0].column), (4, 6));
    assert_eq!((entities[5].line, entities[5].column), (1, 1));
    assert_eq!(entities[1].parent.as_deref(), Some("FB_Motor"));
    assert!(entities[1].id.ends_with(":FB_Motor.Run"));
    assert_eq!(entities[5].kind, EntityKind::Enum);
    assert_eq!(entities[2].parent.as_deref(), Some("FB_Motor.Run"));
    assert!(
        entities[2]
            .id
            .ends_with(":FB_Motor.Run.InvisibleGrandchild")
    );
    assert!(entities[4].id.ends_with(":FB_Motor.Outside"));
    assert_eq!(
        entities[0].signature.as_deref(),
        Some("FUNCTION_BLOCK FB_Motor")
    );
}

#[test]
fn declarations_cover_directions_multiple_names_direct_addresses_and_masked_initializers() {
    let source = concat!(
        "VAR_GLOBAL\nignored : GlobalType;\nEND_VAR\n",
        "PROGRAM Main\n",
        "VAR_INPUT\na, b : array[0..1] of POINTER TO Motor := 0;\nEND_VAR\n",
        "VAR_OUTPUT\nstatus AT %IX0.0: BOOL;\nEND_VAR\n",
        "VAR_IN_OUT\nlink : REFERENCE TO Types.Packet;\nEND_VAR\n",
        "VAR_TEMP\ntemp : INT;\nEND_VAR\n",
        "VAR_GLOBAL\nshared : GlobalType;\nEND_VAR\n",
        "VAR_EXTERNAL\nexternal : GlobalType;\nEND_VAR\n",
        "VAR_CONSTANT\ntext : STRING := 'Fake: Type';\nEND_VAR\n",
        "VAR\nlocal : Motor; // omitted : Wrong\n(* hidden : Wrong; *)\nEND_VAR\n",
        "END_PROGRAM\n",
    );
    let scopes = extract_variables_with_directions(source);
    assert_eq!(scopes.len(), 1);
    assert_eq!(scopes[0].0, "Main");
    assert_eq!(
        scopes[0]
            .1
            .iter()
            .map(|group| group.direction)
            .collect::<Vec<_>>(),
        [
            VariableDirection::Input,
            VariableDirection::Output,
            VariableDirection::InOut,
            VariableDirection::Temp,
            VariableDirection::Global,
            VariableDirection::External,
            VariableDirection::Constant,
            VariableDirection::Local,
        ]
    );
    let variables: Vec<_> = scopes[0]
        .1
        .iter()
        .flat_map(|group| &group.variables)
        .collect();
    assert_eq!(
        variables
            .iter()
            .map(|value| value.name.as_str())
            .collect::<Vec<_>>(),
        [
            "a", "b", "status", "link", "temp", "shared", "external", "text", "local"
        ]
    );
    assert_eq!(variables[0].var_type, "array[0..1] of POINTER TO Motor");
    assert_eq!(variables[0].line, 6);
    assert_eq!(variables[2].var_type, "BOOL");
    assert_eq!(variables[7].var_type, "STRING");
}

#[test]
fn extraction_keeps_the_existing_multiline_and_scope_limits() {
    let source = concat!(
        "FUNCTION_BLOCK Outer\nVAR\nouter : OuterType;\nEND_VAR\n",
        "METHOD Child\nVAR\nmulti : ARRAY[1..3] OF\n  Packet;\n",
        "wrong at %IX0.0 : BOOL;\nEND_VAR\nEND_METHOD\n",
        "VAR\nafter_child : Ignored;\nEND_VAR\nEND_FUNCTION_BLOCK\n",
        "PROGRAM MissingEndVar\nVAR\nunfinished : Ignored;\nEND_PROGRAM\n",
    );
    let scopes = extract_variables_with_directions(source);
    assert_eq!(
        scopes
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["Outer", "Child", "MissingEndVar"]
    );
    assert_eq!(scopes[0].1[0].variables[0].name, "outer");
    assert_eq!(scopes[1].1[0].variables.len(), 1);
    assert_eq!(scopes[1].1[0].variables[0].var_type, "ARRAY[1..3] OF");
    assert_eq!(named_type(&scopes[1].1[0].variables[0].var_type), None);
    assert!(scopes[2].1.is_empty());
}

#[test]
fn multiline_inheritance_comments_and_nested_end_lines_keep_exact_names_and_order() {
    let source = concat!(
        "(* FUNCTION_BLOCK Fake EXTENDS Wrong *)\n",
        "FUNCTION_BLOCK Motor\n EXTENDS Namespace.Base\n IMPLEMENTS First,\n Second\n",
        "METHOD Run\nEND_PROGRAM\nEND_METHOD\nEND_FUNCTION_BLOCK\n",
        "CLASS Child EXTENDS Motor IMPLEMENTS Third\nEND_CLASS\n",
        "PROGRAM NoInheritance\nEND_PROGRAM\n",
    );
    let inherited = extract_extends_implements(source);
    assert_eq!(inherited.len(), 2);
    assert_eq!(inherited[0].0, "Motor");
    assert_eq!(inherited[0].1.extends.as_deref(), Some("Namespace.Base"));
    assert_eq!(inherited[0].1.implements, ["First", "Second"]);
    assert_eq!(inherited[1].0, "Child");
    assert_eq!(
        extract_pou_end_lines(source),
        [
            ("Run".to_owned(), 8),
            ("Motor".to_owned(), 9),
            ("Child".to_owned(), 11),
            ("NoInheritance".to_owned(), 13)
        ]
    );
}

#[test]
fn named_types_strip_nested_wrappers_without_inventing_unavailable_semantics() {
    for (source, expected) in [
        ("ARRAY[0..4] OF POINTER TO Motor := 0", Some("Motor")),
        (
            "POINTER TO ARRAY[0..4] OF ARRAY[0..2] OF Motor",
            Some("Motor"),
        ),
        (
            "reference\tto Namespace.Motor; \r\n",
            Some("Namespace.Motor"),
        ),
        ("INT := 2", None),
        ("STRING(80)", None),
        ("Namespace.Motor", Some("Namespace.Motor")),
        ("ARRAY[0..4] OF", None),
        ("ARRAY[broken OF Motor", None),
        ("POINTER TOFoo", Some("Foo")),
        ("ARRAY[0..1] OFMotor", Some("Motor")),
        ("Motor..Nested", None),
        (".Motor", None),
        ("Мотор", None),
        ("ANY_DATE", None),
        ("LDATE_AND_TIME", None),
        ("my_STRING", Some("my_STRING")),
        ("Motor;;", None),
    ] {
        assert_eq!(named_type(source).as_deref(), expected, "{source}");
    }
}

#[test]
fn file_facts_preserve_storage_ids_type_dedup_structural_edges_and_absent_scope_facts() {
    let source = concat!(
        "TYPE Used : STRUCT\nvalue : INT;\nEND_STRUCT END_TYPE\n",
        "TYPE Unused : STRUCT\nvalue : INT;\nEND_STRUCT END_TYPE\n",
        "FUNCTION_BLOCK Real EXTENDS Base IMPLEMENTS First, Second\n",
        "VAR\nactual, duplicate : Used;\nworker : ARRAY[0..3] OF POINTER TO FB_Worker;\nEND_VAR\n",
        "text := 'FUNCTION_BLOCK Fake EXTENDS Unused';\n",
        "METHOD Run\nEND_METHOD\nEND_FUNCTION_BLOCK\n",
    );
    let mut real = symbol("Real", 5, 6);
    real.children = vec![symbol("Run", 6, 12), symbol("actual", 13, 8)];
    let facts = extract_file(
        "/source.st".to_owned(),
        snapshot(source),
        &[symbol("Used", 23, 0), symbol("Unused", 23, 3), real],
    );
    assert_eq!(facts.entity_count(), 7);
    assert_eq!(facts.pous.len(), 2);
    assert_eq!(facts.pous[0].end_line, Some(15));
    assert_eq!(facts.pous[1].id.as_str(), "st:/source.st:Real.Run");
    assert_eq!(facts.pous[1].namespace.as_deref(), Some("Real"));
    assert_eq!(facts.types[0].id.as_str(), "st:type:/source.st:Used");
    assert_eq!(
        facts.variables[0].id.as_str(),
        "st:var:st:/source.st:Real:actual"
    );
    assert_eq!(
        facts
            .references
            .iter()
            .map(|reference| (reference.relation_type, reference.target_name.as_str()))
            .collect::<Vec<_>>(),
        [
            (RelationKind::UsesType, "Used"),
            (RelationKind::UsesType, "FB_Worker"),
            (RelationKind::Extends, "Base"),
            (RelationKind::Implements, "First"),
            (RelationKind::Implements, "Second"),
        ]
    );
    assert_eq!(facts.references[0].line, Some(9));
    assert_eq!(facts.relationships.len(), 1);
    assert_eq!(
        facts.relationships[0].id.as_str(),
        "st:rel:/source.st:Real->/source.st:Real.Run"
    );
    assert_eq!(facts.relationships[0].to_id, facts.pous[1].id);
    assert_eq!(facts.relationships[0].relation_type, RelationKind::Contains);
    assert!(facts.fields.is_empty());
    assert!(facts.variable_lists.is_empty());
    assert!(
        facts
            .types
            .iter()
            .all(|value| value.definition.is_none() && value.end_line.is_none())
    );
    assert_eq!(facts.source.text(), source);
}

#[test]
fn no_lsp_symbols_means_no_invented_source_definitions() {
    let source = "PROGRAM Main\nVAR\nx : Target;\nEND_VAR\nTarget();\nEND_PROGRAM";
    let facts = extract_file("/main.st".to_owned(), snapshot(source), &[]);
    assert_eq!(facts.entity_count(), 0);
    assert!(facts.references.is_empty());
    assert!(collect_call_references(&facts, &[]).is_empty());
}

#[test]
fn call_candidates_use_ascii_tokens_exact_standard_set_and_utf16_columns() {
    let source = concat!(
        "'😀'; Actual(); Namespaced.Run ( ); _internal(); TON(); int_to_real();\n",
        "// Hidden()\n(* Nested (* Ignore() *) *)\n",
        ".Invalid(); 1Blocked(); аUnicodeBoundary();\n",
        "LineBreak\n(); Custom_TO_INT(); STRING_TO_TIME();\n",
        "A(B()); A.B.C(); A..Bad();\n",
    );
    let calls = extract_call_candidates(source);
    assert_eq!(
        calls
            .iter()
            .map(|call| call.callee_name.as_str())
            .collect::<Vec<_>>(),
        [
            "Actual",
            "Namespaced.Run",
            "UnicodeBoundary",
            "Custom_TO_INT",
            "A",
            "B",
            "A.B.C",
        ]
    );
    assert_eq!(calls[0].character, 6);
    assert_eq!(calls[1].character, 16);
    assert_eq!(calls[2].line, 4);
    assert!(!is_standard_call_name("Custom_TO_INT"));
    assert!(is_standard_call_name("int_to_real"));
    assert!(is_standard_call_name("date_and_time_to_lint"));
}

#[test]
fn semantic_ranges_override_overlapping_tokens_without_dropping_unresolved_calls() {
    let source = concat!(
        "PROGRAM Main\nVAR\nworker : FB_Worker;\nEND_VAR\n",
        "'😀'; instance.Run(); Missing(); worker();\nEND_PROGRAM\n",
    );
    let facts = extract_file(
        "/caller.st".to_owned(),
        snapshot(source),
        &[symbol("Main", 2, 0)],
    );
    let semantic = SemanticCall {
        caller_id: facts.pous[0].id.clone(),
        target_name: Some("ActualMethod (METHOD)".to_owned()),
        target_file: Some("/method.st".to_owned()),
        ranges: vec![range(4, 15, 18)],
    };
    let calls = collect_call_references(&facts, &[semantic]);
    assert_eq!(
        calls
            .iter()
            .map(|reference| reference.target_name.as_str())
            .collect::<Vec<_>>(),
        ["ActualMethod", "Missing", "FB_Worker"]
    );
    assert_eq!(calls[0].context, Some(ReferenceContext::LspCallHierarchy));
    assert_eq!(calls[0].target_file.as_deref(), Some("/method.st"));
    assert_eq!(calls[1].context, Some(ReferenceContext::SourceCandidate));
    assert_eq!(calls[2].target_kind, TargetKind::Pou);
    assert_eq!(
        calls[0].id.as_str(),
        "st:rel:call:/caller.st:Main:ACTUALMETHOD:5"
    );
    assert_eq!(facts.references[0].target_name, "FB_Worker");
}

#[test]
fn call_dedup_fallback_and_caller_bounds_match_the_persisted_contract() {
    let source = concat!(
        "Outside();\nPROGRAM Main\nRepeat(); Repeat(); repeat();\nEND_PROGRAM\nAfter();\n",
        "FUNCTION Next : BOOL\nOther();\nEND_FUNCTION\n",
    );
    let facts = extract_file(
        "/main.st".to_owned(),
        snapshot(source),
        &[symbol("Main", 2, 1), symbol("Next", 12, 5)],
    );
    let calls = collect_call_references(
        &facts,
        &[
            SemanticCall {
                caller_id: facts.pous[0].id.clone(),
                target_name: Some("NoRange".to_owned()),
                target_file: None,
                ranges: vec![],
            },
            SemanticCall {
                caller_id: facts.pous[0].id.clone(),
                target_name: Some("Repeat".to_owned()),
                target_file: Some("/first.st".to_owned()),
                ranges: vec![range(2, 0, 6), range(2, 10, 16)],
            },
            SemanticCall {
                caller_id: facts.pous[0].id.clone(),
                target_name: Some("Repeat".to_owned()),
                target_file: Some("/last.st".to_owned()),
                ranges: vec![range(2, 100, 110)],
            },
            SemanticCall {
                caller_id: EntityId::from("unknown"),
                target_name: Some("Ignored".to_owned()),
                target_file: None,
                ranges: vec![],
            },
        ],
    );
    assert_eq!(
        calls
            .iter()
            .map(|reference| reference.target_name.as_str())
            .collect::<Vec<_>>(),
        ["NoRange", "Repeat", "Other"]
    );
    assert_eq!(calls[0].line, Some(2));
    assert_eq!(calls[1].target_file.as_deref(), Some("/last.st"));
    assert_eq!(calls[1].context, Some(ReferenceContext::LspCallHierarchy));
    assert_eq!(calls[2].from_id, facts.pous[1].id);
}

#[test]
fn qualified_method_ids_preserve_case_sensitive_metadata_behavior() {
    let source = "FUNCTION_BLOCK real EXTENDS Base\nMETHOD Run\nEND_METHOD\nEND_FUNCTION_BLOCK\nFUNCTION_BLOCK Second\nMETHOD Run\nEND_METHOD\nEND_FUNCTION_BLOCK\n";
    let mut first = symbol("Real", 5, 0);
    first.children = vec![symbol("Run", 6, 1)];
    let mut second = symbol("Second", 5, 4);
    second.children = vec![symbol("Run", 6, 5)];
    let facts = extract_file("/scope.st".to_owned(), snapshot(source), &[first, second]);
    assert_ne!(facts.pous[1].id, facts.pous[3].id);
    assert_eq!(facts.pous[1].id.as_str(), "st:/scope.st:Real.Run");
    assert_eq!(facts.pous[3].id.as_str(), "st:/scope.st:Second.Run");
    assert_eq!(facts.pous[0].extends, None);
    assert_eq!(facts.pous[0].end_line, None);
    assert_eq!(facts.references[0].target_name, "Base");
    assert_eq!(facts.references[0].from_id, facts.pous[0].id);
}
