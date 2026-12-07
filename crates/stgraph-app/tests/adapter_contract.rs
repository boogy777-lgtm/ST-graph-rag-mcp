use serde_json::{Value, json};
use stgraph_app::{
    application::{
        Application, requests::Invocation, resources::ResourceQuery, response::Response,
    },
    mcp::{
        codec,
        registry::{TOOLS, ToolKind},
        resources,
    },
    store::{DbOwner, FilePublication, FileRow, PouRow},
};
use tokio_util::sync::CancellationToken;

fn decode(kind: ToolKind, args: Value) -> Result<Invocation, String> {
    codec::decode(kind, args.as_object())
}

#[test]
fn published_catalog_decodes_each_default_and_integer_boundaries() {
    let examples = [
        (ToolKind::Index, json!({})),
        (ToolKind::Search, json!({"query":"Motor"})),
        (ToolKind::References, json!({"entityName":"Motor"})),
        (ToolKind::CallHierarchy, json!({"entityName":"Motor"})),
        (ToolKind::BatchIndex, json!({})),
        (ToolKind::Health, json!({})),
        (ToolKind::VariableFlow, json!({"pouName":"Motor"})),
        (ToolKind::FbInstances, json!({"fbName":"Motor"})),
        (ToolKind::CallChain, json!({"pouName":"Motor"})),
        (ToolKind::GlobalVars, json!({})),
        (ToolKind::ImpactAnalysis, json!({"entityName":"Motor"})),
        (ToolKind::Metrics, json!({})),
        (ToolKind::StateMachine, json!({})),
        (ToolKind::DataFlowGraph, json!({"startPou":"Motor"})),
        (ToolKind::GetVersion, json!({})),
        (ToolKind::ResetGraph, json!({})),
        (ToolKind::ListFileEntities, json!({"filePath":"Motor.st"})),
        (ToolKind::GetGraph, json!({})),
        (ToolKind::GetEntitySource, json!({"entityName":"Motor"})),
        (ToolKind::DetectCodeClones, json!({})),
        (ToolKind::ObsidianExport, json!({"vaultPath":"vault"})),
    ];
    assert_eq!(examples.len(), TOOLS.len());
    for (kind, args) in examples {
        decode(kind, args.clone()).unwrap_or_else(|e| panic!("{}: {e}", kind.name()));
        let properties = kind.schema()["properties"].as_object().unwrap();
        for (field, schema) in properties {
            if schema["type"] != "integer" {
                continue;
            }
            for invalid in [
                json!(-1),
                json!(1.5),
                json!(9_007_199_254_740_992_u64),
                json!("2"),
                Value::Null,
                json!(true),
            ] {
                let mut args = args.clone();
                args[field] = invalid.clone();
                assert!(
                    decode(kind, args).is_err(),
                    "{}.{field} accepted {invalid}",
                    kind.name()
                );
            }
            let mut integral = args.clone();
            integral[field] = json!(2.0);
            decode(kind, integral).unwrap_or_else(|e| {
                panic!(
                    "{}.{field} must accept integer JSON float: {e}",
                    kind.name()
                )
            });
        }
        if !matches!(
            kind,
            ToolKind::GetVersion | ToolKind::ResetGraph | ToolKind::ObsidianExport
        ) {
            let mut args = args;
            args["directory"] = json!("project");
            decode(kind, args).unwrap();
            assert_eq!(properties["directory"]["type"], "string");
        }
    }
    assert!(decode(ToolKind::GetGraph, json!({"limit":0})).is_err());
    assert!(decode(ToolKind::Search, json!({"query":"x","limit":0})).is_ok());
    assert!(
        decode(
            ToolKind::GetEntitySource,
            json!({"entityName":"x","contextLines":9_007_199_254_740_991_u64})
        )
        .is_ok()
    );
    assert!(decode(ToolKind::Index, json!({"extra":true})).is_err());
    assert!(decode(ToolKind::Search, json!({"query":"x","extra":true})).is_ok());
}

#[test]
fn uri_decoding_preserves_legacy_separators_and_rejects_malformed_utf8() {
    match resources::parse("st://entity/A%2FB+C").unwrap() {
        ResourceQuery::Entity(name) => assert_eq!(name, "A/B+C"),
        _ => panic!("entity"),
    }
    match resources::parse("st://statechart/A?v=tree&view=&v=full&view=dot=ignored?view=full")
        .unwrap()
    {
        ResourceQuery::Statechart(name, view) => {
            assert_eq!(name, "A");
            assert_eq!(view, "dot");
        }
        _ => panic!("statechart"),
    }
    assert!(matches!(
        resources::parse("st://files/list?bad=%GG").unwrap(),
        ResourceQuery::Files
    ));
    for uri in [
        "st://entity/%",
        "st://entity/%GG",
        "st://entity/%ED%A0%80",
        "st://entity/%C0%AF",
        "st://statechart/A?view=%GG",
        "st://globals?unused=%GG",
        "st://unknown?unused=%GG",
        "st://calls/?unused=%GG",
        "st://entity?unused=%GG",
    ] {
        assert_eq!(resources::parse(uri).err().unwrap(), "URI malformed");
    }
}

#[test]
fn accepted_codec_errors_and_existing_numeric_checks_match_the_captured_zod_issues() {
    let captured: Value = serde_json::from_str(include_str!(
        "../../../test/fixtures/rust-migration/accepted-codecs.json"
    ))
    .unwrap();
    for tool in captured.as_array().unwrap() {
        let kind = TOOLS
            .iter()
            .copied()
            .find(|kind| kind.name() == tool["tool"].as_str().unwrap())
            .unwrap();
        if kind == ToolKind::GetVersion {
            continue;
        }
        for case in tool["cases"].as_array().unwrap() {
            let input = case.get("input");
            if input.is_some_and(|input| !input.is_object()) || case["outcome"]["success"] != false
            {
                continue;
            }
            let error = codec::decode(kind, input.and_then(Value::as_object)).unwrap_err();
            let issues: Value = serde_json::from_str(&error).unwrap();
            assert_eq!(
                issues, case["outcome"]["issues"],
                "{} {}",
                tool["tool"], case["name"]
            );
        }
    }
    let policies: Value = serde_json::from_str(include_str!(
        "../../../test/fixtures/rust-migration/policy-baseline.json"
    ))
    .unwrap();
    for field in policies["numbers"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|field| {
            matches!(
                field["field"].as_str(),
                Some("maxDepth" | "maxFilesPerBatch")
            )
        })
    {
        let kind = TOOLS
            .iter()
            .copied()
            .find(|kind| kind.name() == field["tool"].as_str().unwrap())
            .unwrap();
        for case in field["cases"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|case| case["outcome"]["success"] == false)
        {
            let error = codec::decode(kind, case["input"].as_object()).unwrap_err();
            let issues: Value = serde_json::from_str(&error).unwrap();
            assert_eq!(
                issues, case["outcome"]["issues"],
                "{} {}",
                field["field"], case["literal"]
            );
        }
    }
}

#[test]
fn multiple_invalid_fields_keep_baseline_schema_issue_order() {
    for (kind, args, expected_paths) in [
        (
            ToolKind::Index,
            json!({"directory":null,"lspPath":null,"incremental":null}),
            json!(["directory", "lspPath", "incremental"]),
        ),
        (
            ToolKind::BatchIndex,
            json!({"sessionId":null,"directory":null,"excludePatterns":null}),
            json!(["sessionId", "directory", "excludePatterns"]),
        ),
    ] {
        let issues: Value = serde_json::from_str(&decode(kind, args).unwrap_err()).unwrap();
        let paths = issues
            .as_array()
            .unwrap()
            .iter()
            .map(|issue| issue["path"][0].clone())
            .collect::<Vec<_>>();
        assert_eq!(json!(paths), expected_paths, "{} issue order", kind.name());
    }
}

#[test]
fn index_removed_file_strings_keep_baseline_absolute_array_semantics() {
    let directory = tempfile::tempdir().unwrap();
    let removed = directory
        .path()
        .join("removed.st")
        .to_string_lossy()
        .into_owned();
    let failed = directory
        .path()
        .join("failed.st")
        .to_string_lossy()
        .into_owned();
    let stats = stgraph_app::indexing::IndexStats {
        removed_files: vec![removed.clone()],
        failed_files: vec![stgraph_app::indexing::FailedFile {
            file: failed.clone(),
            error: "failure".into(),
        }],
        ..Default::default()
    };
    let relative = stgraph_app::mcp::presentation::present_response(
        Response::Index(stats.clone()),
        directory.path(),
        false,
    );
    assert_eq!(relative["stats"]["removedFiles"], json!([removed]));
    assert_eq!(relative["stats"]["failedFiles"][0]["file"], "failed.st");
    let absolute = stgraph_app::mcp::presentation::present_response(
        Response::Index(stats),
        directory.path(),
        true,
    );
    assert_eq!(
        absolute["stats"]["removedFiles"],
        relative["stats"]["removedFiles"]
    );
    assert_eq!(absolute["stats"]["failedFiles"][0]["file"], failed);
}

async fn seed(root: &std::path::Path, name: &str) {
    let file = root.join("fixture.st");
    std::fs::write(&file, format!("PROGRAM {name}\nEND_PROGRAM\n")).unwrap();
    let owner = DbOwner::open(root.join(".code-graph-rag/st-graph.db"), 8)
        .await
        .unwrap();
    owner
        .handle()
        .publish_file(
            FilePublication {
                file: FileRow {
                    path: file.to_string_lossy().into_owned(),
                    hash: "test".into(),
                    last_indexed: 1,
                    index_version: 1,
                    pou_count: 1,
                    ..Default::default()
                },
                pous: vec![PouRow {
                    id: format!("POU:{name}"),
                    name: name.into(),
                    pou_type: "PROGRAM".into(),
                    file_path: file.to_string_lossy().into_owned(),
                    start_line: 1,
                    end_line: Some(2),
                    ..Default::default()
                }],
                ..Default::default()
            },
            CancellationToken::new(),
        )
        .await
        .unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn graph_ids_join_and_relative_paths_round_trip_in_an_explicit_workspace() {
    let directory = tempfile::tempdir().unwrap();
    let a = directory.path().join("a");
    let b = directory.path().join("b");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    seed(&a, "A").await;
    seed(&b, "B").await;
    let app = Application::new(a);
    let invocation = decode(ToolKind::GetGraph, json!({"directory":b,"limit":1})).unwrap();
    let result = app
        .execute(invocation, CancellationToken::new(), None)
        .await
        .unwrap();
    let value =
        stgraph_app::mcp::presentation::present_response(result.value, &result.workspace, false);
    assert_eq!(value["nodes"][0]["id"], "POU:B");
    assert_eq!(value["nodes"][0]["file"], "fixture.st");
    let invocation = decode(
        ToolKind::ListFileEntities,
        json!({"directory":b,"filePath":value["nodes"][0]["file"]}),
    )
    .unwrap();
    let result = app
        .execute(invocation, CancellationToken::new(), None)
        .await
        .unwrap();
    match result.value {
        Response::FileEntities(_, entities) => {
            assert_eq!(entities.len(), 1);
            assert_eq!(entities[0].name, "B");
        }
        _ => panic!("file entities"),
    }
    let invocation = decode(
        ToolKind::GetEntitySource,
        json!({"directory":b,"entityName":"B","contextLines":9_007_199_254_740_991_u64}),
    )
    .unwrap();
    let result = app
        .execute(invocation, CancellationToken::new(), None)
        .await
        .unwrap();
    match result.value {
        Response::Source(_, Some(source)) => {
            assert_eq!(source.start_line, 1);
            assert_eq!(source.end_line, 3);
            assert!(source.source.contains("PROGRAM B"));
        }
        _ => panic!("source"),
    }
    let full = resources::render(
        app.read_resource(
            ResourceQuery::Statechart("A".into(), "full".into()),
            CancellationToken::new(),
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(full["analysisLevel"], "candidate");
    assert_eq!(full["id"], "POU:A");
    assert!(full["metrics"].is_null());
    let unsupported = resources::render(
        app.read_resource(
            ResourceQuery::Statechart("A".into(), "mermaid".into()),
            CancellationToken::new(),
        )
        .await
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        unsupported["error"],
        "State extraction is not implemented for this candidate"
    );
    assert!(unsupported.get("content").is_none());
    app.shutdown().await.unwrap();
}

#[tokio::test]
async fn batch_status_and_abort_keep_workspace_scope_and_present_session_file_paths() {
    let directory = tempfile::tempdir().unwrap();
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    std::fs::File::create(first.join("large.st"))
        .unwrap()
        .set_len(5 * 1024 * 1024)
        .unwrap();
    let app = Application::new(directory.path().to_path_buf());
    let request = |args| decode(ToolKind::BatchIndex, args).unwrap();
    app.execute(
        request(json!({"directory":first,"sessionId":"owned"})),
        CancellationToken::new(),
        None,
    )
    .await
    .unwrap();
    for action in ["statusOnly", "abort"] {
        let response = app
            .execute(
                request(json!({"directory":second,"sessionId":"owned",action:true})),
                CancellationToken::new(),
                None,
            )
            .await
            .unwrap();
        match response.value {
            Response::BusinessError(error) => assert_eq!(error, "Session 'owned' not found"),
            _ => panic!("a foreign workspace cannot inspect or abort the session"),
        }
        assert_eq!(app.active_workspace().unwrap(), first);
    }
    let missing = directory.path().join("missing");
    assert!(
        app.execute(
            request(json!({"directory":missing,"sessionId":"owned","statusOnly":true})),
            CancellationToken::new(),
            None,
        )
        .await
        .is_err()
    );
    assert!(!missing.exists());
    let complete = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
            let response = app
                .execute(
                    request(json!({"directory":first,"sessionId":"owned","statusOnly":true})),
                    CancellationToken::new(),
                    None,
                )
                .await
                .unwrap();
            if matches!(&response.value, Response::Batch(status) if status.status == "running") {
                tokio::task::yield_now().await;
                continue;
            }
            break response;
        }
    })
    .await
    .unwrap();
    assert_eq!(complete.workspace, first);
    assert_eq!(complete.source_workspace.as_ref(), Some(&first));
    let value = stgraph_app::mcp::presentation::present_response_roots(
        complete.value,
        complete.source_workspace.as_ref().unwrap(),
        &complete.workspace,
        false,
    );
    assert_eq!(value["status"], "error");
    assert_eq!(value["result"]["failedFiles"][0]["file"], "large.st");
    let response = app
        .execute(
            request(json!({"sessionId":"owned","abort":true})),
            CancellationToken::new(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(response.workspace, first);
    assert_eq!(response.source_workspace.as_ref(), Some(&first));
    assert!(matches!(response.value, Response::Batch(status) if status.status == "error"));
    app.shutdown().await.unwrap();
}
