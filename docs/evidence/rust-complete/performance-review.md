# Review of paired native performance

These measurements compare actual Linux release executables on one shared host with the same pinned Trust binary. The native executable was built from clean commit `41997efd623249b86ff2f03ab36647b7564e00e1`; its provenance is in [build-release-linux-41997.json](build-release-linux-41997.json). The independent Bun executable comes from `f01737183274778a2845e57c3a7043597e8eb6c4`. All artifact hashes are recorded in the raw reports.

## Method and scope

Each report contains three alternating Bun/Rust pairs on the same three-file ST corpus, semantic comparisons of nine tables after full indexing, one-file edit and deletion, 20 samples per query/export per pair, and a separate 20-launch startup series per runtime. All nine semantic comparisons passed in both reports. Warm and cold no-op preserve SQLite `data_version` and the WAL bytes; the cold no-op has no analyzer child. Memory records the application and the real Trust child separately.

The first run is retained as [paired-release-linux-first.json](paired-release-linux-first.json). It showed large native tail spikes, including incremental-export p95 37.448 ms against Bun 1.508 ms, warm no-op median 6.848 versus 1.159 ms, and one-file edit 68.668 versus 55.763 ms. These are real observations, not discarded samples. The host was shared and some concurrent verification was running; no causal profile proves which process caused those spikes.

A targeted repeat on the **same executable hashes**, after the concurrent local checks finished, is [paired-release-linux.json](paired-release-linux.json). The harness now assigns unique request IDs and also records the existing export `durationMs` result. No production code, SQL pragma, durability mechanism or output contract changed between runs. This repeat investigates the reported regressions; it is not evidence that the earlier tails cannot recur.

## Repeat measurements

All latency values below are milliseconds. Indexing phases have three observations per runtime; they are descriptive medians, not reliable tail estimates for a production project.

| Measure | Bun | Rust |
|---|---:|---:|
| Application bytes | 110,561,456 | 11,900,776 |
| Application RSS after full index, median MiB | 61.035 | 12.043 |
| Startup median / p95 | 133.479 / 235.946 | 3.930 / 4.391 |
| Full index median | 291.174 | 201.766 |
| Warm no-op median | 2.001 | 1.917 |
| One-file edit median | 58.963 | 61.235 |
| Delete median | 7.963 | 6.542 |
| Cold no-op median | 16.899 | 8.582 |
| First export median | 4.074 | 2.119 |
| Search median / p95 | 1.124 / 2.826 | 0.600 / 1.107 |
| References median / p95 | 0.725 / 1.975 | 0.588 / 1.430 |
| Graph median / p95 | 0.696 / 1.930 | 0.803 / 1.189 |
| Incremental export median / p95 | 1.070 / 1.743 | 1.413 / 2.075 |

Trust RSS remains about 7.8 MiB for both runtimes. It is not included in the application RSS or application executable size.

## Regressions and disposition

The repeat still shows a **15.35% graph median increase** (0.107 ms absolute) and **32.08% incremental-export median / 19.09% p95 increases** (0.343 / 0.333 ms absolute). The first run also showed both regressions, with substantially larger tails. Consequently this migration does **not** claim all operations are faster or a general p95 improvement.

The graph query retains deterministic ordering, complete results and typed owner admission. Representative query work is measured separately in [store-cost.md](store-cost.md): indexed adjacency removed repeated scans, dense/diamond/cycle cardinalities are exact, and cancellation is exercised during active SQL. Small-corpus transport latency is not a substitute for that work measurement. No result cap or weaker graph was used to improve the result.

Incremental export now validates ownership and source snapshots and publishes through staged intent/manifest recovery. It also retains the baseline requirement to write `_index.md` on each successful export. These guarantees are kept despite the observed sub-millisecond incremental cost. The server-reported export duration is integer milliseconds: repeat medians are Rust 0 / Bun 1 and both p95 1. This coarse counter cannot isolate actor scheduling, transport, publication or filesystem costs, so the end-to-end difference is not attributed to one unmeasured cause.

The greater-than-10% differences have therefore been reviewed and retained explicitly, with the original report and the repeat both available. Size, startup and application memory show large improvements on this corpus; correctness and bounded work remain the cutover conditions. Neither this three-file experiment nor the CI runner measurements establish an industrial-project performance SLA.
