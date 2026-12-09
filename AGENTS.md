# ST-Graph-RAG-MCP

## Boundaries

- Backend: Rust (`crates/stgraph-core`, `crates/stgraph-app`). No TypeScript/Bun subprocess, RPC fallback or placeholder success for an unimplemented operation.
- Dashboard: shared Rust UI in `crates/stgraph-ui`, compiled for browser WebAssembly and the separate native `stgraph-dashboard`. Both connect to the existing server through HTTP/WebSocket; the MCP server does not launch a graphical window.
- Authority: [Rust plan](docs/RUST-MIGRATION-PLAN.md) → [target contracts](docs/RUST-R1-TARGET-CONTRACT.md) → [architecture](docs/RUST-BACKEND-ARCHITECTURE.md). Go documents are historical alternatives.
- Acceptance: [parity matrix](docs/RUST-PARITY-MATRIX.md) and [implementation evidence](docs/RUST-COMPLETE-IMPLEMENTATION.md) and its [artifact index](docs/evidence/rust-complete/README.md). Registration, test count and smaller binaries do not establish functional parity.
- Baseline: immutable historical Git revision and captured fixtures. Compare independent executables/workspace copies; do not restore a runtime TypeScript fallback. Preserve baseline observations.
- Preserve unrelated edits. Do not edit generated `dist/`, `src/ui/dist/`, `node_modules/`, release archives or binaries manually.
- `trust-platform/`: pinned submodule; no source changes or revision updates in a backend migration. Build the pinned executable; never substitute a mutable latest release.
- `*.local.md`: private, ignored; do not edit or commit.

## Routing

| Change | Read |
|---|---|
| Rust code, native build or package | [.opencode/rules/rust-backend.md](.opencode/rules/rust-backend.md) |
| Allocation, CPU, indexing/export work or performance-sensitive refactor | [.opencode/rules/performance-allocation.md](.opencode/rules/performance-allocation.md); [accepted hotpath mechanisms and measurements](docs/PERFORMANCE-HOTPATHS.md); [incremental work and durability](docs/PARALLEL-INTEGRATION-PERFORMANCE.md) |
| MCP schemas, descriptions, codecs or result paths | [target contracts](docs/RUST-R1-TARGET-CONTRACT.md), `crates/stgraph-app/src/mcp/`, `test/fixtures/rust-migration/` |
| SQLite, extraction or indexing | [architecture](docs/RUST-BACKEND-ARCHITECTURE.md), [incremental scope](docs/BACKEND-INCREMENTAL-AUDIT.md) |
| `.st`, `.pou` | [.opencode/rules/st-pou-types.md](.opencode/rules/st-pou-types.md), [.opencode/rules/st-indexing-strategy.md](.opencode/rules/st-indexing-strategy.md) |
| Dashboard | `crates/stgraph-ui/src/`, `crates/stgraph-ui/web/`, `src/ui/README.md`, `src/ui/tests/` |
| Distribution | [release pipeline](docs/release-pipeline.md), `scripts/build-rust.py`, `scripts/package-rust.py` |

## Invariants

- `stgraph-core`: pure domain/extraction/planning. `stgraph-app`: application services and owned I/O. Transport handlers decode → application → presenter; no raw SQLite connection or independent indexer.
- Workspace: capture at admission; carry canonical storage identity and lexical presentation root through completion. Explicit batch status/abort directory selects that workspace's sessions; control requests do not change active workspace.
- Mutations: one bounded coordinator per workspace. Batch, HTTP, MCP, reset and deletion share it. A committed file remains committed after late cancellation; dropped callers do not abandon accepted work.
- SQLite: one owner thread; one transaction per file snapshot and one read snapshot per logical projection. Publish definitions, children, references, edges, diagnostics and hash/version together. Upsert surviving IDs; relink only affected references.
- Indexing: skip only matching source hash **and** extraction version. Cold no-op does not launch LSP. Scan/hash cost remains; do not claim O(changed files) for a full workspace scan.
- LSP: one owned child per workspace, bounded frames/queues, separate request-ID namespaces, explicit deadlines/cancellation and joined cleanup. Original source offsets and UTF-16 conversions remain consistent.
- Export: verify source revision; stage bytes and durable intent before replacing owned pages. Recover pending publication before new rendering. Preserve unowned/manual files according to the target contract.
- Shutdown: reject admission, cancel jobs, resolve commit/rollback, close/join LSP, SQLite, HTTP and WebSocket owners. Timeout is failure, not proof of cleanup.
- Public semantics: preserve supported facts, IDs, field presence, ordering and error envelopes; register intentional changes in the D-* contract before claiming parity. Keep tool descriptions concise and truthful about analysis limits.
- Allocation: preserve borrowed scans, ordered results with lookup indexes, dense graph storage, and bounded buffer reuse. Avoid materializing rejected rows, duplicate source copies and per-item owned keys when existing ownership permits borrowing. Additional allocation needs a measured benefit or a necessary contract, a bound and recorded evidence; fewer allocations never justify losing correctness or durability.
- Performance evidence: retain the immutable CI baselines and compare each changed hotpath against the accepted pre-change implementation too. A historical-baseline pass does not prove that recent optimizations survived. Record actual source/build and binary hashes, exact output equivalence, allocation calls and requested bytes separately from ordinary release timings.

## Build and verification

| Purpose | Command |
|---|---|
| Native app + desktop/browser UI + pinned Trust | `python scripts/build-rust.py` |
| Install pinned UI build tools and build browser assets | `python scripts/build-ui.py --install-tools` |
| Existing Bun command alias | `bun run build` |
| Rust formatting | `cargo fmt --all -- --check` |
| Rust lint | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| Rust contracts | `cargo test --workspace --locked` |
| Real Trust contract | Set `STGRAPH_REAL_TRUST_LSP`; `cargo test --locked -p stgraph-app --test indexing_real_trust -- --ignored` |
| Dashboard unit/build | `cargo test -p stgraph-ui --lib --locked`; `python scripts/build-ui.py` |
| Dashboard Wasm lint | `cargo clippy -p stgraph-ui --lib --locked --target wasm32-unknown-unknown -- -D warnings` |
| Browser test tooling lint | `bun run lint:ui` |
| Native browser | Set `STGRAPH_TEST_BINARY` and `STGRAPH_REAL_TRUST_LSP`; in `src/ui`: `bun run test:e2e` |
| Desktop CLI/native dependencies | `python scripts/verify-rust-package.py bin/stgraph-dashboard --role dashboard --evidence artifacts/dashboard-package.json` (append `.exe` on Windows) |
| Extracted distribution | `python scripts/package-rust.py`; `python scripts/verify-rust-archive.py ARCHIVE --evidence artifacts/extracted-archive.json` |

- Use pinned toolchain/lockfiles. `wasm-bindgen-cli` must exactly match `wasm-bindgen` in `Cargo.lock`. Cargo and wasm-bindgen build the dashboard; Bun is browser-test and historical-comparison tooling. The shipped application requires no Bun/Node runtime or external SQLite library.
- Reusing browser assets with `--skip-ui` requires matching `artifacts/ui-build.json`, current UI/build-input hashes, release/debug profile and asset hashes. Never substitute old React assets or a placeholder Wasm module.
- Package all three native executables and record their hashes. Keep the server/Trust native-library gates separate from the desktop display/OpenGL gate. Desktop `--version` and `--help` must work without creating a window or requiring a running server.
- Run relevant contracts for the changed mechanism. Final package gates require Linux and Windows evidence, real Trust, native browser interactions, protocol/failure checks and exact artifact hashes.
- Do not add code comments unless requested.
- Rust: rustfmt/Clippy. TypeScript: strict ESM, static imports, public module exports, `biome.json`; no dynamic `require()` or runtime backend imports from the UI.
- Put scope-specific policies in `.opencode/rules/<topic>.md` with an accurate `paths:` marker. OpenCode loads the files listed in `opencode.json.instructions`; the marker describes scope, not automatic discovery.
- Restart the affected OpenCode session after executable replacement or changes to `opencode.json`, `.opencode/rules/`, `.opencode/skills/` or `.opencode/agents/`.
