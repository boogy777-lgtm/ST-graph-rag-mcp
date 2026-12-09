---
paths: ["crates/**/*.rs", "scripts/*.py", ".github/workflows/*.yml"]
topic: performance-allocation
---
# Allocation and performance

## Architecture and semantics

- Keep `stgraph-core` pure and I/O in the existing `stgraph-app` owners. Preserve one SQLite owner, coordinated mutations, read snapshots, per-file atomic publication, cancellation and joined cleanup. Optimize inside these boundaries.
- Preserve IDs, field presence, public array/insertion order, UTF-16 offsets, Unicode/case rules, source hashes and extraction-version checks. Use hash/tree collections for lookup without replacing an ordered result with key iteration. A changed contract requires a named D-* delta and owning-boundary regressions.
- Do not duplicate parsers or protocol implementations for a faster projection. Share a scanner/visitor and materialize only the requested result. Keep legacy projections separate from richer production records without forcing both through an intermediate owned collection.

## Mechanisms to preserve

| Area | Required behavior |
|---|---|
| ST scans and line indexes | Borrow UTF-8 slices; use the existing safe `memchr` scans and ASCII paths while preserving Unicode/UTF-16 behavior. Avoid whole-source `Vec<u16>` copies, per-line character vectors and temporary uppercase strings. Allocate names after accepting a declaration. |
| Declaration lookup | Keep output order in `Vec` and indexed lookup by borrowed names where lifetimes permit. Preserve first insertion order, replacement semantics and case sensitivity; do not restore a linear search through all prior declarations. |
| Graph traversal | Convert string IDs to numeric indexes once; retain dense node/adjacency/queue storage. Preserve cycle/DAG behavior and cancellation; avoid cloning and hashing owned IDs at every visit. |
| SQLite search | Borrow text until a row is accepted; materialize selected output only. Preserve filtering before limit, total counts, deduplication, SQL order and one read snapshot. Retain the wildcard/substring paths without per-name `Vec<char>`. |
| Indexing | Reuse one file catalog per operation and refresh after deletion. Matching hash plus extraction version must skip without per-file DB mutations; cold no-op must not launch LSP. Publish analyzer path, invalidation and revision together; equal path is a no-op. |
| LSP buffers | Reuse bounded buffers with geometric growth and a stack header. Preserve configured frame limits, error recovery and unchanged destination on encode failure. Retained capacity has an owner and lifetime; the default body limit is 8 MiB. |
| Export preparation | Reuse prepared Markdown within the existing 16 MiB allocation-capacity budget; overflow re-renders from the same immutable snapshot with hash validation. Pass the validated manifest and bytes forward; avoid parsing identical bytes again while retaining required file reads and conflict detection. |
| Durable export | Keep source/target checks, manual-file ownership, index-page publication, vault lock and recovery. Private stages use `create_new`, complete write and sync before durable intent. Preserve target/journal/manifest/cache publication and platform-specific sync behavior; fewer writes do not authorize a weaker crash contract. |

- Bound caches, queues, staging and retained buffers by bytes/count and owner lifetime. Document capacity retention separately from allocation traffic. Do not trade bounded ownership for global caches or unbounded task creation.
- Prefer eliminating repeated work and copies before adding concurrency, custom intrinsics or new abstractions. Keep the portable toolchain/ISA; do not add `target-cpu=native`, nightly or custom `unsafe` as a routine optimization.
- Do not prohibit useful `Vec`/indexes mechanically. Additional memory must have a necessary semantic purpose or a measured algorithmic benefit, with its size, lifetime and tradeoff recorded. The accepted declaration index is such a tradeoff; accidental duplicate projections are not.

## Proof required for changes

- Run regressions at the owning boundary for changed behavior; retain independent scanner/Unicode/graph/protocol oracles and immutable historical fixtures. Check error, limit, cancellation and cleanup behavior, not only happy-path counts.
- For a changed hotpath, compare the candidate with the exact accepted pre-change implementation using the same workload, dependencies, toolchain, profile and operation window. Also retain the permanent historical CI gates: hotpaths `3df5bd845e539e686307e9dd06feb7f8a051226e`; native incremental work `50f94c89a457f402f42741fcb023e9ba95e9f656`. Do not reset a baseline or remove a workload to hide a regression.
- Use independent executables/checkouts and alternating AB/BA process order. Keep setup, corpus creation, warmup and verification outside the measurement window consistently. Compare exact input/output digests across implementations, repeats and profiles before interpreting performance.
- Measure CPU with ordinary release executables and Rust allocations separately with `allocation-metrics`/DHAT. Preserve the `--max-allocation-regression-percent 0` CI gate for both median allocation requests and requested bytes on every case/size, including a zero baseline. Investigate any increase against the accepted pre-change implementation; record an explicit measured tradeoff rather than relying on a pass against the older baseline.
- Allocation requests include reallocations; requested bytes include the full new realloc size. These metrics do not measure peak live memory, RSS, retained capacity or SQLite's C allocator. Do not describe them as such or report profiler timing as application latency.
- Preserve raw samples, failed/incomplete runs, actual Git tree/revision, binary SHA-256, build flags, OS/filesystem and workload sizes. CLI labels alone do not prove executable provenance. Review sustained significant median/p95 deterioration above 10% outside noise under the migration plan; p95 requires at least 20 observations and remains scoped to the sampled operation.
- Benchmark helpers must fail on timeout, child/cleanup error, incomplete samples or digest mismatch. For intentional extraction changes, assert exact per-runtime format and the specific D-* identity delta before comparison-only normalization. Preserve raw within-runtime facts, clocks, revisions, WAL and `data_version`; never sort public arrays to hide drift.
- Run the native index/export acceptance when touching those paths; synthetic prepared facts do not measure Trust extraction throughput. Full scans still read/hash files. Do not infer Windows behavior, disk durability latency or industrial SLA from Linux/tmpfs or a microbenchmark.

## Sources and execution

| Purpose | Canonical source |
|---|---|
| Accepted PR #9 incremental mechanisms, platform limits and reproducible native comparison | `docs/PARALLEL-INTEGRATION-PERFORMANCE.md`; `crates/stgraph-app/src/export/README.md` |
| Accepted PR #10 borrowed scans, dense vectors, allocation tradeoffs and measurement method | `docs/PERFORMANCE-HOTPATHS.md`; `docs/evidence/hotpaths/README.md` |
| Baseline overlay without changing historical Rust implementation | `scripts/prepare-hotpath-baseline.py` |
| Shared workload, separate timing/allocation builds and paired runner | `crates/stgraph-app/examples/perf_hotpaths.rs`; `scripts/measure-rust-hotpaths.py` |
| Actual no-op/export facts, process and durability acceptance | `scripts/measure-native-incremental.py`; `.github/workflows/rust-ci.yml` |

Use the commands and build flags in these sources. Save each timing/allocation executable separately before the next build overwrites it. A reduced or debug probe is local evidence only; final packages require the repository's Windows and Linux gates.
