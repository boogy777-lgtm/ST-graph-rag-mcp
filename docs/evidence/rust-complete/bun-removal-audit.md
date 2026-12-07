# Bun backend removal and R5 evidence audit

Review point: `migration/rust-complete`, adapter commit `71af4f4`, 2026-12-07. The shared integration tree contains additional in-progress changes. This document is a source/dependency review, not a declaration that all release gates have passed. No files were deleted by this audit.

## Removal boundary

The active backend can be reduced to the two Cargo crates and the separately pinned Trust process. All **85 tracked files under `src/` outside `src/ui/`** belong to the old backend or its generated embedding module. The UI source/config/test tree has **no relative imports crossing out of `src/ui/`**. Browser tests may read the recorded protocol corpus as test data; that corpus must remain.

Delete these directories/files together after the native acceptance gates, not individual backend modules while old entry points remain active:

| Path | Tracked files | Replacement |
|---|---:|---|
| `src/index.ts` | 1 | Rust executable composition |
| `src/cli/` | 4 | app CLI/application |
| `src/graph/` | 2 | core facts/planning |
| `src/lsp/` | 3 | app LSP session/process |
| `src/mcp/` | 20 | app MCP/application typed adapters |
| `src/obsidian/` | 9 | app export pipeline and embedded templates |
| `src/reporters/` | 4 | app progress/telemetry |
| `src/st/` | 19 | core extraction + app indexing |
| `src/storage/` | 15 | app store owner/typed jobs |
| `src/telemetry/` | 6 | app telemetry + HTTP/WS |
| `src/types/` | 1 | typed Rust progress/events |
| `src/ui-embed.gen.ts` | 1 | Cargo includes `src/ui/dist` directly |

Do **not** delete `src/` wholesale. Keep all of `src/ui/`, including its own `package.json`, `bun.lock`, Vite/Tailwind/PostCSS config, TypeScript config, unit tests and browser tests. `src/ui/dist` is generated and must exist when building the Rust app, but is embedded into the executable rather than loaded from disk at runtime. Legacy `bunVersion` handling in the UI is intentional compatibility with recorded/older telemetry, not a backend dependency.

## Dependencies and manifests

All four root production dependencies can leave the active product dependency graph:

- `@modelcontextprotocol/sdk`: old MCP server/reporters and old `scripts/smoke.js` only.
- `zod`: old backend argument/resource schemas only.
- `zod-to-json-schema`: old backend registry/schema advertisement only.
- `yaml`: no remaining source import was found; native export owns rendering.

Root `@types/bun`, backend `tsconfig.json` and backend `bunfig.toml` can be removed with the TS backend. The UI has independent TypeScript configuration and a TypeScript dev dependency. Its Bun unit runner remains a development tool. Root `typescript` is then redundant unless another deliberately retained root TS tool requires it.

`@biomejs/biome` and the two `@commitlint/*` packages are development-policy tools, not backend runtime dependencies. Either keep them with a small root tooling manifest/lock, or move UI formatting configuration/dependencies and retire commitlint deliberately. Do not remove the root lock and leave active locked tooling installs that still require it.

Keep/rewrite the root `package.json` if the existing npm package/bin contract is retained: remove backend dependencies, `engines.bun`, Bun backend build/export/prepublish scripts and stale Bun/TypeScript product keywords. Cargo uses Cargo package version; npm metadata is a distribution interface, not a Rust runtime requirement. Once no root package install remains, root `bun.lock` is removable. The UI lock must remain regardless.

## Scripts and test entry points

### Retire from the active native tree, or run only from the immutable baseline checkout

- `scripts/build.ts`, `scripts/setup.ts`, `scripts/run-tests.js`, `scripts/clean.ts`, `scripts/embed-probe.ts`.
- `scripts/smoke.js`: imports both the JS MCP SDK and the old `STSQLiteManager`; it is not a native smoke test merely because it launches an executable.
- `scripts/benchmark-storage-incremental.ts`, `scripts/benchmark-graph-queries.ts`: execute old TS repositories. Preserve their historical results and use them from the pinned baseline worktree if needed; native measurements must exercise native store/product APIs.
- `scripts/capture-rust-baseline.ts`, `scripts/capture-rust-policy-baseline.ts`, `scripts/capture-rust-source-baseline.ts`: import old TS source. Their generated corpus/provenance stays authoritative. Reproduction should use the pinned baseline commit/worktree, rather than preserve a hidden runnable backend in the release tree.
- `scripts/test-baseline.cjs`, `scripts/test-st-pipeline.cjs`: old manual scripts superseded by native integration harnesses.
- Root `build.py`: superseded by `scripts/build-rust.py`; it also offers to pull Trust main, contrary to the new pinned dependency policy. Remove or make it a thin native-build compatibility launcher.
- Root `setup.cmd`: replace the mandatory Bun-backend installer path; it currently invokes `bun run setup`.
- Root `publish-npm.sh` and `publish-npm.bat`: replace the old npm-install/test/build flow before retaining these as release entry points.
- Root `test-mcp.js` and `smoke-test.ps1`: hardcoded/manual probes, not acceptance gates. They can be retired or rewritten around the portable native verifier.

The seven old backend tests can leave active execution with the removed implementation, after the corresponding native gates are recorded:

`test/cli.test.ts`, `test/e2e.test.ts`, `test/graph-complexity.test.ts`, `test/indexing-lifecycle.test.ts`, `test/lsp-pipeline.test.ts`, `test/pipeline-incremental.test.ts`, `test/storage-incremental.test.ts`.

This is not permission to delete `test/fixtures/`: Rust tests include `accepted-codecs.json`, `policy-baseline.json`, `protocol.json`, `resources-list.json`, `source-snapshots.json`, `mcp-framing.json` and `target-contracts.json` at compile time. Keep all captured database/source/provenance files, the ST fixture directories and existing evidence reports.

### Keep native scripts

Keep `build-rust.py`, `package-rust.py`, `verify-rust-product.py`, `verify-rust-upgrade.py`, `compare-rust-backend.py`, `run-rust-ui-server.py`, `verify-rust-package.py`, `verify-rust-shutdown.py`, `record-rust-build.py` and `check-mcp-framing.py` under `scripts/`.

`verify-rust-r1.py` currently provides transport/fixture/DB helpers imported by new verifiers. Keep it until those helpers are intentionally extracted; its standalone four-tool/501 acceptance mode is historical and must not be used as full-product acceptance. `measure-rust-r1.py` can remain a historical artifact benchmark, clearly distinguished from paired current-product measurements.

`check-mcp-framing.py --verify` is independent of the old source and stays useful. Its `--capture` branch assumes old `src/index.ts` and the pinned baseline sources. Run that branch in the baseline worktree or add an explicit baseline-root option; do not silently make capture run a different implementation.

Replace old Bun backend jobs in `.github/workflows/ci.yml` and `release.yml` with the native pipeline. Keep UI installation/build/test steps and the native Windows/Linux workflow. Update current `README.md`, `CONTRIBUTING.md`, `AGENTS.md`, `src/ui/README.md`, script references, npm package rules and build comments together. Historical migration/baseline evidence should retain its actual Bun references.

Keep `trust-platform`, its exact gitlink, Cargo files, native package/import verifiers, licenses, and the separately built Trust binary. Release packaging must replace the old app binary with the verified native artifact and record hashes; the Bun baseline artifact belongs in isolated acceptance inputs, not the native shipped archive.

## R5 evidence: do not mark the entire matrix verified

| Requirement | Evidence available now | Remaining proof / qualification |
|---|---|---|
| `GATE-CONTRACT`, MCP/SEM-NULL/SEM-NUM | 80 recorded protocol exchanges passed in the external product review; target matcher/numeric checks; 8 adapter tests cover cold health, nulls, exact cursor errors, limits, grouping and 50-row resource slices | Three mutating tools and native HTTP/WS/browser flows need the completed full-product report and artifact hash, not merely registration or query fixtures. |
| `DATA-01..04`, `GATE-DATA`, upgrade/rollback | Schema/profile/migration/backup tests, failed migration rollback, idempotent legacy cleanup, actual v5 query corpus | Complete the new `verify-rust-upgrade.py` report against the same immutable Bun artifact, with backup restore and original-runtime reopen. Tests of minimal synthetic v4 schema do not replace all existing-version upgrade claims. Root owns this gate. |
| `DATA-08..10`, `D-CANCEL` | Atomic publication failure/cancel tests, dropped reply completion, surviving inbound edges, durable ambiguity/rebind/reopen | Do not describe this as fault injection after every possible storage write. Verify the paired full/edit/rename/delete evidence before claiming complete rebuild equivalence. |
| `GRAPH-01..05`, query cost | Small cycle/data-flow/impact/metrics fixtures; SQL recursion is over `(node,depth)`, not all paths; max-depth50 uses a linear-style node/edge pass; cancellation is wired through SQLite progress and traversal checks | Representative dense/diamond/depth100/frontier500 workloads and cancellation evidence are being added in this review. A result limit does not bound traversal work. Do not promise a fixed completion time for arbitrary graph size. |
| Source/input resource limits | Bounded reader exact/+1/growing/partial-read tests and 35 recorded decoding/UTF16 snapshots; export tests include missing/mismatch/oversize | Production has a new 4 MiB raw-file limit for indexing, source reads and export; export total source capture is 256 MiB and manifest limit128 MiB. Register source limits explicitly and record real tool/index oversized-file failures that preserve the previous graph/hash/diagnostics. Root owns this delta/evidence. |
| `D-TELEMETRY`, HTTP/WS | 6 bus stress tests prove ring/pending/client/event/message bounds; real TCP upgrade/reset/replay test; native UI reset/gap consumer tests | External harness currently proves runtime/reset/replay. Do not claim a separately observed slow TCP client close1013 test unless such evidence is added; queue overflow and the HTTP close path are separately covered/implemented. |
| `LSP-01..09`, `GATE-REAL-LSP`, `LIFE-04..06` | Real-Trust Linux integration and fake-process failure/cancel tests; older R1 Windows evidence exists | Full current Windows artifact + pinned Trust execution is a new gate. Default `cargo test` skips two real-Trust tests unless explicitly enabled. Drives/UNC/8.3/long-path claims require their actual platform fixtures, not a Linux symlink test. |
| `EXP-*`, `D-EXPORT-*` | Typed snapshot, source hash checks, ownership, collisions, recovery/crash tests, baseline ordinary rendering goldens | Complete current Windows replacement/crash and all-three-entry-point evidence. Recovery is not a whole-vault atomicity, external-editor CAS or universal power-loss guarantee. |
| `GATE-COST`, `GATE-PRODUCT` | Native app builds and embedded UI tests; paired benchmark/package scripts are being integrated | Store exact artifact/ZIP sizes, source/Trust revisions and hashes, startup/RSS plus full/no-op/edit/delete/query/export median/p95 and SQL/write evidence on declared corpus. A three-file smoke or old R1 size figure is not the whole cost gate. |
| `D-IDENTITY`, `D-SEMANTIC` | Existing identity scheme retained; delete/rename retires Trust; new facts/UTF16 tests | Preserve documented nested-name/semantic-freshness limitations. A relink is not proof of complete caller reanalysis after every signature or type change. |

## Follow-up from the graph review

The representative graph and publication-write evidence is now recorded in [store-cost.md](store-cost.md) and [store-cost-linux.json](store-cost-linux.json). The review found and fixed recursive SQL adjacency scans, added the internal inheritance/interface APIs, and tested active query cancellation. The R5 table above records the earlier audit point; this follow-up closes its graph workload gap without changing unrelated gate statuses.

## Exact tracked backend deletion list

```text
src/cli/commands.ts
src/cli/index.ts
src/cli/obsidian-export.ts
src/cli/serve.ts
src/graph/builder.ts
src/graph/index.ts
src/index.ts
src/lsp/client.ts
src/lsp/index.ts
src/lsp/poller.ts
src/mcp/dispatcher.ts
src/mcp/handlers/advanced.ts
src/mcp/handlers/analysis.ts
src/mcp/handlers/core.ts
src/mcp/handlers/index.ts
src/mcp/handlers/obsidian-export.ts
src/mcp/handlers/schemas.ts
src/mcp/handlers/shutdown.ts
src/mcp/handlers/sql-graph.ts
src/mcp/handlers/utility.ts
src/mcp/index.ts
src/mcp/middleware/telemetry-middleware.ts
src/mcp/registry.ts
src/mcp/resources/handlers.ts
src/mcp/resources/index.ts
src/mcp/resources/registry.ts
src/mcp/resources/schemas.ts
src/mcp/resources/types.ts
src/mcp/st-tools.ts
src/mcp/workspace-manager.ts
src/obsidian/exporter.ts
src/obsidian/frontmatter-builder.ts
src/obsidian/incremental.ts
src/obsidian/index.ts
src/obsidian/templates/index.md.ts
src/obsidian/templates/pou.md.ts
src/obsidian/templates/type.md.ts
src/obsidian/types.ts
src/obsidian/wikilink-builder.ts
src/reporters/composite-reporter.ts
src/reporters/index.ts
src/reporters/mcp-reporter.ts
src/reporters/stderr-reporter.ts
src/st/batch-indexer.ts
src/st/call-extractor.ts
src/st/comment-stripper.ts
src/st/entity-extractor.ts
src/st/index.ts
src/st/indexer.ts
src/st/pipeline/build-edges-stage.ts
src/st/pipeline/cleanup-stage.ts
src/st/pipeline/collect-calls.ts
src/st/pipeline/extract-stage.ts
src/st/pipeline/index.ts
src/st/pipeline/lsp-open-stage.ts
src/st/pipeline/parse-stage.ts
src/st/pipeline/persist-stage.ts
src/st/pipeline/prepare-stage.ts
src/st/pipeline/resolve-stage.ts
src/st/pipeline/save-diagnostics.ts
src/st/sqlite-manager.ts
src/st/type-reference.ts
src/storage/diagnostic-repository.ts
src/storage/field-repository.ts
src/storage/file-repository.ts
src/storage/graph-repository.ts
src/storage/index-format.ts
src/storage/index.ts
src/storage/interfaces.ts
src/storage/metrics-repository.ts
src/storage/pou-repository.ts
src/storage/relationship-repository.ts
src/storage/sqlite-database.ts
src/storage/symbolic-reference-repository.ts
src/storage/type-repository.ts
src/storage/unit-of-work.ts
src/storage/variable-repository.ts
src/telemetry/application/telemetry-bus.ts
src/telemetry/domain/events.ts
src/telemetry/domain/ports.ts
src/telemetry/index.ts
src/telemetry/infrastructure/port-file.ts
src/telemetry/infrastructure/ws-server.ts
src/types/progress.ts
src/ui-embed.gen.ts
```
