# ST Graph dashboard

The dashboard is a shared Rust `egui/eframe` application in [`crates/stgraph-ui`](../../crates/stgraph-ui). It runs as a native desktop window or as WebAssembly in a browser canvas, using the `glow` OpenGL/WebGL renderer. This is the same architectural approach used by OpenECraft. Both variants use the running ST Graph server's HTTP API and telemetry WebSocket; workspace indexing, SQLite and Trust remain in the server.

## Open the dashboard

Start the MCP server through your configured MCP client. For the browser, open the `Telemetry UI available at:` URL. The server selects the first free loopback port from **61131–61200**. Its working directory contains `.code-graph-rag/ui.port` and `ui.url.txt`, unless a custom discovery path is configured.

For desktop, run the sibling executable:

```sh
stgraph-dashboard --server http://127.0.0.1:61131
stgraph-dashboard --port-file /path/to/workspace/.code-graph-rag/ui.port
```

On Windows the executable is `stgraph-dashboard.exe`. With no arguments it uses the local discovery file, then the default port. Keep the MCP server running. Starting the MCP server does not open a window. The desktop client is a client of the existing workspace service, so there is one coordinator and one database owner for mutations from either interface.

| Screen | Functions |
| --- | --- |
| Activity | Correlated tool calls, argument/error search, raw event kinds and payloads, paused snapshots, older pages and newest-first JSON export. |
| Code graph | Obsidian-style force-directed graph, name/ID and POU-type filters, graph/list views, pan, zoom, fit, node dragging, pause/resume, incoming/outgoing relations, selection and ID copy. |
| Workspace | Statistics, index progress and file errors, incremental sync, full indexing, confirmed clear-and-rebuild, connectivity, incoming-reference ranking and Obsidian export. |
| Connection | WebSocket state, reconnect, independent HTTP probe, endpoint copy, runtime/build identity and last reported workspace. |

Actions are disabled while disconnected or indexing. Rebuild confirmation initially focuses **Keep current graph**; Escape cancels. An individual file failure does not unlock actions while the run is still active. Data views distinguish loading, no workspace, empty data, failure and retained stale data. An empty graph has no connectivity percentage.

Browser routes retain `#radar`, `#graph`, `#analytics` and `#settings`, plus `graphQuery`, `graphType`, `graphView`, `activityView`, `eventQuery` and `eventKinds`. Browser back/forward restores the route and filters. Narrow initial layouts use the entity list; the graph remains selectable. Light/dark preference persists, including the former `st-graph-theme` setting.

## Code graph

The default graph is a free two-dimensional force layout. Nodes repel each other,
links act as springs, and disconnected entities stay near the rest of the graph.
POU type and traversal depth do not assign columns or rows. The layout uses the
Rust source from the open-source Obsidian plugin **Speed Graph**; the existing
egui OpenGL/WebGL renderer draws the circles, links and inspector. See
[engine provenance, licence and adaptation](../../docs/GRAPH-ENGINE.md) and
[verification results](../../docs/GRAPH-VALIDATION.md).

| Action | Result |
| --- | --- |
| Hover a node | Highlight its neighbours and incident links. |
| Click a node | Select the POU and inspect incoming/outgoing relationships; highlighted arrows show direction. |
| Drag a node | Hold it at the pointer while the surrounding graph responds; release it to resume the simulation. |
| Drag the background | Pan the camera. |
| Mouse wheel / Zoom in / Zoom out | Change magnification; wheel zoom keeps the point under the pointer fixed. |
| Fit graph | Frame the currently visible nodes. |
| Pause layout | Freeze the simulation for inspection or manual node arrangement. |
| Resume layout | Continue settling from the current positions. |
| Reset layout | Recreate the deterministic initial layout and fit it while it settles. |

Initial framing follows the settling layout until the first manual camera/node
interaction. Once cooled, physics stops requesting frames. Filters hide entities
without rebuilding their positions; hidden nodes remain in the physical graph so
clearing a filter restores a stable view. Refreshing an unchanged snapshot keeps
the camera, selection and cooled state. Changing workspace or server clears the
previous graph's physical state even if the new project has the same entity IDs.
The inspector retains every recorded directed relationship, including reciprocal
links and self-links; parallel relations share one physical spring.

The desktop graph is the primary interaction surface. Narrow initial layouts
still offer the entity list, and the graph can be selected explicitly.

## Build

From the repository root:

```sh
python scripts/build-ui.py --install-tools
python scripts/build-rust.py
```

The UI builder installs missing pinned tooling only with `--install-tools`; subsequent builds can use `python scripts/build-ui.py`. It builds the Rust library for `wasm32-unknown-unknown`, runs the exact `wasm-bindgen-cli` version from `Cargo.lock`, and publishes generated files to `src/ui/dist/` after validation. `artifacts/ui-build.json` records source hashes, compiler settings and asset hashes. Assets are embedded in the Rust server; no asset directory, Bun or Node is needed on the installed system.

The native client can also be run during development:

```sh
cargo run -p stgraph-ui --bin stgraph-dashboard -- --server http://127.0.0.1:61131
```

`python scripts/serve-ui.py --port 4173` serves a static preview for browser fixture tests. It does not provide a workspace API. For live data, use the embedded dashboard or the native client connected to the running server. Generated `dist/` files must not be edited manually.

## Verification

```sh
cargo test -p stgraph-ui --lib --locked
cargo clippy -p stgraph-ui --all-targets --locked -- -D warnings
cargo clippy -p stgraph-ui --lib --target wasm32-unknown-unknown --locked -- -D warnings
cd src/ui
bun install --frozen-lockfile
bun run typecheck
bunx playwright install chromium
bun run test:e2e
```

Set `STGRAPH_TEST_BINARY` and `STGRAPH_REAL_TRUST_LSP` to test the actual embedded UI with a temporary workspace indexed by the pinned Trust analyzer. `PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH` can select an existing Chromium installation. Reports and real screenshots are written to the Playwright output directory.

Browser tests operate the rendered canvas using pointer and keyboard events. The read-only `window.stgraph.inspect()` interface enables observation of actual egui widget rectangles, focus, painted text and application state. It has no action or state-injection methods. Inspection is disabled during ordinary use and enabled by the first inspection call or `?inspect=1`. Tests cover routing, theme persistence, graph interaction, pause/export, failure states, rebuild confirmation, progress locking, responsive rendering and the real Rust backend. The headless Rust tests additionally drive actual egui input through the same view functions.

The [shared-frame benchmark](../../docs/PERFORMANCE-DASHBOARD.md) records UI construction, CPU tessellation and allocation work, excluding GPU presentation, network, startup and browser memory. The [UI migration report](../../docs/UI-RUST-MIGRATION.md) describes the functional contracts. Backend performance checks remain independent.

## Browser and accessibility boundaries

The interface is rendered into a canvas. Browser-native DOM controls, native page text search and the old React/Radix accessibility tree are no longer the UI model. Keyboard focus, activation, escape/cancel behavior and explicit egui widget labels are covered by tests. Native builds enable AccessKit. The Connection screen exposes egui's browser screen-reader announcements; these need manual testing with the intended browser and assistive technology. Automated canvas interaction and screenshots are not WCAG certification, and the former DOM axe result is not claimed for this implementation.

Browser JSON export uses a download; desktop export uses a native save dialog. Browser clients do not access arbitrary filesystem paths or launch Trust. Obsidian publication is performed by the server in its active workspace. No cancellation endpoint has been added to the existing HTTP API; run cancellation remains available through the existing MCP batch controls.

## Code map

| Rust module | Responsibility |
| --- | --- |
| `app.rs` | Shared shell, navigation, preferences, routing and actions. |
| `model.rs` | Typed wire validation, bounded telemetry, replay, stream reset, tool and indexing reducers, resource status. |
| `transport.rs` | HTTP/WebSocket lifecycle, limits, deadlines, reconnect, snapshot refresh and action acknowledgement. |
| `graph.rs` | Graph identity mapping, physics lifecycle, filtering, circle/link rendering, camera, entity list and relationship inspector. |
| `force_layout/` | Vendored, source-pinned Speed Graph 2D Rust physics and Barnes–Hut quadtree. |
| `views.rs` | Activity, workspace and connection panels. |
| `platform.rs`, `web.rs`, `main.rs` | Platform I/O and native/WASM entrypoints. |
| `inspect.rs` | Opt-in read-only observation of real rendered widgets and text. |

## Screenshots

### Force-directed code graph

These are actual Chromium captures of the shared Rust/WASM dashboard at
1440 × 960 using a synthetic PLC fixture with 60 entities and 79 relationships.
The graph has four linked groups and disconnected utility functions. The images
show the settled layout; labels appear when zoomed in or when a node is selected.

| Dark theme | Light theme |
| --- | --- |
| [![Force-directed graph in dark theme](../../docs/images/dashboard/force-graph-1440-dark.png)](../../docs/images/dashboard/force-graph-1440-dark.png) | [![Force-directed graph in light theme](../../docs/images/dashboard/force-graph-1440-light.png)](../../docs/images/dashboard/force-graph-1440-light.png) |


Selecting a program keeps the overview while highlighting its neighbours and
showing the original directed relationships in the inspector:

![Selected program and relationship inspector](../../docs/images/dashboard/force-graph-1440-selected-dark.png)

The old React screenshots in `docs/images/dashboard/` describe the historical interface. New validation captures are produced by the Rust UI browser suite and identified by the corresponding [CI run](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/workflows/ci.yml). The `dashboard-wasm-browser` artifact contains all four screens in dark/light themes and at 320, 768 and 1440 pixel widths, together with failure traces when a check fails.
