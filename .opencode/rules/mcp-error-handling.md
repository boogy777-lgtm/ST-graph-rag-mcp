---
paths: ["crates/stgraph-app/src/mcp/**/*.rs", "crates/stgraph-app/src/application.rs", "crates/stgraph-app/src/application/**/*.rs"]
topic: mcp-error-handling
---
# MCP errors and outcomes

- Keep typed `Result` errors inside owners/application. Adapters preserve the established wire contract; do not serialize Rust `Debug`, stack traces or arbitrary new error fields.
- `presentation::tool_error` emits JSON `{success:false,error}` inside text content with `isError:true`. Preserve separately specified business results and JSON-RPC envelope errors; do not force every error through one shape.
- Unknown tools, invalid envelopes, codec errors, missing entities and failed operations remain distinguishable. Use the captured corpus and named target corrections.
- Never turn an LSP/SQL/IO error into an empty successful analysis. Unknown diagnostics and rejected snapshot rows fail publication.
- Preserve partial run information: committed files, failures, removals and aborted status. A known commit remains a commit even if cancellation arrives later.
- Run cleanup independently of the cancelled request, await owned completions, and surface cleanup failures. Stdout is protocol output; diagnostics/logging go to stderr or bounded telemetry.

References: `mcp/presentation.rs`, `mcp/results.rs`, `workspace.rs`, `scripts/verify-rust-product.py`.
