# ST-Graph-RAG-MCP

> MCP server for ST (CODESYS Structured Text) code analysis with graph-based representations and SQLite-backed graph queries.
> **Targets:** opencode (Claude Code fallback via `CLAUDE.md`).
> **Version:** 3.0.0 (Bun runtime, `bun:sqlite`, LSP-only, 21 tools, Obsidian export)

## Rules

- All scope-specific rules live in `.opencode/rules/<topic>.md` (one rule = one file)
- LLM applies a rule by matching its `paths:` marker against the file being edited
- Full list: see `@.opencode/rules/` below

## Primary Migration Direction

- Rust is the selected backend migration target. Follow [RUST-MIGRATION-PLAN.md](docs/RUST-MIGRATION-PLAN.md), [RUST-BACKEND-ARCHITECTURE.md](docs/RUST-BACKEND-ARCHITECTURE.md), [RUST-DEPENDENCIES.md](docs/RUST-DEPENDENCIES.md) and [RUST-PARITY-MATRIX.md](docs/RUST-PARITY-MATRIX.md).
- R1 is complete as the contract and working vertical-slice stage in the root Cargo workspace (`crates/stgraph-core`, `crates/stgraph-app`). Read [RUST-R1-IMPLEMENTATION.md](docs/RUST-R1-IMPLEMENTATION.md) for the implemented scope, build prerequisites, Windows/Linux evidence and remaining migration stages. The next stage is R2: repositories, graph queries and atomic per-file publication. Only four MCP tools and one resource are currently implemented; the existing Bun release still provides the full product.
- The Go plan and architecture are superseded historical alternatives. Do not start a parallel Go implementation from those documents.
- The current production backend remains TypeScript/Bun until the Rust acceptance and cutover stages are complete. Existing Bun/ESM rules continue to govern existing TypeScript code and the UI build. Rust-specific code follows the primary Rust architecture when implementation begins.
- Full functional coverage and the explicit D-* correction register are release requirements. A registered tool, placeholder result or fallback into the old backend does not complete a migrated function. Do not remove behavior or weaken verification to reduce binary size.

## MCP Handlers
@.opencode/rules/mcp-tool-definition.md
@.opencode/rules/mcp-input-validation.md
@.opencode/rules/mcp-error-handling.md

## ST Files (.st, .pou)
@.opencode/rules/st-pou-types.md
@.opencode/rules/st-indexing-strategy.md

## SQLite / Database
@.opencode/rules/sqlite-bun.md
@.opencode/rules/sqlite-connection-lifecycle.md
@.opencode/rules/sqlite-schema-migrations.md

## Build

| Field | Value |
|-------|-------|
| Runtime | **Bun ≥ 1.4.5** (single runtime: ESM, TS, SQLite, bundler, test runner; deterministic SQLite shutdown) |
| UI Stack | **Vite + React + Tailwind + React Flow + Recharts** (`src/ui`) |
| Bundler | **`bun build`** via `bun run scripts/build.ts` (Builds UI, then embeds as strings into `.exe`) |
| TypeCheck | `tsc --noEmit` (`bun run typecheck`) |
| Lint/Format | `biome` (`bun run lint`, `bun run format`) |
| Smoke | `bun run scripts/smoke.js` (`bun run smoke`) |
| Output | One `bin/st-graph-rag-mcp.exe` for MCP serving and Obsidian export; Rust LSP is built separately |
| Driver | `bun:sqlite` (built-in, native, ~3× faster than `better-sqlite3`) |

```bash
bun run build      # Builds React UI and compiles bin/st-graph-rag-mcp.exe
bun run typecheck  # tsc --noEmit
bun run lint       # biome check .
bun run smoke      # validates MCP serving and CLI/export behavior
bun test           # bun test via scripts/run-tests.js
```

## MCP Server

| Field | Value |
|-------|-------|
| Entry | `bin/st-graph-rag-mcp.exe` (Standalone Bun binary) |
| Modes | No arguments or `serve`: MCP server; `export-obsidian <workspace> <vault> [--full] [--no-mermaid]`: export and exit |
| Transport | stdio |
| Dashboard | `http://127.0.0.1:61131` (Live telemetry, graph, analytics) |
| Config | `opencode.json` → `mcp.code-graph-rag-st` |
| Command | `D:\ST-graph-rag-mcp\bin\st-graph-rag-mcp.exe` |
| Env | `TRUST_LSP_PATH=bin/trust-lsp.exe` (only env var) |
| Tools | **21 total** (Core 6 + Analysis 6 + Advanced 2 + SQL-Graph 4 + Utility 2 + Export 1) |

## Database

| Field | Value |
|-------|-------|
| Path | `<workspace>/.code-graph-rag/st-graph.db` |
| Engine | SQLite via `bun:sqlite` (native binding, built into Bun) |
| Schema | **v5** (`ST_SCHEMA`, legacy `migrateV3toV4()`, idempotent `migrateV4toV5()`) |
| Auto-create | `workspace-manager.ts` opens/creates the shared DB on first SQLite access; LSP starts separately |
| Graph tables (7) | `st_pous`, `st_variables`, `st_variable_lists`, `st_types`, `st_fields`, `st_relationships`, `st_symbolic_references` |
| State tables (3) | `st_files`, `st_diagnostics`, `st_meta` |
| Extraction version | `st_files.index_version` must match `INDEX_FORMAT_VERSION` (currently 1) before an unchanged hash can be skipped |
| Removed in v4 | `vec_embeddings`, `st_bus_cache`, `st_agent_metrics` (all `DROP IF EXISTS`) |

## LSP Binary

| Field | Value |
|-------|-------|
| Source | Rust crate `trust-platform/crates/trust-lsp` |
| Build | `cargo build --release -p trust-lsp` |
| Deploy to | `D:\ST-graph-rag-mcp\bin\trust-lsp.exe` |
| Config | `opencode.json` → `lsp.trust-lsp` (extensions: `.st`, `.pou`) |

## Indexing Flow (8-stage pipeline)

`WorkspaceManager` shares one SQLite manager and one indexer per workspace. MCP indexing, batch sessions, dashboard indexing, reset and shutdown use the indexer's single mutation queue. `start()` initializes SQLite; the LSP process starts lazily when a file needs parsing and is then reused.

The coordinator scans the requested files, cleans deleted-file records before a full run's file loop, and reads one source snapshot plus SHA256 per candidate. Matching hash **and** extraction version skip parsing and persistence. Reset happens before skip decisions; `forceReindex` or `incremental: false` reparses selected files without implicitly wiping the graph.

1. **Prepare:** reuse the source snapshot and its hash; extract comments without changing source offsets.
2. **LSP open:** send original source and wait for a stable document-symbol snapshot.
3. **Parse:** convert that symbol snapshot to entities without an extra symbol request.
4. **Extract:** read variable declarations, inheritance and POU ranges from masked source.
5. **Build:** create structural edges from entities.
6. **Resolve:** create storage rows and durable symbolic references; LSP call locations take priority over overlapping lexical candidates.
7. **Persist:** collect diagnostics, then atomically publish definitions, child rows, references, resolved edges, hash/version and diagnostics. Empty diagnostics clear prior results; failed snapshots roll back and remain eligible for retry.
8. **Cleanup:** close the document in `finally`.

Surviving POU/TYPE rows are upserted; only removed definitions are deleted. Symbolic references preserve unresolved targets and relink affected names when definitions arrive, change or disappear. An unchanged workspace still incurs file scanning, reading/hashing and stale-file checks; the complete run is not O(changed files). See [Architecture](docs/ARCHITECTURE.md) for the persistence and invalidation contracts.

## Obsidian Export

1. `obsidian_export` MCP tool OR `st-graph-rag-mcp.exe export-obsidian <workspace> <vault> [--full] [--no-mermaid]` (source alias: `bun run obsidian:export`)
2. `src/obsidian/exporter.ts` queries `st_pous`/`st_types`/`st_variables`/`st_relationships`
3. Renders POU/TYPE/index templates, builds `[[wikilinks]]`, adds YAML frontmatter
4. SHA256 incremental cache skips unchanged entities
5. Current pages/cache use direct file writes. The Rust plan requires tested publication/recovery; do not assume the Bun exporter already provides atomic file replacement.

## Cognitive Asymmetry (Когнитивная асимметрия)

**Внимание всем агентам (включая code-engineer и ts-architect):**
ИИ-агенты не держат в контексте весь проект целиком. Из-за этой "когнитивной асимметрии" возникает соблазн писать "бетонный" код, срезать углы и ломать архитектуру ради того, чтобы быстрее получить "зеленые тесты".

**Строгие правила противодействия:**
1. **НИКОГДА** не обходите архитектурные слои проекта ради быстрого локального фикса (например, прямого доступа к БД из хендлеров). Все модули общаются строго через публичные `index.ts`.
2. Внимательно следите за историями ошибок. Мы уже сталкивались с падением бинарника из-за использования динамического `require()` и потерей файлов из-за слепого `git checkout .`.
3. Мы используем **`bun build --compile`** для создания единого монолитного бинарника (`st-graph-rag-mcp.exe`). Все статические ассеты UI зашиваются прямо в код в виде строк (`UI_ASSETS`).
4. Вы обязаны учитывать этот паттерн поведения при каждом изменении кода.

## Restart opencode After

- Rebuilding `bin/*.exe` (`bun run build`)
- Replacing `bin/trust-lsp.exe`
- Changing `opencode.json` (mcp/lsp/agent/instructions sections)
- Creating/editing `.opencode/rules/*.md`
- Creating/editing `.opencode/skills/*/SKILL.md`
- Creating/editing `.opencode/agents/*/agent.md`

## Common Mistakes

| Mistake | Fix |
|---------|-----|
| Ran `node dist/index.js` | Use `bun D:\ST-graph-rag-mcp\dist\index.js` (Bun runtime required for `bun:sqlite`) |
| Ran `npm run X` | Use `bun run X` (project has no `package-lock.json`, npm install fails) |
| Installed `better-sqlite3` | ❌ removed; use `bun:sqlite` (built-in, no install) |
| Search returns empty | DB not persisted — check `.code-graph-rag/st-graph.db` exists |
| Smoke fails after adding a tool | Add the tool name to `REQUIRED_TOOLS` in `scripts/smoke.js` |
| Rule in wrong place | Use `.opencode/rules/<topic>.md` (one rule = one file), not AGENTS.md |
| `Cannot find module 'bun:sqlite'` | Not running under Bun — verify `bun --version` ≥ 1.4.5 |

## Key Files

| File | Role |
|------|-----|
| `src/index.ts` | Unified executable entry: MCP serve or Obsidian export |
| `src/cli/serve.ts` | MCP stdio server and dashboard startup |
| `src/cli/obsidian-export.ts` | Obsidian export command adapter |
| `src/mcp/workspace-manager.ts` | Shared DB/indexer lifecycle, multi-workspace context |
| `src/mcp/st-tools.ts` | Registers all 21 MCP tools |
| `src/mcp/handlers/core.ts` | index, search, references, call_hierarchy, batch_index, health |
| `src/mcp/handlers/analysis.ts` | variable_flow, fb_instances, call_chain, global_vars, impact_analysis, metrics |
| `src/mcp/handlers/advanced.ts` | state_machine, data_flow_graph |
| `src/mcp/handlers/sql-graph.ts` | list_file_entities, get_graph, get_entity_source, detect_code_clones |
| `src/mcp/handlers/utility.ts` | get_version, reset_graph |
| `src/mcp/handlers/obsidian-export.ts` | obsidian_export |
| `src/st/indexer.ts` | Single mutation queue, scan/hash decisions and lazy LSP pipeline |
| `src/st/sqlite-manager.ts` | SQLite operations (Repository pattern, `bun:sqlite`) |
| `src/obsidian/exporter.ts` | Obsidian vault main orchestrator |
| `src/obsidian/frontmatter-builder.ts` | YAML frontmatter (8 fields + schema_version) |
| `src/obsidian/wikilink-builder.ts` | entityName → `[[wikilink]]` |
| `src/obsidian/incremental.ts` | SHA256 cache for incremental export |
| `src/storage/sqlite-database.ts` | Schema v5 + legacy cleanup and `migrateV4toV5()` |
| `src/storage/unit-of-work.ts` | Atomic per-file delta persistence and deletion |
| `src/storage/symbolic-reference-repository.ts` | Durable unresolved references and indexed target resolution |
| `src/storage/graph-repository.ts` | Graph projections and structural queries |
| `src/storage/relationship-repository.ts` | Edges and traversals (CALLS, USES_TYPE, EXTENDS, IMPLEMENTS) |
| `src/storage/metrics-repository.ts` | POU metrics, hotspots |
| `scripts/build.ts` | Bun bundler entry (one MCP/export executable) |
| `scripts/smoke.js` | Validates 21 tools registered in bundle |
| `scripts/run-tests.js` | `bun test` wrapper (empty `test/` = success) |
| `scripts/clean.ts` | `rm -rf dist/` cross-platform |
| `.opencode/rules/*.md` | Scope-specific rules (one per file, 8 files) |
| `opencode.json` | MCP + LSP + agents config |
| `bunfig.toml` | Bun configuration (loader, test runner) |

## Style

- TypeScript strict ESM, `.js` extensions in relative imports
- `biome` for lint+format (not eslint/prettier)
- No comments unless asked
- 2-space indent, single quotes, no semicolons (biome defaults)

## Do Not Touch

- `dist/` (generated by `bun run build`)
- `node_modules/` (transient; Bun uses `bun.lock`)
- `bin/trust-lsp.exe` (binary, replace only via `cargo build`)
- `trust-platform/` (git submodule, locally modified — leave for v3.0.0 final)
- `*.local.md` (gitignored — use for secrets)

@package.json
@opencode.json
