---
paths: ["**/*.st", "**/*.pou"]
topic: st-indexing-strategy
---

# ST Indexing Strategy (scope: **/*.st, **/*.pou)

## LSP Path (symbol parser)

- Use Trust LSP from the pinned `trust-platform` submodule; the distributed Windows binary is `trust-lsp.exe`.
- `WorkspaceManager` selects the explicit executable, the saved `st_meta.lspPath`, or the caller's fallback. MCP handlers also accept `TRUST_LSP_PATH`.
- One LSP process is reused per workspace. It starts only when a file actually needs parsing; SQLite reads and unchanged runs do not spawn it.
- Configuration: `opencode.json` → `lsp.trust-lsp` (extensions `.st`, `.pou`)

## Pipeline

1. MCP, dashboard and batch indexing share `STIndexer`'s mutation queue; reset and shutdown use the same queue.
2. The coordinator scans files, handles reset or deleted-file cleanup, and reads one source snapshot with its SHA256. A file is skipped only when both the persisted hash and `INDEX_FORMAT_VERSION` match.
3. `prepareStage` reuses that snapshot. `lspOpenStage` sends original source and returns a stable `documentSymbol` result; `parseStage` reuses it.
4. Source extraction masks comments and literals while preserving offsets. It supplies variable directions, POU end lines, inheritance and lexical call candidates. LSP call locations override overlapping lexical candidates.
5. `resolveStage` prepares entity rows and symbolic references for `USES_TYPE`, `EXTENDS` and `IMPLEMENTS`; `collectCallReferences` adds `CALLS` candidates. Targets can remain unresolved until their definitions are indexed.
6. Diagnostics are collected before the synchronous SQLite transaction. `persistStage` publishes graph facts, symbolic references, file hash/version and diagnostics together. An empty diagnostics publication clears old rows; missing diagnostics or an invalid snapshot fails the file.
7. The document closes in `finally`. Failed files are marked dirty for retry.

Surviving POU/TYPE identities are upserted; removed identities are deleted. Resolution revisits the changed file's references and references to names whose definitions changed. Body-only edits with stable identities/names preserve incoming edges from other files.

Deleting a file invalidates callers pinned to its path. Cleanup runs before the full indexing loop so those callers can obtain fresh LSP targets in the same pass. Files merely excluded from a scan are not treated as deleted.

## Performance

- Full workspace runs still scan directories, read/hash candidates and check persisted file existence. Incrementality applies to parsing, per-file storage work and affected reference resolution; it is not an O(delta) workspace scan.
- `batch_index` reports a background session over the same coordinator. `maxFilesPerBatch` controls event-loop yielding, not parallel writes or a separate hash cache.
- `incremental: false`, `forceReindex` and batch `fullScan` reparse selected files. `reset` first clears graph data and restarts the LSP lifecycle.
- Reproducible storage/query measurements and their scope are recorded in `docs/BACKEND-INCREMENTAL-AUDIT.md`.

## Workspace

- Workspace path: absolute, normalized (no `..`)
- See `workspace-manager.ts:resolveWs` and `STIndexer` path resolution.
- Multi-workspace supported via `WorkspaceManager` map
- Changing the configured LSP executable path after a restart invalidates stored file versions. Replacing the binary at the same path or changing parser configuration requires a forced reindex; there is no binary/configuration fingerprint.

## Anti-patterns

- ❌ Spawn multiple LSP instances per workspace — one per workspace
- ❌ Modify `.st` files during indexing — race condition
- ❌ Store full file content in SQLite — only source range + path
- ❌ Use `sqlite-vec` for code search — removed in v2.9 (no embeddings)

## Reference

- @src/st/indexer.ts
- @src/st/pipeline/prepare-stage.ts
- @src/st/pipeline/persist-stage.ts
- @src/storage/unit-of-work.ts
- @src/storage/symbolic-reference-repository.ts
- @src/mcp/handlers/core.ts (handleIndex, handleSearch, handleBatchIndex)
- @trust-platform/crates/trust-lsp
