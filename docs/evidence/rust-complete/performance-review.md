# Review of paired native performance

The initial measurements compare actual Linux release executables on one shared host with the same pinned Trust binary. That native executable was built from clean commit `41997efd623249b86ff2f03ab36647b7564e00e1`; its provenance is in [build-release-linux-41997.json](build-release-linux-41997.json). Later sections retain the subsequent local and CI observations separately. The independent Bun executable comes from `f01737183274778a2845e57c3a7043597e8eb6c4`. All artifact hashes are recorded in the raw reports.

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

## Integrated source and CI comparison

After the coherent-resource, socket-lifetime and aggregate fixes, clean branch head `36ad853` was measured again locally. [The raw report](paired-release-linux-36ad.json) records the new executable hash and all nine passing semantic comparisons. Application size is 11,932,776 bytes; startup median/p95 is Rust 3.136/3.771 ms versus Bun 105.593/171.421 ms. Application RSS medians are 12.281 versus 62.223 MiB. Incremental-export median remains 11.62% slower (0.907 versus 0.813 ms); its p95 is 1.222 versus 1.259 ms. These measurements do not replace the earlier observations.

The [actual Linux CI paired report](ci-47844307265-linux-paired.json) is more demanding for export: first-export median is Rust **24.991 ms** versus Bun **2.170 ms**; incremental-export median/p95 is Rust **3.303/7.279 ms** versus Bun **0.555/0.735 ms**. Startup is 2.585/2.816 versus 68.481/74.737 ms, and application RSS is 13.699 versus 69.699 MiB. All nine semantic comparisons pass. CI used its own clean executable, runner and synthetic PR merge revision, recorded in [the CI manifest](ci-47844307265-linux-build.json).

The CI export slowdown is retained as a real cost observation. It is not dismissed as noise because a local run was faster. The publisher preserves source/ownership checks and recoverable staged intent, while the baseline writes final files directly. The migration therefore accepts a measured export latency tradeoff to retain these required guarantees; it does not advertise an export speedup. The evidence supports lower application size/startup/memory on the declared corpora, not uniformly lower operation latency or a production throughput guarantee.

### Storage qualification and publication cost

The local harness used `TemporaryDirectory` under `/tmp`. `/proc/self/mountinfo` and filesystem inspection identify that mount as **tmpfs**. Those runs do not measure the same cost of durable writes to a block filesystem. The CI mount/storage profile was not recorded, so no particular CI disk or mount is asserted. Absolute timings from different machines/filesystems are not pooled.

The CI incremental regression recurs in all three pairs: native medians are 3.366, 3.294 and 3.269 ms. Its two largest end-to-end delays, 142.581 and 419.919 ms, have server-reported export durations 142 and 419 ms. This places those waits inside the export operation (including blocking-worker scheduling); the current telemetry does not attribute them to individual filesystem calls. Rust truncates `Instant` to integer milliseconds, while Bun measures the difference between `Date.now()` values, so their sub-millisecond `durationMs` counters are not interchangeable clocks.

The baseline writes final Markdown/cache files without explicit sync, ownership manifest or recovery journal. The native publisher stages pages, syncs intent before replacing targets, publishes the manifest after pages, derives the cache, then clears recovery data. Each current `atomic_write` syncs its temporary file, publishes it, syncs the returned file handle and syncs the parent directory on Unix. For this single-batch corpus, the code paths imply:

| Operation | Atomic writes | File sync calls | Directory sync calls | Total explicit sync calls |
|---|---:|---:|---:|---:|
| First full export, four pages | 11 | 22 | 13 | 35 |
| Unchanged incremental, index only | 5 | 10 | 7 | 17 |

These are **counts derived from the implementation**, not an observed syscall trace. They explain the additional fixed I/O work; they do not prove the duration of a particular sync or a universal power-loss guarantee.

A future optimization can investigate the second file sync on Unix while retaining data synchronization before rename and directory synchronization afterward. Windows persist also changes file attributes and must be reviewed separately. Such an optimization requires the existing crash/recovery checks and a disk-filesystem measurement; this migration keeps the accepted publication guarantees intact. The paired report's `passed: true` denotes functional comparisons, not automatic acceptance of a latency threshold.

## Coordinated candidate: CI 47851577622

The coordinated candidate is branch head `352c9edaa0b96fcca82e6258a87714de6f6d248b`, incorporating both migration histories. GitHub built the clean synthetic merge `23e9a924437ee318a9c50a92928c9ccb66eb61b5` with the same source tree. The [Linux build manifest](ci-47851577622/linux/build-artifacts.json) and [raw paired report](ci-47851577622/linux/paired-benchmark.json) preserve the exact binaries and all samples. All nine semantic full/edit/delete comparisons pass.

| Linux CI measure | Bun | Rust |
|---|---:|---:|
| Application bytes | 110,561,456 | 11,890,808 |
| Application RSS after full index, median MiB | 69.551 | 13.777 |
| Separate Trust RSS, median MiB | 9.078 | 9.234 |
| Startup median / p95, ms | 65.616 / 71.773 | 2.239 / 2.378 |
| Full index median, ms | 250.417 | 186.985 |
| Warm no-op median, ms | 0.810 | 0.851 |
| One-file edit median, ms | 54.290 | 54.121 |
| Delete median, ms | 2.575 | 1.972 |
| Cold no-op median, ms | 7.400 | 2.916 |
| First export median, ms | 2.151 | 3.988 |
| Incremental export median / p95, ms | 0.559 / 0.745 | 2.054 / 2.284 |

The greater-than-10% regressions in this run are exports: first export is 85.43% slower (+1.837 ms), incremental median is 267.71% slower (+1.496 ms), and incremental p95 is 206.47% slower (+1.539 ms). The native incremental medians in the three pairs are 2.037, 2.047 and 2.117 ms; the largest observation is 12.479 ms with server duration 12 ms. Query medians and p95 improve on this corpus; warm no-op is 5.05% slower.

The newer export values do not erase the earlier CI values or its 419.919 ms tail. The same publication/recovery guarantees and their extra I/O work remain. The review accepts the documented export cost and preserves every raw run; it does not claim uniform speedup or a bound on future tails. First-export values still have only three observations per runtime. Linux and Windows reports use different runners and are evaluated within each platform, never pooled into one latency distribution.
