use std::path::Path;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, backup::Backup, backup::StepResult};

use super::{
    CallDirection, CallHierarchy, CallLocation, DbState, FileRow, JobControl, Reference,
    References, ResetCounts, SqliteInfo, StoreError, StoreResult,
};

pub(super) fn references(state: &mut DbState, entity_name: String) -> StoreResult<References> {
    let transaction = state.connection.transaction()?;
    let entity_id: Option<String> = transaction
        .prepare_cached("SELECT id FROM st_pous WHERE name = ?1 LIMIT 1")?
        .query_row([&entity_name], |row| row.get(0))
        .optional()?;
    let mut references = Vec::new();
    if let Some(id) = &entity_id {
        for sql in [
            "SELECT type, file_path, line FROM st_relationships WHERE from_id = ?1",
            "SELECT type, file_path, line FROM st_relationships WHERE to_id = ?1",
        ] {
            let mut statement = transaction.prepare_cached(sql)?;
            references.extend(
                statement
                    .query_map([id], |row| {
                        Ok(Reference {
                            relationship_type: row.get(0)?,
                            file: row.get(1)?,
                            line: row.get(2)?,
                        })
                    })?
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
    }
    transaction.commit()?;
    Ok(References {
        entity_name,
        entity_id,
        reference_count: references.len(),
        references,
    })
}

pub(super) fn call_hierarchy(
    state: &mut DbState,
    entity_name: String,
    direction: CallDirection,
) -> StoreResult<CallHierarchy> {
    let transaction = state.connection.transaction()?;
    let entity_id: Option<String> = transaction
        .prepare_cached("SELECT id FROM st_pous WHERE name = ?1 LIMIT 1")?
        .query_row([&entity_name], |row| row.get(0))
        .optional()?;
    let mut incoming = Vec::new();
    let mut outgoing = Vec::new();
    if let Some(id) = &entity_id {
        if matches!(direction, CallDirection::Incoming | CallDirection::Both) {
            incoming = locations(
                &transaction,
                "SELECT file_path, line FROM st_relationships WHERE type = 'CALLS' AND to_id = ?1",
                id,
            )?;
        }
        if matches!(direction, CallDirection::Outgoing | CallDirection::Both) {
            outgoing = locations(
                &transaction,
                "SELECT file_path, line FROM st_relationships WHERE type = 'CALLS' AND from_id = ?1",
                id,
            )?;
        }
    }
    transaction.commit()?;
    Ok(CallHierarchy {
        entity_name,
        entity_id,
        direction,
        incoming_count: incoming.len(),
        outgoing_count: outgoing.len(),
        incoming,
        outgoing,
    })
}

fn locations(connection: &Connection, sql: &str, id: &str) -> StoreResult<Vec<CallLocation>> {
    Ok(connection
        .prepare_cached(sql)?
        .query_map([id], |row| {
            Ok(CallLocation {
                file: row.get(0)?,
                line: row.get(1)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(super) fn files(state: &mut DbState) -> StoreResult<Vec<FileRow>> {
    Ok(state
        .connection
        .prepare_cached(
            "SELECT path, hash, last_indexed, pou_count, var_count, index_version
             FROM st_files ORDER BY path",
        )?
        .query_map([], |row| {
            Ok(FileRow {
                path: row.get(0)?,
                hash: row.get(1)?,
                last_indexed: row.get(2)?,
                pou_count: row.get(3)?,
                var_count: row.get(4)?,
                index_version: row.get(5)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?)
}

pub(super) fn reset(state: &mut DbState, control: &JobControl) -> StoreResult<ResetCounts> {
    let transaction = state.connection.transaction()?;
    let deleted_entities = transaction.query_row(
        "SELECT (SELECT COUNT(*) FROM st_pous) +
                (SELECT COUNT(*) FROM st_types) +
                (SELECT COUNT(*) FROM st_variables)",
        [],
        |row| nonnegative_count(row, 0),
    )?;
    let deleted_relationships =
        transaction.query_row("SELECT COUNT(*) FROM st_relationships", [], |row| {
            nonnegative_count(row, 0)
        })?;
    for sql in [
        "DELETE FROM st_relationships",
        "DELETE FROM st_symbolic_references",
        "DELETE FROM st_variables",
        "DELETE FROM st_variable_lists",
        "DELETE FROM st_fields",
        "DELETE FROM st_pous",
        "DELETE FROM st_types",
        "DELETE FROM st_files",
        "DELETE FROM st_diagnostics",
    ] {
        control.check()?;
        transaction.execute(sql, [])?;
    }
    super::write::bump_revision(&transaction)?;
    control.check()?;
    transaction.commit()?;
    Ok(ResetCounts {
        deleted_entities,
        deleted_relationships,
    })
}

fn nonnegative_count(row: &rusqlite::Row<'_>, index: usize) -> rusqlite::Result<u64> {
    let value: i64 = row.get(index)?;
    value
        .try_into()
        .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(index, value))
}

pub(super) fn info(state: &mut DbState) -> StoreResult<SqliteInfo> {
    let connection = &state.connection;
    let compile_options = connection
        .prepare("PRAGMA compile_options")?
        .query_map([], |row| row.get(0))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(SqliteInfo {
        version: connection.query_row("SELECT sqlite_version()", [], |row| row.get(0))?,
        source_id: connection.query_row("SELECT sqlite_source_id()", [], |row| row.get(0))?,
        compile_options,
        journal_mode: connection.query_row("PRAGMA journal_mode", [], |row| row.get(0))?,
        foreign_keys: connection.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?,
        synchronous: connection.query_row("PRAGMA synchronous", [], |row| row.get(0))?,
        cache_size: connection.query_row("PRAGMA cache_size", [], |row| row.get(0))?,
        busy_timeout_ms: connection.query_row("PRAGMA busy_timeout", [], |row| row.get(0))?,
        migration_warnings: state.migration_warnings.clone(),
    })
}

pub(super) fn backup(
    state: &mut DbState,
    destination: &Path,
    control: &JobControl,
) -> StoreResult<()> {
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let staged = tempfile::NamedTempFile::new_in(parent)?;
    let mut target = Connection::open(staged.path())?;
    {
        let backup = Backup::new(&state.connection, &mut target)?;
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            control.check()?;
            if Instant::now() >= deadline {
                return Err(StoreError::BackupBusy);
            }
            match backup.step(128)? {
                StepResult::Done => break,
                StepResult::More => {}
                StepResult::Busy | StepResult::Locked => {
                    std::thread::sleep(Duration::from_millis(5));
                }
                _ => return Err(StoreError::BackupStep),
            }
        }
    }
    target.close().map_err(|(_, error)| error)?;
    staged.as_file().sync_all()?;
    control.check()?;
    staged
        .persist_noclobber(destination)
        .map_err(|error| error.error)?;
    Ok(())
}
