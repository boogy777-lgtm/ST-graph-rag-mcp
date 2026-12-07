---
paths: ["crates/**/*.rs", "crates/**/Cargo.toml", "Cargo.toml", "scripts/**/*.py"]
topic: ai-architecture
---
# Native backend architecture

- Keep two root workspace crates: `stgraph-core` and `stgraph-app`. Trust stays a pinned external LSP process and separate workspace.
- Core is pure: typed source snapshots/facts/planning/resolution; no Tokio, SQLite, transport DTOs, filesystem, clocks or environment reads.
- MCP, CLI and HTTP call `application`. Application captures workspace context and invokes public owner APIs; transport formatting stays in adapters.
- Workspace serializes index/reset/export. Store owns SQL on one bounded owner thread; callers use typed `DbHandle` operations.
- Use concrete owners, enums, `Option`, `Result` and explicit conversions. Do not pass untyped JSON through domain logic or invent a general callback/DI framework.
- Bound queues, source buffers, pending requests and retained sessions. Keep JoinHandles/completions owned; cancelled waiters do not abandon mutations or cleanup.
- Read target contracts before changing boundaries. New behavior requires real implementation and precise fixtures, not a placeholder, hidden fallback or disabled gate.
- Rust style follows rustfmt/Clippy. TypeScript rules belong only to `src/ui`; there is no backend barrel-file convention.

References: `docs/RUST-BACKEND-ARCHITECTURE.md`, `docs/RUST-COMPLETE-IMPLEMENTATION.md`, `crates/stgraph-app/src/application.rs`.
