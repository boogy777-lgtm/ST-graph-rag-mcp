---
paths: ["crates/stgraph-app/src/mcp/**/*.rs", "crates/stgraph-app/src/mcp/catalog.json", "crates/stgraph-app/src/application/requests.rs"]
topic: mcp-input-validation
---
# MCP input validation

- Decode JSON at `mcp/codec.rs` into typed application requests. Keep advertised metadata in `catalog.json` consistent with accepted values.
- Preserve each tool's missing/null/false/zero/empty-string and unknown-key behavior. Do not impose blanket `deny_unknown_fields` or silently change defaults.
- Accept integral JSON spellings such as `1`, `1.0` and `1e0` where the contract permits them. Enforce safe integer bounds and each field's minimum; reject fractions/overflow before conversion. Zero has tool-specific semantics, not a universal clamp.
- Apply D-SEARCH-FLAGS and D-PAGINATION explicitly. Invalid regex/cursors are errors; offsets cannot become unchecked allocations or silently truncated integers.
- Validate an explicit workspace before an operation, including batch status/abort. Capture its logical path once; asynchronous work must not consult a later active workspace.
- Resolve returned relative source paths through the captured workspace. Keep path validation, source-size limits and IO errors explicit.
- Compare accepted-codec fixtures, raw numeric spellings and immutable wire responses. Validation issues, outer protocol errors and tool business errors have different envelopes.

References: `test/fixtures/rust-migration/accepted-codecs.json`, `policy-baseline.json`, `target-contracts.json`, `docs/RUST-R1-TARGET-CONTRACT.md`.
