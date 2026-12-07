---
paths: ["crates/stgraph-app/src/store/**/*.rs", "crates/stgraph-app/src/store/sql/*.sql", "crates/stgraph-app/src/workspace.rs", "crates/stgraph-app/src/indexing/**/*.rs"]
topic: sqlite-rust
---
# SQLite ownership and queries

- Use pinned `rusqlite` with bundled SQLite. The sole connection belongs to `DbOwner`'s dedicated thread; callers submit typed operations through bounded `DbHandle` admission.
- SQL and row conversion stay in `store`. MCP/HTTP/CLI and pure core do not open connections or issue raw SQL.
- Preserve WAL, foreign keys, NORMAL synchronous mode, configured cache and busy timeout in `store/schema.rs`. Verify actual runtime settings rather than inferring them from dependencies.
- Bind values in prepared statements. Use indexed lookups and affected-file/name sets; avoid full graph scans per published file. Add/inspect query plans for meaningful cost risks.
- Keep rows, statements and transactions inside the owner thread. Return owned typed snapshots; never retain a SQLite borrow across an await.
- `publish_file` commits facts, diagnostics, hash/version and revision atomically. Rejected variables/relations/fields roll back the file, rather than producing partial success.
- Cancellation before commit rolls back with a usable connection; clear cancellation hooks before rollback. A successful COMMIT determines the result even if cancellation arrives afterward.
- Query ordering, limits, nulls and graph IDs are public contracts. Do not replace checked counts/conversions with truncating casts or suppress query errors.

References: `crates/stgraph-app/src/store/mod.rs`, `rows.rs`, `read.rs`, `write.rs`, `docs/RUST-PARITY-MATRIX.md`.
