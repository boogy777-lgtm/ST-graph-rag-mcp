# Graph layout engine

The dashboard uses the two-dimensional Rust force-directed layout from
[Speed Graph](https://github.com/jrayas/speed-graph), an open-source Obsidian
graph plugin. The imported source is pinned to commit
[`b2f65d03fd71097fb878bee6b7efc58ce8e876e8`](https://github.com/jrayas/speed-graph/tree/b2f65d03fd71097fb878bee6b7efc58ce8e876e8).
It is a source adaptation of that implementation, not a reconstruction of
Obsidian's proprietary graph code.

## Source and licence

| Local file, under `crates/stgraph-ui/src/force_layout/` | Upstream file at the pinned revision |
| --- | --- |
| `mod.rs` | [`core/src/layout/mod.rs`](https://github.com/jrayas/speed-graph/blob/b2f65d03fd71097fb878bee6b7efc58ce8e876e8/core/src/layout/mod.rs) |
| `barnes_hut.rs` | [`core/src/barnes_hut/mod.rs`](https://github.com/jrayas/speed-graph/blob/b2f65d03fd71097fb878bee6b7efc58ce8e876e8/core/src/barnes_hut/mod.rs) |
| `rng.rs` | [`core/src/layout/rng.rs`](https://github.com/jrayas/speed-graph/blob/b2f65d03fd71097fb878bee6b7efc58ce8e876e8/core/src/layout/rng.rs) |
| `LICENSE` | [`LICENSE`](https://github.com/jrayas/speed-graph/blob/b2f65d03fd71097fb878bee6b7efc58ce8e876e8/LICENSE) |

The imported code is licensed under **0BSD**, copyright 2026 Anthirayas. Its
complete original notice is retained next to the source. The rest of ST Graph
RAG keeps its existing licence.

## Preserved algorithm

The original seeded phyllotaxis initialization, splitmix64 generator, link
springs with degree-dependent bias, Barnes–Hut quadtree repulsion, gravity,
centre shift, velocity decay and alpha cooling are retained. The source also
retains fixed-node dragging and warm starts from previous coordinates.
Coordinates are free in both axes; node type, edge direction and traversal
depth do not assign rows or columns.

The quadtree uses reusable flat arrays and a fixed maximum subdivision depth
of 48. Graph state, edges and tree storage grow as **O(N + E)** for N nodes
and E edges. Approximate repulsion usually avoids scanning every pair, but
pathological coincident distributions can still require quadratic work. This
document makes no FPS or maximum graph-size guarantee.

## Changes for the shared Rust dashboard

1. Removed `wasm-bindgen` exports and the JavaScript/worker bridge. The module
   depends only on the Rust standard library and compiles inside the existing
   native and browser-WASM `egui/eframe` application. It introduces no second
   WebAssembly module, JavaScript layout library or backend subprocess.
2. Removed optional shape forces, region/anchor data, the three-dimensional
   engine and octree, and unused exported metadata getters. These are unrelated
   to the ordinary two-dimensional force layout. The selected force equations
   and their execution order remain unchanged.
3. Replaced the allocating `positions() -> Vec<f32>` export with a borrowed
   iterator of `(f32, f32)` pairs. Reading coordinates each frame does not
   allocate a new coordinate buffer. Internal calculations retain `f64`.
4. Added validation at the layout boundary. Warm starts ignore non-finite
   coordinate pairs. Drag positions must be representable as finite `f32`
   coordinates. Invalid node indices are ignored. Reheating ignores
   non-finite values and clamps finite alpha to `[0, 1]`.
   An accepted `fix_node` immediately updates both coordinates and clears that
   node's velocity, as well as fixing its target. This preserves a drag made
   while simulation is paused when the pointer is released before another tick.
5. Parameter updates are atomic: non-finite forces and invalid ranges leave
   the previous configuration intact. Centre, link, velocity-decay and gravity
   strengths use `[0, 1]`; distance and theta are nonnegative. Repulsion range
   is positive, with positive infinity supported for an unlimited range.
6. Kept the upstream quadtree tests, including comparison against exact
   pairwise forces, and added integration regressions for a vertical warm
   start, truly coincident nodes, empty/single/isolated graphs, invalid edges,
   pin/release through cooling, non-finite boundary inputs, seed reproducibility
   and link distance.

## Runtime contract

`Layout::new(node_count, edges, seed)` accepts flat source/target index pairs.
Self-links, out-of-range endpoints and an incomplete final pair are ignored.
The application maintains the mapping between graph entity IDs and these
indices. `set_positions` supplies warm-start coordinates in the same order.

The application advances a bounded number of `tick` steps while the layout is
active and requests another repaint only while settling or interacting.
`is_cooled()` reports when additional ticks leave positions unchanged. Pan and
zoom transform rendering coordinates and do not reset physics. Dragging uses
`fix_node`, `reheat` and `release_node`; the renderer reads positions through
the borrowed iterator. Selection and directed relationship information remain
application responsibilities.

The upstream defaults have zero gravity. The Obsidian plugin's ordinary UI
uses parameters equivalent to `set_params(1, -30, 1, 30, 0.9, 0.4, 0.2,
Infinity)`, as documented by its
[`toLayoutParams`](https://github.com/jrayas/speed-graph/blob/b2f65d03fd71097fb878bee6b7efc58ce8e876e8/src/settings/settings.ts).
The dashboard can tune spacing for its own node sizes without replacing the
imported engine.

## Verification

The layout and shared UI regressions run with
`cargo test -p stgraph-ui --lib --locked`. Native and WASM lint/build checks use
the repository's existing UI commands. A passing layout test establishes
coordinate and interaction properties; it does not substitute for inspecting
the rendered desktop canvas or running the browser interaction suite.

[Validation and screenshots](GRAPH-VALIDATION.md) record the executed checks.
[CPU/allocation measurements](GRAPH-PERFORMANCE.md) compare the changed visual
contract with the accepted previous renderer and retain the raw evidence.
