# Native release pipeline

The active distribution is a ZIP containing the native Rust server, the separate `stgraph-dashboard` desktop application, pinned Trust LSP, documentation, licenses and BUILD.json. The server embeds the browser build of the shared Rust dashboard. The application version comes from Cargo.toml. The root package.json is private source tooling. Native ZIP archives are the supported Windows/Linux distribution.

## One pinned product build

The application repository records an exact trust-platform gitlink. Both regular CI and release CI build that revision with locked dependencies. They do not download releases/latest or silently move an existing Trust checkout. The builder initializes a missing or empty submodule automatically. The explicit --init-submodules option also initializes nested submodules after verifying an existing Trust checkout. An initialized mismatched or dirty checkout is rejected without reset.

| Input | Owner |
|---|---|
| Rust version | rust-toolchain.toml |
| Application dependencies | Cargo.lock |
| Trust source and dependencies | gitlink and trust-platform/Cargo.lock |
| Shared dashboard dependencies | Cargo.lock and crates/stgraph-ui/Cargo.toml |
| Browser bindings generator | wasm-bindgen-cli, exactly matching wasm-bindgen in Cargo.lock |
| Browser assets and input/asset hashes | scripts/build-ui.py and artifacts/ui-build.json |
| Browser acceptance dependencies | src/ui/bun.lock |
| Build and staging | scripts/build-rust.py |
| Native archive and provenance | scripts/package-rust.py |
| Acceptance | .github/workflows/rust-ci.yml |

Cargo builds `stgraph-ui` for `wasm32-unknown-unknown`; the pinned wasm-bindgen CLI generates browser JavaScript glue and the Wasm module. The builder stages the HTML and generated files, validates the module header, and replaces `src/ui/dist` only after a successful build. It records compiler/tool versions, UI source and lockfile hashes, and the complete asset file set. `--skip-ui` rejects missing or stale provenance, a different release/debug profile, modified assets, or changed build inputs.

Bun 1.4.5 runs browser acceptance tooling and creates isolated immutable historical comparison executables in CI. Neither Bun nor Node is shipped inside or invoked by the Rust product. The browser still executes the generated wasm-bindgen JavaScript glue.

## CI gates

ci.yml calls the reusable native-product workflow on Windows x64 and Linux x64. It builds browser assets from the shared Rust crate, checks native and Wasm Clippy, runs shared UI and backend Rust tests, runs real Trust integration, and builds all three release executables. The server and desktop native-import/isolated-CLI gates run immediately after the release build. Browser installation and the embedded-dashboard interaction gate follow real Trust tests, before historical comparison builds and performance measurements. The separate Bun comparison checkout is pinned to f01737183274778a2845e57c3a7043597e8eb6c4.

The release candidate must pass complete MCP/HTTP/CLI/WS replay, data equivalence, source and export limits, existing-database upgrade/backup rollback, paired measurements, malformed-frame recovery, shutdown and native-import checks. Both platforms run Chromium against the embedded Rust dashboard. Archive verification executes the extracted server and Trust outside the source checkout with no Bun/Node on the child PATH. It also checks the extracted desktop dashboard's native imports and headless `--version`/`--help`; those CLI checks establish packaging and startup behavior, not interactive desktop rendering coverage.

Hotpath comparisons retain their immutable historical backend. The preparation script copies the identical benchmark, Cargo manifests and lockfile, plus the new UI workspace member needed for Cargo resolution. The backend benchmark does not build that UI member. The script checks historical backend source hashes before and after the overlay and rejects unrelated edits. Before the production release build and before switching implementations in the shared Cargo target directory, CI cleans only `stgraph-app` and `stgraph-core` release outputs for the selected target; each executable is copied to `bin/` or `artifacts/` before a subsequent implementation build. This also handles a restored cache last used for a historical baseline, while retaining dependency, UI and Trust caches. This remains a comparison of implementations under one dependency graph, not a reconstruction of historical release artifacts.

Reports retain raw samples, artifact SHA256, source/Trust revisions and UI/lockfile hashes. Passing an older R1 artifact is not evidence for a new product revision.

The shared dashboard has a separate CPU/allocation benchmark: `crates/stgraph-ui/examples/perf_dashboard.rs` and `scripts/measure-ui-dashboard.py`. It invokes the actual `DashboardApp::show` through egui and tessellates its output at 1440×900. Workloads cover warmed graph frames, changing graph filters, and the maximum retained activity buffer with and without changing filters. Setup, network, GPU execution, mesh hashing/destruction and semantic inspection are outside the measured frame. The probe verifies the complete source-model hash, expected graph/event counts and repeated mesh hashes. These are forced-frame CPU measurements, not browser frame rate, idle CPU, desktop GPU performance, or a comparison with React.

The timing build uses the normal allocator; a separate `allocation-metrics` example build uses DHAT. Allocation measurements count Rust allocation/reallocation requests and cumulative requested bytes, not RSS or live/peak memory. CI preserves raw per-frame samples and repeated-process observations on both platforms. It reports medians and includes p95 only for aggregations containing at least 20 frames. Semantic mismatches fail the gate; timing has no unstable pass/fail threshold. Local defaults include 1,000- and 10,000-node graphs, while CI uses 1,000 nodes plus the 1,000-event retained buffer. Optional paired mode runs independent baseline/candidate binaries in AB/BA order and checks the same visible triangle stream while allowing offscreen geometry to differ. CI explicitly runs the canonical-geometry example regression test. See [dashboard measurements](PERFORMANCE-DASHBOARD.md) for preserved source pairs, raw observations and limitations.

## Packaging and publishing

Local commands:

```bash
python scripts/build-rust.py --release --install-ui-tools
python scripts/package-rust.py --output dist-release
```

`--install-ui-tools` explicitly installs the pinned Wasm target and exact wasm-bindgen CLI if needed. Subsequent builds can omit it. To build only browser assets, run `python scripts/build-ui.py`; to reuse a verified browser build when building the product, pass `--skip-ui` to `build-rust.py`.

A clean release build uses --require-clean for both commands. The package checks that all three executable byte sequences still match the build manifest, verifies native dependencies and current browser asset provenance, and records the archive SHA256. scripts/verify-rust-archive.py then extracts the archive and runs the full product verifier with owned cleanup and file-handle checks. bun run smoke builds the archive and performs that extracted-product verification. Linux server/Trust packages retain their GNU system library contract; the separate desktop dashboard also requires the system display and OpenGL libraries. Windows packages use system DLLs and static application CRT/SQLite. CLI/native-import verification does not exercise libraries loaded later when a graphical window opens.

release.yml runs the same native verification before publishing a version tag. Manual dispatch verifies the candidate without publishing a preview release. It verifies tag/application version, source revision, target set and archive checksums. Creating a tag or publishing a release is a separate repository action; building a migration PR does not publish one.

Native archives contain three executables. The server serves the embedded browser dashboard and does not create a desktop window. Start `stgraph-dashboard --server http://127.0.0.1:61131` to connect the desktop UI to an already running server, substituting its actual URL. `--port-file` supports discovery from an explicit server port file; the default is `.code-graph-rag/ui.port`. Desktop and browser use the same Rust UI model and views.

The desktop-only Windows dependency list includes `ComBase.dll`, documented by Microsoft for [Windows Runtime activation](https://learn.microsoft.com/en-us/windows/win32/api/roapi/nf-roapi-roregisteractivationfactories), and `UIAutomationCore.dll`, the [Windows UI Automation core](https://learn.microsoft.com/en-us/windows/win32/winauto/uiauto-uiautomationoverview). Role-boundary regression tests require both imports to be rejected for the server and Trust, and continue to reject external SQLite DLLs for every role.

trust-hir-cli is a development utility and is not required by the server or included as a runtime dependency. CLI export uses the same server executable:

```bash
st-graph-rag-mcp export-obsidian WORKSPACE VAULT --no-mermaid
```

Keep a tested previous executable and a consistent database backup for rollback. See [RUST-CUTOVER.md](RUST-CUTOVER.md) for shutdown, backup, existing vault and recovery procedures.
