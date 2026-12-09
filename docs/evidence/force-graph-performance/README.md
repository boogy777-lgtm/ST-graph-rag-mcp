# Force-graph performance evidence

This evidence describes the intentional `D-DASHBOARD-FORCE` visual change. The final **32/32 process pass is a semantic and within-implementation determinism result**. Timing and allocation outcomes are mixed; it is not an optimization or universal allocation non-regression pass. See [the report](../../GRAPH-PERFORMANCE.md) for phase costs and recorded tradeoffs.

## Accepted run

| File | Meaning |
|---|---|
| [accepted-observations.json](accepted-observations.json) | All 32 process observations, source and binary identities, exact geometry/semantic checks, timing/allocation samples and summaries. |
| [accepted-raw-streams.json](accepted-raw-streams.json) | Every stdout/stderr stream as an exact UTF-8 string, keyed by its original filename, with SHA-256 and byte count. |
| [analysis.json](analysis.json) | Phase statistics independently derived from raw samples, per-pair frame medians, semantic counts and geometry counts. |
| [build-provenance.json](build-provenance.json) | Baseline revision, measured candidate source manifest, toolchain/profile, build commands, artifact hashes and post-build source check. Local merge references are context only. |
| [environment.json](environment.json) | OS, CPU, filesystem and measurement isolation limits. |
| [perf_dashboard-measured.rs](perf_dashboard-measured.rs) | Exact measured candidate harness after the fresh-context setup correction. |
| [perf_dashboard-baseline.rs](perf_dashboard-baseline.rs) | Unmodified harness from the pinned PR #11 baseline. |
| [run_observations.py](run_observations.py) | Observational AB/BA runner. Imports the unchanged repository validator and preserves its within-implementation equality checks. |
| [measurement-accepted.log](measurement-accepted.log) | Completed process order and final success status. |
| [harness-unit.log](harness-unit.log) | Captured native example test output: 2 passed. |

The accepted build logs are [baseline timing](baseline-build-timing.log), [baseline allocations](baseline-build-allocations.log), [candidate timing](candidate-deterministic-build-timing.log), and [candidate allocations](candidate-deterministic-build-allocations.log). [Package-clean output](clean-before-candidate.log) records removal of UI artifacts before the candidate implementation was first compiled. The normal and allocation executables were preserved separately; executables themselves are not checked into this evidence directory.

## Rejected attempt retained

The first corpus stopped at process 25/32 because a repeated candidate filter run changed full/visible mesh hashes. It is not included in the accepted summary. The final setup uses a fresh egui context after physics settles, then runs the ordinary warmup; no equality guard was weakened.

| File | Meaning |
|---|---|
| [rejected-adaptive-observations.json](rejected-adaptive-observations.json) | Original incomplete corpus, explicit failure status and collected samples. |
| [rejected-adaptive-raw-streams.json](rejected-adaptive-raw-streams.json) | All exact original stdout/stderr streams, including the failing observation. |
| [rejected-adaptive-analysis.json](rejected-adaptive-analysis.json) | Actual differing fields and the unproven font-atlas-history hypothesis. |
| [rejected-adaptive-build-provenance.json](rejected-adaptive-build-provenance.json) | Original source manifest, build commands and original candidate executable hashes. |
| [perf_dashboard-rejected-adaptive.rs](perf_dashboard-rejected-adaptive.rs) | Exact rejected harness before fresh-context setup. |
| [measurement-rejected-adaptive.log](measurement-rejected-adaptive.log) | Original process order and validator failure. |

The original [candidate timing](candidate-build-timing.log) and [candidate allocation](candidate-build-allocations.log) build logs belong to that rejected corpus. An [intermediate fresh-context build](candidate-intermediate-fresh-context-build-timing.log) preceded the final explicit `FullOutput` cleanup adjustment and has no timing corpus attributed to it.

## Integrity and reconstruction

[evidence-manifest.json](evidence-manifest.json) hashes every other file in this directory. In either raw-stream archive, `files[original_filename].text.encode("utf-8")` reconstructs the original bytes; verify against the corresponding `bytes` and `sha256` fields. The original observation records' `stdoutFile` and `stderrFile` names resolve to those entries. This consolidation retains failures and empty stderr files without storing scores of separate tiny files.

The baseline is remote revision `4b32cdf4b23fac5f4607b92d9da5488ccc158291`. Candidate provenance is the exact recorded native source manifest, rechecked against the integrated working tree after both final builds. Local contextual merge SHAs are not claimed to exist on the remote. Source filenames and executable paths record the actual measurement workspace; use the portable reproduction command in the report for another checkout.
