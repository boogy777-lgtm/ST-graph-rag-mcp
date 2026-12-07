use std::path::Path;

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use stgraph_app::{
    application::Application,
    mcp::{codec, presentation, registry::ToolKind, resources},
};
use tokio_util::sync::CancellationToken;

fn database(root: &Path) -> Connection {
    let path = root.join(".code-graph-rag/st-graph.db");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let db = Connection::open(path).unwrap();
    db.execute_batch(include_str!("../src/store/sql/base.sql"))
        .unwrap();
    db.execute_batch(include_str!("../src/store/sql/v5.sql"))
        .unwrap();
    db
}

async fn tool(app: &Application, kind: ToolKind, args: Value) -> Value {
    let invocation = codec::decode(kind, args.as_object()).unwrap();
    let response = app
        .execute(invocation, CancellationToken::new(), None)
        .await
        .unwrap();
    presentation::present_response(response.value, &response.workspace, false)
}

async fn resource(app: &Application, uri: &str) -> Value {
    let data = app
        .read_resource(resources::parse(uri).unwrap(), CancellationToken::new())
        .await
        .unwrap();
    resources::render(data).unwrap()
}

#[tokio::test]
async fn cold_health_preserves_null_last_stats_and_omits_unknown_last_indexed() {
    let root = tempfile::tempdir().unwrap();
    let app = Application::new(root.path().to_path_buf());
    let expected = json!({
        "status":"empty", "lastStats":null,
        "entities":{"total":0,"byType":{}}, "edges":{"total":0,"byType":{}},
        "files":{"total":0},
        "extended":{"orphanEntities":[],"staleFiles":[],"stats":{"avgVarsPerPOU":0.0,"avgCallsPerPOU":0.0,"maxCallDepth":0}},
        "metrics":{"totalFiles":0,"totalPous":0,"totalTypes":0,"totalVariables":0,"totalRelationships":0,"avgVariablesPerPou":0.0},
        "stats":{"entityTypes":[],"relationshipTypes":[],"mostConnected":[]}
    });
    assert_eq!(tool(&app, ToolKind::Health, json!({})).await, expected);
    for mode in ["basic", "extended", "metrics", "stats"] {
        let mut expected = expected.clone();
        for field in ["extended", "metrics", "stats"] {
            if field != mode {
                expected.as_object_mut().unwrap().remove(field);
            }
        }
        assert_eq!(
            tool(&app, ToolKind::Health, json!({"mode":mode})).await,
            expected
        );
    }
    assert_eq!(
        tool(&app, ToolKind::Metrics, json!({"limit":0})).await,
        json!({"filter":"all","count":0,"totalCount":0,"hasMore":false,"metrics":[]})
    );
    assert_eq!(
        tool(
            &app,
            ToolKind::Metrics,
            json!({"pouName":"Missing","limit":0})
        )
        .await,
        json!({"pouName":"Missing","message":"POU 'Missing' not found in database"})
    );
    app.shutdown().await.unwrap();
}

#[tokio::test]
async fn invalid_graph_cursors_keep_the_exact_target_error() {
    let root = tempfile::tempdir().unwrap();
    let app = Application::new(root.path().to_path_buf());
    let targets: Value = serde_json::from_str(include_str!(
        "../../../test/fixtures/rust-migration/target-contracts.json"
    ))
    .unwrap();
    for case in targets["pagination"]["cursors"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|case| case.get("error").is_some())
    {
        let args = json!({"cursor":case["input"]});
        let invocation = codec::decode(ToolKind::GetGraph, args.as_object()).unwrap();
        let error = app
            .execute(invocation, CancellationToken::new(), None)
            .await
            .err()
            .expect("invalid cursor must fail");
        assert_eq!(
            error.to_string(),
            case["error"].as_str().unwrap(),
            "cursor {}",
            case["input"]
        );
    }
    app.shutdown().await.unwrap();
}

#[tokio::test]
async fn populated_payloads_keep_grouping_nulls_zero_limits_and_exact_public_fields() {
    let root = tempfile::tempdir().unwrap();
    let file = root
        .path()
        .join("fixture.st")
        .to_string_lossy()
        .into_owned();
    let db = database(root.path());
    for (id, name, kind) in [
        ("main", "Main", "FUNCTION_BLOCK"),
        ("twin", "Twin", "FUNCTION_BLOCK"),
        ("empty-a", "EmptyA", "FUNCTION"),
        ("empty-b", "EmptyB", "METHOD"),
    ] {
        db.execute("INSERT INTO st_pous(id,name,pou_type,file_path,start_line,created_at,updated_at) VALUES(?1,?2,?3,?4,1,1,1)", params![id,name,kind,file]).unwrap();
    }
    for pou in ["main", "twin"] {
        for (name, direction, var_type) in [
            ("Zulu", "VAR_INPUT", "BOOL"),
            ("Alpha", "VAR_INPUT", "BOOL"),
            ("Out", "VAR_OUTPUT", "INT"),
        ] {
            db.execute("INSERT INTO st_variables(id,pou_id,name,direction,var_type) VALUES(?1,?2,?3,?4,?5)",params![format!("{pou}-{name}"),pou,name,direction,var_type]).unwrap();
        }
    }
    db.execute("INSERT INTO st_relationships(id,from_id,to_id,type,file_path) VALUES('call','main','twin','CALLS',?1),('back','twin','main','CALLS',?1)",[&file]).unwrap();
    db.execute("INSERT INTO st_variable_lists(id,file_path,name,direction,start_line) VALUES('global-z',?1,'Zulu','VAR_GLOBAL',NULL),('global-a','','Alpha','VAR_GLOBAL',4),('local',?1,'Local','VAR',5)",[&file]).unwrap();
    for (id, name) in [("type-a", "ShapeA"), ("type-b", "ShapeB")] {
        db.execute("INSERT INTO st_types(id,name,type_kind,file_path,start_line,definition,created_at) VALUES(?1,?2,'STRUCT',?3,30,'{\"fields\":[]}',1)",params![id,name,file]).unwrap();
    }
    drop(db);
    let app = Application::new(root.path().to_path_buf());

    let health = tool(&app, ToolKind::Health, json!({"mode":"stats"})).await;
    assert_eq!(health["lastStats"], Value::Null);
    assert!(health.as_object().unwrap().contains_key("lastStats"));
    assert_eq!(
        health["stats"]["mostConnected"],
        json!([{"name":"Main","connections":4},{"name":"Twin","connections":4}])
    );
    let advanced = tool(
        &app,
        ToolKind::Search,
        json!({"query":"","direction":"VAR_INPUT","limit":0}),
    )
    .await;
    assert_eq!(
        advanced,
        json!({"method":"advanced_search","filters":{"direction":"VAR_INPUT","query":""},"resultCount":2,"totalCount":2,"hasMore":false,"pous":[
            {"name":"Main","type":"FB","file":"fixture.st","line":1,"variableCount":1,"variables":[{"name":"Zulu","direction":"VAR_INPUT","type":"BOOL","defaultValue":null}]},
            {"name":"Twin","type":"FB","file":"fixture.st","line":1,"variableCount":1,"variables":[{"name":"Zulu","direction":"VAR_INPUT","type":"BOOL","defaultValue":null}]}
        ]})
    );
    let selected = tool(
        &app,
        ToolKind::Search,
        json!({"query":"Alpha","direction":"VAR_INPUT","useRegex":true,"limit":1}),
    )
    .await;
    assert_eq!(selected["pous"][0]["variables"][0]["name"], "Alpha");
    assert_eq!(selected["totalCount"], 2);
    assert_eq!(selected["hasMore"], true);
    let flow = tool(&app, ToolKind::VariableFlow, json!({"pouName":"Main"})).await;
    assert_eq!(
        flow["inputs"],
        json!([{"name":"Alpha","type":"BOOL","line":null},{"name":"Zulu","type":"BOOL","line":null}])
    );
    assert_eq!(flow["pouType"], "FUNCTION_BLOCK");
    assert_eq!(
        tool(&app, ToolKind::GlobalVars, json!({"limit":0,"varName":""})).await,
        json!({"filter":null,"count":2,"totalCount":2,"hasMore":false,"globals":[{"name":"Alpha","type":"VAR_GLOBAL","file":"unknown","line":4},{"name":"Zulu","type":"VAR_GLOBAL","file":"fixture.st","line":null}]})
    );
    assert_eq!(
        tool(
            &app,
            ToolKind::GlobalVars,
            json!({"limit":0,"varName":"A%"})
        )
        .await["count"],
        1
    );
    let metrics = tool(&app, ToolKind::Metrics, json!({"limit":0})).await;
    assert_eq!(metrics["count"], 4);
    assert_eq!(metrics["hasMore"], false);
    assert!(metrics.get("limit").is_none());
    let named = tool(
        &app,
        ToolKind::Metrics,
        json!({"pouName":"Main","filePath":"missing","limit":0}),
    )
    .await;
    assert_eq!(
        named,
        json!({"metrics":[{"name":"Main","type":"FB","file":"fixture.st","lines":1,"inputVars":2,"outputVars":1,"internalVars":0,"totalVars":3,"calls":1}]})
    );
    let chain = tool(
        &app,
        ToolKind::CallChain,
        json!({"pouName":"Main","maxDepth":3,"limit":0}),
    )
    .await;
    assert_eq!(chain["chainLength"], 3);
    assert_eq!(chain["totalCount"], 3);
    assert!(chain.get("limit").is_none());
    assert_eq!(
        chain["chain"][0],
        json!({"caller":"main","callee":"twin","depth":1,"file":"fixture.st","line":null})
    );
    let impact = tool(
        &app,
        ToolKind::ImpactAnalysis,
        json!({"entityName":"Main","limit":0}),
    )
    .await;
    assert!(!impact["hasMore"].as_bool().unwrap());
    assert!(impact.get("limit").is_none());
    let clones = tool(&app, ToolKind::DetectCodeClones, json!({"minVariables":0})).await;
    assert_eq!(clones["cloneGroupCount"], 2);
    assert_eq!(clones["clones"][0]["signature"], "");
    assert_eq!(
        clones["clones"][1]["signature"],
        "Zulu:BOOL;Alpha:BOOL;Out:INT"
    );
    assert_eq!(
        tool(
            &app,
            ToolKind::DetectCodeClones,
            json!({"minVariables":0,"scope":"pou"})
        )
        .await["cloneGroupCount"],
        1
    );
    let types = tool(
        &app,
        ToolKind::DetectCodeClones,
        json!({"minVariables":0,"scope":"type"}),
    )
    .await;
    assert_eq!(types["cloneGroupCount"], 1);
    assert_eq!(types["clones"][0]["signature"], "");
    let graph = tool(&app, ToolKind::GetGraph, json!({"limit":2})).await;
    assert_eq!(
        graph["nodes"][0],
        json!({"id":"empty-a","name":"EmptyA","type":"FC","file":"fixture.st"})
    );
    assert_eq!(graph["nextCursor"], "g1:2");
    assert_eq!(
        tool(
            &app,
            ToolKind::ListFileEntities,
            json!({"filePath":"fixture.st","entityTypes":[]})
        )
        .await,
        json!({"file":"fixture.st","entityCount":0,"entities":[]})
    );
    let entity = resource(&app, "st://entity/Main").await;
    assert_eq!(entity["type"], "FUNCTION_BLOCK");
    assert_eq!(entity["file"], file);
    assert_eq!(entity["description"], Value::Null);
    assert!(entity.as_object().unwrap().contains_key("description"));
    assert_eq!(entity["calls"], json!(["twin"]));
    assert_eq!(
        entity["variables"][0],
        json!({"name":"Alpha","direction":"VAR_INPUT","varType":"BOOL"})
    );
    app.shutdown().await.unwrap();
}

#[tokio::test]
async fn resource_slices_count_visible_rows_and_keep_unsliced_call_chain_length() {
    let root = tempfile::tempdir().unwrap();
    let db = database(root.path());
    let root_file = root.path().join("Root.st").to_string_lossy().into_owned();
    db.execute("INSERT INTO st_pous(id,name,pou_type,file_path,start_line,created_at,updated_at) VALUES('root','Root','PROGRAM',?1,1,1,1)",[&root_file]).unwrap();
    for i in 0..52 {
        let file = root
            .path()
            .join(format!("{i:02}.st"))
            .to_string_lossy()
            .into_owned();
        let id = format!("p{i:02}");
        db.execute("INSERT INTO st_files(path,hash,last_indexed,pou_count,var_count,index_version) VALUES(?1,'hash',0,1,0,1)",[&file]).unwrap();
        db.execute("INSERT INTO st_pous(id,name,pou_type,file_path,start_line,created_at,updated_at) VALUES(?1,?1,'FUNCTION',?2,1,1,1)",params![id,file]).unwrap();
        db.execute("INSERT INTO st_variable_lists(id,file_path,name,direction) VALUES(?1,?2,?1,'VAR_GLOBAL')",params![format!("g{i:02}"),file]).unwrap();
        db.execute("INSERT INTO st_relationships(id,from_id,to_id,type,file_path) VALUES(?1,'root',?2,'CALLS',?3)",params![format!("out{i:02}"),id,root_file]).unwrap();
        db.execute("INSERT INTO st_relationships(id,from_id,to_id,type,file_path) VALUES(?1,?2,'root','CALLS',?3)",params![format!("in{i:02}"),id,file]).unwrap();
    }
    drop(db);
    let app = Application::new(root.path().to_path_buf());
    let files = resource(&app, "st://files/list").await;
    assert_eq!(files["totalFiles"], 50);
    assert_eq!(files["totalPOUs"], 50);
    assert_eq!(files["files"].as_array().unwrap().len(), 50);
    assert_eq!(files["files"][0]["lastIndexed"], "1970-01-01T00:00:00.000Z");
    assert!(
        files["files"][49]["path"]
            .as_str()
            .unwrap()
            .ends_with("49.st")
    );
    let globals = resource(&app, "st://globals").await;
    assert_eq!(globals["count"], 50);
    assert_eq!(
        globals["globals"][49],
        json!({"name":"g49","type":"VAR_GLOBAL","line":null})
    );
    let calls = resource(&app, "st://calls/Root").await;
    assert_eq!(calls["incomingCount"], 50);
    assert_eq!(calls["outgoingCount"], 50);
    assert_eq!(calls["callChainDepth"], 260);
    assert_eq!(calls["incoming"][0]["line"], Value::Null);
    let entity = resource(&app, "st://entity/Root").await;
    assert_eq!(entity["calls"].as_array().unwrap().len(), 52);
    assert_eq!(entity["calledBy"].as_array().unwrap().len(), 52);
    let hotspots = tool(
        &app,
        ToolKind::Metrics,
        json!({"mode":"hotspots","limit":0}),
    )
    .await;
    assert_eq!(hotspots["hotspotCount"], 10);
    assert_eq!(hotspots["hotspots"][0]["name"], "Root");
    app.shutdown().await.unwrap();
}
