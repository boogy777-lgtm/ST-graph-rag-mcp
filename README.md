# ST-Graph-RAG-MCP

**Local code intelligence for IEC 61131-3 Structured Text.**

Connect OpenCode or another MCP client to your PLC project. Index `.st` and `.pou` files through the Rust-based Trust LSP, explore semantic relationships in SQLite, and inspect what the AI is doing in the embedded web dashboard.

[![CI](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/workflows/ci.yml/badge.svg)](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/workflows/ci.yml)
![Bun](https://img.shields.io/badge/Bun-1.4.5%2B-222)
![MCP](https://img.shields.io/badge/Protocol-MCP-blue)
![IEC](https://img.shields.io/badge/IEC%2061131--3-ST-337759)
[![MIT](https://img.shields.io/badge/License-MIT-green)](LICENSE)

[Quick start](#quick-start) · [Dashboard](#web-dashboard) · [MCP tools](#available-mcp-tools) · [Documentation](#documentation)

![Workspace overview in the ST Graph dashboard: indexed entities, workspace actions, indexing progress and graph connectivity](docs/images/dashboard/workspace-1440-dark.png)

*Actual dashboard screenshot from the Chromium regression suite, using a synthetic PLC workspace.*

## What it does

- **Semantic analysis:** 21 MCP tools for code search, references, call hierarchy, variable flow, impact analysis and more.
- **Local index:** Rust LSP extracts symbols and relationships; `bun:sqlite` stores the graph in `.code-graph-rag/st-graph.db` within the workspace.
- **Live dashboard:** observe AI calls, explore POU relationships, manage indexing, and diagnose the connection.
- **Obsidian export:** generate linked Markdown notes with YAML metadata and optional Mermaid diagrams.
- **Standalone Windows build:** the web UI is embedded in the MCP executable; no separate web server or frontend installation is required.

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

### 1. Get the Windows binaries

Open [GitHub Actions](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/workflows/ci.yml), select a successful CI run for the revision you want, and download its Windows artifact (when available; artifacts expire). The archive contains the unified `st-graph-rag-mcp.exe`, `trust-lsp.exe`, the supplementary `trust-hir-cli.exe`, and `BUILD.txt`, which records the tested revisions. The server and Obsidian export share one Bun executable; `trust-lsp.exe` supplies ST parsing. The HIR CLI is included as a separate development utility and is not launched by the server.

Extract the executable files together into a directory such as `D:\ST-graph-rag-mcp\bin`. Bun and Cargo are needed for building from source, not for running the precompiled executables.

### 2. Configure OpenCode

Merge this MCP entry into your existing `opencode.json`, adjusting the absolute paths:

```json
{
  "mcp": {
    "code-graph-rag-st": {
      "type": "local",
      "command": ["D:\\ST-graph-rag-mcp\\bin\\st-graph-rag-mcp.exe"],
      "environment": {
        "TRUST_LSP_PATH": "D:\\ST-graph-rag-mcp\\bin\\trust-lsp.exe"
      },
      "enabled": true
    }
  }
}
```

Open your Structured Text workspace in OpenCode, restart the client after configuration changes, and use the indexing MCP tool to populate the graph. Other MCP clients use their own stdio server configuration schema.

### 3. Open the dashboard

With the MCP server running, open the URL announced as `Telemetry UI available at:`. The server binds to loopback and selects the first available port from **61131–61200** (normally [http://127.0.0.1:61131](http://127.0.0.1:61131)). The actual URL is also recorded in `.code-graph-rag/ui.url.txt` alongside `ui.port` in the server working directory unless the port-file location is overridden.

### Build from source (Windows)

Install [Bun ≥ 1.4.5](https://bun.sh/) and a Rust toolchain compatible with the pinned Trust-platform revision. This minimum is the verified runtime for deterministic SQLite shutdown: `close(true)` finalizes outstanding statements and releases database files immediately. Older Bun versions had [statement-finalization defects](https://github.com/oven-sh/bun/issues/36572) that could leave files locked on Windows.

```powershell
git clone --recurse-submodules https://github.com/boogy777-lgtm/ST-graph-rag-mcp.git
cd ST-graph-rag-mcp
bun install --frozen-lockfile
Push-Location trust-platform
cargo build --locked --release -p trust-lsp -p trust-hir-cli
Pop-Location
Copy-Item trust-platform/target/release/trust-lsp.exe bin/ -Force
Copy-Item trust-platform/target/release/trust-hir-cli.exe bin/ -Force
bun run build
bun run smoke
```

The root build generates the frontend assets and compiles one `st-graph-rag-mcp.exe` containing the MCP server, dashboard and Obsidian export command. Rust binaries are built separately. The CI-verified distribution is Windows; other platforms are not claimed as tested here.

## Architecture

The current release uses TypeScript/Bun. **Rust migration has started with the R1 development slice** in `crates/stgraph-core` and `crates/stgraph-app`: four working MCP tools, SQLite storage, embedded dashboard assets and protocol/process foundations. See the [R1 implementation report and build instructions](docs/RUST-R1-IMPLEMENTATION.md), [migration plan](docs/RUST-MIGRATION-PLAN.md), [target architecture](docs/RUST-BACKEND-ARCHITECTURE.md), [selected libraries](docs/RUST-DEPENDENCIES.md) and [functional parity matrix](docs/RUST-PARITY-MATRIX.md). The Rust slice is incomplete and is not the production replacement. The earlier Go proposal is retained as a historical alternative.

```mermaid
flowchart LR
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
| [Primary Rust migration plan](docs/RUST-MIGRATION-PLAN.md) | Delivery stages, complete feature coverage, acceptance and rollout |
| [Rust R1 implementation](docs/RUST-R1-IMPLEMENTATION.md) | Working development slice, reproducible checks, evidence and remaining gates |
| [Rust backend architecture](docs/RUST-BACKEND-ARCHITECTURE.md) | Ownership, typed operations, SQLite/LSP lifecycle and standard mechanisms |
| [Rust dependencies](docs/RUST-DEPENDENCIES.md) | Selected crates, release/API research, features and compatibility gates |
| [Rust parity matrix](docs/RUST-PARITY-MATRIX.md) | Observable contracts, required corrections and verification inventory |
| [Historical Go proposal](docs/GO-MIGRATION-PLAN.md) | Superseded alternative; not the implementation roadmap |
| [Obsidian integration](docs/OBSIDIAN_INTEGRATION.md) | Knowledge-base export |
| [Release pipeline](docs/release-pipeline.md) | Distribution and release process |
| [Contributing](CONTRIBUTING.md) | Development conventions and contribution workflow |

## Verification

The dashboard is checked by TypeScript, Biome, unit tests and Chromium interaction/accessibility tests in CI. Windows CI additionally builds the pinned LSP, runs real-LSP integration tests and smoke-checks the standalone binaries. Browser screenshots use test fixtures; they are not performance evidence for industrial-sized projects.

## License

[MIT](LICENSE).
