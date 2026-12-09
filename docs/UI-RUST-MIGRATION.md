# Shared Rust dashboard

## Decision and scope

The dashboard follows the OpenECraft architecture chosen by the user: one `egui/eframe` application, native desktop and browser/WASM entrypoints, and `glow` rendering with OpenGL/WebGL. The reference is [OpenECraft's pinned editor manifest](https://github.com/nilres/OpenECraft/blob/8f38e46cbfcd6017570c0d4a3fcd4646e506dd68/openecraft/Cargo.toml) and its [two entrypoints](https://github.com/nilres/OpenECraft/blob/8f38e46cbfcd6017570c0d4a3fcd4646e506dd68/openecraft/src/main.rs). ST Graph has its own UI, data model and network lifecycle; no OpenECraft source was copied. The graph layout now adapts the pinned Rust engine from [Speed Graph](GRAPH-ENGINE.md), retaining its 0BSD notice.

`stgraph-ui` is a client of the existing Rust service. The browser library is compiled to WebAssembly, processed by pinned wasm-bindgen, embedded in `st-graph-rag-mcp`, and served with `application/wasm`. `stgraph-dashboard` launches the same `DashboardApp` in a native window and uses HTTP/WebSocket to connect to a running service. Neither client opens a database or starts Trust. MCP startup remains headless. The existing public MCP, HTTP action, graph and telemetry schemas are preserved.

The React/Vite production frontend, React Flow, Radix, Recharts and Zustand dependencies are removed. JavaScript remains only as generated wasm-bindgen/browser startup glue and test tooling. The browser still requires JavaScript, WASM and WebGL; Rust/WASM does not remove those browser requirements.

## Functional mapping

| Existing behavior | Rust implementation | Verification boundary |
| --- | --- | --- |
| Activity routing and tool correlation | Shared shell plus typed event reducer; ID/name/argument/error search | Reducer and actual browser interaction tests |
| Raw event search/kinds/pause/pagination | Bounded retained buffer, stable paused copy, newest-first pages | Rust input-driven view tests and browser tests |
| Export retained matching events | Exact JSON payload order, browser Blob download, desktop native save dialog | Serialization tests and browser downloaded-file comparison |
| Graph/list, query/type filtering | Cached node/edge indices and seeded force layout; filters preserve physics | Layout/filter tests and browser filters |
| Pan/zoom/fit/drag/select/pause | Same egui canvas on both platforms; clipped hit regions; relation inspector | Geometry tests and actual browser pointer input |
| Selection and dragged positions survive refresh | Stable entity IDs, resource revision tracking, refresh reconciliation | Regression tests and browser refresh |
| No workspace/empty/loading/error/stale | Explicit resource states; stale snapshots retained after transient failure | Model and browser failure fixtures |
| Incremental/full/wipe/export | Existing HTTP action endpoints; explicit cancel-first wipe modal | Browser request assertions and real native-server fixture |
| Progress and file errors | Typed run transitions; busy until terminal run event | Reducer and browser telemetry transition tests |
| Connectivity and hotspots | Actual node/isolated counts and incoming-reference ranking; no percentage for empty index | Browser empty and populated fixtures |
| WebSocket replay/reconnect | Stream identity, validation, deduplication, reset/gap handling, bounded queues and backoff | Model/transport regression tests and reconnect fixtures |
| Theme and URL state | Shared preferences, legacy browser theme key, same hash/query keys | Browser reload/back/forward tests |
| Native desktop | Same app/view functions through eframe; explicit endpoint/discovery CLI | Native compilation, shared input-driven UI tests and isolated CLI/package checks |

The existing HTTP dashboard has no batch-abort route. This migration does not invent one. Batch cancellation remains available through the existing MCP controls. Graph nodes expose the facts supplied by the existing snapshot API; full source fetching is not fabricated in the client.

## Resource and lifecycle design

Telemetry retains at most 1,000 events and 4 MiB of raw event payloads. Application receive queues have both message-count and byte budgets; rendering drains a bounded amount of work. Unknown event kinds remain inspectable, malformed envelopes are rejected, and reconnect never treats an old stream's event ID as belonging to a new stream. Partial telemetry causes a snapshot refresh and an explicit gap notice.

HTTP resources have explicit deadlines and bounded response bodies. Graph snapshots allow a larger body than health/progress responses. Superseded responses cannot overwrite a newer resource generation. Native workers and connection attempts are bounded. Native HTTP uses nonblocking TCP reads/writes underneath ureq HTTP, CONNECT and Rustls; a `WouldBlock` wait checks cancellation and the original deadline at intervals of at most 10 ms, subject to OS scheduling. Partial writes retain their offset, so a retry does not repeat a POST body. Cancellation also shuts down the agent connection. OS DNS lookup cannot be forcibly interrupted, and an in-progress TCP connect remains bounded by its separate timeout rather than the I/O polling interval. The browser adapter owns WebSocket handlers and closes/removes them on disposal; fetch uses AbortController. The application message limit applies after a browser WebSocket has assembled a message, so it is not presented as a bound on the browser engine's internal buffers.

Graph indices, type counts and adjacency are recomputed when snapshot data changes, rather than by hashing the whole graph on each frame. Layout coordinates are retained by stable entity ID; an identical refresh does not restart cooled physics. Labels are painted inside the visible canvas according to zoom/hover/selection. Edges whose conservative line/loop bounds do not intersect the canvas are omitted before tessellation. Formatted node types and lazily created tooltip text are cached until the snapshot revision changes. These caches trade retained memory for fewer repeated allocations; frame allocation counters are not a measure of resident heap. Event and entity lists are bounded/paginated. The graph requests animation frames while settling and stops after cooling; it checks a 4 ms simulation budget between at most eight fixed steps per frame, without a hard bound on one step. The idle application otherwise requests repaint for input, network results or the next relevant deadline. Opt-in inspection allocates a trace of actual widgets, their clipped hit rectangles and painted text only when requested.

## Intentional presentation changes

`D-DASHBOARD-CANVAS` in the [target contract](RUST-R1-TARGET-CONTRACT.md) records the switch from HTML controls to a canvas. Egui supplies the focus and modal behavior; it does not reproduce the former DOM accessibility tree. Native AccessKit is enabled. Browser screen-reader announcements are available as an explicit preference, with manual browser/assistive-technology validation still required. Former React axe results are historical evidence and are not reused as a claim about this UI.

`D-DASHBOARD-FORCE` records the later change from depth/row rectangles to a free
two-dimensional graph with circular nodes. The directed data and relationship
inspector remain authoritative. [Implementation and browser evidence](GRAPH-VALIDATION.md)
cover the new visual and interaction contract; the old renderer's mesh is not
an expected output for this deliberate presentation change.

Event timestamps use explicit UTC date/time identically in browser and desktop. Browser-native page text search and text selection do not act on every painted label; the application supplies search fields, payload text controls and copy actions. These platform differences are documented instead of being called full DOM parity.

## Build, acceptance and measurements

The Python UI builder hashes all relevant crate source, template, manifest, lockfile, compiler configuration and its own implementation. It publishes only a completed WASM/JS asset set, rejects changed inputs during compilation, and rejects stale assets for `--skip-ui`. Native archives contain the server, pinned Trust and desktop dashboard, with separate dependency checks for the graphical client. The server and Trust system-library allowlists are not broadened for GUI dependencies.

The immutable backend hotpath baseline remains independent: the new UI workspace member is supplied only to make the current workspace/lockfile resolvable, while the baseline's original backend Rust sources remain byte-identical. Backend correctness and allocation gates are retained on Linux and Windows.

The [historical dashboard benchmark](PERFORMANCE-DASHBOARD.md) measures the earlier rectangular renderer. [Force-graph measurements](GRAPH-PERFORMANCE.md) compare the new presentation with the accepted pre-change implementation. Both measure actual shared egui frame construction and CPU tessellation using separate timing and dhat allocation executables, checking fixture hashes, visible counts and repeated mesh output. These measurements exclude startup, active force settling, network, GPU presentation, browser memory and the server's indexing work; they do not establish a speedup over React. The existing backend benchmark remains the evidence for SIMD/extraction/allocation optimizations.

CI includes a focused WASM/browser job for early interaction feedback and the complete Linux/Windows product jobs with real Trust, native browser, shutdown/protocol, upgrade, hotpath and extracted-archive gates. Rust tests, Python probe tests, raw benchmark JSON, Playwright traces, screenshots and exact product hashes are retained as separate evidence. A queued or failed job is not considered acceptance.
