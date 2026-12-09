# Contributing to ST-Graph-RAG-MCP

## Setup

Clone with submodules, install the pinned Rust toolchain and native C/desktop build tools, Python 3.12 and Bun 1.4.5 for test tooling. Run `bun install --frozen-lockfile`, `python scripts/build-ui.py --install-tools`, then `python scripts/build-rust.py`. The UI builder installs the pinned WASM target and wasm-bindgen CLI when missing; the installed product does not require Bun or Node. Trust is built from the repository gitlink; do not update it as a side effect of setup.

## Development routes

| Area | Source | Verification |
|---|---|---|
| Pure ST facts/extraction/planning | `crates/stgraph-core` | Core fixtures and property-style cases |
| Typed use cases/workspace | `crates/stgraph-app/src/application*`, `workspace.rs` | Application/workspace contracts |
| SQLite | `crates/stgraph-app/src/store*` | Real SQLite, transaction/cancellation/migration tests |
| LSP/indexing | `crates/stgraph-app/src/lsp`, `indexing` | Fake-protocol failures plus explicit real-Trust test |
| MCP/HTTP/WS | `crates/stgraph-app/src/mcp`, `http.rs`, `telemetry.rs` | Wire corpus, adapters, socket/shutdown contracts |
| Obsidian | `crates/stgraph-app/src/export` | Byte fixtures, source/ownership checks and process-crash recovery |
| Shared dashboard | `crates/stgraph-ui` | Rust input-driven/model/transport tests, native and WASM Clippy, shared-frame benchmark |
| Browser acceptance | `src/ui/tests/browser` | TypeScript, Biome and Chromium driving the actual WASM UI with fixtures and native server |
| Distribution | `scripts/build-rust.py`, `scripts/package-rust.py` | Extracted package on Windows and Linux |

Follow [AGENTS.md](AGENTS.md), the [Rust target contracts](docs/RUST-R1-TARGET-CONTRACT.md) and [architecture](docs/RUST-BACKEND-ARCHITECTURE.md). Domain types remain independent of I/O. Handlers use application services; SQLite has one owner thread. Preserve supported external behavior or record an explicit D-* change with a fixture. Do not edit immutable baseline observations to hide a regression.

## Commands

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo clippy -p stgraph-ui --lib --target wasm32-unknown-unknown --locked -- -D warnings
bun run lint:ui
bun --cwd src/ui run test:unit
python scripts/build-ui.py
python scripts/build-rust.py --skip-ui
python scripts/package-rust.py
```

Set `STGRAPH_REAL_TRUST_LSP` to the built Trust executable, then run `cargo test --locked -p stgraph-app --test indexing_real_trust -- --ignored`. Set `STGRAPH_TEST_BINARY` and `STGRAPH_REAL_TRUST_LSP` before running `bun run test:e2e` inside `src/ui`; the native fixture owns the MCP process and its workspace.

For paired acceptance, build the preserved Bun revision in a separate checkout and pass its executable to `scripts/compare-rust-backend.py`. Both runtimes must use the same Trust artifact and independent workspace copies. Reports must state the platform/profile, source revisions, normalization and corpus size; a small fixture does not establish industrial-project performance.

## Pull requests

Explain the concrete defect, resulting behavior and relevant executed checks. Preserve unrelated work and pinned submodule state. Release CI verifies full packages; the older R1 report is historical evidence, not proof for a new revision. A new tool must update the typed dispatch, public catalog, accepted codec, presenter and executable contract tests together.
