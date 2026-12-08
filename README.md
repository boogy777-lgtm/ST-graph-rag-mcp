# ST-Graph-RAG-MCP

**Local code intelligence for IEC 61131-3 Structured Text.**

Connect OpenCode or another MCP client to your PLC project. Index `.st` and `.pou` files through the Rust-based Trust LSP, explore semantic relationships in SQLite, and inspect what the AI is doing in the embedded web dashboard.

[![CI](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/workflows/ci.yml/badge.svg)](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/workflows/ci.yml)
![Rust](https://img.shields.io/badge/Rust-native%20backend-dea584)
![MCP](https://img.shields.io/badge/Protocol-MCP-blue)
![IEC](https://img.shields.io/badge/IEC%2061131--3-ST-337759)
[![MIT](https://img.shields.io/badge/License-MIT-green)](LICENSE)

[Quick start](#quick-start) · [Dashboard](#web-dashboard) · [MCP tools](#available-mcp-tools) · [Documentation](#documentation)

![Workspace overview in the ST Graph dashboard: indexed entities, workspace actions, indexing progress and graph connectivity](docs/images/dashboard/workspace-1440-dark.png)

*Actual dashboard screenshot from the Chromium regression suite, using a synthetic PLC workspace.*

## What it does

- **Semantic analysis:** 21 MCP tools for code search, references, call hierarchy, variable flow, impact analysis and more.
- **Local index:** Rust LSP extracts symbols and relationships; `rusqlite` with bundled SQLite stores the graph in `.code-graph-rag/st-graph.db` within the workspace.
- **Live dashboard:** observe AI calls, explore POU relationships, manage indexing, and diagnose the connection.
- **Obsidian export:** generate linked Markdown notes with YAML metadata and optional Mermaid diagrams.
- **Native Windows/Linux packages:** the web UI is embedded in the MCP executable; no separate web server or frontend installation is required.

## Web dashboard

| Activity — MCP calls and events | Code graph — POU relationships |
| --- | --- |
| [![Activity, dark theme](docs/images/dashboard/activity-1440-dark.png)](docs/images/dashboard/activity-1440-dark.png) | [![Code graph, dark theme](docs/images/dashboard/code-graph-1440-dark.png)](docs/images/dashboard/code-graph-1440-dark.png) |
| Search tool calls and raw events, pause the raw stream, inspect details and export JSON. | Search names/IDs, filter by POU type, inspect incoming and outgoing links, switch between graph and list. |
| **Workspace — indexing and insights** | **Connection — server diagnostics** |
| [![Workspace, light theme](docs/images/dashboard/workspace-1440-light.png)](docs/images/dashboard/workspace-1440-light.png) | [![Connection diagnostics, dark theme](docs/images/dashboard/connection-1440-dark.png)](docs/images/dashboard/connection-1440-dark.png) |
| Sync changed files, re-index, confirm a graph rebuild, export to Obsidian, and review connectivity. | Inspect live WebSocket state, reconnect, check the HTTP server and copy endpoints. |

Both light and dark themes are available. On narrow screens the graph defaults to a readable entity list; the interactive canvas remains available. Connectivity measures recorded relationships, not code quality.

[Full screenshot gallery and UI guide](src/ui/README.md#screenshots) · [UI/UX audit](docs/DASHBOARD-UX-AUDIT.md)

## Quick start

### 1. Get a verified native package

Open [Native product CI](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/workflows/ci.yml), select a successful run for the revision you need, and download the Windows or Linux artifact. Use the `st-graph-rag-mcp-<version>-linux-x64.zip` or `st-graph-rag-mcp-<version>-win-x64.zip` inside it. The package contains the native application, the exact pinned Trust LSP, `BUILD.json`, licenses and the cutover guide. Verification reports are retained as separate CI evidence artifacts.

Extract the package into one directory, for example `D:\ST-graph-rag-mcp\bin`. Keep `st-graph-rag-mcp.exe` and `trust-lsp.exe` together on Windows; Linux uses the same names without `.exe`. The application discovers its sibling Trust executable automatically. Running the package requires no Bun, Node, Python or source checkout.

The native application implements the complete Rust interface. Acceptance status and platform evidence are recorded in the [implementation report](docs/RUST-COMPLETE-IMPLEMENTATION.md); each native package run verifies its recorded revision and target platform.

### 2. Configure OpenCode

Merge this MCP entry into your existing `opencode.json`, adjusting the absolute paths:

```json
{
  "mcp": {
    "code-graph-rag-st": {
      "type": "local",
      "command": ["D:\\ST-graph-rag-mcp\\bin\\st-graph-rag-mcp.exe"],
      "enabled": true
    }
  }
}
```

Open your Structured Text workspace in OpenCode, restart the client after configuration changes, and use the indexing MCP tool to populate the graph. Other MCP clients use their own stdio server configuration schema.

After upgrading to extraction format 2, run a normal workspace `index`: existing format-1 files are reprocessed even when their source has not changed. No database reset is required. Nested enum/type/method IDs now include their owner; refresh graph results after indexing. See [issue #12 migration and regression coverage](docs/ISSUE-12-SCOPED-IDENTITY.md).

### 3. Open the dashboard

With the MCP server running, open the URL announced as `Telemetry UI available at:`. The server binds to loopback and selects the first available port from **61131–61200** (normally [http://127.0.0.1:61131](http://127.0.0.1:61131)). The actual URL is also recorded in `.code-graph-rag/ui.url.txt` alongside `ui.port` in the server working directory unless the port-file location is overridden.

### Build from source

Install the pinned Rust toolchain from `rust-toolchain.toml`, the native C build tools required for bundled SQLite, Python 3.12 and Bun 1.4.5. Bun builds the React dashboard; Rust implements the runtime application.

```sh
git clone --recurse-submodules https://github.com/boogy777-lgtm/ST-graph-rag-mcp.git
cd ST-graph-rag-mcp
bun install --frozen-lockfile
python scripts/build-rust.py
python scripts/package-rust.py
```

`bun run build` remains an alias for the same native builder. The builder checks the pinned Trust gitlink, compiles both Rust executables with their lockfiles, embeds the UI and records hashes in `artifacts/build-artifacts.json`. The packager verifies native dependencies and creates the ZIP with `BUILD.json`; `bun run smoke` also extracts it into an independent installation directory and runs real indexing, MCP, HTTP/WS and export scenarios with no Bun/Node on the application's PATH. `--skip-ui` reuses previously built assets; normal builds rebuild the dashboard.

## Architecture

The root Cargo workspace contains `stgraph-core` for pure extraction/planning and `stgraph-app` for typed application services, SQLite ownership, MCP, HTTP/WebSocket and export. All 21 MCP tools, two static resources, three resource templates and both CLI modes execute in Rust. Trust remains a separately owned analyzer process. The existing React dashboard is embedded as bytes in the application.

See the [current implementation and acceptance evidence](docs/RUST-COMPLETE-IMPLEMENTATION.md), [target contracts](docs/RUST-R1-TARGET-CONTRACT.md), [architecture](docs/RUST-BACKEND-ARCHITECTURE.md) and [parity matrix](docs/RUST-PARITY-MATRIX.md). The [R1 report](docs/RUST-R1-IMPLEMENTATION.md) records the historical four-tool foundation. The former Go proposal remains historical.

```mermaid
flowchart TD
    ST["ST / POU sources"] --> LSP["Trust LSP (Rust)"]
    LSP --> IDX["Indexing pipeline"]
    IDX --> DB[("SQLite graph")]
    DB <--> MCP["21 MCP tools"]
    MCP <-->|stdio / JSON-RPC| AI["OpenCode / MCP client"]
    IDX --> T["Telemetry bus"]
    MCP --> T
    DB --> API["Local HTTP API"]
    T --> WS["WebSocket"]
    API --> UI["Embedded React dashboard"]
    WS --> UI
    DB --> EXP["Obsidian exporter"]
    EXP --> VAULT["Linked Markdown vault"]
```

## Available MCP tools

The server exposes 21 granular tools for the LLM to explore your codebase:

| Category | Tools | Description |
|----------|-------|-------------|
| **Core** | `index`, `search`, `references`, `call_hierarchy`, `batch_index`, `health` | Build the graph and find exact usages. |
| **Analysis** | `variable_flow`, `fb_instances`, `call_chain`, `global_vars`, `impact_analysis`, `metrics` | Trace IO variables, depth analysis, and complexity. |
| **Advanced** | `state_machine`, `data_flow_graph` | List state-machine candidates and structural data-flow projections; see the [analysis limits](docs/BACKEND-INCREMENTAL-AUDIT.md). |
| **SQL Graph**| `list_file_entities`, `get_graph`, `get_entity_source`, `detect_code_clones` | Graph and source queries, code duplication detection. |
| **Utility** | `get_version`, `reset_graph` | Server metadata and DB wipe. |
| **Export** | `obsidian_export` | Render the SQLite graph to Markdown. |

## Obsidian vault export

Turn your PLC codebase into a navigable knowledge base. You can trigger this via the MCP client (using the `obsidian_export` tool) or directly from your terminal:

```powershell
# Export the indexed workspace to a local vault folder
.\bin\st-graph-rag-mcp.exe export-obsidian "D:\My_PLC_Project" "D:\Obsidian\My_Vault"
```

Export defaults to incremental mode. Add `--full` to rewrite all exported entities, or `--no-mermaid` to omit Mermaid diagrams. The command uses the existing workspace database and exits after export; it does not start the MCP server, dashboard or LSP. Running the executable without arguments starts the MCP server as before; `serve` is an explicit equivalent.

When upgrading, replace the old `obsidian-export.exe` or npm `obsidian-export` invocation with this subcommand; see the [export CLI migration note](docs/OBSIDIAN_INTEGRATION.md#2-via-cli).

The exporter generates:

- Individual `.md` files for every `PROGRAM`, `FUNCTION_BLOCK`, `METHOD`, and `TYPE`.
- Rich YAML frontmatter for [Dataview](https://github.com/blacksmithgu/obsidian-dataview) querying (`dependencies_count`, `variable_count`, etc.).
- Internal `[[wikilinks]]` mapping recorded relationships between entities.
- Mermaid diagrams for visual topology.


## Documentation

| Document | Scope |
| --- | --- |
| [Dashboard guide & screenshots](src/ui/README.md) | Usage, screenshots, development and UI tests |
| [Dashboard UI/UX audit](docs/DASHBOARD-UX-AUDIT.md) | Findings, design decisions and verification |
| [Architecture](docs/ARCHITECTURE.md) | Indexing, storage and MCP layers |
| [Backend incremental audit](docs/BACKEND-INCREMENTAL-AUDIT.md) | Legacy cleanup, incremental persistence, correctness checks and scoped benchmarks |
| [Integrated native performance](docs/PARALLEL-INTEGRATION-PERFORMANCE.md) | Parallel-PR reconciliation, native incremental mechanisms and paired measurements |
| [CPU and allocation performance](docs/PERFORMANCE-HOTPATHS.md) | SIMD byte scans, dense graph vectors, reusable buffers and measured allocation budgets |
| [Primary Rust migration plan](docs/RUST-MIGRATION-PLAN.md) | Delivery stages, complete feature coverage, acceptance and rollout |
| [Current Rust implementation](docs/RUST-COMPLETE-IMPLEMENTATION.md) | Full native interface, verified artifacts, measurements and scope |
| [Rust R1 implementation](docs/RUST-R1-IMPLEMENTATION.md) | Historical foundation and its Windows/Linux evidence |
| [Rust backend architecture](docs/RUST-BACKEND-ARCHITECTURE.md) | Ownership, typed operations, SQLite/LSP lifecycle and standard mechanisms |
| [Rust dependencies](docs/RUST-DEPENDENCIES.md) | Selected crates, release/API research, features and compatibility gates |
| [Rust parity matrix](docs/RUST-PARITY-MATRIX.md) | Observable contracts, required corrections and verification inventory |
| [Historical Go proposal](docs/GO-MIGRATION-PLAN.md) | Superseded alternative; not the implementation roadmap |
| [Obsidian integration](docs/OBSIDIAN_INTEGRATION.md) | Knowledge-base export |
| [Release pipeline](docs/release-pipeline.md) | Distribution and release process |
| [Contributing](CONTRIBUTING.md) | Development conventions and contribution workflow |

## Verification

Native CI runs formatting, Clippy, Rust contracts, real pinned-Trust indexing, malformed-protocol and shutdown checks, extracted-package acceptance, UI unit tests and Chromium interactions on Windows and Linux. Browser tests include the native backend and synthetic UI edge cases. Package reports identify the exact binaries and source revisions; screenshots and the small comparison corpus are not performance evidence for industrial-sized projects.

## License

[MIT](LICENSE).
