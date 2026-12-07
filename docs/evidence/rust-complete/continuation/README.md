# Continuation evidence

This directory records the additional native cutover verification after R1. The source revision and executable hashes are part of each result's scope; local measurements are separate from CI release artifacts.

## Clean local release at c7629fe

[Build provenance](local-build-c7629fe.json) records source `c7629fe70c8986c4df4b02335b98efad7d6e9e6c`, `source.dirty=false`, Rust 1.100.1 and Trust `6666e94ca8231ba45d951137b086dabe9f1ab66b`. The later Windows fixture and comparison-harness changes do not change executable implementation logic. They still require their own platform acceptance.

| Artifact | Bytes | SHA-256 |
|---|---:|---|
| Rust application | 11,932,392 | `88d06948bc8b13c2878af688a4761b2a87d706b2112d4c5fd8b725eb1c992a5b` |
| Pinned Trust LSP | 6,256,792 | `ab2464072b3e630c12ea156069eb929dde13891eb9d281e4c32ab993274f4680` |
| Local Linux archive | 7,673,529 | `78e74700a9974c2de4904871b3b6c046b965025afdd6c21578e2cae0e75debdd` |
| Independent Bun baseline application | 110,561,456 | `f656ee27e3df0a517628de3d62785503803d6a8885d45c0ba32bad2d02f5bc40` |

The immutable Bun source is `f01737183274778a2845e57c3a7043597e8eb6c4`. The local GNU application and Trust require glibc 2.39 or newer. The archive passed 584 product assertions and eight sibling-Trust/SQLite lifecycle checks; no process needed forced cleanup and both executable handles were released. Those counts describe that artifact and harness checkpoint, not a later CI replay.

## Local paired comparison

[The unchanged raw report](local-paired-c7629fe.json) contains three alternating pairs using separate copies of the same three-file source corpus and the same exact Trust executable. All nine full/edit/delete comparisons matched across the nine persisted semantic tables. Warm and cold no-op preserved facts, timestamps and WAL state; cold no-op started no Trust child.

| Measurement | Rust median, ms | Bun median, ms |
|---|---:|---:|
| Process launch through initialize and tools/list, 30 samples each | 3.18 | 106.82 |
| Full indexing, three pairs | 221.85 | 278.15 |
| Warm unchanged indexing | 1.29 | 1.35 |
| One-file edit | 57.57 | 56.82 |
| One-file deletion | 6.84 | 5.98 |
| Cold unchanged indexing | 5.53 | 15.27 |
| First full export | 1.51 | 4.68 |

The edit and deletion cases did not improve in this sample. The deletion median was approximately 14% higher, with an absolute difference below one millisecond. These small synthetic-corpus results do not establish throughput or latency on an industrial project, and the startup series is separate from the three-pair indexing series. The raw report retains both series, distributions and separate application/Trust memory observations.

## Existing database and rollback

[The unchanged upgrade report](local-upgrade-c7629fe.json) passed all 28 checks. It creates a real Bun v5 database, closes its writer, makes a SQLite backup, performs queries/no-op/edit/delete/export under Rust, closes the native owners, restores the backup and corresponding source files, then reopens under the original Bun executable. This establishes that explicit backup/restore procedure on the recorded corpus; it does not authorize concurrent writers or promise arbitrary future-schema backward compatibility.

The upstream negative archive-cleanup regression also ran against the same clean c7629fe ZIP. [Its unchanged injection report](local-cleanup-injection-c7629fe.json) records 589 successful product assertions before a deliberately injected outer cleanup exception. Actual extraction cleanup completed, sibling Trust checks passed, both executable handles were released and no process required forced cleanup. The exception correctly changed the archive verifier to exit 1 with `passed:false`; the regression fixture itself exited 0. Archive-verifier SHA-256: `96f2088d1b34f7567d3181750c83027520c438ce7dedf389b13e5d0170f9599f`. This is a new harness check against an older recorded binary, not a new local build.

## Platform acceptance

[CI #59](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47849225306) runs the exact pushed commit `aa9d7b122a6c5cf25716a3a56e5731a778938f3b`. These reports predate the acceptance follow-up at `654a9c7`: preserving raw path suffix spelling, retaining two HTTP tests after integration, adding the outer-cleanup failure gate and saving evidence. That follow-up preserved runtime/UI implementation source. The subsequent observer fix below also adds native startup error context and a partial-publication recovery test; its exact-head CI is separate.

### Ubuntu 24.04, x86_64-unknown-linux-gnu

The [complete job](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47849225306/job/146733146975) succeeded. [The collected summary](ci-47849225306-linux/summary.json) records source/toolchain identity, all artifact hashes and raw-report checksums. The nine adjacent reports are unchanged copies from the downloaded evidence artifact.

| Gate | Result |
|---|---:|
| Cargo | 179 passed, zero failed, two ignored |
| Explicit real Trust | 2 passed |
| UI unit / native browser | 35 / 18 passed |
| Complete product with independent Bun comparison | 628 passed |
| Existing database upgrade / rollback | 28 passed |
| Paired full/edit/delete semantic comparisons | 9 passed |
| Framing / shutdown | 62 / 6 passed |
| Extracted product / sibling Trust and SQLite lifecycle | 589 / 8 passed |

The extracted archive required no forced process cleanup and released both executable handles. The application is 11,890,808 bytes, SHA-256 `822a84dcf03ad32f0e46a261c0dbda7431017382f356e8bacf597b30df646b43`. The release ZIP is 7,658,507 bytes, SHA-256 `2755988e3d65cd37690b1e17849ef5f0b0a781d07ece41edd688ee2793eeb2e6`. Product artifact `16073382472` and evidence artifact `16074630654` were downloaded and their digests verified; the packaged binaries, embedded/sidecar manifest and archive execution/checksum records agree. Both application and Trust require glibc 2.39 and import only the accepted system libraries.

#### Export latency review for this CI artifact

The [raw paired report](ci-47849225306-linux/paired-benchmark.json), SHA-256 `0b0c56b1fd7727f213150ec5090e8fa164c67eddb06907072c25951693700325`, records a consistent export regression. The plan's greater-than-10% condition requires a documented review. All aggregated median/p95 comparisons above that threshold are listed below; sample counts are per runtime and values are milliseconds.

| Measurement | Samples | Bun | Rust | Absolute increase | Relative increase |
|---|---:|---:|---:|---:|---:|
| First full export, end-to-end median | 3 | 2.211576 | 6.583662 | 4.372086 | 197.69% |
| Incremental export, end-to-end median | 60 | 0.537864 | 3.393444 | 2.855580 | 530.91% |
| Incremental export, end-to-end p95 | 60 | 0.719716 | 4.404684 | 3.684968 | 512.00% |
| Incremental export, server durationMs median | 60 | 0 | 3 | 3 | Undefined: zero baseline |
| Incremental export, server durationMs p95 | 60 | 1 | 4 | 3 | 300.00% |

Incremental-export pair medians are Rust 3.432/3.415/3.308 ms against Bun 0.524/0.543/0.565 ms: every pair is slower. First-export observations are Rust 6.024/6.584/24.959 ms and Bun 2.212/2.536/2.201 ms; the large observation is retained, and three samples do not establish a reliable first-export p95. The faster local export observation does not invalidate this CI regression. The earlier [performance review](../performance-review.md) describes its own source/artifact checkpoints; its sub-millisecond incremental cost is not the result of this run.

Source-revision validation, captured render inputs, ownership and prior-hash checks, staged publication intents, manifest/cache recovery, file synchronization and the required `_index.md` write remain enabled. The measurements do not separate the cost of those mechanisms, filesystem behavior or scheduling, so no unmeasured cause is assigned to the delta. The disposition is a documented, retained export latency regression on this corpus, with no claim of export performance parity or an industrial-project SLA. All nine semantic comparisons passed independently of these timing results.

### Windows 2022, x86_64-pc-windows-msvc

The [complete Windows job](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47849225306/job/146733147610) succeeded. [The collected summary](ci-47849225306-windows/summary.json) records the artifact identities, nine unchanged raw-report checksums, exact DLL imports and individual shutdown cases.

| Gate | Result |
|---|---:|
| Cargo | 182 passed, zero failed, one ignored |
| Explicit real Trust | 1 passed |
| UI unit / native browser | 35 / 18 passed |
| Complete product with independent Bun comparison | 628 passed |
| Existing database upgrade / rollback | 28 passed |
| Paired full/edit/delete semantic comparisons | 9 passed |
| Framing / shutdown | 62 / 7 passed |
| Extracted product / sibling Trust and SQLite lifecycle | 589 / 8 passed |

All seven shutdown cases recorded `forcedKill:false`; native console `CTRL_BREAK_EVENT`, blocked output and closed output were exercised. Expected output-failure and abandoned-delivery outcomes remain explicit in the reports. Extracted execution required no forced process cleanup and released both executable handles. The application is 13,615,616 bytes, SHA-256 `86a4cc269d40442ea14fb6bf6529ce2aaaa1863018dd678870c23336dffda413`; the native ZIP is 7,722,683 bytes, SHA-256 `f019e9e5166a4f6bab6f94d92cb2f33323a348977eb0a33fc81b425de18bb8c1`. Product artifact `16075136641` and evidence artifact `16075251432` were downloaded and independently verified against GitHub digests, packaged binaries, manifests and archive execution/checksum records.

Both application and Trust import only the five permitted system DLLs recorded in the summary, with static MSVC CRT. Provenance records actual checkout bytes: Windows lockfile/toolchain-file hashes differ from Linux because of CRLF conversion and match the same pinned Git blobs after that conversion. Raw Windows JSON retains CRLF; `.gitattributes` disables newline conversion for these captured reports so their recorded hashes remain reproducible across checkouts.

#### Windows latency review

The [raw Windows paired report](ci-47849225306-windows/paired-benchmark.json), SHA-256 `3fa73fb42e6f0401e020d1459a0cc89b76cf046c2c28a0286a798b22bab930ca`, records the following aggregated median/p95 regressions above 10%. Sample counts are per runtime; values are milliseconds.

| Measurement | Samples | Bun | Rust | Absolute increase | Relative increase |
|---|---:|---:|---:|---:|---:|
| Warm no-op median | 3 | 1.573500 | 1.976200 | 0.402700 | 25.59% |
| One-file edit median | 3 | 57.087600 | 65.748700 | 8.661100 | 15.17% |
| Deletion median | 3 | 4.266200 | 5.100500 | 0.834300 | 19.56% |
| First full export, end-to-end median | 3 | 5.270900 | 96.284300 | 91.013400 | 1726.71% |
| Incremental export, end-to-end median | 60 | 1.485800 | 41.036850 | 39.551050 | 2661.94% |
| Incremental export, end-to-end p95 | 60 | 2.029800 | 46.123800 | 44.094000 | 2172.33% |
| Incremental export, server durationMs median | 60 | 1 | 40 | 39 | 3900.00% |
| Incremental export, server durationMs p95 | 60 | 2 | 45 | 43 | 2150.00% |

Incremental-export pair medians are Rust 40.753/41.037/40.950 ms against Bun 1.485/1.482/1.497 ms. All three observations of warm no-op, editing and deletion are also slower; editing exceeds 10% in two of three pairs. First-export observations are Rust 86.351/96.940/96.284 ms against Bun 5.450/5.271/5.148 ms. Three indexing/first-export observations support descriptive medians, not reliable tail estimates. Separate startup median/p95 improve to 18.151/20.180 ms from 99.889/107.465 ms; search, references and graph-query median/p95 do not regress in this run.

The disposition retains these measured regressions explicitly under the plan's review criterion. All nine semantic comparisons passed, and the source/snapshot/ownership/publication/recovery guarantees listed in the Linux review remain enabled. The measurements do not identify the contribution of individual mechanisms, filesystem behavior or scheduling, and do not establish that the additional export cost is unavoidable. Favorable startup, memory or query observations do not establish export performance parity or an industrial-project SLA.

Browser interaction/accessibility checks are distinct from native shutdown checks: Playwright forces its Windows fixture process tree to stop, so successful Windows browser tests do not establish graceful Python fixture teardown.

## CI #61 Windows startup failure and observer correction

[CI #61](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47853820931) tested clean source `654a9c7defd52caa1ae185ad1f7af8a3b5f31f08`. Ubuntu passed every gate, including the new negative archive-cleanup regression. Windows passed its 182 Rust tests, explicit real Trust, 628 product checks, upgrade/rollback, paired comparisons and framing, then failed one of seven shutdown scenarios during startup. Its browser/archive gates were not run and no Windows product ZIP was uploaded. The [failed-run summary](ci-47853820931-windows-failed/summary.json), [unchanged shutdown report](ci-47853820931-windows-failed/shutdown-contract.json) and [build manifest](ci-47853820931-windows-failed/build-artifacts.json) retain that outcome.

The failing `blocked-output` scenario received `Access is denied. (os error 5)` before discovery completed and before it applied output backpressure. The native startup banner was absent; stdio worker initialization occurs after that banner. The old message did not identify an operation or path, so the exact failing OS call cannot be established from that log alone.

The observer was polling an existing `ui.port` with ordinary Python reads while the application atomically replaced it. The first attempted correction opened the file with read/write/delete sharing. CI #63 rejected that design before native Windows compilation: ten Python tests passed, while the control expecting replacement to succeed over the held shared reader failed with Windows error 5. The [failed-control summary](ci-47858366323-windows-failed/summary.json) and [matching decoded job log](ci-47858366323-windows-failed/job.log) preserve the exact source `8655e016`, traceback and absence of native gates/artifacts. The ordinary-reader denial control passed.

Delete sharing alone therefore does not justify the attempted replacement on this runner. [Microsoft's rename contract](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_file_rename_information) distinguishes ordinary replacement from `FILE_RENAME_POSIX_SEMANTICS`, which explicitly permits a replaced destination to retain open handles. The unsupported ctypes reader and its incorrect positive expectation are removed; the passing Windows denial control remains as a recordable mechanism check.

The replacement observer waits for the application's complete startup-banner line, emitted after discovery publication, before opening `ui.port`. Stderr is collected with `read1(4096)` so the short banner is visible while the child keeps stdin open; the captured tail remains bounded at 64 KiB. No observer handle is held while the original discovery files are replaced. The existing eight-second startup deadline, polling interval, PID/health checks, post-shutdown handle checks, process exits, signal/backpressure assertions and atomic native publication remain intact. No process restart or broad filesystem retry is added.

The observer tests exercise a real child that emits the banner and stays alive with open input, chunked banner input, bounded diagnostic retention, no discovery reads before acknowledgement, and existing premature-exit/timeout/PID behavior. The Windows held-reader denial control executes only on Windows; portable observation tests do not substitute for the complete native Windows shutdown and archive gates.

Native startup diagnostics now distinguish workspace/runtime setup, signal registration, telemetry, HTTP/discovery and the individual discovery file operation/path. A Rust failure-path test makes `ui.url.txt` a directory after establishing a previous `ui.port`; startup must fail with context and restore the original port file. The observer conflict is a concrete defect addressed by the fix and is consistent with the CI symptom, while the added context preserves visibility of any different cause on a future run.

The supported semantic boundaries remain in the [parity matrix](../../../RUST-PARITY-MATRIX.md) and [cutover guide](../../../RUST-CUTOVER.md). All source-size, export ownership, bounded telemetry and dependency-reanalysis limitations continue to apply.
