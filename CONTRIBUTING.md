# Contributing to ST-Graph-RAG-MCP

The backend is a native Rust application with two workspace crates: pure `stgraph-core` and effect-owning `stgraph-app`. Trust is a separate pinned LSP process. React/Vite remains in `src/ui`; Bun is its build/test tool. The shipped application does not require Bun, Node or Python.

## Prerequisites

- Git with the `trust-platform` submodule at the exact recorded gitlink.
- Rust from `rust-toolchain.toml` (currently 1.100.1), including rustfmt and Clippy; a native C/linker toolchain for bundled SQLite and Trust.
- Python 3.11 or newer for build, acceptance and packaging scripts; CI selects Python 3.12.
- Bun 1.4.5 for the locked UI build. Browser tests also need Playwright Chromium or the documented installed-browser override in the CI workflow.

Product packages target `x86_64-unknown-linux-gnu` and `x86_64-pc-windows-msvc`. Build each on its native OS; Windows needs the MSVC toolchain. Do not silently update or reset a modified Trust checkout.

```bash
git clone --recurse-submodules https://github.com/boogy777-lgtm/ST-graph-rag-mcp.git
cd ST-graph-rag-mcp
python scripts/build-rust.py --debug
```

The script installs locked UI dependencies, builds actual dashboard assets, builds the app and pinned Trust with locked Cargo dependencies, stages executables in `bin/`, and writes `artifacts/build-artifacts.json`. It checks Trust provenance before and after the build. `--skip-ui` reuses a complete `src/ui/dist`; it cannot substitute empty assets.

## Backend workflow

After the first UI build, iterate with Cargo:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build -p stgraph-app --locked --bin st-graph-rag-mcp
```

Run the tests relevant to the changed contract while developing. The full acceptance gates below belong to review/delivery. Inspect failures; do not weaken assertions, change immutable baselines or disable functionality to make a smaller executable.

Trust integration tests are deliberately ignored by the default test run. Point them to the separately built pinned binary and run them explicitly.

Linux / Bash:

```bash
STGRAPH_REAL_TRUST_LSP="$PWD/bin/trust-lsp" cargo test -p stgraph-app --locked --test indexing_real_trust -- --ignored --nocapture
```

Windows / PowerShell:

```powershell
$env:STGRAPH_REAL_TRUST_LSP = (Resolve-Path bin/trust-lsp.exe).Path
cargo test -p stgraph-app --locked --test indexing_real_trust -- --ignored --nocapture
```

A successful fake-child test proves protocol/lifecycle behavior, not real Trust semantics. Keep both kinds of evidence.

## Dashboard workflow

Run frontend commands from `src/ui`; its `package.json`, lockfile and TypeScript configuration are independent of backend Cargo commands.

```bash
cd src/ui
bun install --frozen-lockfile
bun run typecheck
bun run test:unit
bun run build
bun run test:e2e
```

For native browser tests, set `STGRAPH_TEST_BINARY` and `STGRAPH_REAL_TRUST_LSP` to absolute staged executable paths before running `test:e2e`. `PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH` selects an already installed compatible browser when needed. The workflow in `.github/workflows/rust-ci.yml` records browser setup and execution separately; an unavailable browser is not a passing UI test.

Use strict TypeScript and ESM in this scope. Follow `src/ui/tsconfig.json` and the repository formatter configuration. Preserve deterministic graph IDs, telemetry reset/gap handling and accessible interactions. Backend Rust has no TypeScript barrel-file or Zod requirement.

## Public-contract acceptance

The examples below run from the repository root and use Linux executable names. Append `.exe` to both binary names on Windows. Use the actual release executables for delivery evidence.

```bash
python scripts/verify-rust-product.py bin/st-graph-rag-mcp --trust-lsp bin/trust-lsp --evidence artifacts/product.json
python scripts/check-mcp-framing.py --verify bin/st-graph-rag-mcp --evidence artifacts/framing.json
python scripts/verify-rust-shutdown.py bin/st-graph-rag-mcp --evidence artifacts/shutdown.json
python scripts/verify-rust-package.py bin/st-graph-rag-mcp --evidence artifacts/native-dependencies.json
```

`verify-rust-product.py` covers all 21 tools, resources, codecs, named target corrections, real indexing/batch cancellation, HTTP/WebSocket, embedded assets, source limits and MCP/CLI export. It compares outer JSON and separately decoded inner JSON while preserving IDs, array order, missing fields and nulls.

For paired acceptance, build the immutable Bun revision `f01737183274778a2845e57c3a7043597e8eb6c4` in a separate checkout/worktree with its own locked dependencies. Use the same pinned Trust executable for both artifacts. Never restore the old backend into the native working tree or run historical capture scripts against modified sources. The CI workflow contains the exact comparison-build steps; historical helpers live in `scripts/legacy-bun/`.

```bash
python scripts/verify-rust-product.py bin/st-graph-rag-mcp --trust-lsp bin/trust-lsp --baseline-binary /absolute/path/to/bun-baseline --evidence artifacts/product-paired.json
python scripts/verify-rust-upgrade.py bin/st-graph-rag-mcp --trust-lsp bin/trust-lsp --baseline-binary /absolute/path/to/bun-baseline --evidence artifacts/upgrade-rollback.json
python scripts/compare-rust-backend.py bin/st-graph-rag-mcp --trust-lsp bin/trust-lsp --baseline-binary /absolute/path/to/bun-baseline --pairs 3 --startup-samples 20 --evidence artifacts/paired-benchmark.json
```

These scripts verify semantic rows, closed-database backup/upgrade/rollback and measured runtime behavior. Record artifact hashes, Trust revision, OS and measurement scope. A small corpus or a debug build is not evidence of production-wide performance.

## Architecture and review

- Adapters call typed `application` operations. Workspace owns index/reset/export sequencing; `DbHandle` is the SQL boundary. No direct connection or second writer in MCP, HTTP or CLI.
- Pure core owns values and algorithms. Keep I/O, cancellation, clocks, LSP transport and SQL in app owners; preserve source/UTF-16 and identity fixtures.
- Preserve owned completion: bounded admission, queued cancellation before effects, atomic file transactions, joined analyzer/tasks and DB shutdown after mutations. A cancelled waiter must not discard an admitted operation.
- Keep `mcp/catalog.json`, decoders and presenters consistent. Descriptions stay concise; shared usage rules go once in initialize instructions. Apply documented D-* corrections precisely.
- Schema changes go through `store/schema.rs` and its SQL migrations, with real old-database fixtures. Extraction format version and schema version are distinct.
- Export changes must preserve source checks, ownership conflicts, complete relations, safe names, staged publication and recovery. Run the existing recovery/failure tests when changing those paths.

Read `AGENTS.md`, applicable scoped rules, the target contract and parity matrix before changing boundaries. PRs explain the problem, resulting behavior, contract changes, checks actually run and any remaining failures. Preserve unrelated work; never use destructive Git resets to hide errors.

## Release build and packaging

Review and commit the source before requiring a clean release build:

```bash
python scripts/build-rust.py --release --require-clean --evidence artifacts/build-artifacts.json
python scripts/package-rust.py --build-manifest artifacts/build-artifacts.json --output dist-release --require-clean
```

Run the acceptance gates on the built artifacts before publishing. The package contains the native app, pinned Trust, licenses and build provenance; Python and Bun are build/verification dependencies only. Release acceptance follows `.github/workflows/rust-ci.yml` and the cutover guide. Report each OS/browser/archive gate from its evidence; do not infer a full green matrix from a local run.

References: [implementation/evidence](docs/RUST-COMPLETE-IMPLEMENTATION.md), [architecture](docs/RUST-BACKEND-ARCHITECTURE.md), [target contract](docs/RUST-R1-TARGET-CONTRACT.md), [parity matrix](docs/RUST-PARITY-MATRIX.md), [cutover](docs/RUST-CUTOVER.md).
