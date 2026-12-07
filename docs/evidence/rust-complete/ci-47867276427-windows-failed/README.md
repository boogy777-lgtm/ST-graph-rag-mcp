# Windows paired failure: run 47867276427

[Push CI run](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47867276427), Windows job `146796898980`, PR8 head `3de2deb144c5753e5c429c6ed2e9a20d3d403021`.

The full product passed **634/0** and upgrade/rollback passed **28/28**. The paired verifier then failed for **Rust, pair 0, phase `full-index`**: parent PID **3472**, reported child PIDs **3740** and **5304**, while the assertion required exactly one retained Trust child. The partial report retains `passed: false` and `incomplete: true`. Later browser, package and archive gates were skipped.

The same job log later records:

```text
2026-12-07T16:39:20.1951562Z Terminate orphan process: pid (5304) (vctip)
```

This is an exact PID match with one reported child. The failed Rust sample has **no captured parent/child creation times, image records, raw PPIDs or identity API outcomes**. The cardinality assertion ran before the rich cold-no-op observations. The preceding successful Bun sample has identity data for different processes; it cannot supply the missing Rust identity.

**PID reuse is not an established cause of this failure.** The cleanup line does not establish creation order or ownership. Missing identity data must not be interpreted as successful API queries or an observed dead process. The failed run remains failed; no PID filtering or semantic normalization was applied to these records.

The raw JSON files and complete decoded job log are copied without byte conversion. Existing `-text` attributes preserve their retrieved line endings. Artifact `16081332912` had ZIP SHA256 `4ed48b893520a5e7f59527b0843e6df74db84a1421a6861ba1f755e43936f559`.

| Preserved file | Bytes | SHA256 |
|---|---:|---|
| `paired-benchmark.json` | 15863 | `51a3a15257d1e8621fcd3b48762441416d24cfb3f26e55f47c257a9bbdb9f3dc` |
| `build-artifacts.json` | 2114 | `82b1a004486cbeb8467a2aa82c75f9771f3357437080cd00b75f6da7337fa994` |
| `windows-job.txt` | 162620 | `ce42cbd8ead6d39e87216fe9cd26a286f0867c6ae9fa23abb421cf1ecf4455f6` |

`summary.json` records the failure context, absent observations, build identities and these checksums. No new benchmark or rerun was performed while preserving this evidence.
