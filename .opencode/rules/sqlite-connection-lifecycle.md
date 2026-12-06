---
paths: ["src/st/**/*.ts", "**/*repository*.ts"]
topic: sqlite-connection-lifecycle
---

# SQLite Connection Lifecycle (scope: src/st/**, **/*repository*)

## Single Instance

- One shared `STSQLiteManager` per workspace in the running MCP server.
- `WorkspaceManager` creates or recovers it and injects it into `STIndexer`; concurrent indexer acquisition shares the pending startup promise.
- `SQLiteDatabase` constructs the underlying `bun:sqlite` connection. Application handlers obtain the existing manager through the workspace lifecycle instead of opening competing connections.
- `STIndexer.start()` initializes SQLite without spawning LSP. The first file requiring parsing starts the workspace's LSP process.

## Read-Only

- Use `readonly: true` for read-only operations
- Avoids WAL lock contention with writers

The MCP workspace manager currently shares its read/write connection for both queries and indexing; this section describes separately opened read-only consumers, not a second connection for every MCP read.

## Transactions

- Wrap mutations: `db.transaction(() => { ... })()`
- Auto-rollback on throw inside transaction
- SQLite transactions are synchronous. LSP requests and diagnostics collection finish before `persistStage` opens the publication transaction.
- `persistStage` commits the file's graph, symbolic references, resolved edges, hash/version and diagnostic replacement together. Empty diagnostics replace old rows; unexpected storage errors and rejected snapshot rows cause rollback.
- `UnitOfWork` uses prepared indexed lookups and transaction-local ID caches. It upserts surviving POU/TYPE rows, deletes removed identities and replaces child/outgoing data only for the changed file.
- Indexing, batch/dashboard requests, reset and shutdown are serialized through the per-workspace indexer queue; batch sessions do not own a second mutation path.

## Cleanup

- `SQLiteDatabase.close()` uses `raw.close(true)` on the required Bun 1.4.5+ runtime to finalize outstanding statements and release file handles synchronously. Default `close(false)` can retain handles until statement finalization/GC.
- Switching the active workspace retains other workspace contexts; it does not close their connections.
- `shutdownAll()` waits for pending startup, aborts and awaits batch work, then stops the indexer and closes its database. `STIndexer.stop()` drains queued mutations before closing LSP/SQLite and rejects newly submitted operations.
- `reset_graph` enters the same mutation queue when an indexer exists. Reset clears graph data atomically, preserves `st_meta` and stops the old LSP process; a later changed file starts it again.
- Missing files are deleted transactionally through `deleteFileData()`. Its cleanup includes fields, lists, diagnostics, references and affected edges; callers pinned to a deleted target path are marked dirty.
- After detecting removed files, the indexer awaits retirement of the current LSP before processing more files. The next changed/dirty file starts a fresh process; SQLite stays incremental. This avoids stale source identities in the pinned Trust LSP when a removed path can no longer be canonicalized (notably Windows short paths). Ordinary edits and no-op runs retain the existing LSP.

## Anti-patterns

- ❌ Application handlers opening a competing database instead of using the workspace manager
- ❌ Awaiting LSP/network work inside a synchronous SQLite transaction
- ❌ Direct `fs.unlink()` of `.code-graph-rag/` — use `reset_graph` tool

## Reference

- @src/st/sqlite-manager.ts
- @src/mcp/workspace-manager.ts
