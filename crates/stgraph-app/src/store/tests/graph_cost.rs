use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use serde::Serialize;
use serde_json::{Value, json};

use super::super::*;
use super::enqueue;

const RUNS: usize = 5;
const WARMUP: usize = 1;

#[tokio::test]
async fn graph_cost_structural_directions_interfaces_and_depth_boundaries() {
    let graph = Graph::new(
        "mixed_inheritance_directions",
        vec![
            edge("child,_%", "parent", "EXTENDS"),
            edge("parent", "grandparent", "EXTENDS"),
            edge("sibling", "parent", "EXTENDS"),
            edge("child,_%", "unrelated", "CALLS"),
            edge("child,_%", "unrelated", "IMPLEMENTS"),
            edge("unrelated", "grandparent", "USES_TYPE"),
            edge("unrelated", "parent", "CONTAINS"),
        ],
        &[],
    )
    .await;
    let ancestors = graph
        .db()
        .ancestors("child,_%".to_owned(), 100, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        ancestors
            .iter()
            .map(|row| (row.id.as_str(), row.depth))
            .collect::<Vec<_>>(),
        [("parent", 1), ("grandparent", 2)]
    );
    let descendants = graph
        .db()
        .descendants("grandparent".to_owned(), 100, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        descendants
            .iter()
            .map(|row| (row.id.as_str(), row.depth))
            .collect::<Vec<_>>(),
        [("parent", 1), ("child,_%", 2), ("sibling", 2)]
    );
    assert_eq!(
        graph
            .db()
            .ancestors("child,_%".to_owned(), 1, CancellationToken::new())
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        graph
            .db()
            .descendants("grandparent".to_owned(), 1, CancellationToken::new())
            .await
            .unwrap()
            .len(),
        1
    );
    assert!(
        graph
            .db()
            .ancestors("missing".to_owned(), 100, CancellationToken::new())
            .await
            .unwrap()
            .is_empty()
    );

    let path = "/graph/interfaces.st".to_owned();
    let publication = FilePublication {
        file: FileRow {
            path: path.clone(),
            hash: "interfaces".to_owned(),
            index_version: 1,
            ..FileRow::default()
        },
        pous: ["Alpha", "Zeta", "WrongCall", "WrongExtends"]
            .map(|name| PouRow {
                id: format!("impl-{name}"),
                name: name.to_owned(),
                file_path: path.clone(),
                pou_type: "FUNCTION_BLOCK".to_owned(),
                start_line: 1,
                ..PouRow::default()
            })
            .into(),
        types: ["interface-first", "interface-duplicate"]
            .map(|id| TypeRow {
                id: id.to_owned(),
                name: "I_Port".to_owned(),
                file_path: path.clone(),
                type_kind: "INTERFACE".to_owned(),
                start_line: 1,
                ..TypeRow::default()
            })
            .into(),
        relationships: [
            ("Alpha", "interface-first", "IMPLEMENTS"),
            ("Zeta", "interface-first", "IMPLEMENTS"),
            ("WrongCall", "interface-first", "CALLS"),
            ("WrongExtends", "interface-first", "EXTENDS"),
            ("Zeta", "interface-duplicate", "IMPLEMENTS"),
        ]
        .into_iter()
        .enumerate()
        .map(|(index, (name, target, kind))| RelationshipRow {
            id: format!("impl-rel-{index}"),
            from_id: format!("impl-{name}"),
            to_id: target.to_owned(),
            relationship_type: kind.to_owned(),
            file_path: path.clone(),
            ..RelationshipRow::default()
        })
        .collect(),
        ..FilePublication::default()
    };
    graph
        .db()
        .publish_file(publication, CancellationToken::new())
        .await
        .unwrap();
    let implementers = graph
        .db()
        .interface_implementers("I_Port".to_owned(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        implementers
            .iter()
            .map(|row| row.name.as_str())
            .collect::<Vec<_>>(),
        ["Alpha", "Zeta"]
    );
    assert!(
        implementers
            .iter()
            .all(|row| row.file_path == path && row.pou_type == "FUNCTION_BLOCK")
    );
    assert!(
        graph
            .db()
            .interface_implementers("i_port".to_owned(), CancellationToken::new())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        graph
            .db()
            .interface_implementers("missing".to_owned(), CancellationToken::new())
            .await
            .unwrap()
            .is_empty()
    );
    graph.owner.shutdown().await.unwrap();

    let control = JobControl {
        request: CancellationToken::new(),
        closing: CancellationToken::new(),
    };
    assert_eq!(analysis::call_depth(Vec::new(), &control).unwrap(), 0);
    for edges in [49, 50, 51] {
        let chain = (0..edges)
            .map(|index| (format!("n{index}"), format!("n{}", index + 1)))
            .collect();
        assert_eq!(
            analysis::call_depth(chain, &control).unwrap(),
            edges.min(50)
        );
    }
    assert_eq!(
        analysis::call_depth(
            vec![
                ("a".to_owned(), "b".to_owned()),
                ("a".to_owned(), "b".to_owned()),
                ("b".to_owned(), "c".to_owned())
            ],
            &control
        )
        .unwrap(),
        2
    );
    assert_eq!(
        analysis::call_depth(
            vec![
                ("root".to_owned(), "leaf".to_owned()),
                ("cycle".to_owned(), "cycle".to_owned())
            ],
            &control
        )
        .unwrap(),
        50
    );
}

#[derive(Clone)]
struct Edge {
    from: String,
    to: String,
    kind: &'static str,
    line: i64,
}

fn edge(from: impl Into<String>, to: impl Into<String>, kind: &'static str) -> Edge {
    Edge {
        from: from.into(),
        to: to.into(),
        kind,
        line: 1,
    }
}

struct Graph {
    _directory: tempfile::TempDir,
    owner: DbOwner,
    name: String,
    nodes: usize,
    edges: usize,
}

impl Graph {
    async fn new(name: &str, edges: Vec<Edge>, isolated: &[&str]) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let owner = DbOwner::open(directory.path().join("graph.db"), 8)
            .await
            .unwrap();
        let path = format!("/graph/{name}.st");
        let mut ids = BTreeSet::new();
        for item in &edges {
            ids.insert(item.from.clone());
            ids.insert(item.to.clone());
        }
        ids.extend(isolated.iter().map(|value| (*value).to_owned()));
        let publication = FilePublication {
            file: FileRow {
                path: path.clone(),
                hash: name.to_owned(),
                index_version: 1,
                pou_count: ids.len() as i64,
                last_indexed: 1_000,
                ..FileRow::default()
            },
            pous: ids
                .iter()
                .map(|id| PouRow {
                    id: id.clone(),
                    name: id.clone(),
                    file_path: path.clone(),
                    pou_type: "FUNCTION_BLOCK".to_owned(),
                    start_line: 1,
                    ..PouRow::default()
                })
                .collect(),
            relationships: edges
                .iter()
                .enumerate()
                .map(|(index, item)| RelationshipRow {
                    id: format!("edge-{index}"),
                    from_id: item.from.clone(),
                    to_id: item.to.clone(),
                    relationship_type: item.kind.to_owned(),
                    file_path: path.clone(),
                    line: Some(item.line),
                    ..RelationshipRow::default()
                })
                .collect(),
            ..FilePublication::default()
        };
        let counts = owner
            .handle()
            .publish_file(publication, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(counts.entity_count, ids.len() as u64);
        assert_eq!(counts.edge_count, edges.len() as u64);
        Self {
            _directory: directory,
            owner,
            name: name.to_owned(),
            nodes: ids.len(),
            edges: edges.len(),
        }
    }

    fn db(&self) -> DbHandle {
        self.owner.handle()
    }
}

fn diamonds(layers: usize, kind: &'static str) -> Vec<Edge> {
    let mut edges = Vec::new();
    for layer in 0..layers {
        let join = format!("join-{layer:03}");
        let next = format!("join-{:03}", layer + 1);
        let left = format!("left-{layer:03}");
        let right = format!("right-{layer:03}");
        edges.extend([
            edge(&join, &left, kind),
            edge(&join, &right, kind),
            edge(&left, &next, kind),
            edge(&right, &next, kind),
        ]);
    }
    edges
}

fn dense(size: usize, cyclic: bool, kind: &'static str) -> Vec<Edge> {
    let mut edges = Vec::new();
    for from in 0..size {
        for to in 0..size {
            if from != to && (cyclic || from < to) {
                edges.push(edge(format!("n{from:03}"), format!("n{to:03}"), kind));
            }
        }
    }
    edges
}

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
enum Query {
    CallChain {
        root: String,
        depth: u64,
        limit: u64,
    },
    Health,
    Impact {
        root: String,
        limit: u64,
    },
    Ancestors {
        root: String,
        depth: u64,
    },
    Descendants {
        root: String,
        depth: u64,
    },
}

#[derive(Debug, PartialEq)]
enum Outcome {
    CallChain(CallChain),
    Health(Box<HealthReport>),
    Impact(ImpactAnalysis),
    Inheritance(Vec<InheritanceRow>),
}

impl Query {
    fn execute(self, state: &mut DbState, control: &JobControl) -> StoreResult<Outcome> {
        match self {
            Self::CallChain { root, depth, limit } => {
                analysis::call_chain(state, root, depth, limit, control).map(Outcome::CallChain)
            }
            Self::Health => analysis::health_report(state, 1_000, control)
                .map(Box::new)
                .map(Outcome::Health),
            Self::Impact { root, limit } => {
                analysis::impact_analysis(state, root, limit, control).map(Outcome::Impact)
            }
            Self::Ancestors { root, depth } => {
                analysis::inheritance(state, root, InheritanceDirection::Ancestors, depth, control)
                    .map(Outcome::Inheritance)
            }
            Self::Descendants { root, depth } => analysis::inheritance(
                state,
                root,
                InheritanceDirection::Descendants,
                depth,
                control,
            )
            .map(Outcome::Inheritance),
        }
    }
}

#[derive(Serialize)]
struct Sample {
    elapsed_ms: f64,
    sqlite_vm_steps_lower_bound: u64,
}

async fn observe(db: &DbHandle, query: Query) -> (Outcome, Sample) {
    let progress = Arc::new(AtomicU64::new(0));
    let progress_callback = progress.clone();
    let (send, receive) = oneshot::channel();
    let start = Instant::now();
    enqueue(db, CancellationToken::new(), move |state, control| {
        let request = control.request.clone();
        let closing = control.closing.clone();
        state.connection.progress_handler(
            1_000,
            Some(move || {
                progress_callback.fetch_add(1, Ordering::Relaxed);
                request.is_cancelled() || closing.is_cancelled()
            }),
        )?;
        let result = query.execute(state, control)?;
        assert!(send.send(result).is_ok());
        Ok(())
    })
    .await
    .await
    .unwrap()
    .unwrap();
    let sample = Sample {
        elapsed_ms: start.elapsed().as_secs_f64() * 1_000.0,
        sqlite_vm_steps_lower_bound: progress.load(Ordering::Relaxed) * 1_000,
    };
    (receive.await.unwrap(), sample)
}

async fn record(graph: &Graph, query: Query, expected: Outcome, proof: Value) -> Value {
    let mut samples = Vec::new();
    for run in 0..WARMUP + RUNS {
        let (actual, sample) = observe(&graph.db(), query.clone()).await;
        assert_eq!(actual, expected);
        if run >= WARMUP {
            samples.push(sample);
        }
    }
    let mut times: Vec<_> = samples.iter().map(|sample| sample.elapsed_ms).collect();
    times.sort_by(f64::total_cmp);
    eprintln!(
        "{} {:?}: {:.3}ms, {} VM steps (lower bound)",
        graph.name,
        query,
        times[times.len() / 2],
        samples[0].sqlite_vm_steps_lower_bound
    );
    json!({
        "scenario": graph.name,
        "nodes": graph.nodes,
        "edges": graph.edges,
        "query": query,
        "proof": proof,
        "samples": samples,
        "median_ms": times[times.len() / 2],
        "p95_ms": times[((times.len() as f64 * 0.95).ceil() as usize) - 1],
    })
}

fn assert_chain_order(rows: &[CallChainRow]) {
    let mut unique = BTreeSet::new();
    for row in rows {
        assert!(unique.insert((row.depth, &row.caller, &row.callee, &row.file, row.line,)));
    }
    assert!(rows.windows(2).all(|pair| {
        let key = |row: &CallChainRow| {
            (
                row.depth,
                row.caller.clone(),
                row.callee.clone(),
                row.file.clone(),
                row.line,
            )
        };
        key(&pair[0]) < key(&pair[1])
    }));
}

async fn record_chain(
    graph: &Graph,
    root: &str,
    depth: u64,
    expected_total: usize,
    expected_max_depth: u64,
    proof: &str,
) -> Value {
    let complete = graph
        .db()
        .call_chain(root.to_owned(), depth, 0, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(complete.total, expected_total);
    assert_eq!(complete.rows.len(), expected_total);
    assert_eq!(
        complete.rows.iter().map(|row| row.depth).max().unwrap_or(0),
        expected_max_depth
    );
    assert!(complete.total <= graph.edges * depth as usize);
    assert_chain_order(&complete.rows);
    let limited = graph
        .db()
        .call_chain(root.to_owned(), depth, 10, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(limited.total, complete.total);
    assert_eq!(limited.rows, complete.rows[..complete.rows.len().min(10)]);
    record(
        graph,
        Query::CallChain {
            root: root.to_owned(),
            depth,
            limit: 10,
        },
        Outcome::CallChain(limited),
        json!({
            "total_edge_depth_rows": complete.total,
            "returned_rows": complete.rows.len().min(10),
            "maximum_depth": expected_max_depth,
            "edge_depth_upper_bound": graph.edges * depth as usize,
            "expected_count": proof,
            "unique_call_sites_per_depth": true,
            "limited_result_is_full_prefix": true,
        }),
    )
    .await
}

async fn record_health(graph: &Graph, expected_depth: u64) -> Value {
    let health = graph
        .db()
        .health_report(1_000, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(health.extended.stats.max_call_depth, expected_depth);
    assert_eq!(health.basic.entities.total, graph.nodes as u64);
    assert_eq!(health.basic.edges.total, graph.edges as u64);
    record(
        graph,
        Query::Health,
        Outcome::Health(Box::new(health)),
        json!({"max_call_depth": expected_depth}),
    )
    .await
}

async fn cancel_active(graph: &Graph, query: Query, callback: u64) -> Value {
    let db = graph.db();
    let before = db.snapshot(CancellationToken::new()).await.unwrap();
    let cancellation = CancellationToken::new();
    let cancel_from_progress = cancellation.clone();
    let progress = Arc::new(AtomicU64::new(0));
    let callback_progress = progress.clone();
    let (cancelled_at, receipt) = oneshot::channel();
    let query_record = query.clone();
    let start = Instant::now();
    let result = enqueue(&db, cancellation, move |state, control| {
        let mut cancelled_at = Some(cancelled_at);
        let closing = control.closing.clone();
        state.connection.progress_handler(
            1_000,
            Some(move || {
                let count = callback_progress.fetch_add(1, Ordering::Relaxed) + 1;
                if count == callback {
                    cancel_from_progress.cancel();
                    let _ = cancelled_at.take().unwrap().send(Instant::now());
                }
                cancel_from_progress.is_cancelled() || closing.is_cancelled()
            }),
        )?;
        query.execute(state, control).map(|_| ())
    })
    .await
    .await
    .unwrap();
    let finished = Instant::now();
    assert!(matches!(result, Err(StoreError::Cancelled)), "{result:?}");
    let signal = receipt.await.unwrap();
    assert_eq!(db.snapshot(CancellationToken::new()).await.unwrap(), before);
    db.set_meta(
        "after-query-cancel".to_owned(),
        "connection remains usable".to_owned(),
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        db.get_meta("after-query-cancel".to_owned(), CancellationToken::new())
            .await
            .unwrap()
            .as_deref(),
        Some("connection remains usable")
    );
    json!({
        "scenario": graph.name,
        "query": query_record,
        "cancel_after_progress_callbacks": callback,
        "progress_interval_vm_steps": 1_000,
        "observed_progress_callbacks": progress.load(Ordering::Relaxed),
        "elapsed_ms": finished.duration_since(start).as_secs_f64() * 1_000.0,
        "cancel_to_reply_ms": finished.duration_since(signal).as_secs_f64() * 1_000.0,
        "result": "StoreError::Cancelled",
        "snapshot_unchanged": true,
        "next_read_and_write_succeeded": true,
    })
}

#[tokio::test]
async fn graph_cost_bounded_traversals_and_active_cancellation() {
    let mut measurements = Vec::new();
    let mut cancellations = Vec::new();
    let mut plans = Vec::new();
    let empty = Graph::new("empty", Vec::new(), &["isolated"]).await;
    measurements.push(record_health(&empty, 0).await);
    empty.owner.shutdown().await.unwrap();

    for layers in [24, 48] {
        let graph = Graph::new(
            &format!("diamonds_{layers}"),
            diamonds(layers, "CALLS"),
            &[],
        )
        .await;
        measurements.push(
            record_chain(
                &graph,
                "join-000",
                100,
                layers * 4,
                layers as u64 * 2,
                "4 * layers; 2^layers root-to-terminal paths collapse at each join",
            )
            .await,
        );
        measurements.push(record_health(&graph, (layers as u64 * 2).min(50)).await);
        graph.owner.shutdown().await.unwrap();
    }

    for size in [8, 16, 32] {
        let graph = Graph::new(
            &format!("dense_cycle_{size}"),
            dense(size, true, "CALLS"),
            &[],
        )
        .await;
        let total = (size - 1) + (size - 1).pow(2) + 98 * size * (size - 1);
        measurements.push(
            record_chain(
                &graph,
                "n000",
                100,
                total,
                100,
                "(n-1) + (n-1)^2 + (depth-2)*n*(n-1), depth=100",
            )
            .await,
        );
        let one = graph
            .db()
            .call_chain("n000".to_owned(), 1, 0, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(one.total, size - 1);
        measurements.push(record_health(&graph, 50).await);
        let impact = graph
            .db()
            .impact_analysis("n000".to_owned(), 0, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(impact.transitive.total, size - 1);
        assert!(
            impact
                .transitive
                .rows
                .iter()
                .all(|row| row.depth == 1 && row.dependent.id != "n000")
        );
        measurements.push(
            record(
                &graph,
                Query::Impact {
                    root: "n000".to_owned(),
                    limit: 0,
                },
                Outcome::Impact(impact),
                json!({"minimum_depth": 1, "transitive_rows": size - 1}),
            )
            .await,
        );
        if size == 32 {
            let (send, receive) = oneshot::channel();
            enqueue(&graph.db(), CancellationToken::new(), move |state, _| {
                let mut plans = Vec::new();
                for (variant, sql) in [
                    ("current", analysis::CALL_CHAIN_SQL.to_owned()),
                    (
                        "before_explicit_adjacency_index",
                        analysis::CALL_CHAIN_SQL
                            .replace("INDEXED BY idx_st_rel_from ", "")
                            .replace("CROSS JOIN", "INNER JOIN"),
                    ),
                ] {
                    let plan = state
                        .connection
                        .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))?
                        .query_map(rusqlite::params!["n000", 100, 10], |row| {
                            row.get::<_, String>(3)
                        })?
                        .collect::<Result<Vec<_>, _>>()?;
                    if variant == "current" {
                        assert_eq!(
                            plan.iter()
                                .filter(|detail| detail
                                    .contains("SEARCH r USING INDEX idx_st_rel_from"))
                                .count(),
                            2,
                            "{plan:#?}"
                        );
                    }
                    plans.push(json!({"variant": variant, "detail": plan}));
                }
                assert!(send.send(plans).is_ok());
                Ok(())
            })
            .await
            .await
            .unwrap()
            .unwrap();
            plans = receive.await.unwrap();
            cancellations.push(
                cancel_active(
                    &graph,
                    Query::CallChain {
                        root: "n000".to_owned(),
                        depth: 100,
                        limit: 10,
                    },
                    20,
                )
                .await,
            );
            cancellations.push(cancel_active(&graph, Query::Health, 5).await);
        }
        graph.owner.shutdown().await.unwrap();
    }

    let size = 64;
    let dag = Graph::new("dense_dag_64", dense(size, false, "CALLS"), &[]).await;
    measurements.push(
        record_chain(
            &dag,
            "n000",
            100,
            (size - 1) + size * (size - 1) * (size - 2) / 6,
            63,
            "(n-1) + binomial(n,3), n=64",
        )
        .await,
    );
    measurements.push(record_health(&dag, 50).await);
    dag.owner.shutdown().await.unwrap();

    let mut parallel_edges = vec![
        edge("root", "left", "CALLS"),
        edge("root", "right", "CALLS"),
        edge("left", "join", "CALLS"),
        edge("right", "join", "CALLS"),
        edge("root", "join", "CALLS"),
        edge("join", "tail", "CALLS"),
        edge("join", "tail", "CALLS"),
        edge("join", "tail", "CALLS"),
        edge("root", "unrelated", "USES_TYPE"),
    ];
    parallel_edges[6].line = 2;
    let parallel = Graph::new(
        "parallel_sites_and_unequal_paths",
        parallel_edges,
        &["disconnected"],
    )
    .await;
    measurements.push(
        record_chain(
            &parallel,
            "root",
            100,
            9,
            3,
            "3 direct + 4 at depth2 + 2 at depth3; duplicate same-site edges collapse",
        )
        .await,
    );
    measurements.push(record_health(&parallel, 3).await);
    for invalid_depth in [0, 101, u64::MAX] {
        assert!(matches!(
            parallel
                .db()
                .call_chain(
                    "root".to_owned(),
                    invalid_depth,
                    0,
                    CancellationToken::new()
                )
                .await,
            Err(StoreError::InvalidInput(_))
        ));
        assert!(matches!(
            parallel
                .db()
                .ancestors("root".to_owned(), invalid_depth, CancellationToken::new())
                .await,
            Err(StoreError::InvalidInput(_))
        ));
        assert!(matches!(
            parallel
                .db()
                .descendants("root".to_owned(), invalid_depth, CancellationToken::new())
                .await,
            Err(StoreError::InvalidInput(_))
        ));
    }
    parallel.owner.shutdown().await.unwrap();

    let recursive = Graph::new(
        "self_cycle_with_tail",
        vec![
            edge("root", "root", "CALLS"),
            edge("root", "tail", "CALLS"),
            edge("tail", "end", "CALLS"),
        ],
        &[],
    )
    .await;
    measurements.push(
        record_chain(
            &recursive,
            "root",
            100,
            299,
            100,
            "2*depth root edges + (depth-1) tail edges",
        )
        .await,
    );
    measurements.push(record_health(&recursive, 50).await);
    recursive.owner.shutdown().await.unwrap();

    let mut wide_edges = Vec::new();
    let mut expected = BTreeMap::new();
    for index in 0..1_201 {
        let first = format!("first-{index:04}");
        let second = format!("second-{index:04}");
        wide_edges.extend([
            edge(&first, "root", "CALLS"),
            edge(&second, &first, "CALLS"),
        ]);
        expected.insert((first, "CALLS".to_owned()), 1);
        expected.insert((second, "CALLS".to_owned()), 2);
    }
    wide_edges.extend([
        edge("shared", "root", "CALLS"),
        edge("shared", "first-0000", "USES_TYPE"),
        edge("shared", "first-0500", "USES_TYPE"),
        edge("shared", "first-1000", "USES_TYPE"),
        edge("shared", "first-1200", "USES_TYPE"),
        edge("shared", "second-0000", "EXTENDS"),
        edge("last", "shared", "CALLS"),
        edge("contained", "root", "CONTAINS"),
        edge("blocked", "contained", "CONTAINS"),
        edge("root", "second-1200", "CALLS"),
        edge("long", "last", "USES_TYPE"),
        edge("\u{10000}", "root", "CALLS"),
        edge("\u{e000}", "root", "CALLS"),
    ]);
    for (id, kind, depth) in [
        ("shared", "CALLS", 1),
        ("shared", "USES_TYPE", 2),
        ("shared", "EXTENDS", 3),
        ("last", "CALLS", 2),
        ("contained", "CONTAINS", 1),
        ("long", "USES_TYPE", 3),
        ("\u{10000}", "CALLS", 1),
        ("\u{e000}", "CALLS", 1),
    ] {
        expected.insert((id.to_owned(), kind.to_owned()), depth);
    }
    let wide = Graph::new("impact_frontier_1201_mixed_types", wide_edges, &[]).await;
    let impact = wide
        .db()
        .impact_analysis("root".to_owned(), 0, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(impact.direct.total, 1_205);
    assert_eq!(impact.transitive.total, 2_410);
    assert_eq!(impact.transitive.rows.len(), expected.len());
    let actual: BTreeMap<_, _> = impact
        .transitive
        .rows
        .iter()
        .map(|row| {
            (
                (row.dependent.id.clone(), row.dependent.rel_type.clone()),
                row.depth,
            )
        })
        .collect();
    assert_eq!(actual, expected);
    let ordered: Vec<_> = impact
        .transitive
        .rows
        .iter()
        .map(|row| {
            (
                row.depth,
                row.dependent.name.encode_utf16().collect::<Vec<_>>(),
                row.dependent.id.encode_utf16().collect::<Vec<_>>(),
                row.dependent.rel_type.encode_utf16().collect::<Vec<_>>(),
            )
        })
        .collect();
    assert!(ordered.windows(2).all(|pair| pair[0] < pair[1]));
    let limited = wide
        .db()
        .impact_analysis("root".to_owned(), 1, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(limited.direct.total, impact.direct.total);
    assert_eq!(limited.transitive.total, impact.transitive.total);
    assert_eq!(limited.direct.rows, impact.direct.rows[..1]);
    assert_eq!(limited.transitive.rows, impact.transitive.rows[..1]);
    measurements.push(record(&wide, Query::Impact { root: "root".to_owned(), limit: 0 }, Outcome::Impact(impact), json!({"frontier_width": 1_205, "sql_chunk_maximum": 500, "direct_rows": 1_205, "transitive_rows": 2_410, "cross_chunk_duplicates_deduplicated": true, "relation_types_preserved_at_minimum_depth": true, "root_excluded": true, "contains_only_first_step": true, "order": "depth/name/id/rel_type using UTF16 string comparison"})).await);
    cancellations.push(
        cancel_active(
            &wide,
            Query::Impact {
                root: "root".to_owned(),
                limit: 1,
            },
            5,
        )
        .await,
    );
    wide.owner.shutdown().await.unwrap();

    let bounded = Graph::new(
        "impact_depth20",
        (1..=25)
            .map(|index| {
                edge(
                    format!("n{index:03}"),
                    format!("n{:03}", index - 1),
                    "CALLS",
                )
            })
            .collect(),
        &[],
    )
    .await;
    let impact = bounded
        .db()
        .impact_analysis("n000".to_owned(), 0, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(impact.transitive.total, 20);
    assert_eq!(impact.transitive.rows.last().unwrap().depth, 20);
    measurements.push(
        record(
            &bounded,
            Query::Impact {
                root: "n000".to_owned(),
                limit: 0,
            },
            Outcome::Impact(impact),
            json!({"returned_depths": [1,20], "nodes_beyond_depth20_excluded": true}),
        )
        .await,
    );
    bounded.owner.shutdown().await.unwrap();

    let inheritance = Graph::new("inheritance_diamonds_48", diamonds(48, "EXTENDS"), &[]).await;
    for (query, rows) in [
        (
            Query::Ancestors {
                root: "join-000".to_owned(),
                depth: 100,
            },
            inheritance
                .db()
                .ancestors("join-000".to_owned(), 100, CancellationToken::new())
                .await
                .unwrap(),
        ),
        (
            Query::Descendants {
                root: "join-048".to_owned(),
                depth: 100,
            },
            inheritance
                .db()
                .descendants("join-048".to_owned(), 100, CancellationToken::new())
                .await
                .unwrap(),
        ),
    ] {
        assert_eq!(rows.len(), 144);
        assert_eq!(rows.last().unwrap().depth, 96);
        assert!(
            rows.windows(2)
                .all(|pair| (pair[0].depth, &pair[0].id) < (pair[1].depth, &pair[1].id))
        );
        measurements.push(record(&inheritance, query, Outcome::Inheritance(rows), json!({"rows": 144, "maximum_depth": 96, "expected_count": "3*layers; one node/depth per converged path"})).await);
    }
    measurements.push(record_health(&inheritance, 0).await);
    inheritance.owner.shutdown().await.unwrap();

    let cyclic = Graph::new("inheritance_cycle_3", dense(3, true, "EXTENDS"), &[]).await;
    for (query, rows) in [
        (
            Query::Ancestors {
                root: "n000".to_owned(),
                depth: 100,
            },
            cyclic
                .db()
                .ancestors("n000".to_owned(), 100, CancellationToken::new())
                .await
                .unwrap(),
        ),
        (
            Query::Descendants {
                root: "n000".to_owned(),
                depth: 100,
            },
            cyclic
                .db()
                .descendants("n000".to_owned(), 100, CancellationToken::new())
                .await
                .unwrap(),
        ),
    ] {
        assert_eq!(rows.len(), 299);
        assert_eq!(rows.last().unwrap().depth, 100);
        assert_eq!(
            rows.iter()
                .map(|row| (&row.id, row.depth))
                .collect::<BTreeSet<_>>()
                .len(),
            rows.len()
        );
        measurements.push(
            record(
                &cyclic,
                query,
                Outcome::Inheritance(rows),
                json!({"rows": 299, "maximum_depth": 100, "expected_count": "2 + 3*(depth-1)"}),
            )
            .await,
        );
    }
    cancellations.push(
        cancel_active(
            &cyclic,
            Query::Ancestors {
                root: "n000".to_owned(),
                depth: 100,
            },
            2,
        )
        .await,
    );
    let sqlite = cyclic.db().info(CancellationToken::new()).await.unwrap();
    cyclic.owner.shutdown().await.unwrap();

    let cancelled = CancellationToken::new();
    cancelled.cancel();
    let control = JobControl {
        request: cancelled,
        closing: CancellationToken::new(),
    };
    assert!(matches!(
        analysis::call_depth(vec![("a".to_owned(), "a".to_owned())], &control),
        Err(StoreError::Cancelled)
    ));

    if let Some(output) = std::env::var_os("STGRAPH_GRAPH_EVIDENCE") {
        let path = std::path::PathBuf::from(output);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        let report = json!({
            "scope": "Typed SQLite owner queries; synthetic exact-cardinality corpus; not an end-to-end LSP or fixed-latency guarantee",
            "profile": if cfg!(debug_assertions) { "debug" } else { "release" },
            "sqlite_version": sqlite.version,
            "sqlite_source_id": sqlite.source_id,
            "warmup_runs": WARMUP,
            "measured_runs": RUNS,
            "timing": "owner queue submission through reply; data publication excluded; same connection per scenario; VM progress every1000 instructions",
            "measurements": measurements,
            "cancellation": cancellations,
            "call_chain_query_plans": plans,
            "guarantees": {
                "call_chain": "UNION deduplicates node/depth states (at most V*D); unique call-site/depth output at most E*D; D in1..100",
                "inheritance": "EXTENDS only, requested direction; UNION deduplicates node/depth; D in1..100",
                "impact": "reverse BFS20 levels, frontier SQL chunks500; expand each node once, emit each dependent/relation once at minimum depth; CONTAINS only first step",
                "max_call_depth": "hash adjacency and topological pass; expected O(V+E), longest DAG edge depth cap50; any cycle gives50; cancellation checkpoints every128 edges/nodes",
                "limit": "presentation limit does not bound traversal work; counts remain exact",
                "cancellation": "in-query token cancellation from deterministic SQLite progress callback; error propagated; unchanged snapshot and subsequent read/write verified",
                "cost_qualification": "SQL indexes, DISTINCT/window/sort and string costs remain; no constant memory, exact linear SQL-time or automatic wall-clock deadline claim"
            }
        });
        std::fs::write(path, serde_json::to_string_pretty(&report).unwrap() + "\n").unwrap();
    }
}

#[test]
fn empty_call_depth_checks_cancellation() {
    let request = CancellationToken::new();
    request.cancel();
    let control = JobControl {
        request,
        closing: CancellationToken::new(),
    };
    assert!(matches!(
        analysis::call_depth(Vec::new(), &control),
        Err(StoreError::Cancelled)
    ));
}

#[test]
fn dense_call_depth_matches_capped_walks_for_all_three_node_graphs() {
    let control = JobControl {
        request: CancellationToken::new(),
        closing: CancellationToken::new(),
    };
    let names = ["root", "é", "😀"];
    for mask in 0..(1 << 9) {
        let mut edges = Vec::new();
        for from in 0..3 {
            for to in 0..3 {
                if mask & (1 << (from * 3 + to)) != 0 {
                    edges.push((from, to));
                }
            }
        }
        let mut depths = [0; 3];
        for _ in 0..50 {
            let before = depths;
            for &(from, to) in &edges {
                depths[to] = depths[to].max(before[from] + 1);
            }
        }
        let expected = *depths.iter().max().unwrap();
        for reverse in [false, true] {
            let mut input: Vec<_> = edges
                .iter()
                .map(|&(from, to)| (names[from].to_owned(), names[to].to_owned()))
                .collect();
            if reverse {
                input.reverse();
                input.extend(input.clone());
            }
            assert_eq!(
                analysis::call_depth(input, &control).unwrap(),
                expected,
                "mask={mask}, reverse={reverse}",
            );
        }
    }
    let long_chain = (0..4096)
        .map(|index| (format!("n{index}"), format!("n{}", index + 1)))
        .collect();
    assert_eq!(analysis::call_depth(long_chain, &control).unwrap(), 50);
    let wide_dag = (0..4096)
        .flat_map(|index| {
            [
                ("root".to_owned(), format!("leaf-{index}")),
                (format!("leaf-{index}"), "sink".to_owned()),
            ]
        })
        .collect();
    assert_eq!(analysis::call_depth(wide_dag, &control).unwrap(), 2);
    control.request.cancel();
    assert!(matches!(
        analysis::call_depth(Vec::new(), &control),
        Err(StoreError::Cancelled),
    ));
}
