---
paths: ["crates/stgraph-app/src/mcp/**/*.rs", "crates/stgraph-app/src/mcp/catalog.json", "crates/stgraph-app/src/application.rs", "crates/stgraph-app/src/application/**/*.rs"]
topic: mcp-tool-definition
---
# MCP tool definition

- `mcp/catalog.json` is the authoritative catalog: 21 existing `snake_case` tool names and shared initialize instructions. `registry`, `tools/list` and `get_version.features` must agree.
- Keep descriptions short and directive. Put shared workspace/ID/limit guidance once in instructions; retain exact schema constraints and argument semantics. Do not duplicate long usage prose per tool or add redundant per-tool `$schema`.
- Decode once into `application::requests::Invocation`; execute through `Application`; render typed responses in `mcp/results.rs` and `presentation.rs`.
- No SQL, analyzer startup, filesystem publication or separate mutation queue in a tool adapter.
- Honor captured `directory`, request cancellation and `_meta.progressToken`, including numeric zero. Graph/file-entity/FSM public IDs remain available for follow-up calls.
- Keep resources and tool presenters distinct. Preserve two static resources and three templates, including the legacy combined `resources/list` envelope.
- A new/changed tool needs real behavior, decoder/schema agreement and external contract tests. Catalog registration alone is insufficient.

Groups: core 6, analysis 6, advanced 2, SQL graph 4, utility 2, export 1. Names and fields are read from the catalog rather than copied into another registry.

References: `mcp/catalog.json`, `mcp/registry.rs`, `application/requests.rs`, `scripts/verify-rust-product.py`, `docs/RUST-R1-TARGET-CONTRACT.md`.
