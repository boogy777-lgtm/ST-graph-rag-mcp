# Obsidian vault export

The native Rust exporter reads an indexed SQLite workspace and generates linked Markdown pages with YAML metadata and optional Mermaid diagrams. CLI, MCP and dashboard actions use the same export operation.

## Run an export

The MCP tool is obsidian_export with a required vaultPath, optional mode (incremental or full) and includeMermaid. It uses the captured active workspace. The dashboard offers export for that same workspace.

From the command line:

```powershell
.\bin\st-graph-rag-mcp.exe export-obsidian "D:\Project" "D:\Vault"
```

Linux uses st-graph-rag-mcp without the .exe suffix. Add --full to rewrite known owned pages, or --no-mermaid to omit diagrams. The command opens the existing workspace database, exports and exits; it does not start MCP, HTTP or Trust. Index the source before exporting. A missing database is an error.

The old separate obsidian-export executable and Bun source aliases are retired. Build the native product with python scripts/build-rust.py --release.

## Generated files

| Path | Content |
|---|---|
| _index.md | Navigation, entity groups, counts and optional CALLS diagram |
| pous/&lt;name&gt;.md | POU metadata, variables, relationships and captured source |
| types/&lt;name&gt;.md | TYPE definition, USES_TYPE dependents and source |
| .code-graph-rag-manifest.json | Authoritative ownership, identity/path mapping and published hashes |
| .code-graph-rag-cache.json | Compatibility cache derived from the manifest |
| Export journal/staging files | Temporary durable publication state; recovered before a new render |

Ordinary unique portable names keep the familiar filenames and wikilinks. Reserved names, Unicode, collisions and unsafe syntax use the deterministic encoded/suffixed mapping defined in [the target contract](RUST-R1-TARGET-CONTRACT.md). Once published, a page keeps its manifest mapping. The exporter never treats a familiar basename as proof that it owns a user's file.

Frontmatter version 2 quotes strings and tags:

```yaml
---
name: "FB_PID"
type: "FUNCTION_BLOCK"
file: "D:/workspace/FB_PID.st"
start_line: 10
end_line: 45
variable_count: 8
dependencies_count: 2
dependents_count: 5
tags: ["function_block", "pou"]
schema_version: 2
---
```

All prior metadata fields remain. TYPE Used By follows actual USES_TYPE edges. The root index includes the other recorded POU categories and uses deterministic UTF-16 ordering. Mermaid CALLS output is bounded at 200 edges; it illustrates recorded relationships and is not a formal program proof.

## Incremental behavior and conflicts

An unchanged generated entity page is skipped. The root index is written on each successful export; therefore repeated export can report filesWritten: 1 even when every entity page was skipped. No fixed latency is promised.

A missing known generated page is repaired. An existing generated page whose bytes differ from the last published hash causes an incremental conflict. Explicit full mode may replace a known owned page using its observed content as the expected prior state. Unowned files are not overwritten or deleted. Keep personal notes in separate pages linked to generated content.

A Bun-era vault lacks the ownership manifest required by the new publisher. It is not adopted automatically, including in full mode. Export to a fresh directory, retain the old vault, and merge personal notes separately as described in [the cutover guide](RUST-CUTOVER.md).

## Snapshot and recovery

Export captures one consistent database snapshot, closes that read transaction, and captures source bytes whose hashes match the index. A modified, missing or dirty source produces an explicit conflict. Re-index before retrying. Each source file is limited to 4 MiB raw bytes; total captured sources with line indexes are limited to 256 MiB.

Publication uses bounded batches, staged bytes and typed intents. Recovery completes an interrupted recorded publication before rendering a newer source revision. The manifest is the final authoritative checkpoint; the compatibility cache follows it. A conflicting external edit or missing required staging is reported rather than silently replaced.

This provides tested process-crash recovery. It does not make the entire vault one atomic transaction, provide compare-and-swap against every external editor, or guarantee recovery after arbitrary storage/power failure. Preserve manual notes and follow reported conflict paths.
