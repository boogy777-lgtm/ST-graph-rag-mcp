# Force-directed graph: implementation and verification

The shared Rust dashboard replaces depth/row placement with the two-dimensional
Rust layout from [Speed Graph](GRAPH-ENGINE.md). The source adaptation runs in
both the native desktop client and the existing browser WASM application.

## Integration baseline

The Rust UI changes extend PR #11 and include current `main` commit
[`327bdddfceb9ec654870f24f691639e3d6e26152`](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/commit/327bdddfceb9ec654870f24f691639e3d6e26152),
the merge of [PR #13](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/pull/13).
Its indexing, storage, LSP and core sources remain byte-for-byte identical to
that `main`. The merge did not change the UI sources, dependency locks or
compiler configuration used for the browser checks.

## Resulting behaviour

- Entities occupy both axes regardless of POU type or relationship depth.
- Circle size reflects connection count; colours retain the POU type legend.
- Straight links and self-loop arcs retain the original graph relationships.
  Selection/hover highlight neighbours and show directions; the inspector keeps
  all incoming/outgoing relations, including reciprocal and parallel relations.
- Nodes can be dragged while physics is running or paused. Background drag pans;
  wheel zoom preserves the point under the pointer. Fit and Reset remain explicit.
- Initial fitting stops after manual interaction. After cooling, the graph stops
  requesting animation frames. Unchanged refresh does not restart the engine.
- Workspace/endpoint scope changes discard old coordinates, pins and selection,
  including changes while another screen is open. Same-workspace stale snapshots
  remain usable through transient connection failures.
- Low-zoom labels show the selected/hovered entity; zooming in reveals other
  names. This prevents a selected cluster from becoming a stack of labels.

The full graph drives physics while filters control visibility. Stable ID/index
mapping and a deterministic seed preserve existing positions on data refresh.
The UI runs at most eight fixed physics steps per frame, checking a 4 ms budget
between steps. A single step is not preemptible, so this is not a hard latency
or frame-rate guarantee. The view owns the engine, camera and indexing buffers.
Their logical contents follow the current snapshot; reusable buffers may retain
capacity from the largest snapshot seen by that view. A scope reset drops the
physics engine and clears the logical graph/selection state.

## Executed local checks

[Machine-readable results and logs](evidence/force-graph/validation-linux.json)
record the commands and limits. The pinned Rust version is 1.100.1.

| Check | Result |
| --- | --- |
| Combined Rust workspace, including current main / PR #13 | 288 passed, 0 failed, 5 explicitly ignored real-Trust tests |
| Shared UI unit tests (included in the workspace total) | 69 passed |
| Benchmark geometry-digest and fresh-context state-preservation tests | 2 passed |
| Workspace / all-target Clippy | Passed with `-D warnings` |
| Native UI and WASM UI Clippy | Passed with `-D warnings` |
| Locked release WASM build and asset provenance | Passed |
| Formatting and diff whitespace | Passed |
| Chromium fixture suite | 24 distinct cases passed; the nine affected graph cases were rechecked after label refinement |
| TypeScript and Biome for browser acceptance tooling | Passed |
| Paired native performance corpus | 32 processes passed semantic/determinism checks; measured CPU/allocation regressions are recorded separately |

[Browser evidence](evidence/force-graph/browser-validation.json) records the
actual commands, versions, the corrected test-only pan-threshold assertion and
final screenshots. Tests use actual pointer/keyboard input; the inspection API
is read-only. Coverage includes 320, 768 and 1440 px, dark/light themes, two-axis
isolated and cyclic graphs, drag without camera movement, zoom, fit, refresh,
selection, pause/resume, cooling and idle sleep.

The screenshots are actual Chromium captures at 1440 × 960 using 60 synthetic
PLC entities and 79 relationships:

| Overview | Selected program |
| --- | --- |
| [![Force graph overview](images/dashboard/force-graph-1440-dark.png)](images/dashboard/force-graph-1440-dark.png) | [![Program selection and relationships](images/dashboard/force-graph-1440-selected-dark.png)](images/dashboard/force-graph-1440-selected-dark.png) |

## Limits and historical evidence

The browser run uses synthetic HTTP/WebSocket fixtures and Linux Chromium with
SwiftShader. Native Windows display/packaging and the five tests requiring the
separately built pinned Trust LSP were not run locally. Their existing CI gates
remain intact. Earlier PR #11 CI/package evidence describes its earlier source
revision and is not relabelled as evidence for this change.

The earlier [dashboard performance report](PERFORMANCE-DASHBOARD.md) describes
the former rectangular renderer. Its timings and exact cross-renderer geometry
comparison do not apply to the changed circle/force rendering contract. The
current [force-graph benchmark](GRAPH-PERFORMANCE.md) settles the unfiltered
simulation, transfers its unchanged state/model to a fresh rendering context
before warm frames, checks that it remains cooled, and retains exact
within-implementation mesh equality. The fresh context excludes the variable
font-atlas history of intermediate settling frames; the rejected run and
corrective harness change are retained in the performance evidence. This final
benchmark-only change passed its two tests and native all-target UI Clippy;
production UI inputs remained unchanged from the workspace/browser checks.
Performance of active settling and end-to-end browser/GPU presentation must be
assessed separately from steady CPU rendering.
