# Coordinated candidate: CI 47851577622

[Workflow run](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47851577622).

The branch candidate is `352c9edaa0b96fcca82e6258a87714de6f6d248b`, a merge preserving both migration histories. GitHub built clean synthetic PR merge `23e9a924437ee318a9c50a92928c9ccb66eb61b5`; its tree `fa3b29717eb137f9e52eb7496b8c3c4374881e38` is identical to the candidate tree. Trust is pinned to `6666e94ca8231ba45d951137b086dabe9f1ab66b`.

## Observed gates

| Check | Linux x64 | Windows x64 |
|---|---:|---:|
| Cargo workspace | 177 passed, 2 ignored | 180 passed, 1 ignored |
| Separately executed real Trust | 2 passed | 1 passed |
| UI unit | 35 passed, 116 assertions | 35 passed, 116 assertions |
| Product with baseline | 628 passed, 0 failed | 628 passed, 0 failed |
| Upgrade/backup rollback | 28 passed | 28 passed |
| Paired benchmark | 9/9 semantic comparisons | Failed before writing report |
| Framing/shutdown/native dependencies | Passed | Not executed after benchmark failure |
| Native browser | 18 passed | Not executed after benchmark failure |
| Extracted archive | 589 passed, sibling Trust passed | Not executed after benchmark failure |
| Late cleanup error rejection | Passed: underlying verifier exits 1 | Not executed after benchmark failure |

Linux job `146741376258` completed successfully. Its [product artifact](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47851577622/artifacts/16074912664) and [evidence artifact](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47851577622/artifacts/16075061192) were downloaded and checked against their digests. The [download verification](linux/download-verification.json) records archive, executable and raw-report hashes. The native ZIP is 7,658,513 bytes, SHA256 `ca59d9a1cfdfdf4c2953dc750151774a37f726c93b22a80f27d3766d6a60f26c`. Its Linux dependency report requires glibc 2.39.

Windows job `146741376422` failed at `compare-rust-backend.py` with `Cold no-op started an analyzer child`. The [original traceback excerpt](windows/paired-failure-excerpt.txt) identifies the gate. The original harness did not record the failing runtime, pair or child identity and wrote its JSON only after all samples. Consequently no Windows paired timing report exists for this run. The exception only establishes a nonempty PID list; it does not identify that process as Trust or prove the cause of the observation. The successful product/upgrade reports do not replace the failed gate. [Windows evidence artifact](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47851577622/artifacts/16075246661).

Raw JSON and test logs below retain their original bytes. Subsequent harness diagnostics preserve runtime/pair/phase, process identity and partial failure reports while retaining the same strict verdict. A later successful complete Windows job is required for native cutover acceptance.

## Reports

| Scope | Linux | Windows |
|---|---|---|
| Build provenance | [Manifest](linux/build-artifacts.json) | [Manifest](windows/build-artifacts.json) |
| Full product | [Product](linux/product-verification.json) | [Product](windows/product-verification.json) |
| Upgrade/rollback | [Upgrade](linux/upgrade-rollback.json) | [Upgrade](windows/upgrade-rollback.json) |
| Store workload | [Store](linux/store-cost.json), [SQLite profile](linux/sqlite-profile.json) | [Store](windows/store-cost.json), [SQLite profile](windows/sqlite-profile.json) |
| Paired measurements | [Benchmark](linux/paired-benchmark.json) | No completed report |
| Distribution | [Native imports](linux/native-package.json), [extracted archive](linux/extracted-archive.json) | Not executed |
| Cleanup fault injection | [Expected rejection](linux/archive-cleanup-failure.injection.json) | Not executed |

The immutable-baseline and language-analysis limits in the parent evidence index continue to apply. These small corpora do not establish industrial-project performance or every Windows path/environment combination.
