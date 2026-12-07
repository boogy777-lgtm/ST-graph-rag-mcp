# Native release pipeline

The active distribution is a ZIP containing the native Rust application, its separately built Trust LSP, documentation, licenses and BUILD.json. The application version comes from Cargo.toml. The root package.json is private source tooling. Native ZIP archives are the supported Windows/Linux distribution; this continuation preserves that publication boundary.

## One pinned product build

The application repository records an exact trust-platform gitlink. Both regular CI and release CI build that revision with locked dependencies. They do not download releases/latest or silently move an existing Trust checkout. The builder initializes a missing or empty submodule automatically. The explicit --init-submodules option also initializes nested submodules after verifying an existing Trust checkout. An initialized mismatched or dirty checkout is rejected without reset.

| Input | Owner |
|---|---|
| Rust version | rust-toolchain.toml |
| Application dependencies | Cargo.lock |
| Trust source and dependencies | gitlink and trust-platform/Cargo.lock |
| Dashboard dependencies | src/ui/bun.lock |
| Build and staging | scripts/build-rust.py |
| Native archive and provenance | scripts/package-rust.py |
| Acceptance | .github/workflows/rust-ci.yml |

Bun 1.4.5 builds/tests React assets and creates an isolated immutable Bun comparison executable in CI. Neither runtime is shipped inside or invoked by the Rust app.

## CI gates

ci.yml calls the reusable native-product workflow on Windows x64 and Linux x64. It builds UI assets, checks formatting/Clippy, runs Rust tests and real Trust integration, and builds release binaries. The separate comparison checkout is pinned to f01737183274778a2845e57c3a7043597e8eb6c4.

The release candidate must pass complete MCP/HTTP/CLI/WS replay, data equivalence, source and export limits, existing-database upgrade/backup rollback, paired measurements, malformed-frame recovery, shutdown and native-import checks. Both platforms run Chromium against the embedded Rust dashboard. Archive verification executes the extracted application and Trust outside the source checkout with no Bun/Node on the child PATH.

Reports retain raw samples, artifact SHA256, source/Trust revisions and UI/lockfile hashes. Passing an older R1 artifact is not evidence for a new product revision.

## Packaging and publishing

Local commands:

```bash
python scripts/build-rust.py --release
python scripts/package-rust.py --output dist-release
```

A clean release build uses --require-clean for both commands. The package checks that executable bytes still match the build manifest, verifies native dependencies for both binaries, and records the archive SHA256. scripts/verify-rust-archive.py then extracts the archive and runs the full product verifier with owned cleanup and file-handle checks. bun run smoke builds the archive and performs that extracted-product verification. Linux packages depend only on the documented GNU system libraries; Windows packages use system DLLs and static application CRT/SQLite.

release.yml runs the same native verification before publishing a version tag. Manual dispatch verifies the candidate without publishing a preview release. It verifies tag/application version, source revision, target set and archive checksums. Creating a tag or publishing a release is a separate repository action; building a migration PR does not publish one.

Native archives contain two executables. trust-hir-cli is a development utility and is not required by the server or included as a runtime dependency. CLI export uses the same application executable:

```bash
st-graph-rag-mcp export-obsidian WORKSPACE VAULT --no-mermaid
```

Keep a tested previous executable and a consistent database backup for rollback. See [RUST-CUTOVER.md](RUST-CUTOVER.md) for shutdown, backup, existing vault and recovery procedures.
