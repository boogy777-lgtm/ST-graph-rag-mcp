---
paths: ["**/*.st", "**/*.pou", "crates/stgraph-app/src/indexing/**/*.rs", "crates/stgraph-app/src/lsp/**/*.rs", "crates/stgraph-core/src/extraction/**/*.rs"]
topic: st-indexing-strategy
---
# ST indexing

- Use real Trust from the recorded `trust-platform` gitlink. Select executable in order: explicit, `TRUST_LSP_PATH`, stored `lspPath`, sibling `trust-lsp`, PATH. Do not import Trust compiler internals or silently replace it with a parser fallback.
- Reuse one lazy LSP per workspace. Health/read and unchanged runs do not spawn it. A changed executable path invalidates file versions; replacing its bytes/configuration at the same path requires a forced reindex.
- Scan `.st`/`.pou`, apply exclusions, read one bounded source snapshot and SHA-256 per candidate. The source limit is 4 MiB. Skip only matching hash and extraction version.
- Obtain stable document symbols, enrich them with pure source extraction, collect semantic calls and confirm diagnostics before publication. Keep document version, analyzer generation and source hash associated through every stage.
- Prefer negotiated full pull diagnostics after semantic requests; otherwise require an owned push observation. Unknown, stale or invalid diagnostic reports cannot become successful empty snapshots. Confirmed empty reports clear old diagnostics.
- Preserve original text and UTF-16 positions. LSP call sites suppress overlapping lexical candidates; unsupported call-hierarchy capability/method is distinct from other semantic errors.
- Persist each complete file atomically through Store. Keep durable unresolved references and relink affected names/targets. Close the document on success, error and cancellation; failures remain dirty for retry.
- Process real deletions before the full file loop, invalidate pinned callers and retire the stale analyzer. Exclusions do not delete existing indexed files.
- `incremental:false`, `forceReindex` and batch `fullScan` reparse selected files. Reset clears graph data first. `maxFilesPerBatch` controls yielding, not parallel writes.
- A workspace noop still scans, checks existence and reads/hashes source. Do not claim O(changed files) for the whole run or full cross-project invalidation after every signature/config change.

References: `indexing/mod.rs`, `indexing/publication.rs`, `lsp/session.rs`, `tests/indexing_real_trust.rs`, `docs/RUST-PARITY-MATRIX.md`.
