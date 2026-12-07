# Native migration evidence

Evidence is tied to the source revision, executable hash, harness and platform recorded in each file. A successful old report does not verify subsequent fixes. The native backend is implemented, Bun runtime sources/dependencies are removed, and the complete Windows/Linux artifact gates passed for the coordinated candidate. Working-installation cutover and tagged release publication are separate actions.

## Accepted native product

[CI 47857442835](ci-47857442835/README.md) completed successfully on both Windows and Linux for head `6ba9991`. Each platform passed 634 product checks, 28 upgrade/rollback checks, nine paired comparisons, 18 native browser cases, 595 extracted-product checks, sibling Trust discovery and the negative cleanup gate. All six reset→unchanged reindex assertions pass in both the ordinary and extracted product runs. Exact source merge, binaries, UI and ZIP hashes are preserved in the linked raw reports.

The [performance review](performance-review.md) retains substantial export regressions on both platforms and the additional Windows regressions. Metadata savings use the documented tokenizer proxy. The old Windows child-PID observation below remains unexplained and unreproduced in the complete diagnostic run; no assertion was filtered or disabled to obtain green.

## Parallel acceptance follow-up

[CI #64](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47861612426) passed on both platforms for exact source `3a0ffdd44b5d1654cd9435158168f98f02f2e85b`. It retains strict path suffix comparisons, restores two independent HTTP/WS regressions, adds native startup error context and partial-publication recovery coverage, and orders discovery-file observation after the native startup banner. Linux/Windows passed 180/183 Cargo tests, 634 product checks, 28 upgrade checks, nine paired comparisons, 18 browser cases and 595 extracted-product checks. [PR8](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/pull/8) records exact artifact hashes, raw evidence links and the separate same-run performance review. Neither this run nor a later integration relabels the checked-in `6ba9991` evidence.

## Integrated follow-up observations

The coordinated head `3de2deb` has two distinct results: [PR CI #68](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47867289549) passed both platforms, while [push CI #67](ci-47867276427-windows-failed/README.md) passed Linux and failed the Windows full-index child-count assertion after product 634/0 and upgrade 28/28. The failed Rust sample has no creation-time identity; the exact PID match to `vctip` in cleanup is retained without claiming a proven cause. [Windows process-probe correction](windows-process-probe.md) documents the separate PPID-only model defect, conservative creation-time checks and unchanged cardinality requirements. The failed raw evidence remains unchanged and is not superseded by the successful parallel run.

## Windows and Linux acceptance at aa9d7b1

[CI #59](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47849225306) completed successfully on the exact pushed commit `aa9d7b122a6c5cf25716a3a56e5731a778938f3b`. [The continuation evidence](continuation/README.md) preserves raw reports, source/artifact hashes, the separate clean local build, and the measured export regressions.

| Gate | Ubuntu 24.04 | Windows 2022 |
|---|---:|---:|
| Cargo workspace passed | 179 | 182 |
| Explicit real Trust passed | 2 | 1 |
| UI unit / native browser passed | 35 / 18 | 35 / 18 |
| Complete product with independent Bun passed | 628 | 628 |
| Upgrade/rollback checks passed | 28 | 28 |
| Paired full/edit/delete comparisons passed | 9 | 9 |
| Extracted product checks passed | 589 | 589 |

The recorded executable implementation is subsequently retained in the integrated branch. A final acceptance follow-up keeps the exact raw path suffix when normalizing Windows roots, restores two unique HTTP regressions after integration, and includes the new outer-cleanup failure gate. Its exact-head CI is separate from the successful aa9d7b1 run; the earlier reports are not relabelled.

CI #61 subsequently passed on Ubuntu but Windows encountered an access error during startup of one shutdown scenario. The [continuation report](continuation/README.md#ci-61-windows-startup-failure-and-observer-correction) retains that failure, the CI #63 control that disproved the first delete-sharing design, and the replacement readiness-ordered observer. It also covers native startup context and partial-publication recovery. The corrected head `3a0ffdd` subsequently passed the complete Windows/Linux CI #64 described above; this does not change the recorded outcomes or hashes of CI #61 and #63.

## Earlier coordinated candidate

The histories of PR #6 and PR #7 are preserved in candidate `352c9ed`. [CI 47851577622 and its checked-in raw reports](ci-47851577622/README.md) establish complete Linux acceptance (628 product checks, 18 browser cases, 589 extracted-product checks plus sibling Trust and the cleanup-failure regression). Windows passed all Cargo/real-Trust tests, 628 product checks and 28 upgrade checks, then failed the paired benchmark's cold-child assertion. Its downstream browser/archive gates did not run. The old benchmark lost the runtime/pair/process identity on failure; a diagnostic follow-up retains those observations and partial JSON without weakening the assertion. This checkpoint does not establish complete Windows acceptance.

## Focused follow-up checks

The new [reset/reindex scenario](reset-reindex-linux-36ad.json) executed 96 real-product checks successfully on the already built clean 36ad Linux executable. It explicitly clears all nine fact tables, reindexes unchanged source bytes, compares every semantic row and awaits the new Trust child. This is harness verification on the recorded older executable, not a relabelled final candidate build.

The diagnostic benchmark change preserves strict child assertions and records partial failure evidence atomically. [One actual Linux Rust sample](benchmark-diagnostics-linux.json) passes; [controlled child-PID injection](benchmark-diagnostics-injected-failure.json) fails with unknown process state and API errors retained. The committed unittest suite also verifies a nonzero subprocess exit with durable failed JSON and preservation of the primary failure when workspace cleanup fails. These checks do not determine the cause of the earlier Windows observation; the next real Windows run provides process identity.

## Earlier CI observations

[Run 47839177899](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47839177899), PR head `41997efd623249b86ff2f03ab36647b7564e00e1`:

| Platform | Observed outcome |
|---|---|
| Linux x64 | Entire job passed: Cargo/real Trust, 622 product assertions, store cost workload, upgrade/rollback, paired comparison, framing/shutdown/package, 18 browser cases, extracted archive 583 assertions and sibling Trust discovery. |
| Windows x64 | UI and Clippy passed. One export byte-golden failed because checkout converted the Markdown fixture to CRLF. This run does not establish Windows release acceptance. LF-only attributes and native fixture-path instantiation are included in the following revision. |

Linux release ZIP from that CI run: 7,647,067 bytes, SHA256 `5307537c8810dcee8448489ae1543ba355dd35db2292c589ba193f67a389959d`. Evidence artifact `16068768824`; product artifact `16069051881`. The local release build below is a separate artifact and has its own hashes.

Follow-up [run 47842376741](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47842376741) tests head `cebccb46de438f6be2838032fec37d888ca84931`. Windows Clippy and every Cargo target except `source_contract` passed. Its remaining fixture used the Windows device name `nul.st`; prefixing only the temporary filename preserves the source bytes/hash under test. Further reviewed fixes cover coherent multi-query resources, WebSocket upgrade/shutdown ownership, bounded dashboard aggregates and exact absolute `removedFiles` parity. Their final run must replace this pending status before claiming completed cutover acceptance.

## Reviewed native integration checkpoint

[Run 47844307265](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47844307265), PR head `36ad8533d452293ad1b7f16abf6f69eadd70bc9b`, includes the coherent-resource, WebSocket lifetime, SQL aggregate, absolute removed-file and Windows NUL-fixture fixes. Its complete Linux job passed: 627 product assertions, 18 browser cases, extracted archive 588 assertions plus sibling Trust, real Trust, upgrade, cost, framing and shutdown. Cargo reported 174 passed / 0 failed / 2 ignored; both real-Trust cases were run explicitly in the separate gate.

The CI source manifest records the synthetic PR merge revision `1097e94a5c2820e881359eac5193b3cb5e316431`; it must not be relabelled as the branch head. The [CI build manifest](ci-47844307265-linux-build.json) and [paired report](ci-47844307265-linux-paired.json) preserve that provenance. CI ZIP: 7,658,531 bytes, SHA256 `763eb3b8ed47aad8aafb682ee1ec97662446902a0891cd8c64c1f1e08f33e4ae`. [Complete CI evidence](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47844307265/artifacts/16072255501).

The separate clean local branch-head build is [build-release-linux-36ad.json](build-release-linux-36ad.json), with [627/0 product replay](product-release-linux-36ad.json) and [nine paired semantic comparisons](paired-release-linux-36ad.json). These are distinct executables from the CI artifact. Windows on this source passed Clippy, all Cargo targets, store cost and real Trust. Product replay reached 624 successful assertions; three paired comparisons exposed the lowercase temporary-root spelling returned by Trust in symbolic-reference target paths. The [captured failures](windows-36ad-normalization-failures.json), five committed unittest cases and [38 additional normalization checks](windows-root-normalization-checks.json) show the scoped fix. Only `path`, `file_path` and `target_file` fact columns receive Windows-aware temporary-root matching. Suffixes remain exact; opaque IDs and metadata retain the original case-sensitive prefix logic. All three captured failures become equal, changing only the affected `target_file` on each side. The following full PR7 integration includes that harness fix plus UI/delivery changes and requires its own Windows/Linux CI result.

## Checked-in reports

| File | What it establishes |
|---|---|
| [build-release-linux-41997.json](build-release-linux-41997.json) | Clean native release build of `41997ef`; app/Trust/assets/lock hashes and pinned dependency identity. |
| [product-release-linux-41997.json](product-release-linux-41997.json) | 622 successful external assertions on that release. Includes actual Linux child-process ownership and cold no-op checks. The removed-file path assertion has the qualification below. |
| [paired-release-linux-first.json](paired-release-linux-first.json), [paired-release-linux.json](paired-release-linux.json) | Two runs on identical clean release artifact hashes; three semantic full/edit/delete comparisons per run, startup, application/child RSS, query/export distributions and no-op DB/WAL invariance. |
| [performance-review.md](performance-review.md) | Review of observed regressions above 10%, original tail spikes, targeted repeat and retained publication guarantees. |
| [store-cost-linux.json](store-cost-linux.json), [store-cost.md](store-cost.md) | 27 measured synthetic queries, four active cancellations and two publication corpora, with exact cardinalities and VM/write counts. This local debug build records its dirty working tree; the same workload also passed the clean Linux CI run above. |
| [graph-cost-before-index.json](graph-cost-before-index.json) | Before-fix query costs retained to explain the indexed-adjacency correction. |
| [upgrade-debug-linux.json](upgrade-debug-linux.json) | 28 upgrade/rollback checks using a real Bun-created v5 database, closed SQLite backup, Rust operations, restore and original-runtime reopen. The file records the exact compared binaries. |
| [mcp-metadata.json](mcp-metadata.json) | Token proxy for complete tool metadata: baseline 2,037; native 1,810 plus 46 for JSON-serialized initialize instructions. This is not a Claude-tokenizer or end-to-end agent benchmark. |
| [delivery-negative-linux.json](delivery-negative-linux.json) | Dirty Trust, stale/wrong build metadata and corrupted archive refusals. |

## Late archive-cleanup regression

The integrated archive verifier fails explicitly if final extraction-directory cleanup raises after otherwise successful product checks. [Fault-injection evidence](archive-cleanup-failure-linux.json) records an actual verifier exit 1 / `passed:false` following 589 successful product assertions, sibling Trust and closed executable handles, with no forcibly killed processes. The [fixture provenance](archive-cleanup-fixture-provenance.json) identifies the clean 36ad ZIP and the matching genuine UI assets used for that harness review. It does not claim that ZIP contains the later merged UI.

`scripts/test-rust-archive-cleanup.py` preserves this executable regression in CI. It changes only the verifier module's local `TemporaryDirectory` binding, performs real cleanup, then raises the recorded exception. The test passes only if the underlying verifier reports failure after successful product checks; it never converts an unrelated product failure into acceptance.

## Earlier local checkpoints

`build-release-linux.json`, `archive-release-linux.json`, `archive-product-release-linux.json` and `product-debug-linux.json` preserve the first complete local build/replay. The build manifest explicitly records `source.dirty: true`; its archive is not the final clean release or the CI ZIP. Archive replay was 566 assertions; the earlier debug product replay was 605. These files are retained for audit rather than silently relabelled as current.

The earlier full-product harness incorrectly allowed a relative native `removedFiles` string under a test label `D-WORKSPACE-relative-path`. The approved D-WORKSPACE contract never authorized that change: strings inside arrays remain absolute in the Bun presenter. The raw old reports retain the historical assertion name; the corrected harness and implementation compare the same absolute path for both runtimes. Their old passing count is not evidence for this corrected edge case.

`bun-removal-audit.md` records the pre-deletion inventory. Its original remaining-proof table is a dated audit point. Subsequent product, graph cost, oversized-source, upgrade and real slow-TCP-client checks supersede the corresponding gaps. The actual tracked backend source/dependency deletion is visible in the migration diff; the React UI, its build/test dependencies and immutable baseline fixtures remain intentionally.

## Scope boundaries

These checks preserve the supported ST extraction and graph semantics. They do not prove complete IEC 61131-3 analysis, dependency-wide semantic reanalysis, arbitrary Windows UNC/8.3/long-path configurations, an atomic whole-vault transaction, external-editor CAS or universal power-loss durability. FSM output remains an explicitly labelled candidate view. Input size and telemetry budgets are published in the target contract. None of these boundaries is implemented through a Bun fallback.
