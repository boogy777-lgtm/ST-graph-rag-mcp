use serde::Deserialize;
use stgraph_app::store::*;
use tokio_util::sync::CancellationToken;

fn token() -> CancellationToken {
    CancellationToken::new()
}

fn publication(path: &str, hash: &str, pous: &[(&str, &str)]) -> FilePublication {
    FilePublication {
        file: FileRow {
            path: path.to_owned(),
            hash: hash.to_owned(),
            last_indexed: 1_000,
            pou_count: pous.len() as i64,
            var_count: 0,
            index_version: 1,
        },
        pous: pous
            .iter()
            .enumerate()
            .map(|(index, (id, name))| PouRow {
                id: (*id).to_owned(),
                name: (*name).to_owned(),
                pou_type: "FUNCTION_BLOCK".to_owned(),
                file_path: path.to_owned(),
                start_line: index as i64 + 1,
                end_line: Some(index as i64 + 10),
                created_at: 10,
                updated_at: 20,
                ..PouRow::default()
            })
            .collect(),
        ..FilePublication::default()
    }
}

fn reference(id: &str, from: &str, target: &str, path: &str) -> SymbolicReferenceRow {
    SymbolicReferenceRow {
        id: id.to_owned(),
        from_id: from.to_owned(),
        target_name: target.to_owned(),
        target_kind: "pou".to_owned(),
        relationship_type: "CALLS".to_owned(),
        file_path: path.to_owned(),
        line: Some(5),
        ..SymbolicReferenceRow::default()
    }
}

fn variable(id: &str, pou: &str, name: &str, direction: &str) -> VariableRow {
    VariableRow {
        id: id.to_owned(),
        pou_id: pou.to_owned(),
        name: name.to_owned(),
        direction: direction.to_owned(),
        var_type: "BOOL".to_owned(),
        start_line: Some(2),
        ..VariableRow::default()
    }
}

#[tokio::test]
async fn publication_relinks_durable_references_and_preserves_surviving_incoming_edges() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("graph.db");
    let owner = DbOwner::open(path.clone(), 8).await.unwrap();
    let db = owner.handle();
    let mut caller = publication("/w/caller.st", "caller1", &[("caller", "Caller")]);
    caller
        .symbolic_references
        .push(reference("call", "caller", "Target", "/w/caller.st"));
    let first = db.publish_file(caller.clone(), token()).await.unwrap();
    assert_eq!(
        (first.entity_count, first.edge_count, first.revision),
        (1, 0, 1)
    );
    assert_eq!(
        db.snapshot(token())
            .await
            .unwrap()
            .symbolic_references
            .len(),
        1
    );

    let mut target = publication("/w/target.st", "target1", &[("target", "Target")]);
    db.publish_file(target.clone(), token()).await.unwrap();
    let linked = db.snapshot(token()).await.unwrap();
    assert_eq!(linked.relationships[0].to_id, "target");
    target.file.hash = "target2".to_owned();
    target.pous[0].signature = Some("changed interface".to_owned());
    target.pous[0].created_at = 999;
    db.publish_file(target.clone(), token()).await.unwrap();
    let surviving = db.snapshot(token()).await.unwrap();
    assert_eq!(surviving.relationships[0].id, "call");
    assert_eq!(
        surviving
            .pous
            .iter()
            .find(|row| row.id == "target")
            .unwrap()
            .created_at,
        10
    );

    db.publish_file(
        publication("/w/duplicate.st", "dupe1", &[("duplicate", "Target")]),
        token(),
    )
    .await
    .unwrap();
    assert!(db.snapshot(token()).await.unwrap().relationships.is_empty());
    assert_eq!(
        db.snapshot(token())
            .await
            .unwrap()
            .symbolic_references
            .len(),
        1
    );
    db.remove_files(vec!["/w/duplicate.st".to_owned()], token())
        .await
        .unwrap();
    assert_eq!(
        db.snapshot(token()).await.unwrap().relationships[0].to_id,
        "target"
    );

    caller.symbolic_references[0].target_file = Some("/w/sub/../target.st".to_owned());
    db.publish_file(caller, token()).await.unwrap();
    db.remove_files(vec!["/w/target.st".to_owned()], token())
        .await
        .unwrap();
    assert_eq!(
        db.file("/w/caller.st".to_owned(), token())
            .await
            .unwrap()
            .unwrap()
            .index_version,
        0
    );
    assert!(db.snapshot(token()).await.unwrap().relationships.is_empty());
    owner.shutdown().await.unwrap();

    let reopened = DbOwner::open(path, 8).await.unwrap();
    reopened
        .handle()
        .publish_file(target, token())
        .await
        .unwrap();
    let restored = reopened.handle().snapshot(token()).await.unwrap();
    assert_eq!(restored.symbolic_references.len(), 1);
    assert_eq!(restored.relationships[0].to_id, "target");
    assert!(restored.revision > first.revision);
    reopened.shutdown().await.unwrap();
}

#[tokio::test]
async fn rejected_file_snapshot_rolls_back_facts_hash_diagnostics_and_revision() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("atomic.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let mut initial = publication("/w/main.st", "old", &[("main", "Main")]);
    initial
        .variables
        .push(variable("v", "main", "Ready", "VAR_INPUT"));
    initial.diagnostics.push(DiagnosticRow {
        id: "diag".to_owned(),
        file_path: "/w/main.st".to_owned(),
        line: 3,
        message: "old diagnostic".to_owned(),
        ..DiagnosticRow::default()
    });
    db.publish_file(initial.clone(), token()).await.unwrap();
    let before = db.snapshot(token()).await.unwrap();
    let mut invalid = publication("/w/main.st", "new", &[("new", "Replacement")]);
    invalid
        .variables
        .push(variable("broken", "missing", "Oops", "VAR"));
    assert!(
        matches!(db.publish_file(invalid,token()).await,Err(StoreError::InvalidInput(message)) if message.contains("Invalid file snapshot"))
    );
    assert_eq!(db.snapshot(token()).await.unwrap(), before);

    let mut invalid = publication("/w/main.st", "new", &[("new", "Replacement")]);
    invalid.diagnostics.push(DiagnosticRow {
        id: "foreign".to_owned(),
        file_path: "/w/other.st".to_owned(),
        ..DiagnosticRow::default()
    });
    assert!(db.publish_file(invalid, token()).await.is_err());
    assert_eq!(db.snapshot(token()).await.unwrap(), before);

    let mut valid = initial;
    valid.file.hash = "confirmed-empty".to_owned();
    valid.diagnostics.clear();
    db.publish_file(valid, token()).await.unwrap();
    let after = db.snapshot(token()).await.unwrap();
    assert!(after.diagnostics.is_empty());
    assert_eq!(after.files[0].hash, "confirmed-empty");
    assert_eq!(after.revision, before.revision + 1);
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn foreign_ids_and_reference_collisions_cannot_steal_another_files_rows() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("ownership.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let mut first = publication("/w/a.st", "a", &[("a", "A"), ("b", "B")]);
    first
        .symbolic_references
        .push(reference("owned-ref", "a", "B", "/w/a.st"));
    db.publish_file(first, token()).await.unwrap();
    let before = db.snapshot(token()).await.unwrap();
    assert!(
        db.publish_file(publication("/w/b.st", "bad", &[("a", "Moved")]), token())
            .await
            .is_err()
    );
    assert_eq!(db.snapshot(token()).await.unwrap(), before);
    let mut collision = publication("/w/b.st", "bad", &[("c", "C")]);
    collision.relationships.push(RelationshipRow {
        id: "owned-ref".to_owned(),
        from_id: "c".to_owned(),
        to_id: "b".to_owned(),
        relationship_type: "CALLS".to_owned(),
        file_path: "/w/b.st".to_owned(),
        ..RelationshipRow::default()
    });
    assert!(db.publish_file(collision, token()).await.is_err());
    assert_eq!(db.snapshot(token()).await.unwrap(), before);
    owner.shutdown().await.unwrap();
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MatcherCase {
    name: String,
    query: String,
    subject: String,
    use_regex: bool,
    case_sensitive: bool,
    mode: String,
    expected_match: bool,
}

#[derive(Deserialize)]
struct SearchCases {
    cases: Vec<MatcherCase>,
}

#[derive(Deserialize)]
struct Contracts {
    search: SearchCases,
}

#[tokio::test]
async fn search_executes_the_selected_matcher_contract_corpus() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("search-corpus.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let contracts: Contracts = serde_json::from_str(include_str!(
        "../../../test/fixtures/rust-migration/target-contracts.json"
    ))
    .unwrap();
    for case in contracts.search.cases {
        db.publish_file(
            publication("/w/corpus.st", "case", &[("subject", &case.subject)]),
            token(),
        )
        .await
        .unwrap();
        let request = SearchRequest {
            query: case.query,
            use_regex: case.use_regex,
            case_sensitive: case.case_sensitive,
            direction: if case.mode == "advanced" {
                Some(String::new())
            } else {
                None
            },
            mode: if case.mode.starts_with("resolve") {
                SearchMode::Resolve
            } else {
                SearchMode::Search
            },
            ..SearchRequest::default()
        };
        let matches = match db.search(request, token()).await.unwrap() {
            SearchResult::Basic(rows) => !rows.is_empty(),
            SearchResult::Advanced { rows, .. } => !rows.is_empty(),
            SearchResult::Resolve(rows) => !rows.is_empty(),
        };
        assert_eq!(matches, case.expected_match, "{}", case.name);
    }
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn search_filters_before_limits_and_validates_regex_before_exact_resolution() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("search-filter.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let mut facts = publication(
        "/w/search.st",
        "one",
        &[
            ("program", "FB_pump"),
            ("fb", "FB_Pump"),
            ("bad-regex", "["),
        ],
    );
    facts.pous[0].pou_type = "PROGRAM".to_owned();
    facts
        .variables
        .push(variable("ignored", "fb", "A", "VAR_OUTPUT"));
    facts
        .variables
        .push(variable("matched", "fb", "PumpVariable", "VAR_INPUT"));
    db.publish_file(facts, token()).await.unwrap();
    let SearchResult::Basic(rows) = db
        .search(
            SearchRequest {
                query: "^FB_P".to_owned(),
                use_regex: true,
                case_sensitive: true,
                entity_type: Some("FUNCTION_BLOCK".to_owned()),
                limit: 1,
                ..SearchRequest::default()
            },
            token(),
        )
        .await
        .unwrap()
    else {
        panic!("basic result required")
    };
    assert_eq!(
        rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>(),
        ["FB_Pump"]
    );
    let SearchResult::Advanced { rows, total } = db
        .search(
            SearchRequest {
                query: "^PumpVariable$".to_owned(),
                use_regex: true,
                direction: Some("VAR_INPUT".to_owned()),
                limit: 1,
                ..SearchRequest::default()
            },
            token(),
        )
        .await
        .unwrap()
    else {
        panic!("advanced result required")
    };
    assert_eq!(total, 1);
    assert_eq!(rows[0].var_name.as_deref(), Some("PumpVariable"));
    let SearchResult::Resolve(rows) = db
        .search(
            SearchRequest {
                query: "FB_Pump".to_owned(),
                use_regex: true,
                mode: SearchMode::Resolve,
                ..SearchRequest::default()
            },
            token(),
        )
        .await
        .unwrap()
    else {
        panic!("resolve result required")
    };
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "FB_Pump");
    for pattern in ["[", "(?<=FB_)Pump", "(Pump)\\1"] {
        assert!(matches!(
            db.search(
                SearchRequest {
                    query: pattern.to_owned(),
                    use_regex: true,
                    mode: SearchMode::Resolve,
                    ..SearchRequest::default()
                },
                token()
            )
            .await,
            Err(StoreError::InvalidInput(_))
        ));
    }
    assert!(matches!(
        db.search(
            SearchRequest {
                query: "a".repeat(49_999),
                ..SearchRequest::default()
            },
            token()
        )
        .await,
        Err(StoreError::InvalidInput(_))
    ));
    assert!(matches!(
        db.search(
            SearchRequest {
                query: "a".repeat(65_537),
                use_regex: true,
                ..SearchRequest::default()
            },
            token()
        )
        .await,
        Err(StoreError::InvalidInput(_))
    ));
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn graph_pages_share_one_order_total_cursor_and_outgoing_edge_projection() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("pages.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let mut facts = publication(
        "/w/pages.st",
        "one",
        &[("p-b", "A"), ("p-a", "A"), ("p-c", "B"), ("p-d", "😀")],
    );
    facts.types = [("t-a", "A"), ("t-c", "Насос")]
        .into_iter()
        .map(|(id, name)| TypeRow {
            id: id.to_owned(),
            name: name.to_owned(),
            type_kind: "STRUCT".to_owned(),
            file_path: "/w/pages.st".to_owned(),
            start_line: 1,
            ..TypeRow::default()
        })
        .collect();
    facts.relationships.push(RelationshipRow {
        id: "cross-page".to_owned(),
        from_id: "p-a".to_owned(),
        to_id: "p-d".to_owned(),
        relationship_type: "CALLS".to_owned(),
        file_path: "/w/pages.st".to_owned(),
        ..RelationshipRow::default()
    });
    db.publish_file(facts, token()).await.unwrap();
    let mut cursor = Some("000".to_owned());
    let mut ids = Vec::new();
    loop {
        let page = db
            .graph_page(
                GraphPageRequest {
                    limit: 2,
                    cursor,
                    ..GraphPageRequest::default()
                },
                token(),
            )
            .await
            .unwrap();
        assert_eq!(page.total, 6);
        if ids.is_empty() {
            assert_eq!(page.next_cursor.as_deref(), Some("g1:2"));
            assert_eq!(page.edges.len(), 1);
            assert_eq!(page.edges[0].target, "p-d");
        }
        ids.extend(page.nodes.into_iter().map(|node| node.id));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(ids, ["p-a", "p-b", "t-a", "p-c", "t-c", "p-d"]);
    let exhausted = db
        .graph_page(
            GraphPageRequest {
                cursor: Some("g1:9007199254740991".to_owned()),
                ..GraphPageRequest::default()
            },
            token(),
        )
        .await
        .unwrap();
    assert_eq!(exhausted.total, 6);
    assert!(
        exhausted.nodes.is_empty() && exhausted.edges.is_empty() && exhausted.next_cursor.is_none()
    );
    let empty = db
        .graph_page(
            GraphPageRequest {
                include_types: Vec::new(),
                ..GraphPageRequest::default()
            },
            token(),
        )
        .await
        .unwrap();
    assert_eq!(empty.total, 0);
    for cursor in [
        "g1:",
        " 1",
        "+1",
        "-1",
        "1.0",
        "1e0",
        "12tail",
        "g2:1",
        "9007199254740992",
    ] {
        assert!(
            db.graph_page(
                GraphPageRequest {
                    cursor: Some(cursor.to_owned()),
                    ..GraphPageRequest::default()
                },
                token()
            )
            .await
            .is_err(),
            "{cursor}"
        );
    }
    assert!(
        db.graph_page(
            GraphPageRequest {
                limit: 0,
                ..GraphPageRequest::default()
            },
            token()
        )
        .await
        .is_err()
    );
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn analytics_keep_legacy_graph_meaning_and_candidate_metadata() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("analytics.db"), 8)
        .await
        .unwrap();
    let db = owner.handle();
    let mut facts = publication(
        "/w/flow.st",
        "one",
        &[
            ("a", "A"),
            ("b", "B"),
            ("empty1", "Empty1"),
            ("empty2", "Empty2"),
        ],
    );
    facts.variables.extend([
        variable("a-out", "a", "Output", "VAR_OUTPUT"),
        variable("b-in", "b", "Input", "VAR_INPUT"),
        variable("b-io", "b", "Shared", "VAR_IN_OUT"),
    ]);
    for (id, from, to) in [("ab", "a", "b"), ("ba", "b", "a")] {
        facts.relationships.push(RelationshipRow {
            id: id.to_owned(),
            from_id: from.to_owned(),
            to_id: to.to_owned(),
            relationship_type: "CALLS".to_owned(),
            file_path: "/w/flow.st".to_owned(),
            line: Some(4),
            ..RelationshipRow::default()
        });
    }
    db.publish_file(facts, token()).await.unwrap();
    let flow = db.data_flow("A".to_owned(), token()).await.unwrap();
    assert!(flow.pou_exists);
    assert_eq!(flow.rows.len(), 1);
    assert_eq!(
        (&flow.rows[0].from_var, &flow.rows[0].to_var),
        (&"Output".to_owned(), &"Input".to_owned())
    );
    let chain = db.call_chain("A".to_owned(), 3, 0, token()).await.unwrap();
    assert_eq!(
        chain.rows.iter().map(|row| row.depth).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    let impact = db
        .impact_analysis("A".to_owned(), 0, token())
        .await
        .unwrap();
    assert_eq!(impact.transitive.total, 1);
    assert_eq!(impact.transitive.rows[0].dependent.name, "B");
    let health = db.health_report(90_000_000, token()).await.unwrap();
    assert_eq!(health.extended.stats.max_call_depth, 50);
    assert_eq!(health.metrics.total_variables, 3);
    assert_eq!(health.extended.stale_files.len(), 1);
    let candidates = db
        .fsm_candidates(Some("A".to_owned()), token())
        .await
        .unwrap();
    assert_eq!(candidates[0].pou_id, "a");
    let candidate = serde_json::to_value(&candidates[0]).unwrap();
    assert_eq!(candidate["id"], "a");
    assert_eq!(candidate["pouName"], "A");
    assert!(candidate.get("pouId").is_none());
    let clones = db.clones(0, CloneScope::All, token()).await.unwrap();
    assert_eq!(
        clones
            .iter()
            .find(|group| group.signature.is_empty())
            .unwrap()
            .entities
            .len(),
        2
    );
    let metrics = db
        .pou_metrics(Some("A".to_owned()), None, 0, token())
        .await
        .unwrap();
    assert_eq!(metrics.rows[0].output_vars, 1);
    assert_eq!(metrics.rows[0].calls, 1);
    owner.shutdown().await.unwrap();
}
