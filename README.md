# ST-Graph-RAG-MCP

**Local code intelligence for IEC 61131-3 Structured Text.**

Connect OpenCode or another MCP client to your PLC project. Index `.st` and `.pou` files through the Rust-based Trust LSP, explore semantic relationships in SQLite, and inspect what the AI is doing in the embedded web dashboard.

[![CI](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/workflows/ci.yml/badge.svg)](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/workflows/ci.yml)
![Rust](https://img.shields.io/badge/Backend-Rust-orange)
![MCP](https://img.shields.io/badge/Protocol-MCP-blue)
![IEC](https://img.shields.io/badge/IEC%2061131--3-ST-337759)
[![MIT](https://img.shields.io/badge/License-MIT-green)](LICENSE)

[Quick start](#quick-start) · [Dashboard](#web-dashboard) · [MCP tools](#available-mcp-tools) · [Documentation](#documentation)

![Workspace overview in the ST Graph dashboard: indexed entities, workspace actions, indexing progress and graph connectivity](docs/images/dashboard/workspace-1440-dark.png)

*Actual dashboard screenshot from the Chromium regression suite, using a synthetic PLC workspace.*

## What it does

- **Semantic analysis:** 21 MCP tools for code search, references, call hierarchy, variable flow, impact analysis and more.
- **Local index:** the native Rust backend coordinates Trust LSP and stores the graph in bundled SQLite at `.code-graph-rag/st-graph.db` within the workspace.
- **Live dashboard:** observe AI calls, explore POU relationships, manage indexing, and diagnose the connection.
- **Obsidian export:** generate linked Markdown notes with YAML metadata and optional Mermaid diagrams.
- **Native Windows/Linux package:** the web UI and SQLite are embedded in the MCP executable; the adjacent pinned `trust-lsp` supplies semantic analysis. Bun and Node are not required at runtime.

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

### 1. Get the native binaries

Open [GitHub Actions](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/workflows/ci.yml), select a successful native-product run for the revision you want, and download its Windows or Linux archive. CI artifacts expire. The package contains `st-graph-rag-mcp` and `trust-lsp` (`.exe` on Windows), licenses and build provenance. MCP, HTTP/WS and Obsidian export run in the same Rust application. The LSP is built from the exact submodule revision recorded in that application checkout.

Extract both executable files together, for example into `D:\ST-graph-rag-mcp\bin`. Keep them adjacent, or set an explicit absolute `TRUST_LSP_PATH`. Linux uses a GNU build and the system libraries listed in its native-package report. The package does not include or launch Bun, Node, Python or a separate frontend server.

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

### Build from source

Install Rust **1.100.1**, Python **3.11+**, [Bun 1.4.5](https://bun.sh/) for the frontend build, and the platform C/C++ toolchain. Rust and UI dependencies use committed lockfiles. Build on Windows x64 or Linux x64; the build script verifies the Trust gitlink and refuses an already initialized mismatched or dirty Trust checkout.

```powershell
git clone --recurse-submodules https://github.com/boogy777-lgtm/ST-graph-rag-mcp.git
cd ST-graph-rag-mcp
python scripts/build-rust.py --release
python scripts/package-rust.py --output dist-release
```

The build produces both native executables in `bin/`, embeds the generated UI bytes, and records artifact/lockfile/source hashes. `--debug` selects a development build. `--skip-ui` reuses an existing UI build; it still fails when embedded assets are absent. [Cutover and rollback instructions](docs/RUST-CUTOVER.md) describe upgrading an existing database and vault.

## Architecture

The backend has two Rust crates: `stgraph-core` owns pure source extraction and planning; `stgraph-app` owns application operations, SQLite, Trust processes, MCP/HTTP adapters and export. Each workspace has one bounded mutation owner and one SQLite owner. CLI, MCP and dashboard actions use the same application operations. See the [full implementation report](docs/RUST-COMPLETE-IMPLEMENTATION.md), [target architecture](docs/RUST-BACKEND-ARCHITECTURE.md), [functional parity matrix](docs/RUST-PARITY-MATRIX.md) and [explicit contract corrections](docs/RUST-R1-TARGET-CONTRACT.md). Historical R1 and Go documents retain their original scope.

```mermaid
flowchart TD
    CLIENT["MCP client"] --> MCP["MCP adapters"]
    UI["Embedded React dashboard"] --> HTTP["HTTP / WebSocket"]
    MCP --> APP["Typed application operations"]
    HTTP --> APP
    APP --> WS["Workspace owner"]
    WS --> TRUST["Pinned Trust LSP"]
    WS --> DB[("SQLite owner")]
    WS --> EXP["Snapshot export"]
    EXP --> VAULT["Markdown vault"]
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

Tool descriptions remain short and directive. Shared execution guidance appears once in MCP `instructions`; 18 tools expose their workspace `directory`. Results retain JSON text content for existing clients. Search flags, graph cursors, stable graph IDs and honest FSM candidate responses follow `rust-v1`. The supported analysis scope and file/queue budgets are documented in the [target contract](docs/RUST-R1-TARGET-CONTRACT.md).

## Obsidian vault export

Turn your PLC codebase into a navigable knowledge base. You can trigger this via the MCP client (using the `obsidian_export` tool) or directly from your terminal:

```powershell
# Export the indexed workspace to a local vault folder
.\bin\st-graph-rag-mcp.exe export-obsidian "D:\My_PLC_Project" "D:\Obsidian\My_Vault"
```

Export defaults to incremental mode. Add `--full` to rewrite all exported entities, or `--no-mermaid` to omit Mermaid diagrams. The command uses the existing workspace database and exits after export; it does not start the MCP server, dashboard or LSP. Running the executable without arguments starts the MCP server as before; `serve` is an explicit equivalent.

Export checks source hashes against the index and tracks generated-file ownership. Missing generated pages are repaired; manual changes cause an incremental conflict. Full export can replace known owned pages. A legacy vault without an ownership manifest is not adopted automatically; use a new output directory and follow the [vault migration instructions](docs/RUST-CUTOVER.md).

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
| [Native implementation and evidence](docs/RUST-COMPLETE-IMPLEMENTATION.md) | Full backend, verification and declared analysis limits |
| [Cutover and rollback](docs/RUST-CUTOVER.md) | Native packaging, database backup, existing vault handling |
| [Previous backend architecture](docs/ARCHITECTURE.md) | Historical Bun indexing and storage design |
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

Native CI targets Windows and Linux: Cargo formatting/Clippy/tests, real pinned Trust, complete external product replay, paired Bun comparison, upgrade/rollback, native dependencies and archive verification. Chromium interaction/accessibility tests run against the embedded Rust server on Linux. Exact revision/platform reports establish which gates passed; browser screenshots and small differential corpora are not performance evidence for industrial-sized projects.

## License

[MIT](LICENSE).
