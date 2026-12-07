# Complete native acceptance: CI 47857442835

[Workflow run](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47857442835): both Windows and Linux jobs completed successfully.

The tested PR head is `6ba9991d07e3a75fb5a4befbe7a5aac00870d0f7`. GitHub built clean synthetic merge `216db8cc69c0814df0c6ca13253498b039015356`; its source tree `9c4865b63cd59e0962f281b8ee7d98cecca178a4` matches the branch candidate exactly. The coordinated history includes PR #7 through `352c9ed`. Trust is the exact gitlink `6666e94ca8231ba45d951137b086dabe9f1ab66b`. Subsequent documentation commits do not relabel these binaries or their hashes.

## Executed gates

| Gate | Linux x64 | Windows x64 |
|---|---:|---:|
| Harness regression tests | 9 passed | 9 passed |
| UI unit tests | 35 passed, 116 assertions | 35 passed, 116 assertions |
| Cargo workspace | 177 passed, 2 ignored | 180 passed, 1 ignored |
| Explicit real Trust tests | 2 passed | 1 passed |
| Full product with immutable Bun comparison | 634 passed, 0 failed | 634 passed, 0 failed |
| Existing database upgrade/backup rollback | 28 passed | 28 passed |
| Paired full/edit/delete semantic comparisons | 9/9 | 9/9 |
| Framing | 62 passed | 62 passed |
| Signal shutdown | 6 passed | 7 passed |
| Native dependency and isolated launch checks | Passed | Passed |
| Browser/accessibility against embedded Rust UI | 18 passed | 18 passed |
| Extracted product | 595 passed, 0 failed | 595 passed, 0 failed |
| Sibling Trust with no explicit path/runtime PATH | Passed | Passed |
| Executable handles closed; forced cleanup PIDs | True; [] | True; [] |
| Late cleanup error rejection | Expected exit 1 / passed:false | Expected exit 1 / passed:false |

All six `real-reset/*` assertions pass in the main product and extracted-product runs: populated reset, empty fact tables, ordinary reindex of unchanged bytes, equality of all semantic rows, one owned Trust child and awaited child shutdown. The negative cleanup gate passes only after the underlying verifier correctly rejects the injected error following 595 otherwise successful checks. The injection changes only the archive verifier's local temporary-directory binding and performs real cleanup.

The store workload records 27 query measurements, four active cancellations and two publication corpora. The paired benchmark uses three alternating Bun/Rust pairs and 20 separate startup samples per runtime. Its `passed:true` is semantic acceptance; performance regressions are reviewed separately in [performance-review.md](../performance-review.md).

## Artifact integrity

| Artifact | Bytes | SHA256 |
|---|---:|---|
| linux Application | 11,890,808 | `69311b8799813d1f202d18af113dedeb306efd9b8647178bd8da0240506bb8a9` |
| linux Trust | 6,257,176 | `d543208f4c2a47539e76cdca5ebf7869a5211332d9811daa2ffd72fe12960509` |
| linux ZIP | 7,659,110 | `2a747591ec5387a9811e7e4adfc5d984371cef6082a2901db1c4ebb520570c50` |
| windows Application | 13,615,616 | `da44af7efb206b395c5d4f33b0c6318db9bc1f08aceb69c75392fbe275fb95c3` |
| windows Trust | 5,899,264 | `be8c37ba8478d075116a9bb850ca2166941bcfe755af2c6c254e64a60eedc605` |
| windows ZIP | 7,723,283 | `615555950e1f63f7f843af99cbc3cb5b8b0861d5df81bdcebab95fcd284b29f8` |

Both downloaded product bundles were checked against GitHub artifact digests, ZIP checksum sidecars, embedded `BUILD.json`, extracted executable bytes and all related reports. Linux [download verification](linux/download-verification.json) and Windows [provenance review](windows/provenance-review.json) retain the checks. Linux native imports require **glibc 2.39**; Windows imports are system DLLs. The archives contain the native app and pinned Trust, with no Bun/Node runtime or external SQLite library.

| Platform | Product artifact | Complete CI evidence |
|---|---|---|
| Linux | [16077092984](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47857442835/artifacts/16077092984) | [16077816498](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47857442835/artifacts/16077816498) |
| Windows | [16077042168](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47857442835/artifacts/16077042168) | [16077951314](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47857442835/artifacts/16077951314) |

## Raw reports and limits

| Evidence | Linux | Windows |
|---|---|---|
| Build | [Manifest](linux/build-artifacts.json) | [Manifest](windows/build-artifacts.json) |
| Product | [634 checks](linux/product-verification.json) | [634 checks](windows/product-verification.json) |
| Upgrade/rollback | [28 checks](linux/upgrade-rollback.json) | [28 checks](windows/upgrade-rollback.json) |
| Paired measurements | [Benchmark](linux/paired-benchmark.json) | [Benchmark](windows/paired-benchmark.json) |
| Archive | [595 checks and sibling Trust](linux/extracted-archive.json) | [595 checks and sibling Trust](windows/extracted-archive.json) |
| Cleanup rejection | [Fault injection](linux/archive-cleanup-failure.injection.json) | [Fault injection](windows/archive-cleanup-failure.injection.json) |
| Store workload | [Store](linux/store-cost.json), [SQLite](linux/sqlite-profile.json) | [Store](windows/store-cost.json), [SQLite](windows/sqlite-profile.json) |

The raw JSON/test logs preserve original bytes, including Windows CRLF. Cross-platform source-input hashes can differ because of checkout line endings; artifact hashes always identify the actual binary/UI bytes.

The earlier Windows cold-child failure in [run 47851577622](../ci-47851577622/README.md) remains unexplained. This run retained the same strict PID verdict and recorded process identity; all six samples on each platform have empty child lists before and after cold no-op. No runtime fix is claimed for the earlier observation, and its unsuccessful report is retained. The diagnostic harness remains active for future failures.

These gates establish the declared product/corpus scope on the recorded Windows Server 2022 and Ubuntu 24.04 runners. They do not prove every UNC/8.3/long-path environment, industrial-project performance, full language analysis, whole-vault atomicity, external-editor CAS or universal power-loss durability. Switching the user's working installation and publishing a tagged release are separate deployment actions described by the cutover guide.
