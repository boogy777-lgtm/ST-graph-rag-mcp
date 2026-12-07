# Historical Bun comparison scripts

These five scripts are retained as the exact sources of the captured baseline and historical benchmarks. They are not active build/test entry points and must not run against the native source tree: their relative imports refer to the former TypeScript backend.

Reproduce them from the immutable baseline checkout, where the scripts retain their original paths:

```bash
git worktree add ../stgraph-bun-baseline f01737183274778a2845e57c3a7043597e8eb6c4
cd ../stgraph-bun-baseline
bun install --frozen-lockfile
bun run scripts/benchmark-graph-queries.ts
```

Source/protocol capture scripts have their own arguments; inspect them in that baseline checkout. The recorded corpus under `test/fixtures/rust-migration` includes provenance and stays unchanged. New expected Rust corrections belong in separate target fixtures, not a recaptured baseline.

Current native verification uses `scripts/verify-rust-product.py`, `compare-rust-backend.py`, `verify-rust-upgrade.py` and the Cargo test suites. The native application never invokes the comparison checkout.
