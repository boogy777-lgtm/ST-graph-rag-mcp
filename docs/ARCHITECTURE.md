# Historical Bun architecture reference

This document records the former TypeScript/Bun implementation of **ST-Graph-RAG-MCP** (v3.0). Its source paths refer to the immutable baseline, not the current native tree.

The current backend is described in the [full Rust implementation report](RUST-COMPLETE-IMPLEMENTATION.md), [Rust architecture](RUST-BACKEND-ARCHITECTURE.md), [dependency catalog](RUST-DEPENDENCIES.md) and [parity matrix](RUST-PARITY-MATRIX.md). This historical document preserves the comparison context and does not authorize restoring a Bun runtime fallback.

The current native/WASM frontend is described in the [shared Rust dashboard report](UI-RUST-MIGRATION.md). The React frontend and screenshots below belong to the historical comparison implementation.

## System Context

The server builds a local graph of IEC 61131-3 Structured Text definitions and relationships. Trust LSP supplies document symbols and call targets; source extraction adds declaration facts and unresolved reference candidates. MCP tools, the dashboard and the Obsidian exporter query the persisted SQLite graph.

```mermaid
C4Context
    title System Context
    
    Person(dev, "Developer", "Uses OpenCode/Claude")
    System_Ext(llm, "LLM Assistant", "MCP client")
    System(mcp, "ST-Graph-RAG-MCP", "The MCP Server")
    SystemDb(db, "SQLite Database", "Embedded Graph Index")
    System_Ext(rust_lsp, "trust-lsp.exe", "Native Rust Parser")
    System_Ext(obsidian, "Obsidian", "Markdown Knowledge Base")

    Rel(dev, llm, "Asks questions about PLC code")
    Rel(llm, mcp, "Calls MCP Tools (JSON-RPC)")
    Rel(mcp, db, "Reads/Writes ST Graph")
    Rel(mcp, rust_lsp, "Requests symbols and calls via LSP stdio")
    Rel(mcp, obsidian, "Exports Markdown Vault")
```

## Internal Components

The TypeScript application is strictly modularized:

### Executable Entry (`src/index.ts`)

The Bun build produces one `st-graph-rag-mcp.exe` with two modes:

| Invocation | Behavior |
| --- | --- |
| No arguments, or `serve` | Start the MCP stdio server and embedded dashboard. LSP remains lazy until indexing requires it. |
| `export-obsidian <workspace> <vault> [--full] [--no-mermaid]` | Export an existing SQLite graph to an Obsidian vault, then exit without starting MCP, dashboard or LSP. |

Both modes use the same storage and export implementation. There is no separate Bun-compiled exporter. `trust-lsp.exe` remains a separate Rust parser process; the supplementary `trust-hir-cli.exe` in CI artifacts is not invoked by this backend.

### 1. MCP Layer (`src/mcp/`)

Handles the Model Context Protocol lifecycle.

- **`st-tools.ts`**: Registers 21 tool names with their Zod schemas and handlers.
- **`dispatcher.ts`**: Invokes registered handlers, adds telemetry and normalizes responses.
- **`workspace-manager.ts`**: Owns per-workspace contexts with a shared SQLite manager, indexer and optional batch-session adapter. Concurrent startup requests share one pending startup promise.
- **`handlers/`**: The domain logic for every tool (Core, Analysis, Advanced, SQL-Graph, Utility).

### 2. Indexing Pipeline (`src/st/`)
[`STIndexer`](../src/st/indexer.ts) coordinates scanning, skip decisions and publication for `.st` and `.pou` files. Its mutation queue is shared by direct indexing, batch sessions, dashboard requests, reset and shutdown. [`BatchIndexer`](../src/st/batch-indexer.ts) adds background session/progress/abort handling over the same coordinator; it does not maintain a second hash cache or write pipeline.

[`LSPClient`](../src/lsp/client.ts) uses `Bun.spawn` and JSON-RPC over stdio. Indexer startup initializes SQLite only. The first file requiring parsing starts one workspace LSP process, which is reused until reset or shutdown. An unchanged run and graph queries can complete without starting LSP.

Each changed file follows the eight stages in [`src/st/pipeline/`](../src/st/pipeline/):

| Stage | Responsibility |
| --- | --- |
| Prepare | Reuse the coordinator's source text and SHA256 snapshot; extract comments and construct the document URI. |
| LSP open | Send the original text, then wait for a stable document-symbol snapshot. The poller compares symbol content, not only the number of symbols. |
| Parse | Convert the returned snapshot to entities without repeating the symbol request. |
| Extract | Read variable sections, inheritance declarations and POU end lines from source with comments/literals masked at their original offsets. |
| Build edges | Construct structural relationships between extracted entities. |
| Resolve | Build persistence rows and symbolic references. LSP call locations override overlapping lexical call candidates; unrelated candidates remain available for later resolution. |
| Persist | Collect diagnostics, then atomically publish definitions, child rows, references, materialized edges, file hash/version and diagnostic replacement. |
| Cleanup | Close the LSP document in `finally`, including failed files. |

The LSP receives unmodified source text. Local masking preserves line breaks and UTF-16 offsets so comments and strings cannot introduce declarations/calls or shift recorded locations. Document opens use increasing versions; diagnostics carrying a different version are rejected. A known empty diagnostics publication is a valid result and clears old rows. Missing diagnostics fails publication instead of recording a successful new hash.

### 3. Storage Layer (`src/storage/`)
[`STSQLiteManager`](../src/st/sqlite-manager.ts) is the public storage facade. It delegates to repositories and [`UnitOfWork`](../src/storage/unit-of-work.ts).

- **`sqlite-database.ts`**: Owns the `bun:sqlite` connection, WAL/foreign-key configuration, DDL and idempotent migrations through v5.
- **Repositories**: Encapsulate definitions, relationships, symbolic references, diagnostics and graph/metrics queries behind typed APIs and prepared statements.
- **Unit of Work**: Upserts surviving POU/TYPE identities, deletes removed identities and replaces the changed file's variables, lists, fields and outgoing facts. It preserves incoming edges to surviving definitions. Foreign-key checks use indexed ID lookups and transaction-local caches rather than loading all project IDs for each file.

The publication transaction is synchronous: LSP work finishes before it opens. The outer [`persistStage`](../src/st/pipeline/persist-stage.ts) transaction includes both graph/file publication and diagnostic replacement. Unexpected database errors or rejected snapshot rows cause rollback. The coordinator marks a failed file dirty so it remains eligible for retry. This is a per-file publication boundary; an entire workspace run is not one transaction.

### 4. Obsidian Exporter (`src/obsidian/`)
The visual rendering engine.

- Shared by the `obsidian_export` MCP tool, dashboard export action and `export-obsidian` executable subcommand.
- Reads from the Storage Layer.
- Constructs YAML frontmatter via `frontmatter-builder.ts`.
- Resolves cross-file relationships into Obsidian `[[wikilinks]]`.
- Uses `incremental.ts` (SHA256 caching) to skip unchanged exported entities. This export cache is separate from the source indexing/version contract.

### 5. Embedded Web Dashboard (`src/ui/` and `src/telemetry/`)

The local HTTP/WebSocket adapter serves the embedded React dashboard. It presents MCP activity, the POU graph, workspace metrics and connection diagnostics. The production build embeds HTML, CSS and JavaScript as text assets in the executable.

![Dashboard graph explorer](images/dashboard/code-graph-1440-dark.png)

See the [dashboard guide and screenshots](../src/ui/README.md#screenshots) and the [UI/UX audit](DASHBOARD-UX-AUDIT.md) for implementation and verification details.

## Workspace Execution and Skip Decisions

The workspace database is opened or created on first SQLite access at `.code-graph-rag/st-graph.db`. An active-workspace switch retains other contexts; shutdown aborts and awaits batch work, drains queued indexer operations and then closes LSP/SQLite. Requests submitted after indexer shutdown starts are rejected.

Before a run's file loop, the coordinator handles reset or removes records for files that no longer exist. Excluding an existing file from the scan does not delete its graph data. Each candidate is read once into a source snapshot and hashed once; that same text/hash is used if parsing is required. A file can be skipped only when both `st_files.hash` and `st_files.index_version` match the current input and `INDEX_FORMAT_VERSION`.

`forceReindex`, `incremental: false` and batch `fullScan` bypass skip decisions for selected files. Reset also clears all graph/file/diagnostic rows before indexing and stops the previous LSP process; `st_meta` survives. Batch cancellation stops before the next file and lets the active file finish. `maxFilesPerBatch` controls event-loop yielding rather than concurrent persistence.

Changing the configured LSP executable path after a restart marks stored files dirty. Replacing a binary at the same path or changing parser configuration is not detected by a binary/configuration fingerprint; use forced reindexing for those changes. File edits made after a source snapshot is read are detected on a subsequent indexing run.

## Data Model (SQLite v5)

| Table | Stored data |
| --- | --- |
| `st_pous` | Program, function block, function, method and other POU definitions. |
| `st_types` | User-defined types and enums. |
| `st_variables` | Variables attached to POUs, with declaration direction and type. |
| `st_variable_lists` | Storage for variable-list scopes. |
| `st_fields` | Storage for structured type fields. |
| `st_relationships` | Materialized `from_id`/`to_id` edges, including `CALLS`, `USES_TYPE`, `EXTENDS`, `IMPLEMENTS` and structural edges. |
| `st_symbolic_references` | Source-owned named targets, including unresolved references. |
| `st_files` | Source hash, indexing time/counts and extraction format version. |
| `st_diagnostics` | Published LSP diagnostics per file. |
| `st_meta` | Workspace metadata, including the configured LSP path. |

[`SQLiteDatabase.initialize()`](../src/storage/sqlite-database.ts) applies base DDL, the real v3→v4 legacy cleanup and the v4→v5 migration. V5 adds symbolic references, indexed name/file/target-file lookup paths, deletion triggers and `st_files.index_version`. Existing file rows get version 0, so their next indexing pass regenerates facts even if the source hash is unchanged.

Schema version and extraction version are distinct. [`INDEX_FORMAT_VERSION`](../src/storage/index-format.ts) is currently 1 and is recorded after successful publication. The schema migrations are idempotent and inspect existing columns; there is no stored schema-version counter. The v3→v4 cleanup still removes legacy agent/cache tables. An old `vec_embeddings` virtual table may remain with a warning if its extension is unavailable; current graph operations do not use it.

## Symbolic References and Invalidation

A symbolic reference records `from_id`, `target_name`, `target_kind` (`pou`, `type` or `any`), optional `target_file`, relationship type and source location. Its ID is also the ID of its materialized relationship. A missing target leaves the reference in SQLite without a dangling edge, allowing a later file to supply the definition without reparsing the unchanged caller.

[`SymbolicReferenceRepository`](../src/storage/symbolic-reference-repository.ts) resolves indexed names case-insensitively. A target file supplied by LSP pins the candidate set to that file. Otherwise same-file definitions take priority. Within the selected scope, `any` prefers POU candidates over TYPE candidates. A unique candidate creates the edge; missing or ambiguous candidates leave the reference unresolved. File comparisons normalize separators/case on Windows and preserve case on POSIX platforms.

| Change | Persistence and resolution behavior |
| --- | --- |
| Body-only edit with unchanged definition IDs/names | Upsert current definitions and replace their file-owned outgoing facts; preserve incoming edges and avoid rewriting other files' references. |
| Added, removed or renamed definition | Resolve current-file references plus references indexed under affected old/new target names. |
| Target disappears or becomes ambiguous | Remove the materialized edge and retain the source reference for later resolution. |
| Source entity/file is removed | Delete its outgoing facts and references with its other file data. |
| File used by an LSP-pinned reference is deleted/moved | Mark only its persisted pinned caller files dirty before deleting the target. During a full run, cleanup precedes the file loop so those callers can obtain fresh LSP targets in the same pass. |

The current `USES_TYPE` extraction records named types in variable declarations. It does not establish complete dependency coverage for function return types or structured type fields. Duplicate nested method names within one file also remain an entity-identity limitation. The [backend audit](BACKEND-INCREMENTAL-AUDIT.md) records these boundaries and verification results.

## Performance Boundaries

Incremental behavior removes repeated parsing and publication for unchanged files and restricts reference resolution to affected names. It does not make the entire workspace run O(changed files): directory traversal, candidate reads/hashes, persisted-file existence checks and graph-wide metrics still have workspace-dependent cost. Per-file child rows are replaced as a group rather than diffed individually.

See the [backend incremental audit](BACKEND-INCREMENTAL-AUDIT.md) for reproducible paired storage/query benchmarks, fixture sizes and limitations. Storage timings isolate SQLite publication and must not be presented as end-to-end LSP indexing speedups.
