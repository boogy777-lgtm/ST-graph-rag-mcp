# Force graph: native performance observations

The force graph is an intentional desktop visual redesign under `D-DASHBOARD-FORCE`, not a geometry-equivalent optimization. In this Linux run, the settled 1,000-node frame median changed from **10.211 to 1.848 ms**, while the 10,000-node median **increased from 13.982 to 18.652 ms (+33.40%)**. Warm allocation traffic fell for both steady workloads, but increased in two large-graph filter phases. There is no universal timing or allocation non-regression claim.

All **32 processes, 640 ordinary timing frames and 128 separately instrumented allocation frames** passed the semantic and exact within-implementation determinism checks. This success status does not mean that performance improved. [Raw observations](evidence/force-graph-performance/accepted-observations.json), [independently derived phase statistics](evidence/force-graph-performance/analysis.json), [exact stdout/stderr](evidence/force-graph-performance/accepted-raw-streams.json), and [build provenance](evidence/force-graph-performance/build-provenance.json) retain the measurements.

## Scope and method

The immutable baseline is the accepted Rust UI at [`4b32cdf4b23fac5f4607b92d9da5488ccc158291`](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/commit/4b32cdf4b23fac5f4607b92d9da5488ccc158291), including its existing rectangular renderer optimizations and unchanged benchmark harness. The candidate is the new Rust force renderer integrated with main PR #13. The main merge did not alter the compiled UI/Cargo inputs. Local contextual merge revisions in the provenance are not remote commit identities; the exact candidate source manifest identifies the measured code. Historical dashboard measurements remain unchanged in [PERFORMANCE-DASHBOARD.md](PERFORMANCE-DASHBOARD.md).

The headless harness calls production `DashboardApp::show` and egui CPU tessellation at 1440 × 900 logical pixels, pixel density 1. Query changes are measured. Network, GPU submission, output hashing/destruction, semantic inspection, initial graph construction, physics settling and warmup are excluded from frame timing. Physics is asserted inactive for each sampled graph frame. This measures forced warm rendering, not idle redraws, desktop/browser FPS, input latency or startup latency.

Two AB/BA process pairs cover `graph_steady` and `graph_filters` at 1,000 and 10,000 nodes. The second repetition also reverses configuration order. Each process warms 32 frames; each timing process measures 40 frames, each allocation process eight. A steady row therefore contains 80 timing and 16 allocation frames per implementation; each filter phase contains 20 timing and four allocation frames. p95 uses the nearest observed rank and is reported only with at least 20 frames. No outliers were discarded.

Builds used rustc 1.100.1, the unchanged lockfile, release ThinLTO, one codegen unit and stripped symbols. Timing and DHAT allocation binaries are distinct; all four final executable SHA-256 values differ. An isolated release target reused third-party dependencies, with the UI package cleaned before candidate compilation. Each completed binary was copied before the next build. Source manifests were checked again against the live candidate after both final builds. The [environment](evidence/force-graph-performance/environment.json) was Linux x86_64 on an Intel Xeon Platinum 8573C with nine available logical CPUs. Our compiler/test processes finished before the sequential measurements; host scheduling, frequency and other tenants were not controlled.

## Settled steady frames

Times are milliseconds per forced frame. Allocation counts include allocation/reallocation requests; byte totals are cumulative requested bytes, including the full new size of reallocations. They are not RSS, retained capacity or live/peak memory.

| Nodes | Baseline median ms | Force median ms | Median change | Baseline p95 ms | Force p95 ms | Requests/frame baseline → force | Requested bytes/frame baseline → force |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1,000 | 10.211 | 1.848 | -81.90% | 13.259 | 2.372 | 6,375 → 322 | 24,237,394 → 2,744,647 |
| 10,000 | 13.982 | 18.652 | +33.40% | 25.964 | 25.854 | 7,825 → 328 | 24,729,778 → 20,221,759 |

The 10,000-node median increase appears in both process pairs: **+29.20% and +40.11%**. Median UI layout/painting changed from 4.097 to 11.320 ms, while tessellation changed from 9.683 to 7.321 ms. Component medians need not sum to the total median. This is a material CPU tradeoff for the new visual contract. The changed circle/link work and viewport presentation are possible contributors, but no CPU profile was collected to assign a cause.

Tail measurements are noisy: the 10,000-node steady maxima were 117.443 ms baseline and 74.971 ms candidate. Two process pairs on a shared host do not establish a portable speedup or a precise small timing effect.

## Filter transitions

The empty-query phase clears the preceding filter; it includes that transition and differs from an unchanged steady frame. The raw report retains all p95 values, both per-process phase medians, component times and allocation totals.

| Input nodes | Query | Baseline median ms | Force median ms | Median change | Requests/frame baseline → force | Requested bytes/frame baseline → force |
|---:|---|---:|---:|---:|---:|---:|
| 1,000 | `empty` | 10.723 | 2.152 | -79.93% | 6,407 → 354 | 24,246,637 → 2,753,890 |
| 1,000 | `Valve` | 1.080 | 0.522 | -51.63% | 2,289 → 2,285 | 1,837,082 → 468,111 |
| 1,000 | `NoSuchNode` | 0.410 | 0.283 | -30.93% | 2,425 → 2,425 | 347,807 → 347,807 |
| 1,000 | `POU000` | 10.462 | 2.123 | -79.71% | 7,667 → 1,639 | 24,376,588 → 2,891,049 |
| 10,000 | `empty` | 16.262 | 18.912 | +16.29% | 7,911 → 414 | 24,785,101 → 20,277,082 |
| 10,000 | `Valve` | 3.153 | 2.451 | -22.27% | 19,003 → 19,005 | 2,068,246 → 1,206,539 |
| 10,000 | `NoSuchNode` | 2.354 | 0.916 | -61.06% | 20,425 → 20,425 | 583,197 → 583,197 |
| 10,000 | `POU000` | 2.779 | 2.654 | -4.51% | 19,591 → 19,638 | 698,930 → 2,368,559 |

At 10,000 nodes, `POU000` increases allocation requests by **47 (+0.24%)** and requested bytes by **1,669,629 (+238.88%)** per frame. `Valve` increases requests by **2 (+0.01%)**, while requesting fewer bytes. These are recorded regressions, not an allocation-gate pass. All measured allocation values for a particular implementation/workload/phase were identical across repeated samples. The no-match allocation metrics are unchanged.

The large empty-filter phase also has a CPU median regression (+16.29%). Other median changes must be read with their tails: for example, the 10,000-node `Valve` median is lower, but its observed p95 rises from 3.556 to 4.345 ms. The raw samples and phase summaries retain these mixed outcomes.

## Same semantic graph, different rendered work

The fixture constructor is byte-identical across implementations, SHA-256 `7ad657fd42542a257661ff883967d4e79012541d3af5e054f96da66f11a97d90`. Edges connect each node to its next node and the node 17 positions ahead. `Valve` matches every seventh node; `POU000` matches the first 1,000; `NoSuchNode` matches none. IDs, graph contents and per-phase node/edge counts agree.

The following counts come directly from the measured outputs. “Nodes/edges” are the graph view's filter-visible semantic counts, not a census of centers inside the viewport. “Visible triangles” includes the dashboard shell and counts triangles whose bounding boxes intersect their clip rectangles; it is conservative and does not measure exact covered pixels.

| Input nodes | Phase | Nodes, both | Edges, both | Visible triangles baseline | Visible triangles force |
|---:|---|---:|---:|---:|---:|
| 1,000 | steady | 1,000 | 1,982 | 245,275 | 24,279 |
| 1,000 | `empty` | 1,000 | 1,982 | 245,275 | 24,279 |
| 1,000 | `Valve` | 143 | 0 | 16,427 | 2,921 |
| 1,000 | `NoSuchNode` | 0 | 0 | 2,005 | 2,005 |
| 1,000 | `POU000` | 1,000 | 1,982 | 245,391 | 24,395 |
| 10,000 | steady | 10,000 | 19,982 | 299,973 | 213,874 |
| 10,000 | `empty` | 10,000 | 19,982 | 299,973 | 213,874 |
| 10,000 | `Valve` | 1,429 | 0 | 19,499 | 5,457 |
| 10,000 | `NoSuchNode` | 0 | 0 | 2,007 | 2,007 |
| 10,000 | `POU000` | 1,000 | 1,982 | 2,527 | 22,235 |

The 10,000-node `POU000` phase has 22,235 visible triangles in the force view versus 2,527 in the layered view, despite identical semantic counts. This demonstrates that the two presentations do different visible work and is consistent with the larger requested-byte total; without allocation profiling by call site it does not prove which allocation caused the increase. In the full steady view, the force renderer has fewer visible triangles yet higher CPU time, so triangle counts alone do not explain frame cost.

Within each implementation, complete mesh digests (clip/texture/position/UV/color/index data), conservative visible-triangle digests, model digests and semantic counts match across every repeated phase, independent process and timing/allocation executable. Source models also remain unchanged during rendering. Across implementations, mesh equality is intentionally not claimed. The serialized whole-model digest also differs because the candidate adds `Resource.scope_revision` metadata; the unchanged fixture constructor and exact semantic counts are checked separately. Neither the existing `scripts/measure-ui-dashboard.py` comparator nor its equality guards were weakened. Its geometry-equivalent optimization comparison is not applicable to this registered visual change.

## Bounded settling and rejected setup

Before measuring, the candidate advances the real production graph until it reports inactive, with a 600-frame setup limit that fails rather than silently proceeding. All 16 candidate processes settled: 1,000 nodes used **74–82 frames**; 10,000 nodes used **300 frames**. This demonstrates completion for these fixtures, not a wall-clock bound for arbitrary graphs. The recorded process elapsed seconds include construction, settling, warmup, sample hashing and checks; they are not settling-only or frame-latency measurements.

The first attempt was correctly rejected at process **25 of 32**. In the repeated 1,000-node filter case, phases 1–3 had different mesh digests despite identical geometry counters and model/semantic counts; even the zero-node phase differed. The [failed corpus](evidence/force-graph-performance/rejected-adaptive-observations.json), [exact raw streams](evidence/force-graph-performance/rejected-adaptive-raw-streams.json), [old harness](evidence/force-graph-performance/perf_dashboard-rejected-adaptive.rs), [old build provenance](evidence/force-graph-performance/rejected-adaptive-build-provenance.json), and [field-level comparison](evidence/force-graph-performance/rejected-adaptive-analysis.json) are retained. Those samples are excluded from the accepted summaries.

Intermediate adaptive settling can visit different zoom-label histories, potentially changing later glyph UVs through egui font-atlas history. This was the working hypothesis; no UV-level trace was collected. The measured harness now moves the unchanged settled app state and model into a new headless egui `Context`, then performs the ordinary warmup. This removes intermediate renderer history without changing physics positions, the model or any equality check. Activity retains its existing context path, and the baseline harness is unchanged. Headless `FullOutput` texture deltas are explicitly discarded after timing capture, which makes the same test valid in debug builds.

The targeted example tests passed **2/2**, including preservation of settled positions/model across the new context and all four filter phases; [captured output](evidence/force-graph-performance/harness-unit.log) is retained. The final 32-process run then passed every original within-implementation geometry check. This supports the setup correction without turning the font-atlas hypothesis into a proven low-level diagnosis.

## Reproduction and limits

The [evidence index](evidence/force-graph-performance/README.md) contains exact source manifests, four binary hashes, commands, build logs, the measured baseline/candidate examples, the unchanged-validator identity, and the runner. Create a detached baseline checkout at the pinned revision and use the published candidate source matching the recorded manifest. Build separate normal/allocation release examples as recorded; when sharing a target directory, clean only `stgraph-ui` artifacts before changing implementation. Preserve each executable before the next build, then run:

```bash
python docs/evidence/force-graph-performance/run_observations.py \
  --repo . \
  --baseline-dir ../stgraph-perf-baseline \
  --candidate-dir . \
  --binary-dir ../force-perf-binaries \
  --output ../force-perf-results
```

The binary directory must contain `baseline-timing`, `baseline-allocations`, `candidate-timing` and `candidate-allocations`. All raw stdout/stderr streams are archived as exact UTF-8 strings keyed by their original filenames and accompanied by byte counts and SHA-256; they can be reconstructed without altering bytes. Browser/Wasm behavior, GPU rendering, Windows performance, initial layout cost and idle CPU usage require their own evidence. The graph behavior checks are documented separately in [GRAPH-VALIDATION.md](GRAPH-VALIDATION.md).
