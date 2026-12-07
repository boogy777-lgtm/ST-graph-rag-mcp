# ST-Graph-RAG-MCP

Native Rust backend for ST/CODESYS analysis: 21 MCP tools, resources, an embedded React dashboard and Obsidian export. The product runs `st-graph-rag-mcp` plus the separate pinned `trust-lsp` executable. Bun builds/tests the UI and the isolated historical comparison artifact; user operations do not invoke Bun, Node or Python.

## Authority and scope

- Implemented scope and evidence: [RUST-COMPLETE-IMPLEMENTATION.md](docs/RUST-COMPLETE-IMPLEMENTATION.md). Architecture: [RUST-BACKEND-ARCHITECTURE.md](docs/RUST-BACKEND-ARCHITECTURE.md).
- Public behavior: [RUST-R1-TARGET-CONTRACT.md](docs/RUST-R1-TARGET-CONTRACT.md), [RUST-PARITY-MATRIX.md](docs/RUST-PARITY-MATRIX.md), immutable fixtures in `test/fixtures/rust-migration/` and named D-* corrections. Historical R1/Go documents do not define current implementation coverage.
- Versions and features come from `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` and `src/ui/bun.lock`. Use the recorded `trust-platform` gitlink.
- Release readiness requires evidence for the exact artifact and OS. Registered tools, compiled code and a planned CI workflow are not completed acceptance checks.
- Apply `.opencode/rules/*.md` by each file's `paths` scope. TypeScript rules apply to `src/ui`; the backend follows Rust module boundaries.

## Architecture

| Owner | Responsibility |
|---|---|
| `crates/stgraph-core` | Pure source snapshots, UTF-16 positions, facts, extraction, planning and reference resolution. No runtime, SQL, transport, filesystem or environment access. |
| `stgraph-app::application` | Typed use cases shared by MCP, CLI and HTTP; request capture and batch sessions. |
| `stgraph-app::workspace` | Shared workspace startup, one mutation queue for index/reset/export, active context and shutdown. |
| `stgraph-app::store` | Typed `DbHandle` operations and a bounded queue to the sole SQLite owner thread. |
| `stgraph-app::indexing` / `lsp` | Scan/read/hash, actual Trust protocol, per-file publication and owned analyzer lifecycle. |
| `stgraph-app::mcp` / `http` / `cli` | Transport adapters, codecs and presentation. No direct SQL or alternate mutation path. |
| `stgraph-app::export` | Checked DB/source snapshots, Askama pages, ownership manifest, staging and recovery. |
| `stgraph-app::telemetry` / `assets` | Bounded WebSocket stream and genuine embedded `src/ui/dist` assets. |

Keep these two application crates; `trust-platform` remains a separate workspace and process. Use public module APIs, concrete owners, typed requests/results and explicit conversions. Do not spread transport JSON or SQLite rows through pure core.

## Contracts to preserve

- `mcp/catalog.json` is the authoritative 21-tool catalog and shared initialize instructions. Keep descriptions short and directive; put shared rules once in instructions. Verify schema and decoder together.
- Tool names, IDs, numeric bounds, missing/null behavior, array order and JSON inside `content[].text` are contracts. New differences need named fixtures; do not strip fields to make comparisons pass.
- Workspace requests capture an existing directory before awaiting work. Physical aliases share an owner; logical paths remain presentation/identity inputs. Invalid directories do not create workspaces or change the active context.
- DB path: `<workspace>/.code-graph-rag/st-graph.db`; schema v5; bundled SQLite through `rusqlite`. A successful file transaction publishes definitions, child rows, references, resolved edges, diagnostics and hash/version together.
- `INDEX_FORMAT_VERSION` is an extraction contract, separate from schema migration. Skip only matching hash and version; failures remain eligible for retry. Deletions invalidate pinned callers and retire stale LSP state.
- Trust provides symbols and semantic calls. Source scanning enriches confirmed symbols; it never replaces failed LSP analysis with invented definitions or successful empty results.
- Source reads are bounded at 4 MiB per file. Unknown diagnostics cannot publish a file. Confirmed empty diagnostics clear old rows; pull reports and push observations retain document/generation ownership.
- All admitted mutations and child tasks remain owned through completion. Cancellation does not discard cleanup or a known commit outcome. Abort waits for the final batch outcome; shutdown joins mutations/LSP before closing SQLite.
- Export respects page ownership and source hashes. Incremental mode preserves edited pages through explicit conflicts; full repair applies to owned pages. `_index.md` and cache are written each export. Preserve recoverable publication, safe names and complete relations.

## Development and delivery

See [CONTRIBUTING.md](CONTRIBUTING.md) for prerequisites, Windows syntax and full acceptance commands.

```bash
python scripts/build-rust.py --debug
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
python scripts/verify-rust-product.py bin/st-graph-rag-mcp --trust-lsp bin/trust-lsp --evidence artifacts/product.json
```

Use `.exe` names on Windows. The build script builds the genuine UI, app and clean pinned Trust, stages both executables in `bin/`, and records hashes. `--skip-ui` requires existing built assets. Release delivery uses `--release --require-clean`, then `scripts/package-rust.py --require-clean`; verify the resulting archive and preserve reports. Bun/Node are absent from the product runtime.

MCP uses stdio; no arguments or `serve` starts the server. `export-obsidian <workspace> <vault> [--full] [--no-mermaid]` exports and exits. Dashboard binds loopback ports 61131–61200. LSP selection: explicit path, `TRUST_LSP_PATH`, stored path, sibling executable, then PATH. Reads and unchanged runs do not launch LSP. Restart the MCP client after replacing its executables or changing cached tool metadata/configuration.

## Cognitive asymmetry and change discipline

An agent sees only part of the project. Read the applicable contract and owner before changing a boundary. A locally green test does not justify bypassing `application`, adding a second DB writer, weakening fixtures or dropping behavior.

- Preserve other contributors' changes. Never use blanket `git checkout .`, `git reset --hard` or destructive cleanup to solve build/type errors; repair the specific cause.
- Keep deterministic public identities; do not generate random graph IDs or canonicalize stored identities as a convenience.
- Verify the executable with real assets, SQLite and pinned Trust. Fake peers test failures and protocol ownership; they do not prove semantic parity.
- Keep generated `target/`, `bin/`, `src/ui/dist/`, release archives and dependency directories out of manual source edits. Preserve local Trust changes; use a clean pinned checkout for builds, never reset it silently.
- Keep historical captures immutable. Report infrastructure failures and unsupported behavior explicitly. Do not claim Windows, browser, release or performance gates passed without their reports.

## Scoped rules

@.opencode/rules/ai-architecture.md
@.opencode/rules/ai-architecture-stories.md
@.opencode/rules/mcp-tool-definition.md
@.opencode/rules/mcp-input-validation.md
@.opencode/rules/mcp-error-handling.md
@.opencode/rules/st-pou-types.md
@.opencode/rules/st-indexing-strategy.md
@.opencode/rules/sqlite-rust.md
@.opencode/rules/sqlite-connection-lifecycle.md
@.opencode/rules/sqlite-schema-migrations.md
@.opencode/rules/ui-typescript.md
