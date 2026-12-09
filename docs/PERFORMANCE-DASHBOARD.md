# Shared Rust dashboard performance

## Graph renderer follow-up: isolated A/B comparison

An isolated renderer change reduced the 10,000-node warm-frame median from **17.986 to 11.218 ms (37.63%)**. Its two paired processes improved by 39.20% and 34.51%. Rust allocation/reallocation requests fell from **13,701 to 7,825 per frame (42.89%)**, and requested bytes fell from **31,584,907 to 24,729,778 (21.70%)**. At 1,000 nodes, requests fell by 42.91%, but the measured frame median increased by 3.98%; this experiment does not demonstrate a timing improvement for the smaller graph.

The baseline is the initial UI commit `28383d44bb703edd482757b97b353026c08628de`, tree `fad5955c692a6e2f0c1de2ad022912e49c6f7f95`, with the identical updated benchmark example overlaid on both checkouts. The candidate differs only in `crates/stgraph-ui/src/graph.rs`, SHA-256 `8890ba8fc9c2dd6c54de0a0abc456a36faa6881fe77a10f7808ba95ce8e83e41`. It conservatively rejects offscreen edges before painting and caches display-type/tooltip text per graph revision. Concurrent transport, browser-focus and shell fixes in the main checkout are outside this isolated experiment. These values describe that source pair, not a timing run of the complete later integration revision.

Sources: [48 raw process observations and summaries](evidence/dashboard/benchmark-linux-paired.json), [independently recomputed phase/pair statistics](evidence/dashboard/analysis-linux-paired.json), [commands, fresh compiler artifacts and executable hashes](evidence/dashboard/builds-linux-paired.json), [preparation](evidence/dashboard/preparation-linux-paired.json), [environment and source mapping](evidence/dashboard/environment-linux-paired.json).

### Paired steady frames

Each implementation has 80 timing frames and 16 separately instrumented allocation frames per steady workload. Times are milliseconds. These rows come from the same paired experiment; the original single-implementation measurements remain below.

| Workload | Input count | Baseline median ms | Candidate median ms | Change | Baseline p95 ms | Candidate p95 ms |
|---|---:|---:|---:|---:|---:|---:|
| graph_steady | 1,000 | 6.819 | 7.091 | +3.98% | 8.594 | 8.043 |
| graph_steady | 10,000 | 17.986 | 11.218 | -37.63% | 47.547 | 18.076 |
| activity_steady | 1,000 | 0.326 | 0.342 | +4.89% | 0.412 | 0.409 |

| Workload | Input count | Baseline requests/frame | Candidate requests/frame | Baseline requested bytes/frame | Candidate requested bytes/frame |
|---|---:|---:|---:|---:|---:|
| graph_steady | 1,000 | 11,167 | 6,375 | 24,356,976 | 24,237,394 |
| graph_steady | 10,000 | 13,701 | 7,825 | 31,584,907 | 24,729,778 |
| activity_steady | 1,000 | 2,473 | 2,473 | 843,101 | 843,101 |

For 10,000 nodes, median layout/painting time changed from 8.873 to 3.712 ms and tessellation from 9.135 to 7.533 ms. At 1,000 nodes, layout changed from 1.468 to 1.429 ms while tessellation changed from 5.350 to 5.609 ms. Component medians need not sum to the total median.

### Paired filter transitions

Each query phase has 20 timing frames and four allocation frames per implementation. `empty` clears the previous filter and includes that transition. Percentages describe the observed total-frame medians. All phase p95 values, both per-process median comparisons, raw frame samples and exact allocation totals are retained in the linked JSON.

| Workload | Input count | Query | Baseline median ms | Candidate median ms | Time change | Requests change | Requested bytes change |
|---|---:|---|---:|---:|---:|---:|---:|
| graph_filters | 1,000 | `empty` | 7.379 | 7.623 | +3.30% | -42.79% | -0.49% |
| graph_filters | 1,000 | `Valve` | 0.871 | 0.889 | +2.10% | -22.96% | -0.96% |
| graph_filters | 1,000 | `NoSuchNode` | 0.303 | 0.316 | +4.20% | +0.00% | +0.00% |
| graph_filters | 1,000 | `POU000` | 7.164 | 7.585 | +5.88% | -38.46% | -0.49% |
| graph_filters | 10,000 | `empty` | 18.191 | 11.536 | -36.59% | -42.62% | -21.67% |
| graph_filters | 10,000 | `Valve` | 3.120 | 2.943 | -5.65% | -4.23% | -1.05% |
| graph_filters | 10,000 | `NoSuchNode` | 1.600 | 1.670 | +4.40% | +0.00% | +0.00% |
| graph_filters | 10,000 | `POU000` | 2.609 | 2.064 | -20.89% | +0.00% | -52.13% |
| activity_filters | 1,000 | `empty` | 3.529 | 3.605 | +2.16% | +0.00% | +0.00% |
| activity_filters | 1,000 | `Valve` | 4.853 | 4.915 | +1.28% | +0.00% | +0.00% |
| activity_filters | 1,000 | `NoSuchEvent` | 0.497 | 0.502 | +1.03% | +0.00% | +0.00% |
| activity_filters | 1,000 | `tool_completed` | 5.364 | 5.560 | +3.65% | +0.00% | +0.00% |

The 10,000-node empty-filter transition improved in both process pairs (34.97% and 38.77%), as did `POU000` (19.28% and 23.41%). The smaller `Valve` change was 1.41% and 9.88%, so its precise magnitude is less certain. All allocation counts and requested-byte totals were identical across repeated samples of a given phase, and no phase increased either allocation metric.

The observed regressions remain visible: the 1,000-node steady frame was 2.31–5.05% slower in the two pairs, all four 1,000-node filter medians increased, and the 10,000-node no-match phase increased by 4.40%. The unchanged activity path also measured 4.89% slower in steady frames, while its filter pair medians changed direction between repetitions. This control demonstrates variation or binary-layout effects beyond the changed graph code; it does not prove that the smaller regressions are harmless. Two process pairs on a shared host support the substantial large-graph reductions but cannot establish a precise small timing effect or a portable speedup. Tail timings were noisy, including a 63.140 ms candidate 1,000-node frame and an 80.952 ms baseline 10,000-node frame; neither was discarded.

### Equality, provenance and reproducibility

All **48 processes, 960 timing frames and 192 allocation frames** passed. For each configuration, repetition one runs baseline then candidate and repetition two runs candidate then baseline; configuration order also reverses. Each process warms 32 frames. Setup, initial caches, network, GPU execution and validation remain outside the measured frame. The bounds and limitations described below also apply to this paired run.

The source-model digest, fixture and filtered node/edge/event counts match. Within each implementation, full mesh digests repeat across timing/allocation modes and processes. Across implementations, the checker compares the ordered triangle stream whose triangle bounding boxes intersect the primitive clip rectangle, including clip, texture ID, position, UV and color. Offscreen-only triangles may differ; triangles crossing the viewport remain in the comparison. The retained triangle counts and digests match for every phase. This establishes equivalent checked CPU geometry for these fixtures, not a browser screenshot or a general GPU rendering proof. A regression test verifies that removing offscreen triangles preserves this digest and removing a crossing triangle changes it; CI runs that example test explicitly.

A first build attempt reused a shared Cargo cache and produced identical baseline/candidate executable hashes despite different source inputs. It was rejected before measurements; [the rejected build record](evidence/dashboard/builds-shared-cache-rejected.json) and logs remain available. The accepted builds clean only `stgraph-ui` outputs before each implementation, require library/example `fresh=false` compiler records from the expected checkout, copy the executable named by Cargo, and verify input hashes before and after compilation. The final four executable hashes are distinct. This observation motivated targeted backend package cleaning in CI; it does not establish that any earlier backend measurement used the wrong executable.

The exact measured [example](evidence/dashboard/perf_dashboard-paired.rs), SHA-256 `d649b0c12bace55329b6477b2213bfcb5784d72a2bbfedbf2c9944eb27294eb3`, and [candidate graph source](evidence/dashboard/graph-paired.rs) are retained. After measurement, the current example replaced `chunks_exact(3)` with `as_chunks::<3>().0` to satisfy Clippy; the [one-line patch](evidence/dashboard/harness-clippy-after-measurement.patch) records that change. No timing is attributed to the later example binary. To reproduce the measured pair, create two detached checkouts of the baseline commit, copy the retained example into both, and copy the retained graph source into only the candidate. Build separate normal/allocation executables with the locked release commands in the build record, cleaning only the UI package when reusing one target directory. Preserve all four executables before running:

```bash
python scripts/measure-ui-dashboard.py \
  --baseline artifacts/baseline-timing \
  --baseline-allocation-binary artifacts/baseline-allocations \
  --binary artifacts/candidate-timing \
  --allocation-binary artifacts/candidate-allocations \
  --baseline-ref 28383d44bb703edd482757b97b353026c08628de \
  --candidate-ref 28383d44bb703edd482757b97b353026c08628de+graph-8890ba8f \
  --baseline-dir ../ui-perf-baseline \
  --candidate-dir ../ui-perf-candidate \
  --evidence artifacts/ui-dashboard-paired.json
```

## Initial measured implementation

The initial Linux release measurement covers the real shared `DashboardApp::show` UI and egui CPU tessellation. Warm graph frames took **6.794 ms median for a 1,000-node input** and **17.587 ms for a 10,000-node input**. The retained 1,000-event activity view took **0.330 ms median**. These measurements establish a local starting point for the Rust UI. They do not establish an improvement over React, a browser frame rate, or idle CPU consumption.

The native benchmark inputs match commit `28383d44bb703edd482757b97b353026c08628de`, tree `fad5955c692a6e2f0c1de2ad022912e49c6f7f95`. The measurements preceded that commit; all recorded native source/build input hashes were subsequently checked against it. The contextual checkout revision in the original environment record predates the UI changes and is not the measured implementation identity.

Sources: [raw samples and results](evidence/dashboard/benchmark-linux-initial.json), [build commands and source/executable hashes](evidence/dashboard/builds-linux-initial.json), [environment and commit-to-input verification](evidence/dashboard/environment-linux-initial.json), [timing build log](evidence/dashboard/timing-build-linux-initial.txt), [allocation build log](evidence/dashboard/allocations-build-linux-initial.txt).

### Initial method

The harness is `crates/stgraph-ui/examples/perf_dashboard.rs`; the orchestrator is `scripts/measure-ui-dashboard.py`. It creates a deterministic model, initializes the production app in headless mode, and invokes the same UI code used by the desktop and browser builds. Every frame runs egui layout/painting and `Context::tessellate` at 1440 × 900 logical pixels with one physical pixel per logical pixel. Query changes are part of the measured frame. Setup and the initial graph layout, network, GPU execution, mesh hashing/destruction, model validation and read-only semantic inspection are outside the measured interval.

Each process warms 32 frames. Each of six configurations runs in two independent timing processes, with 40 measured frames per process, and two independent allocation processes, with eight measured frames per process. The second repetition reverses configuration order. This gives **24 processes, 480 timing frames and 96 allocation frames**. Timing and allocation builds are different executables; profiler overhead is never reported as application timing.

The graph fixture is a deterministic DAG with edges from each node to its next node and the node 17 positions ahead, where present. It contains 1,982 edges for 1,000 nodes and 19,982 edges for 10,000 nodes. The complete graph remains in the model; the viewport and current filter determine the painted subset. Activity contains the maximum retained event count, 1,000, with Unicode payload text. It uses the real paginated view, which displays at most 100 records on a page; it does not render 1,000 expanded records at once.

Each timing configuration has 80 frames. Each changing-filter phase has 20 timing frames and four allocation frames across the two processes. The reported p95 is the nearest-rank observed percentile and is omitted for aggregations with fewer than 20 samples. The small per-phase tail sample and shared host limit precision. The environment was Linux x86_64 on an AMD EPYC 9V74 with nine available logical CPUs; builds finished before the sequential measurement run. The host scheduler and other tenants were not isolated.

### Initial warm steady frames

All times are milliseconds per forced frame. Allocation columns are medians per frame from the separately instrumented process. Median component times need not sum to the median total.

| Workload | Input count | Frame median ms | Frame p95 ms | Layout median ms | Tessellation median ms | Rust requests/frame | Requested bytes/frame |
|---|---:|---:|---:|---:|---:|---:|---:|
| graph_steady | 1,000 | 6.794 | 7.841 | 1.447 | 5.349 | 11,167 | 24,356,976 |
| graph_steady | 10,000 | 17.587 | 19.332 | 8.794 | 8.865 | 13,701 | 31,584,907 |
| activity_steady | 1,000 | 0.330 | 0.418 | 0.295 | 0.034 | 2,473 | 843,101 |

The 16 measured allocation frames in each steady configuration had identical counts and requested-byte totals. The large graph request volume is a concrete optimization target; it is not evidence that the process retained that many new bytes after each frame.

DHAT counts Rust allocation and reallocation requests. Its cumulative requested-byte total includes the requested new size of reallocations. It does not measure RSS, live/peak heap, system allocation traffic after allocator reuse, GPU memory, or JavaScript/Wasm memory. Initial model/cache allocations are outside this warm-frame measurement.

### Initial changing filters

Filters cycle through four fixed queries. The empty-query phase clears the preceding filter, so it includes a filter transition and is distinct from an unchanged steady frame. The mixed-case median is not useful for comparing graph sizes: different queries leave very different subsets on the fixed viewport. The phase results expose that difference.

| Workload | Input count | Query | Frame median ms | Frame p95 ms | Rust requests/frame | Requested bytes/frame |
|---|---:|---|---:|---:|---:|---:|
| graph_filters | 1,000 | `empty` | 7.183 | 9.458 | 11,199 | 24,366,219 |
| graph_filters | 1,000 | `Valve` | 0.752 | 1.025 | 2,971 | 1,854,952 |
| graph_filters | 1,000 | `NoSuchNode` | 0.280 | 0.351 | 2,425 | 347,807 |
| graph_filters | 1,000 | `POU000` | 6.978 | 8.096 | 12,459 | 24,496,170 |
| graph_filters | 10,000 | `empty` | 16.996 | 18.533 | 13,787 | 31,640,230 |
| graph_filters | 10,000 | `Valve` | 2.939 | 3.177 | 19,843 | 2,090,261 |
| graph_filters | 10,000 | `NoSuchNode` | 1.570 | 1.673 | 20,425 | 583,197 |
| graph_filters | 10,000 | `POU000` | 2.546 | 2.765 | 19,591 | 1,460,018 |
| activity_filters | 1,000 | `empty` | 3.560 | 6.322 | 6,254 | 6,157,533 |
| activity_filters | 1,000 | `Valve` | 4.810 | 10.390 | 9,400 | 8,281,463 |
| activity_filters | 1,000 | `NoSuchEvent` | 0.482 | 1.507 | 2,320 | 776,392 |
| activity_filters | 1,000 | `tool_completed` | 5.485 | 6.528 | 10,239 | 9,441,293 |

`Valve` matches every seventh fixture item. `NoSuchNode` and `NoSuchEvent` have no matches. `POU000` matches up to the first 1,000 graph nodes. `tool_completed` matches every third activity item. Graph nodes and edges surviving each query are checked against the fixture, and the activity check confirms that the real painted label reports the expected number of events.

### Initial correctness and shared limits

Every source-model SHA-256 remained unchanged after rendering. Within each phase, the complete tessellated mesh SHA-256 and geometry counters repeated exactly across all timing frames, allocation frames and independent processes. All 24 processes passed. Failures, timeouts, partial stdout/stderr and collected samples are retained by the runner instead of being replaced by a success summary.

This is native optimized CPU code, even though its UI implementation is shared with WebAssembly. It does not measure Wasm compilation/download, browser execution, browser compositing, desktop OpenGL submission, input-to-display latency, cold graph ingestion, network reconnection, or an end-to-end user workflow. Browser and desktop behavior gates remain separate. No timing pass/fail threshold or React speedup claim is attached to these results.

## Single-implementation reproduction

Build and preserve separate executables before starting the runner. For Linux x64:

```bash
cargo build --release --locked --target x86_64-unknown-linux-gnu -p stgraph-ui --example perf_dashboard
cp target/x86_64-unknown-linux-gnu/release/examples/perf_dashboard artifacts/perf-dashboard-timing
cargo build --release --locked --target x86_64-unknown-linux-gnu -p stgraph-ui --example perf_dashboard --features allocation-metrics
cp target/x86_64-unknown-linux-gnu/release/examples/perf_dashboard artifacts/perf-dashboard-allocations
python scripts/measure-ui-dashboard.py --binary artifacts/perf-dashboard-timing --allocation-binary artifacts/perf-dashboard-allocations --evidence artifacts/ui-dashboard-benchmark.json
```

The example uses the normal allocator unless its explicit benchmark feature is enabled. No profiler allocator is installed in the production dashboard binary. On Windows, use the native `x86_64-pc-windows-msvc` target and `.exe` suffix. CI builds both modes on Windows and Linux, records a smaller 1,000-node/1,000-event workload, and retains the complete raw evidence. A queued workflow is not evidence of a passed Windows run.
