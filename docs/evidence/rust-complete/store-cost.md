# Native graph cost and publication boundaries

This evidence covers the typed SQLite owner and the production query/publication functions. It does not replace the compiled-product, Trust, HTTP, Windows or export acceptance reports. The recorded Linux run uses the debug test profile; its elapsed times are observations on a shared machine, not a latency guarantee or a release-performance comparison.

## Reproduce

Build the UI assets once, as required for the native app, then run:

```sh
python3 scripts/measure-rust-store.py --profile debug --output store-cost.json
```

The runner accepts `--cargo <path>`, `--profile release` and optional `--target <triple>`. CI passes the same native target as its Cargo test step to reuse that target's test artifacts:

```sh
python3 scripts/measure-rust-store.py --profile debug --target x86_64-unknown-linux-gnu --output artifacts/store-cost.json
```

Use `x86_64-pc-windows-msvc` on the Windows runner. The target must be executable on the runner. The script builds the library test executable with the locked dependencies, runs the three `cost` tests, and records the executable hash, toolchain, target, platform, source hashes, SQLite version, raw samples, query plans, cancellation results and write counts. Its 180-second watchdog is a test-harness safeguard; it is not a production query deadline.

The checked-in result is [store-cost-linux.json](store-cost-linux.json). The initial review measurement, before correcting adjacency access, is [graph-cost-before-index.json](graph-cost-before-index.json). That earlier file includes the reviewed `analysis.rs` hash and is historical evidence of the problem, not an accepted implementation.

## Query findings and corrections

The recursive CTE already deduplicated `(node, depth)`, but SQLite chose the relationship-type index for the recursive expansion. This repeatedly inspected unrelated call edges. Merely forcing the existing source index still allowed the outer join to scan the entire relationship index once. The corrected queries use the existing `from_id`/`to_id` indexes and an explicit join order. `EXPLAIN QUERY PLAN` now proves two source-key searches for the recursive call query. No schema migration, result field, row ordering or paging change was needed.

The following counters are lower bounds rounded down by the SQLite progress-hook interval of 1,000 virtual-machine instructions. They compare the same exact-cardinality corpus; they do not depend on noisy elapsed-time ratios.

| Query at depth 100 | Before | After | Verified result |
|---|---:|---:|---|
| 24 converging diamonds | 64,000 | 8,000 | 96 call-site/depth rows; 16,777,216 possible terminal paths |
| 48 converging diamonds | 238,000 | 15,000 | 192 call-site/depth rows; 281,474,976,710,656 possible terminal paths |
| Complete directed cycle, 8 nodes | 665,000 | 355,000 | One row per reachable call-site/depth |
| Complete directed cycle, 16 nodes | 4,324,000 | 1,483,000 | One row per reachable call-site/depth |
| Complete directed cycle, 32 nodes | 30,324,000 | 6,053,000 | 98,208 rows, including depth 100 |
| Dense DAG, 64 nodes | 34,802,000 | 2,592,000 | 41,727 rows, deepest edge at 63 |
| 48 inheritance diamonds, either direction | 283,000 | 8,000 | 144 node/depth rows, deepest node at 96 |

Every measured query has one warmup and five samples. Complete call-chain results are checked separately from the measured ten-row presentation: the limited result is exactly the ordered prefix, and its total still includes the full traversal. Parallel call sites, duplicate same-site edges, unequal-length routes, self-cycles, cycles with tails, isolated nodes, depth 1 and invalid depths are covered. No path list is constructed.

`maxCallDepth` now builds hash adjacency and checks cancellation while building and visiting edges as well as nodes. The traversal has expected `O(V+E)` work, returns the longest DAG edge depth capped at 50, and returns 50 for a cycle. Empty input, parallel edges, disconnected cycles and chain lengths 49/50/51 are checked. The complete health operation also runs its documented global SQL aggregates; the complexity statement describes the depth algorithm, not every health query combined.

The impact fixture starts with a frontier of 1,205 dependents, spanning three SQL batches of at most 500. It verifies all 2,410 dependent/relation rows, minimum depth across duplicate cross-batch routes, multiple relation types for the same node, root exclusion, `CONTAINS` only at the first step, UTF-16 ordering and exact totals under a one-row presentation limit. A separate chain proves the depth 20 boundary.

Typed ancestor/descendant and interface-implementer queries now cover the remaining internal structural operations. Inheritance follows only `EXTENDS`, with a requested direction, node/depth deduplication and a typed depth in 1..100. Interface lookup preserves exact-name, first-type selection and `IMPLEMENTS` filtering. These methods do not add or change an MCP tool.

## Cancellation evidence

Four active query jobs cancel their actual request token from a deterministic SQLite progress callback: a dense call chain, global health, wide impact and cyclic inheritance. This avoids a timing race where a test could cancel only an unstarted request. Each returns `StoreError::Cancelled`, leaves the complete graph snapshot unchanged, and permits the next read and write on the same connection. The report retains the callback threshold and observed cancel-to-reply time. The ordinary owner tests separately cover queue admission, shutdown cancellation and transaction rollback.

Call-chain states are bounded by `V*D` and call-site/depth output by `E*D`. Impact expands a node once and emits a dependent/relation pair once at its minimum depth. These bounds depend on graph size and string/index/sort costs. `limit` is a presentation limit; it does not cap traversal work, allocate a fixed amount of memory or impose a fixed completion time. Cancellation is cooperative. There is no automatic production wall-clock deadline in this change.

## Measured publication writes

The publication test installs a test-only SQLite update hook inside the owner, then invokes the ordinary typed `DbHandle` operations. It reconciles every callback with `Connection::total_changes`, maps changed row IDs to their logical entity/file keys, and compares all rows outside the edited file. It exposes no raw SQL endpoint or production metrics API.

Each fixture file contains two POUs, one TYPE, eight variables, two fields, a global variable list, a structural edge, a local symbolic call and diagnostics. All files after the first also call the preceding file. This gives both local publication work and a preserved incoming edge from another file when a middle file is edited.

| Corpus | Full publication changed rows | Unchanged-file read checks | One file body edit |
|---|---:|---:|---:|
| 16 files, 32 POUs, 128 variables | 350 | 0 | 39 |
| 512 files, 1,024 POUs, 4,096 variables | 11,262 | 0 | 39 |

The 39 changes comprise only the edited file's upserted definitions, replaced child/outgoing/diagnostic rows, source hash/version row and graph revision. Every foreign definition, variable, field, list, reference, diagnostic, source hash and incoming edge is unchanged. The edit retains definition identities and names, so it does not introduce a broader resolution frontier.

These are row-change counts, including trigger writes where present; they are not SQL-statement counts or physical disk bytes. The unchanged-file phase checks stored hash/version values and performs no publication. It is not labelled a complete indexing no-op: the paired compiled-product report separately proves scanning/hashing, Trust skip decisions, database data-version and WAL-byte behavior.

## Matrix scope

This closes the representative graph workload and active-query cancellation gap identified in the removal audit, and adds concrete publication write-amplification evidence. It supports `GRAPH-01..04` and the bounded-depth part of `GRAPH-05`; formulas, null behavior, resource slices and clone thresholds remain covered by their adapter/store fixtures. It does not automatically mark every R5 row or the whole `GATE-COST` verified.
