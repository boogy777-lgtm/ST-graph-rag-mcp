use std::sync::mpsc as blocking;
use std::time::Duration;

use super::*;

mod analyzer_configuration;
mod graph_cost;
mod publication_cost;
mod reference_order;
mod search_allocations;

fn publication_for_cancel(hash: &str) -> FilePublication {
    FilePublication {
        file: FileRow {
            path: "/w/cancel.st".to_owned(),
            hash: hash.to_owned(),
            index_version: 1,
            ..FileRow::default()
        },
        pous: vec![PouRow {
            id: "cancel-pou".to_owned(),
            name: "Main".to_owned(),
            file_path: "/w/cancel.st".to_owned(),
            pou_type: "PROGRAM".to_owned(),
            start_line: 1,
            ..PouRow::default()
        }],
        diagnostics: vec![DiagnosticRow {
            id: "cancel-diag".to_owned(),
            file_path: "/w/cancel.st".to_owned(),
            message: hash.to_owned(),
            line: 1,
            ..DiagnosticRow::default()
        }],
        ..FilePublication::default()
    }
}

#[tokio::test]
async fn cancellation_inside_file_publication_rolls_back_with_a_clean_connection() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("publication-cancel.db"), 4)
        .await
        .unwrap();
    let db = owner.handle();
    db.publish_file(publication_for_cancel("before"), CancellationToken::new())
        .await
        .unwrap();
    let before = db.snapshot(CancellationToken::new()).await.unwrap();
    let cancellation = CancellationToken::new();
    let cancel_from_update = cancellation.clone();
    let result = enqueue(&db, cancellation, move |state, control| {
        state.connection.update_hook(Some(
            move |_: rusqlite::hooks::Action, _: &str, table: &str, _: i64| {
                if table == "st_pous" {
                    cancel_from_update.cancel();
                }
            },
        ))?;
        let result = super::write::publish_file(state, publication_for_cancel("after"), control);
        state
            .connection
            .update_hook(None::<fn(rusqlite::hooks::Action, &str, &str, i64)>)?;
        result.map(|_| ())
    })
    .await
    .await
    .unwrap();
    assert!(matches!(result, Err(StoreError::Cancelled)));
    assert_eq!(db.snapshot(CancellationToken::new()).await.unwrap(), before);
    db.publish_file(
        publication_for_cancel("recovered"),
        CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(
        db.files(CancellationToken::new()).await.unwrap()[0].hash,
        "recovered"
    );
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn dropped_file_publication_reply_finishes_the_admitted_transaction() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("publication-detached.db"), 4)
        .await
        .unwrap();
    let db = owner.handle();
    let (reply, result) = oneshot::channel();
    db.sender
        .send(Command::PublishFile(
            publication_for_cancel("detached"),
            Job {
                token: CancellationToken::new(),
                reply,
            },
        ))
        .await
        .unwrap();
    drop(result);
    let snapshot = db.snapshot(CancellationToken::new()).await.unwrap();
    assert_eq!(snapshot.files[0].hash, "detached");
    assert_eq!(snapshot.diagnostics[0].message, "detached");
    owner.shutdown().await.unwrap();
}

type TestOperation = Box<dyn FnOnce(&mut DbState, &JobControl) -> StoreResult<()> + Send>;

pub(super) struct TestCommand {
    job: Job<()>,
    operation: TestOperation,
}

impl TestCommand {
    pub(super) fn run(self, state: &mut DbState, closing: &CancellationToken) {
        self.job.run(state, closing, self.operation);
    }

    pub(super) fn reject(self) {
        self.job.reject();
    }
}

async fn enqueue(
    handle: &DbHandle,
    token: CancellationToken,
    operation: impl FnOnce(&mut DbState, &JobControl) -> StoreResult<()> + Send + 'static,
) -> oneshot::Receiver<StoreResult<()>> {
    let (reply, result) = oneshot::channel();
    handle
        .sender
        .send(Command::Test(TestCommand {
            job: Job { token, reply },
            operation: Box::new(operation),
        }))
        .await
        .unwrap();
    result
}

#[tokio::test]
async fn foreign_keys_reject_invalid_ownership_without_poisoning_connection() {
    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("foreign-keys.db"), 4)
        .await
        .unwrap();
    let handle = owner.handle();
    let result = enqueue(&handle, CancellationToken::new(), |state, _| {
        state.connection.execute(
            "INSERT INTO st_variables (id,pou_id,name,direction,var_type)
             VALUES ('orphan','missing','X','VAR','BOOL')",
            [],
        )?;
        Ok(())
    })
    .await
    .await
    .unwrap();
    assert!(
        matches!(result, Err(StoreError::Sqlite(rusqlite::Error::SqliteFailure(code, _))) if code.code == rusqlite::ErrorCode::ConstraintViolation)
    );
    assert!(
        handle
            .info(CancellationToken::new())
            .await
            .unwrap()
            .foreign_keys
    );
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn queued_and_pre_admission_cancellation_do_not_execute_work() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("queue.db");
    let owner = DbOwner::open(path.clone(), 1).await.unwrap();
    let handle = owner.handle();
    let (started, running) = oneshot::channel();
    let (release, gate) = blocking::channel();
    let active = enqueue(&handle, CancellationToken::new(), move |_, _| {
        started.send(()).unwrap();
        gate.recv_timeout(Duration::from_secs(3)).unwrap();
        Ok(())
    })
    .await;
    running.await.unwrap();

    let queued_cancel = CancellationToken::new();
    let queued = enqueue(&handle, queued_cancel.clone(), |state, _| {
        state.connection.execute(
            "INSERT INTO st_meta (key, value) VALUES ('queued', 'must not run')",
            [],
        )?;
        Ok(())
    })
    .await;
    queued_cancel.cancel();

    let before_admission = CancellationToken::new();
    before_admission.cancel();
    assert!(matches!(
        handle.reset(before_admission).await,
        Err(StoreError::Cancelled)
    ));
    release.send(()).unwrap();
    active.await.unwrap().unwrap();
    assert!(matches!(queued.await.unwrap(), Err(StoreError::Cancelled)));
    handle.info(CancellationToken::new()).await.unwrap();
    owner.shutdown().await.unwrap();
    let connection = Connection::open(path).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT COUNT(*) FROM st_meta", [], |row| row
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn active_sql_cancellation_rolls_back_and_cannot_poison_next_job() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("interrupt.db");
    let owner = DbOwner::open(path.clone(), 4).await.unwrap();
    let handle = owner.handle();
    let cancellation = CancellationToken::new();
    let (started, running) = oneshot::channel();
    let result = enqueue(&handle, cancellation.clone(), move |state, _| {
        let transaction = state.connection.transaction()?;
        transaction.execute(
            "INSERT INTO st_meta (key, value) VALUES ('active', 'must roll back')",
            [],
        )?;
        started.send(()).unwrap();
        transaction.query_row(
            "WITH RECURSIVE numbers(x) AS (
                 VALUES(0) UNION ALL SELECT x + 1 FROM numbers WHERE x < 1000000000
             ) SELECT sum(x) FROM numbers",
            [],
            |row| row.get::<_, i64>(0),
        )?;
        transaction.commit()?;
        Ok(())
    })
    .await;
    running.await.unwrap();
    cancellation.cancel();
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(3), result)
            .await
            .unwrap()
            .unwrap(),
        Err(StoreError::Cancelled)
    ));
    let second = enqueue(&handle, CancellationToken::new(), |state, _| {
        state.connection.execute(
            "INSERT INTO st_meta (key, value) VALUES ('next', 'committed')",
            [],
        )?;
        Ok(())
    })
    .await;
    cancellation.cancel();
    second.await.unwrap().unwrap();
    owner.shutdown().await.unwrap();
    let connection = Connection::open(path).unwrap();
    let rows = connection
        .prepare("SELECT key, value FROM st_meta ORDER BY key")
        .unwrap()
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(rows, vec![("next".to_owned(), "committed".to_owned())]);
}

#[tokio::test]
async fn dropped_receiver_does_not_cancel_accepted_transaction() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("detached-request.db");
    let owner = DbOwner::open(path.clone(), 4).await.unwrap();
    let handle = owner.handle();
    let (started, running) = oneshot::channel();
    let (release, gate) = blocking::channel();
    let result = enqueue(&handle, CancellationToken::new(), move |state, _| {
        let transaction = state.connection.transaction()?;
        transaction.execute(
            "INSERT INTO st_meta (key, value) VALUES ('accepted', 'committed')",
            [],
        )?;
        started.send(()).unwrap();
        gate.recv_timeout(Duration::from_secs(3)).unwrap();
        transaction.commit()?;
        Ok(())
    })
    .await;
    running.await.unwrap();
    drop(result);
    release.send(()).unwrap();
    handle.info(CancellationToken::new()).await.unwrap();
    owner.shutdown().await.unwrap();
    let connection = Connection::open(path).unwrap();
    let value: String = connection
        .query_row(
            "SELECT value FROM st_meta WHERE key = 'accepted'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(value, "committed");
}

#[tokio::test]
async fn cancellation_after_commit_preserves_success() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("commit-race.db");
    let owner = DbOwner::open(path.clone(), 4).await.unwrap();
    let cancellation = CancellationToken::new();
    let late = cancellation.clone();
    enqueue(&owner.handle(), cancellation, move |state, _| {
        let transaction = state.connection.transaction()?;
        transaction.execute(
            "INSERT INTO st_meta (key, value) VALUES ('winner', 'commit')",
            [],
        )?;
        transaction.commit()?;
        late.cancel();
        Ok(())
    })
    .await
    .await
    .unwrap()
    .unwrap();
    owner.shutdown().await.unwrap();
    let connection = Connection::open(path).unwrap();
    let count: i64 = connection
        .query_row("SELECT COUNT(*) FROM st_meta", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn shutdown_cancels_active_sql_rejects_queue_and_joins_with_live_handles() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("shutdown.db");
    let owner = DbOwner::open(path.clone(), 2).await.unwrap();
    let handle = owner.handle();
    let (started, running) = oneshot::channel();
    let active = enqueue(&handle, CancellationToken::new(), move |state, _| {
        started.send(()).unwrap();
        state.connection.query_row(
            "WITH RECURSIVE n(x) AS (VALUES(0) UNION ALL SELECT x+1 FROM n WHERE x<1000000000)
             SELECT sum(x) FROM n",
            [],
            |row| row.get::<_, i64>(0),
        )?;
        Ok(())
    })
    .await;
    running.await.unwrap();
    let (reply, pending) = oneshot::channel();
    handle
        .sender
        .send(Command::Files(Job {
            token: CancellationToken::new(),
            reply,
        }))
        .await
        .unwrap();
    tokio::time::timeout(Duration::from_secs(3), owner.shutdown())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(active.await.unwrap(), Err(StoreError::Closed)));
    assert!(matches!(pending.await.unwrap(), Err(StoreError::Closed)));
    assert!(matches!(
        handle.info(CancellationToken::new()).await,
        Err(StoreError::Closed)
    ));
    let moved = directory.path().join("closed.db");
    std::fs::rename(path, &moved).unwrap();
    std::fs::remove_file(moved).unwrap();
}

async fn projection_fixture(handle: &DbHandle) {
    enqueue(handle, CancellationToken::new(), |state, _| {
        state.connection.execute_batch(
            "INSERT INTO st_pous(id,name,pou_type,file_path,start_line,signature,created_at,updated_at) VALUES
                ('root','Main','PROGRAM','/w/main.st',10,'before',1,1),
                ('one','One','FUNCTION_BLOCK','/w/one.st',1,NULL,1,1),
                ('two','Two','FUNCTION','/w/two.st',1,NULL,1,1);
             INSERT INTO st_variables(id,pou_id,name,direction,var_type) VALUES
                ('value','root','Value','VAR','BOOL');
             INSERT INTO st_relationships(id,from_id,to_id,type,file_path,line) VALUES
                ('call','root','one','CALLS','/w/main.st',15);",
        )?;
        Ok(())
    })
    .await
    .await
    .unwrap()
    .unwrap();
}

#[tokio::test]
async fn entity_overview_keeps_one_wal_revision_across_resolution_and_child_rows() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("entity-overview.db");
    let owner = DbOwner::open(path.clone(), 4).await.unwrap();
    let handle = owner.handle();
    projection_fixture(&handle).await;
    let committed = Arc::new(AtomicBool::new(false));
    let observed = committed.clone();
    let writer = Connection::open(path).unwrap();
    enqueue(&handle, CancellationToken::new(), move |state, _| {
        state
            .connection
            .authorizer(Some(move |context: AuthContext<'_>| {
                if matches!(
                    context.action,
                    AuthAction::Read {
                        table_name: "st_variables",
                        ..
                    }
                ) && !observed.swap(true, Ordering::SeqCst)
                {
                    writer
                        .execute_batch(
                            "BEGIN IMMEDIATE;
                     UPDATE st_pous SET signature='after',start_line=20 WHERE id='root';
                     UPDATE st_variables SET var_type='INT' WHERE id='value';
                     COMMIT;",
                        )
                        .expect(
                            "external WAL writer must commit while resource read remains active",
                        );
                }
                Authorization::Allow
            }))?;
        Ok(())
    })
    .await
    .await
    .unwrap()
    .unwrap();

    let before = handle
        .entity_overview("Main".into(), CancellationToken::new())
        .await
        .unwrap();
    assert!(committed.load(Ordering::SeqCst));
    assert_eq!(
        before.entity.as_ref().unwrap().description.as_deref(),
        Some("before")
    );
    assert_eq!(before.entity.as_ref().unwrap().line, 10);
    assert_eq!(before.details.pou.as_ref().unwrap().start_line, 10);
    assert_eq!(before.details.variables[0].var_type, "BOOL");
    let after = handle
        .entity_overview("Main".into(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(
        after.entity.as_ref().unwrap().description.as_deref(),
        Some("after")
    );
    assert_eq!(after.entity.as_ref().unwrap().line, 20);
    assert_eq!(after.details.pou.as_ref().unwrap().start_line, 20);
    assert_eq!(after.details.variables[0].var_type, "INT");
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn calls_overview_keeps_edges_and_chain_count_in_one_wal_revision() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("calls-overview.db");
    let owner = DbOwner::open(path.clone(), 4).await.unwrap();
    let handle = owner.handle();
    projection_fixture(&handle).await;
    let committed = Arc::new(AtomicBool::new(false));
    let observed = committed.clone();
    let writer = Connection::open(path).unwrap();
    enqueue(&handle, CancellationToken::new(), move |state, _| {
        state
            .connection
            .authorizer(Some(move |context: AuthContext<'_>| {
                if matches!(
                    context.action,
                    AuthAction::Function {
                        function_name: "count"
                    }
                ) && !observed.swap(true, Ordering::SeqCst)
                {
                    writer
                        .execute_batch(
                            "BEGIN IMMEDIATE;
                     UPDATE st_relationships SET to_id='two' WHERE id='call';
                     INSERT INTO st_relationships(id,from_id,to_id,type,file_path,line)
                        VALUES('next','two','one','CALLS','/w/two.st',2);
                     COMMIT;",
                        )
                        .expect("external WAL writer must commit before the resource count query");
                }
                Authorization::Allow
            }))?;
        Ok(())
    })
    .await
    .await
    .unwrap()
    .unwrap();

    let before = handle
        .calls_overview("Main".into(), CancellationToken::new())
        .await
        .unwrap();
    assert!(committed.load(Ordering::SeqCst));
    assert_eq!(before.details.outgoing[0].to_id, "one");
    assert_eq!(before.chain_length, 1);
    let after = handle
        .calls_overview("Main".into(), CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(after.details.outgoing[0].to_id, "two");
    assert_eq!(after.chain_length, 2);
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn dashboard_aggregates_do_not_read_unrelated_graph_tables_and_keep_wire_shapes() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    use serde_json::json;

    let directory = tempfile::tempdir().unwrap();
    let owner = DbOwner::open(directory.path().join("dashboard.db"), 4)
        .await
        .unwrap();
    let handle = owner.handle();
    assert_eq!(
        serde_json::to_value(
            handle
                .dashboard_health(CancellationToken::new())
                .await
                .unwrap()
        )
        .unwrap(),
        json!({"score":100,"fbCount":0,"prgCount":0,"totalNodes":0,"isolatedNodes":0}),
    );
    assert!(
        handle
            .dashboard_hotspots(CancellationToken::new())
            .await
            .unwrap()
            .is_empty()
    );
    projection_fixture(&handle).await;
    enqueue(&handle, CancellationToken::new(), |state, _| {
        state.connection.execute_batch(
            "INSERT INTO st_types(id,name,type_kind,file_path,start_line,created_at)
                VALUES('type','Mode','ENUM','/w/mode.st',1,1);
             INSERT INTO st_relationships(id,from_id,to_id,type,file_path,line) VALUES
                ('second','root','one','USES_TYPE','/w/main.st',16),
                ('type-edge','root','type','USES_TYPE','/w/main.st',17);",
        )?;
        state
            .connection
            .authorizer(Some(|context: AuthContext<'_>| match context.action {
                AuthAction::Read { table_name, .. }
                    if !matches!(table_name, "st_pous" | "st_relationships") =>
                {
                    Authorization::Deny
                }
                _ => Authorization::Allow,
            }))?;
        Ok(())
    })
    .await
    .await
    .unwrap()
    .unwrap();
    assert_eq!(
        serde_json::to_value(
            handle
                .dashboard_health(CancellationToken::new())
                .await
                .unwrap()
        )
        .unwrap(),
        json!({"score":67,"fbCount":1,"prgCount":1,"totalNodes":3,"isolatedNodes":1}),
    );
    assert_eq!(
        serde_json::to_value(
            handle
                .dashboard_hotspots(CancellationToken::new())
                .await
                .unwrap()
        )
        .unwrap(),
        json!([{"name":"one","dependents_count":2},{"name":"type","dependents_count":1}]),
    );
    assert!(handle.snapshot(CancellationToken::new()).await.is_err());
    enqueue(&handle, CancellationToken::new(), |state, _| {
        state
            .connection
            .authorizer(None::<fn(AuthContext<'_>) -> Authorization>)?;
        Ok(())
    })
    .await
    .await
    .unwrap()
    .unwrap();
    owner.shutdown().await.unwrap();
}
