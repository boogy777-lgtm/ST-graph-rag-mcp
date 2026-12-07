---
paths: ["**/*.st", "**/*.pou", "crates/stgraph-app/src/indexing/**/*.rs", "crates/stgraph-core/src/extraction/**/*.rs"]
topic: st-indexing-strategy
---
# ST indexing

- Source: `.st` and `.pou`; analyzer: pinned `trust-platform` child. Preserve original bytes/decoded-source hash, ranges and UTF-16 position semantics.
- Analyzer priority: explicit path → TRUST_LSP_PATH → saved path → application sibling → PATH. Invalid explicit configuration is not replaced silently.
- One workspace owns one bounded mutation coordinator and at most one LSP process. MCP, HTTP, batch, reset and deletion share it.
- Scan, stale-file cleanup and one source snapshot/hash precede skip decisions. Skip only matching hash and `INDEX_FORMAT_VERSION`; cold no-op does not launch LSP.
- Reuse the confirmed symbol snapshot. Mask comments/literals without changing offsets; LSP call targets take precedence over overlapping lexical candidates.
- Publish definitions, children, durable references, resolved edges, diagnostics and hash/version in one SQLite transaction. Missing/stale diagnostics fail the file; confirmed empty diagnostics clear previous rows.
- Upsert surviving identities; delete removed definitions; re-resolve affected names and paths. Unresolved symbolic references remain available for later relinking.
- Deleted paths invalidate pinned callers before indexing; excluded-but-existing files are not deletions. Retire/restart Trust after deletion when required by its pinned cache semantics.
- Cancellation before commit discards the incomplete snapshot; cleanup closes documents with its own deadline. Failed files remain eligible for retry.
- `forceReindex`, non-incremental mode and full scan reparse selected files. Reset clears graph state before skip decisions. Batch size controls yielding, not parallel writers.
- Full scans still walk/read/hash files. Do not claim whole-run O(delta), full semantic invalidation, complete IEC analysis or runtime data-flow proof.
- Changed LSP path invalidates stored extraction versions. Same-path binary/config replacement requires forced reindex; no content fingerprint is claimed.
- Source references: `crates/stgraph-app/src/indexing/`, `crates/stgraph-app/src/lsp/`, `crates/stgraph-core/src/extraction/`, `crates/stgraph-app/src/store/`.
