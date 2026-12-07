use rusqlite::{Connection, OptionalExtension};

use super::StoreResult;

pub(super) fn initialize(connection: &mut Connection) -> StoreResult<Vec<String>> {
    connection.busy_timeout(std::time::Duration::from_secs(5))?;
    connection.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA foreign_keys = ON;
         PRAGMA synchronous = NORMAL;
         PRAGMA cache_size = -64000;",
    )?;
    let transaction = connection.transaction()?;
    transaction.execute_batch(include_str!("sql/base.sql"))?;
    let mut warnings = Vec::new();
    let old_embeddings: Option<String> = transaction
        .query_row(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name = 'vec_embeddings'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    if old_embeddings.is_some()
        && let Err(error) = transaction.execute_batch("DROP TABLE IF EXISTS vec_embeddings;")
    {
        match error {
            rusqlite::Error::SqliteFailure(_, Some(ref message))
                if message.contains("no such module: vec0") =>
            {
                warnings.push("vec_embeddings retained: sqlite-vec is unavailable".to_owned());
            }
            other => return Err(other.into()),
        }
    }
    transaction.execute_batch(
        "DROP TABLE IF EXISTS st_bus_cache;
         DROP TABLE IF EXISTS st_agent_metrics;
         DROP INDEX IF EXISTS idx_bus_cache_topic;
         DROP INDEX IF EXISTS idx_bus_cache_key;
         DROP INDEX IF EXISTS idx_agent_metrics_timestamp;
         DROP INDEX IF EXISTS idx_agent_metrics_query_type;",
    )?;
    let has_index_version = {
        let mut statement = transaction.prepare("PRAGMA table_info(st_files)")?;
        let names = statement
            .query_map([], |row| row.get::<_, String>(1))?
            .collect::<Result<Vec<_>, _>>()?;
        names.iter().any(|name| name == "index_version")
    };
    if !has_index_version {
        transaction.execute_batch(
            "ALTER TABLE st_files ADD COLUMN index_version INTEGER NOT NULL DEFAULT 0;",
        )?;
    }
    transaction.execute_batch(include_str!("sql/v5.sql"))?;
    transaction.commit()?;
    Ok(warnings)
}
