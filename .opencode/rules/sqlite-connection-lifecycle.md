---
paths: ["crates/stgraph-app/src/store/**/*.rs", "crates/stgraph-app/src/workspace.rs", "crates/stgraph-app/src/application/batch.rs", "crates/stgraph-app/src/indexing/**/*.rs", "crates/stgraph-app/src/lsp/**/*.rs"]
topic: sqlite-connection-lifecycle
---
# Workspace and resource lifecycle

- Share one workspace owner, SQLite connection and lazy analyzer. Concurrent acquisition shares startup; aliases share a physical registry key without replacing the first logical owner root.
- Require an existing directory. Opening its DB may create `.code-graph-rag`; it must not create a missing workspace. Retain other workspace owners when active context changes.
- Index, dashboard/batch index, reset and export use the same bounded mutation queue. Batch sessions submit work there; they do not own another writer or unbounded task list.
- Reject closed/full admission explicitly. Check cancellation before queued work has effects. Once admitted, keep the operation owned even if its caller drops the receiver.
- Abort cancels and waits for a stable session result. Check the requested workspace before status/abort; shared shutdown completion survives cancelled/concurrent waiters.
- Complete LSP requests and diagnostics before opening a file transaction. Reset is atomic, preserves metadata and retires the analyzer; the next changed file starts it lazily.
- Delete missing files transactionally, including owned references/diagnostics/edges. Dirty callers pinned to a removed path and retire old LSP state before processing more files. Excluded existing files are not deletions.
- Shutdown joins batches and workspace mutations, closes/reaps LSP and its pumps, then closes/joins the SQLite owner. Preserve all relevant failures; no fire-and-forget cleanup.
- Do not delete the live DB directory or introduce a read connection per handler. Use owner operations and explicit backup/cutover procedures.

References: `workspace.rs`, `application/batch.rs`, `store/mod.rs`, `indexing/mod.rs`, `lsp/session.rs`.
