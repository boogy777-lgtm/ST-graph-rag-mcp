# ST Graph dashboard

The dashboard is a React application built with Vite and Tailwind CSS. It is embedded in the MCP executable and served by the same local process as its HTTP API and telemetry WebSocket.

## Open the running dashboard

Start the MCP server through your configured MCP client, then open the URL printed as `Telemetry UI available at:`. By default, the server selects the first available port from **61131–61200** on `127.0.0.1`.

The selected port is also written to `.code-graph-rag/ui.port` in the server’s working directory, with a companion `ui.url.txt`. A configured `PORT_FILE` or explicit port-file path changes that location. Keep the MCP process running while using the dashboard.

| Screen | Purpose |
| --- | --- |
| **Activity** | Inspect tool calls and raw events; search, filter, pause the raw-event view and export the retained events. |
| **Code graph** | Search and filter POUs, inspect a selected entity, and explore its recorded relationships. |
| **Workspace** | Review indexed entities/files, connectivity and incoming relationships; sync changed files, re-index, clear and rebuild, or export to Obsidian. |
| **Connection** | Check telemetry state and the HTTP server, copy the endpoint, reconnect, and inspect the last reported workspace. |

Navigation uses URL hashes (`#radar`, `#graph`, `#analytics`, `#settings`). Activity and graph filters are reflected in URL parameters.

Workspace actions apply to the server’s active workspace. A clear-and-rebuild action requires confirmation. While indexing or disconnected, the dashboard disables workspace actions. Connectivity describes recorded graph relationships; it is not a code-quality score. An empty graph is shown explicitly.

## Screenshots

All images below are actual Chromium captures from [CI run 47679135363](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47679135363) (PR head `bbd1711`, tested merge `1b72c2b`). They use synthetic PLC test data. PNGs are checked into the repository so the documentation does not depend on expiring artifacts.

### Activity

![Activity: searchable MCP calls and live status](../../docs/images/dashboard/activity-1440-dark.png)

### Code graph

![Code graph: POU nodes, relationships, filters and inspector](../../docs/images/dashboard/code-graph-1440-dark.png)

### Workspace

![Workspace: index statistics, actions and connectivity](../../docs/images/dashboard/workspace-1440-dark.png)

### Connection

![Connection: WebSocket status, server probe and workspace context](../../docs/images/dashboard/connection-1440-dark.png)

### Light theme

| Activity | Workspace |
| --- | --- |
| [![Activity in light theme](../../docs/images/dashboard/activity-1440-light.png)](../../docs/images/dashboard/activity-1440-light.png) | [![Workspace in light theme](../../docs/images/dashboard/workspace-1440-light.png)](../../docs/images/dashboard/workspace-1440-light.png) |

### Responsive layouts

<table>
  <tr>
    <th>320 px — entity list</th>
    <th>768 px — compact navigation</th>
    <th>320 px — workspace analytics</th>
  </tr>
  <tr>
    <td><a href="../../docs/images/dashboard/code-graph-320-dark.png"><img src="../../docs/images/dashboard/code-graph-320-dark.png" width="220" alt="Mobile graph entity list"></a></td>
    <td><a href="../../docs/images/dashboard/code-graph-768-dark.png"><img src="../../docs/images/dashboard/code-graph-768-dark.png" width="400" alt="Tablet graph entity list"></a></td>
    <td><a href="../../docs/images/dashboard/workspace-details-320-dark.png"><img src="../../docs/images/dashboard/workspace-details-320-dark.png" width="220" alt="Mobile workspace connectivity and referenced entities"></a></td>
  </tr>
</table>

## Develop the UI

Use the pinned Bun 1.4.5 frontend build tool. The product backend is native Rust. From the repository root:

```bash
cd src/ui
bun install --frozen-lockfile
bun run dev
```

Vite normally starts on port 5173. For live data, **dev and preview require a same-origin proxy** to a running MCP server:

| Path | Proxy behavior |
| --- | --- |
| `/api/*` | Forward HTTP requests to the MCP server. |
| `/healthz` | Forward the HTTP health check. |
| `/ws` | Forward WebSocket upgrades and messages. |

The browser derives these addresses from the page’s origin. **The checked-in Vite configuration does not create this proxy.** Configure one in your local development setup, or use the dashboard served by a rebuilt MCP binary. Starting Vite alone serves the UI but does not provide the backend API or telemetry.

To type-check and build only the frontend, run from `src/ui`:

```bash
bun run typecheck
bun run build
bun run preview
```

The UI build runs TypeScript validation and writes Vite output to `src/ui/dist/`.

## Build the standalone application

Run the application build from the **repository root**:

```bash
python scripts/build-rust.py --release
```

The root [build script](../../scripts/build-rust.py):

1. Installs UI dependencies with the frozen UI lockfile and runs its TypeScript/Vite build.
2. Builds the Rust app with generated UI bytes embedded through `include_dir`.
3. Builds Trust LSP from the exact clean submodule revision recorded by the checkout.
4. Stages `bin/st-graph-rag-mcp` and `bin/trust-lsp` (`.exe` on Windows), with artifact/source/asset hashes in a build manifest.

The [native HTTP adapter](../../crates/stgraph-app/src/http.rs) serves embedded bytes. It does not read a UI directory from disk at runtime. Rebuild and restart the MCP process to use changed frontend code. Binary assets are supported by the byte-based embedding; add the appropriate MIME mapping when introducing a new asset format.

Treat `dist/` as generated output. Bun runs the frontend build and unit tests; the packaged application does not require a JavaScript runtime.

## Tests

From `src/ui`:

```bash
bun run test:unit
bun run build
bunx playwright install chromium
bun run test:e2e
```

Unit tests cover telemetry validation/replay, tool-call aggregation, graph state/layout and indexing-run transitions.

By default Playwright starts Vite preview on `127.0.0.1:4173` and uses recorded HTTP/WS fixtures. Native CI sets absolute `STGRAPH_TEST_BINARY` and `STGRAPH_REAL_TRUST_LSP` paths: the fixture launcher creates a temporary ST workspace, indexes it with the real Rust server and Trust, then serves the embedded dashboard at `127.0.0.1:61131`. The native test checks the unmocked graph, telemetry runtime, indexing and export actions. Existing interaction/accessibility cases use the same embedded assets and their explicit scenario fixtures.

Coverage includes navigation, theme persistence, graph interaction, loading/error/empty states, responsive layouts and automated axe checks. Reports, failure traces and screenshots are produced by the [Playwright configuration](playwright.config.ts). Temporary native test workspaces are removed after the process has shut down.

`PLAYWRIGHT_CHROMIUM_EXECUTABLE_PATH` can point tests to an installed Chromium executable. Browser checks complement native Windows/Linux integration; automated accessibility checks do not replace manual keyboard and screen-reader review.

Run the shared TypeScript and Biome gates from the repository root:

```bash
bun run typecheck
bun run lint
```

## Theme and UI structure

The first visit follows the browser’s light/dark preference. The header theme button saves an explicit choice under `st-graph-theme` in local storage.

[CSS tokens](src/index.css) define both themes through `--ui-*` properties and Tailwind’s `@theme inline` aliases. Use semantic tokens such as `bg-panel`, `text-fg-muted` and `text-danger`, plus the shared button, field, notice and dialog classes. Keep visible keyboard focus and reduced-motion behavior.

| File | Responsibility |
| --- | --- |
| [App.tsx](src/App.tsx) | Shell, routing, theme persistence and WebSocket subscriptions. |
| [ActivityView.tsx](src/ActivityView.tsx) | Accessible view tabs, event search/filtering and paused snapshots. |
| [GraphCanvas.tsx](src/GraphCanvas.tsx) | React Flow exploration, entity list and inspector. |
| [AnalyticsView.tsx](src/AnalyticsView.tsx) | Workspace actions, confirmed destructive operation and analytics polling. |
| [ConnectionView.tsx](src/ConnectionView.tsx) | Server diagnostics and reconnect controls. |
| [ws-client.ts](src/ws-client.ts) | Connection lifecycle, replay, deduplication and bounded event buffer. |

Radix supplies the tabs and confirmation-dialog behavior; Lucide supplies icons. React Flow handles the graph. Every data view must distinguish loading, empty, failed and stale data, including after reconnection.
