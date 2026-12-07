use std::path::Path;

use rusqlite::{Connection, types::Value};
use stgraph_app::store::{CallDirection, DbOwner, StoreError};
use tokio_util::sync::CancellationToken;

fn token() -> CancellationToken {
    CancellationToken::new()
}

fn fixture(path: &Path) {
    let connection = Connection::open(path).unwrap();
    connection
        .execute_batch(include_str!("../src/store/sql/base.sql"))
        .unwrap();
    connection
        .execute_batch(include_str!("../src/store/sql/v5.sql"))
        .unwrap();
    connection.execute_batch(
        "INSERT INTO st_pous (id,name,pou_type,file_path,start_line,created_at,updated_at) VALUES
            ('main','Main','PROGRAM','/project/Main.st',1,1,1),
            ('motor','Motor','FUNCTION_BLOCK','/project/Motor.st',1,1,1);
         INSERT INTO st_types (id,name,type_kind,file_path,start_line,created_at) VALUES
            ('state','State','ENUM','/project/State.st',1,1);
         INSERT INTO st_variables (id,pou_id,name,direction,var_type) VALUES
            ('v','main','motor','VAR','Motor');
         INSERT INTO st_relationships (id,from_id,to_id,type,file_path,line) VALUES
            ('call','main','motor','CALLS','/project/Main.st',12),
            ('self','motor','motor','CALLS','/project/Motor.st',NULL),
            ('uses','motor','state','USES_TYPE','/project/Motor.st',5);
         INSERT INTO st_files VALUES
            ('/project/Motor.st','motor-hash',100,1,0,1),
            ('/project/Main.st','main-hash',101,1,1,1);
         INSERT INTO st_variable_lists VALUES ('list','/project/Globals.st','Globals','VAR_GLOBAL',1,2);
         INSERT INTO st_fields VALUES ('field','state','Value','INT',NULL,2,2,'/project/State.st');
         INSERT INTO st_symbolic_references (id,from_id,target_name,target_kind,type,file_path) VALUES
            ('ref','main','Motor','pou','CALLS','/project/Main.st');
         INSERT INTO st_diagnostics (id,file_path,line,message) VALUES ('diag','/project/Main.st',2,'Example');
         INSERT INTO st_meta VALUES ('lspPath','/tools/trust-lsp');"
    ).unwrap();
}

fn snapshot(path: &Path) -> Vec<(String, Vec<Vec<Value>>)> {
    let connection = Connection::open(path).unwrap();
    [
        "st_pous",
        "st_types",
        "st_variables",
        "st_variable_lists",
        "st_fields",
        "st_symbolic_references",
        "st_relationships",
        "st_files",
        "st_diagnostics",
        "st_meta",
    ]
    .into_iter()
    .map(|table| {
        let mut statement = connection
            .prepare(&format!("SELECT * FROM {table} ORDER BY 1"))
            .unwrap();
        let columns = statement.column_count();
        let rows = statement
            .query_map([], |row| {
                (0..columns)
                    .map(|column| row.get::<_, Value>(column))
                    .collect::<Result<Vec<_>, _>>()
            })
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        (table.to_owned(), rows)
    })
    .collect()
}

#[tokio::test]
async fn queries_preserve_exact_lookup_directions_nulls_and_self_reference_duplicates() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("graph.db");
    fixture(&path);
    let owner = DbOwner::open(path, 8).await.unwrap();
    let handle = owner.handle();
    let references = handle
        .references("Motor".to_owned(), token())
        .await
        .unwrap();
    assert_eq!(references.reference_count, 4);
    assert_eq!(references.entity_id.as_deref(), Some("motor"));
    assert_eq!(references.references[0].line, None);
    assert_eq!(references.references[1].relationship_type, "USES_TYPE");
    assert_eq!(references.references[2].line, Some(12));
    assert_eq!(references.references[3].line, None);
    let absent = handle
        .references("motor".to_owned(), token())
        .await
        .unwrap();
    assert_eq!(absent.reference_count, 0);
    assert!(absent.entity_id.is_none());
    assert!(
        serde_json::to_value(absent)
            .unwrap()
            .get("entityId")
            .is_none()
    );
    for (direction, expected) in [
        (CallDirection::Incoming, (2, 0)),
        (CallDirection::Outgoing, (0, 1)),
        (CallDirection::Both, (2, 1)),
    ] {
        let calls = handle
            .call_hierarchy("Motor".to_owned(), direction, token())
            .await
            .unwrap();
        assert_eq!((calls.incoming_count, calls.outgoing_count), expected);
        assert_eq!(calls.direction, direction);
    }
    let files = handle.files(token()).await.unwrap();
    assert_eq!(
        files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        vec!["/project/Main.st", "/project/Motor.st"]
    );
    assert_eq!(files[0].index_version, 1);
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn legacy_migration_preserves_rows_metadata_and_is_idempotent() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("v4.db");
    {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE st_files (
                path TEXT PRIMARY KEY, hash TEXT NOT NULL, last_indexed INTEGER NOT NULL,
                pou_count INTEGER NOT NULL DEFAULT 0, var_count INTEGER NOT NULL DEFAULT 0);
             INSERT INTO st_files VALUES ('Old.st','preserved',42,1,2);
             CREATE TABLE st_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
             INSERT INTO st_meta VALUES ('lspPath','legacy-lsp');
             CREATE TABLE st_bus_cache (topic TEXT);
             CREATE TABLE st_agent_metrics (timestamp INTEGER);
             CREATE TABLE vec_embeddings (value TEXT);",
            )
            .unwrap();
    }
    for _ in 0..2 {
        let owner = DbOwner::open(path.clone(), 4).await.unwrap();
        let files = owner.handle().files(token()).await.unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].hash, "preserved");
        assert_eq!(files[0].index_version, 0);
        owner.shutdown().await.unwrap();
    }
    let connection = Connection::open(path).unwrap();
    assert_eq!(
        connection
            .query_row("SELECT value FROM st_meta WHERE key='lspPath'", [], |row| {
                row.get::<_, String>(0)
            })
            .unwrap(),
        "legacy-lsp"
    );
    assert_eq!(connection.query_row("SELECT COUNT(*) FROM sqlite_master WHERE name IN ('st_bus_cache','st_agent_metrics','vec_embeddings')", [], |row| row.get::<_, i64>(0)).unwrap(), 0);
    assert_eq!(
        connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name='idx_st_symbolic_name'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
}

#[tokio::test]
async fn actual_sqlite_profile_and_backup_include_wal_data_and_do_not_clobber() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("source.db");
    fixture(&path);
    let retained = Connection::open(&path).unwrap();
    retained.execute_batch("PRAGMA journal_mode=WAL; PRAGMA wal_autocheckpoint=0; INSERT INTO st_meta VALUES ('wal-only', 'live snapshot');").unwrap();
    assert!(
        std::fs::metadata(path.with_extension("db-wal"))
            .unwrap()
            .len()
            > 32
    );
    let owner = DbOwner::open(path, 4).await.unwrap();
    let handle = owner.handle();
    let info = handle.info(token()).await.unwrap();
    if let Some(path) = std::env::var_os("STGRAPH_SQLITE_EVIDENCE") {
        let path = std::path::PathBuf::from(path);
        assert!(path.is_absolute(), "SQLite evidence path must be absolute");
        std::fs::write(path, serde_json::to_vec_pretty(&info).unwrap()).unwrap();
    }
    assert!(!info.version.is_empty());
    assert!(!info.source_id.is_empty());
    assert!(!info.compile_options.is_empty());
    assert_eq!(info.journal_mode, "wal");
    assert!(info.foreign_keys);
    assert_eq!(info.synchronous, 1);
    assert_eq!(info.cache_size, -64000);
    assert_eq!(info.busy_timeout_ms, 5000);
    assert!(info.migration_warnings.is_empty());
    let backup = directory.path().join("backup.db");
    handle.backup(backup.clone(), token()).await.unwrap();
    let copied = Connection::open(&backup).unwrap();
    assert_eq!(
        copied
            .query_row(
                "SELECT hash FROM st_files WHERE path='/project/Main.st'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "main-hash"
    );
    assert_eq!(
        copied
            .query_row(
                "SELECT value FROM st_meta WHERE key='wal-only'",
                [],
                |row| row.get::<_, String>(0)
            )
            .unwrap(),
        "live snapshot"
    );
    copied.close().unwrap();
    let before = std::fs::read(&backup).unwrap();
    assert!(matches!(
        handle.backup(backup.clone(), token()).await,
        Err(StoreError::Io(_))
    ));
    assert_eq!(std::fs::read(backup).unwrap(), before);
    retained.close().unwrap();
    owner.shutdown().await.unwrap();
}

#[tokio::test]
async fn reset_is_atomic_preserves_metadata_and_releases_windows_handles() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("reset.db");
    fixture(&path);
    let before_failure = snapshot(&path);
    {
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch("CREATE TRIGGER fail_reset BEFORE DELETE ON st_types BEGIN SELECT RAISE(ABORT, 'injected reset failure'); END;").unwrap();
    }
    let owner = DbOwner::open(path.clone(), 4).await.unwrap();
    let handle = owner.handle();
    let error = handle.reset(token()).await.unwrap_err();
    assert!(error.to_string().contains("injected reset failure"));
    assert_eq!(
        handle
            .references("Motor".to_owned(), token())
            .await
            .unwrap()
            .reference_count,
        4
    );
    assert_eq!(handle.files(token()).await.unwrap().len(), 2);
    owner.shutdown().await.unwrap();
    assert_eq!(snapshot(&path), before_failure);
    {
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch("DROP TRIGGER fail_reset").unwrap();
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM st_diagnostics", [], |row| row
                    .get::<_, i64>(0))
                .unwrap(),
            1
        );
    }
    let owner = DbOwner::open(path.clone(), 4).await.unwrap();
    let handle = owner.handle();
    let reset = handle.reset(token()).await.unwrap();
    assert_eq!(reset.deleted_entities, 4);
    assert_eq!(reset.deleted_relationships, 3);
    assert!(handle.files(token()).await.unwrap().is_empty());
    owner.shutdown().await.unwrap();
    assert!(matches!(
        handle.info(token()).await,
        Err(StoreError::Closed)
    ));
    {
        let connection = Connection::open(&path).unwrap();
        assert_eq!(
            connection
                .query_row("SELECT value FROM st_meta WHERE key='lspPath'", [], |row| {
                    row.get::<_, String>(0)
                })
                .unwrap(),
            "/tools/trust-lsp"
        );
        for table in [
            "st_pous",
            "st_types",
            "st_variables",
            "st_variable_lists",
            "st_fields",
            "st_symbolic_references",
            "st_relationships",
            "st_files",
            "st_diagnostics",
        ] {
            assert_eq!(
                connection
                    .query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row
                        .get::<_, i64>(0))
                    .unwrap(),
                0
            );
        }
    }
    let moved = directory.path().join("released.db");
    std::fs::rename(&path, &moved).unwrap();
    std::fs::remove_file(moved).unwrap();
    assert!(!path.with_extension("db-wal").exists());
    assert!(!path.with_extension("db-shm").exists());
}

#[tokio::test]
async fn unavailable_legacy_vec0_is_reported_without_losing_current_schema() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("vec0.db");
    {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE st_bus_cache (value TEXT);
             PRAGMA writable_schema=ON;
             INSERT INTO sqlite_master (type,name,tbl_name,rootpage,sql)
             VALUES ('table','vec_embeddings','vec_embeddings',0,
                     'CREATE VIRTUAL TABLE vec_embeddings USING vec0');
             PRAGMA writable_schema=OFF;",
            )
            .unwrap();
    }
    let owner = DbOwner::open(path.clone(), 4).await.unwrap();
    let info = owner.handle().info(token()).await.unwrap();
    assert_eq!(
        info.migration_warnings,
        vec!["vec_embeddings retained: sqlite-vec is unavailable"]
    );
    owner.handle().files(token()).await.unwrap();
    owner.shutdown().await.unwrap();
    let connection = Connection::open(path).unwrap();
    assert_eq!(
        connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name='vec_embeddings'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        1
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name='st_bus_cache'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
}

#[tokio::test]
async fn failed_startup_returns_error_and_zero_capacity_is_rejected() {
    let directory = tempfile::tempdir().unwrap();
    assert!(matches!(
        DbOwner::open(directory.path().join("zero.db"), 0).await,
        Err(StoreError::InvalidCapacity)
    ));
    let failed = DbOwner::open(directory.path().to_path_buf(), 1).await;
    assert!(matches!(failed, Err(StoreError::Sqlite(_))));
    std::fs::remove_dir(directory.path()).unwrap();
}

#[tokio::test]
async fn failed_migration_does_not_publish_partial_schema_or_legacy_cleanup() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("incompatible.db");
    {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE st_files (
                path TEXT PRIMARY KEY, hash TEXT NOT NULL, last_indexed INTEGER NOT NULL,
                pou_count INTEGER NOT NULL DEFAULT 0, var_count INTEGER NOT NULL DEFAULT 0);
             INSERT INTO st_files VALUES ('Old.st','preserved',42,1,2);
             CREATE TABLE st_symbolic_references (id TEXT PRIMARY KEY);
             CREATE TABLE st_bus_cache (value TEXT);
             INSERT INTO st_bus_cache VALUES ('preserved');",
            )
            .unwrap();
    }
    assert!(matches!(
        DbOwner::open(path.clone(), 4).await,
        Err(StoreError::Sqlite(_))
    ));
    let connection = Connection::open(path).unwrap();
    let columns = connection
        .prepare("PRAGMA table_info(st_files)")
        .unwrap()
        .query_map([], |row| row.get::<_, String>(1))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert!(!columns.iter().any(|column| column == "index_version"));
    assert_eq!(
        connection
            .query_row("SELECT value FROM st_bus_cache", [], |row| row
                .get::<_, String>(0))
            .unwrap(),
        "preserved"
    );
    assert_eq!(
        connection
            .query_row("SELECT hash FROM st_files", [], |row| row
                .get::<_, String>(0))
            .unwrap(),
        "preserved"
    );
    assert_eq!(
        connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE name='st_pous'",
                [],
                |row| row.get::<_, i64>(0)
            )
            .unwrap(),
        0
    );
}
