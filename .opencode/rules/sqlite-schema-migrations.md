---
paths: ["src/st/**/*.ts"]
topic: sqlite-schema-migrations
---

# SQLite Schema Migrations (scope: src/st/**)

## Auto-Create

- Schema is auto-created on the first workspace SQLite access, independently of LSP startup.
- See `WorkspaceManager.getSQLiteManager()` and `SQLiteDatabase.initialize()`.
- Schema version: **v5** (current).
- Initialization applies `ST_SCHEMA`, the real legacy `migrateV3toV4()` cleanup, then `migrateV4toV5()`. Former v1→v2/v2→v3 logging-only methods are gone.

## Adding New Tables

- Add base DDL to `ST_SCHEMA` in `src/storage/sqlite-database.ts`; incremental v5 DDL lives in `INCREMENTAL_SCHEMA`.
- Use `IF NOT EXISTS` — idempotent
- Pair with `migrateV<N>toV<N+1>()` function for existing DBs

## Current Tables (v5)

| Table | Purpose |
| --- | --- |
| `st_pous` | POU definitions such as FUNCTION_BLOCK, PROGRAM, FUNCTION and METHOD |
| `st_variables` | Variable declarations, direction and type |
| `st_variable_lists` | Variable-list scopes |
| `st_types` | User-defined types and enums |
| `st_fields` | Structured type fields |
| `st_relationships` | Materialized CALLS, USES_TYPE, EXTENDS, IMPLEMENTS and structural edges |
| `st_symbolic_references` | Durable named targets including unresolved references |
| `st_files` | Source hash and extraction version per indexed file |
| `st_diagnostics` | Published LSP diagnostics |
| `st_meta` | Workspace metadata such as `lspPath` |

## migrateV4toV5 (incremental persistence)

- Adds `st_files.index_version INTEGER NOT NULL DEFAULT 0` only if absent, using `PRAGMA table_info(st_files)`.
- Creates `st_symbolic_references`, name/file/target-file lookup indexes, definition name indexes with `COLLATE NOCASE`, and file/parent indexes for delta operations.
- Adds deletion triggers for POU relationships and source references, and for TYPE fields/source references. The existing TYPE relationship trigger remains active.
- Runs the column addition and `INCREMENTAL_SCHEMA` in one transaction. Reopening an already migrated database is idempotent.

`index_version` describes extracted facts, not the database schema. `INDEX_FORMAT_VERSION` is defined in `src/storage/index-format.ts` (currently 1). Existing v4 file rows migrate with version 0, so a matching source hash alone cannot skip the first extraction that creates symbolic references. Successful file publication writes the current format; invalidation sets it back to 0.

## migrateV3toV4 (P5 cleanup)

```sql
DROP TABLE IF EXISTS vec_embeddings;
DROP TABLE IF EXISTS st_bus_cache;
DROP TABLE IF EXISTS st_agent_metrics;
DROP INDEX IF EXISTS idx_bus_cache_topic;
DROP INDEX IF EXISTS idx_bus_cache_key;
DROP INDEX IF EXISTS idx_agent_metrics_timestamp;
DROP INDEX IF EXISTS idx_agent_metrics_query_type;
```

The cleanup is idempotent on fresh/current databases. An old `vec_embeddings` virtual table may remain when the `vec0` extension is unavailable: that DROP emits a warning, while the other legacy tables/indexes are removed. No current graph query depends on it.

## Removed in v4

- ~~vec_embeddings~~ (sqlite-vec removed; no embeddings)
- ~~st_bus_cache~~ (agent bus removed)
- ~~st_agent_metrics~~ (agent telemetry removed)

## Versioning

- Pattern: `migrateV<N>toV<N+1>()` methods in `src/storage/sqlite-database.ts`
- Called from `initialize()` after the base DDL and metadata statement preparation.
- No stored schema-version counter or `SCHEMA_VERSION` constant; migrations inspect the existing schema and use idempotent DDL.
- `INDEX_FORMAT_VERSION` is a separate per-file extraction contract, not a substitute for schema migration.

## Anti-patterns

- ❌ `DROP TABLE` outside `migrateV<N>toV<N+1>()` methods
- ❌ Adding `DROP TABLE` for current tables (use IF EXISTS only in migrations)
- ❌ Direct schema edits outside `SQLiteDatabase`'s DDL and migration methods

## Reference

- @src/storage/sqlite-database.ts
- @src/st/sqlite-manager.ts
