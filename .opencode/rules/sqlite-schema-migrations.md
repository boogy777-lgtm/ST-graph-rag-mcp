---
paths: ["crates/stgraph-app/src/store/**/*.rs", "crates/stgraph-app/src/store/sql/*.sql", "crates/stgraph-core/src/planning.rs"]
topic: sqlite-schema-migrations
---
# SQLite schema and extraction versions

- Schema v5 is initialized/migrated on the SQLite owner in `store/schema.rs`, using `sql/base.sql` and `sql/v5.sql`. Reopening fresh/current/legacy databases must be idempotent and preserve their data.
- Keep the ten tables: `st_pous`, `st_variables`, `st_variable_lists`, `st_types`, `st_fields`, `st_relationships`, `st_symbolic_references`, `st_files`, `st_diagnostics`, `st_meta`.
- Schema changes require owner-side transactional DDL and real old-schema fixtures. Inspect existing columns before adding them; maintain file/name/parent/target indexes and deletion triggers.
- Legacy cleanup removes obsolete bus/agent tables and indexes. An old `vec_embeddings` table may remain with an explicit warning when its unavailable `vec0` module prevents DROP; never hide other migration errors.
- `st_files.index_version` is independent of DB schema. `stgraph-core::planning::INDEX_FORMAT_VERSION` is currently 1; old rows migrate with 0, and invalidation returns a file to 0.
- A matching hash alone does not permit skipping. Successful complete publication writes the current extraction version; do not mark a failed snapshot current.
- The current schema uses inspected/idempotent migrations, not a new invented schema counter. Introduce any format change with an explicit upgrade and rollback contract.
- Do not drop current tables to repair a migration or reset graphs by deleting DB files. Use `reset_graph` for graph reset; retain closed-database backups for cutover/rollback.

References: `store/schema.rs`, `store/sql/base.sql`, `store/sql/v5.sql`, `scripts/verify-rust-upgrade.py`, `docs/RUST-CUTOVER.md`.
