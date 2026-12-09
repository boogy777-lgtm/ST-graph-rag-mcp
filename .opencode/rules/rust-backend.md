---
paths: ["crates/**/*.rs", "Cargo.toml", "Cargo.lock", "scripts/*rust*.py", "scripts/build.ts", ".github/workflows/*.yml"]
topic: rust-backend
---
# Native backend

- Contracts: `docs/RUST-R1-TARGET-CONTRACT.md`; boundaries: `docs/RUST-BACKEND-ARCHITECTURE.md`; coverage: `docs/RUST-PARITY-MATRIX.md`.
- Allocation, CPU and incremental work follow `.opencode/rules/performance-allocation.md`. Preserve the accepted PR #9/#10 mechanisms linked there when implementing features or refactoring; do not treat performance rules as applying only to commits named `perf`.
- Domain code uses typed enums/DTOs and pure functions. External JSON is decoded at adapters; do not propagate string opcodes or raw `Value` into domain workflows.
- Blocking SQLite belongs to its owner thread. Reuse typed repository queries and one transaction for each logical publication/read. Never run filesystem/LSP work inside a write transaction.
- Capture workspace before awaiting; preserve storage/presentation identities. Bare strings in `removedFiles` remain absolute; object path fields follow the established presenter.
- Cancellation before commit rolls back; cancellation after commit preserves success. Await accepted DB work and owned cleanup despite a dropped response receiver.
- Retain bounded admission, frames, telemetry buffers and clients. HTTP shutdown separately awaits upgraded WebSocket lifetimes.
- LSP priority: nonempty explicit `lspPath` → nonempty `TRUST_LSP_PATH` → saved path → sibling `trust-lsp[.exe]` → bare executable name. An invalid configured path does not fall back.
- `trust-platform` is source-pinned. App and Trust compile with lockfiles; package checks exact hashes and both native dependency lists after extraction, with no runtime Bun/Node on PATH.
- Add behavior-changing fixes with regression coverage at the owning boundary. Report the executed platform/profile; do not label ignored real-Trust tests or queued CI as passed.
