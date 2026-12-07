# Native migration evidence

Evidence is tied to the source revision, executable hash, harness and platform recorded in each file. A successful old report does not verify subsequent fixes. The native backend has been implemented and the Bun runtime sources/dependencies removed; final Windows/Linux acceptance of the integrated cutover revision is tracked separately.

## CI observations

[Run 47839177899](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47839177899), PR head `41997efd623249b86ff2f03ab36647b7564e00e1`:

| Platform | Observed outcome |
|---|---|
| Linux x64 | Entire job passed: Cargo/real Trust, 622 product assertions, store cost workload, upgrade/rollback, paired comparison, framing/shutdown/package, 18 browser cases, extracted archive 583 assertions and sibling Trust discovery. |
| Windows x64 | UI and Clippy passed. One export byte-golden failed because checkout converted the Markdown fixture to CRLF. This run does not establish Windows release acceptance. LF-only attributes and native fixture-path instantiation are included in the following revision. |

Linux release ZIP from that CI run: 7,647,067 bytes, SHA256 `5307537c8810dcee8448489ae1543ba355dd35db2292c589ba193f67a389959d`. Evidence artifact `16068768824`; product artifact `16069051881`. The local release build below is a separate artifact and has its own hashes.

Follow-up [run 47842376741](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47842376741) tests head `cebccb46de438f6be2838032fec37d888ca84931`. Windows Clippy and every Cargo target except `source_contract` passed. Its remaining fixture used the Windows device name `nul.st`; prefixing only the temporary filename preserves the source bytes/hash under test. Further reviewed fixes cover coherent multi-query resources, WebSocket upgrade/shutdown ownership, bounded dashboard aggregates and exact absolute `removedFiles` parity. Their final run must replace this pending status before claiming completed cutover acceptance.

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

## Earlier local checkpoints

`build-release-linux.json`, `archive-release-linux.json`, `archive-product-release-linux.json` and `product-debug-linux.json` preserve the first complete local build/replay. The build manifest explicitly records `source.dirty: true`; its archive is not the final clean release or the CI ZIP. Archive replay was 566 assertions; the earlier debug product replay was 605. These files are retained for audit rather than silently relabelled as current.

The earlier full-product harness incorrectly allowed a relative native `removedFiles` string under a test label `D-WORKSPACE-relative-path`. The approved D-WORKSPACE contract never authorized that change: strings inside arrays remain absolute in the Bun presenter. The raw old reports retain the historical assertion name; the corrected harness and implementation compare the same absolute path for both runtimes. Their old passing count is not evidence for this corrected edge case.

`bun-removal-audit.md` records the pre-deletion inventory. Its original remaining-proof table is a dated audit point. Subsequent product, graph cost, oversized-source, upgrade and real slow-TCP-client checks supersede the corresponding gaps. The actual tracked backend source/dependency deletion is visible in the migration diff; the React UI, its build/test dependencies and immutable baseline fixtures remain intentionally.

## Scope boundaries

These checks preserve the supported ST extraction and graph semantics. They do not prove complete IEC 61131-3 analysis, dependency-wide semantic reanalysis, arbitrary Windows UNC/8.3/long-path configurations, an atomic whole-vault transaction, external-editor CAS or universal power-loss durability. FSM output remains an explicitly labelled candidate view. Input size and telemetry budgets are published in the target contract. None of these boundaries is implemented through a Bun fallback.
