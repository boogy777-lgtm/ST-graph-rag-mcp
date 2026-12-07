---
paths: ["crates/**/*.rs", "scripts/**/*.py", "src/ui/**/*.ts", "src/ui/**/*.tsx"]
topic: ai-architecture-stories
---
# Lessons to preserve

Agents see only part of the project. A quick local fix can remove behavior or break another owner. Inspect the contract, callers and current changes before editing.

- A blanket `git checkout .` previously erased working UI embedding code while fixing type errors. Repair specific failures; do not use destructive reset/cleanup as a debugging technique. Preserve other contributors' changes.
- The former bundled backend compiled while dynamic loading or discarded generated assets failed at runtime. The native app embeds real Vite output through `assets`/`include_dir`; exercise the executable's HTTP assets, not only compilation. Keep frontend imports compatible with its ESM/Vite build.
- Random or duplicate graph IDs broke React Flow reconciliation. Preserve deterministic stored node/edge IDs; do not invent mapper UUIDs or replace an edge ID with a lossy source/target pair.
- Bypassing a module made a local test pass while splitting ownership. Use `application`, workspace mutations and `DbHandle`; never open another writer from an adapter.
- A confirmed empty LSP push can differ from completed semantic analysis. Keep owned document/generation checks and negotiated pull diagnostics; never replace errors/unknown diagnostics with success.

Historical implementation details are not current APIs. Use Rust module boundaries for the backend and scoped UI rules for TypeScript. Preserve immutable captures and report the exact artifact/OS tested.
