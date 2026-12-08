# Issue 12: scoped identities and diagnostic deadlines

Contract: `D-SCOPED-IDENTITY`, extraction format **2**, SQLite schema **5**.
Related report: [issue #12](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/issues/12).

## Corrected behavior

The previous Rust extraction rebuilt storage IDs from a symbol's leaf name, discarding the owner already present in its LSP hierarchy. Two enum members named `FAULT` therefore collided within one file. The same issue affected nested type and method identities. Publication correctly rejected the complete transaction, so the file never acquired a successful index hash.

Extraction now preserves the complete supported symbol owner chain:

| Definition | Format 1 | Format 2 |
| --- | --- | --- |
| Top-level POU `Main` | `st:<file>:Main` | unchanged |
| Top-level type `E_Mode` | `st:type:<file>:E_Mode` | unchanged |
| Member `E_Mode.FAULT` | `st:<file>:FAULT` | `st:<file>:E_Mode.FAULT` |
| Member `E_Phase.FAULT` | `st:<file>:FAULT` | `st:<file>:E_Phase.FAULT` |
| Method `Motor.Run` | `st:<file>:Run` | `st:<file>:Motor.Run` |
| Variable owned by a method | `st:var:<old-pou-id>:<name>` | `st:var:<scoped-pou-id>:<name>` |
| Nested type symbol | `st:type:<file>:<name>` | `st:type:<file>:<owner>.<name>` |

Names presented to the user remain leaf names. IDs depend on names and ownership, not source line numbers, traversal order, or generated counters. `CONTAINS` endpoints and caller identities use the same qualified IDs. Variables and end lines attach to the matching declaration position, so two methods named `Run` retain their own variables and ranges. The public legacy scanner helpers keep their captured projection; the production extractor uses individual declaration records before that projection.

Pinned Trust can return flat type recovery symbols for incomplete `TYPE Owner` blocks without a `: STRUCT` declaration. For those existing symbols, extraction obtains the owner label from the corresponding closed source block after masking comments and literals. It does not manufacture an owner definition missing from the analyzer, create an edge to a nonexistent owner, or suppress the analyzer's diagnostics. Children beneath variable symbols describe their referenced type and are not traversed as new definitions.

## Reference resolution

Qualified references such as `E_Mode.FAULT` match the complete qualified definition name. SQLite first selects candidates through the existing leaf-name index; the core matcher checks the full owner chain. Windows drive colons remain part of the exact file prefix and are not split to recover an identifier.

The relink frontier includes old and new leaf and qualified names. Replacing a legacy definition, renaming or deleting its file, or recreating a definition therefore updates affected `USES_TYPE`, `CALLS` and structural edges without a graph reset. Resolving a file's references preserves their persisted insertion order and deduplicates overlapping frontier reads separately; an unchanged-source rebuild no longer sorts the public reference array by internal relationship ID. Ambiguous bare names remain unresolved. Existing unique bare-name resolution, kind filtering, local preference and strict target-file semantics remain unchanged; this change does not add complete IEC lexical visibility or infer enum-value uses from expressions.

## Variable declaration token

`D-DECLARATION-TOKEN`: a colon followed by `=` belongs to an assignment, not a variable declaration. Repeated named arguments inside multiline FB or aggregate initializers no longer produce duplicate variable rows. Real repeated declarations are not silently deduplicated. This correction shares extraction format 2, ensuring an unchanged source is reconsidered even when its old snapshot happened to publish.

## Existing databases and clients

SQLite tables and schema version remain unchanged. `INDEX_FORMAT_VERSION` changes from 1 to 2. A normal `index` or `batch_index` reparses selected files whose stored format differs, even when their source hash is unchanged. Successfully published files then return to the ordinary no-op path. A full workspace index upgrades the whole selected workspace; a partial index upgrades only its selected files.

Each file keeps the existing atomic publication boundary: definitions, children, references, resolved edges, diagnostics, hash and format version publish together. Failure keeps the previous committed facts and diagnostics and marks the file for retry. The migration does not clear the database at startup or require `reset_graph`.

Top-level IDs remain stable. Previously exposed nested IDs are replaced; clients retaining those IDs must refresh the graph after indexing. There is deliberately no alias from an ambiguous legacy `FAULT` ID to one arbitrary owner. Obsidian export treats a replaced child ID as a new identity and follows its existing collision-safe mapping and manual-file preservation policy; previously exported pages are not deleted by this correction.

An older executable can still open schema 5, but its extraction format and collision behavior are unchanged. Restoring an old executable is not a reverse migration of qualified child IDs. Exact pre-upgrade rollback requires the previous executable and a consistent pre-upgrade SQLite backup.

## Diagnostic identity

`D-DIAGNOSTIC-IDENTITY`: the legacy diagnostic ID contains the file, start position and first 50 UTF-16 message units. Different diagnostics can share that key, including reports with the same visible message but different related locations. After the entity corrections, these collisions also rejected otherwise complete file snapshots.

Publication now groups diagnostics by the legacy key. Exact duplicates of the complete LSP payload collapse to one row. Distinct payloads retain separate rows; when a group contains multiple unique payloads, every member receives a `:sha256:<digest>` suffix computed from its canonical full JSON payload, including end range, code, severity, source, tags, related information and data. Object key order and report order do not change the derived identities. A singleton or repeated identical diagnostic keeps the existing ID. Stored diagnostic fields retain their existing schema; the ID distinguishes payload differences not represented by separate columns.

This correction also uses extraction format 2. The generic publication validator still rejects conflicting entity IDs; it is not weakened to ignore insertion errors.

## Diagnostic deadline

An active `textDocument/diagnostic` request now uses the existing semantic `request_timeout` (300 seconds by default). The passive wait for unsolicited `publishDiagnostics` retains `diagnostics_timeout` (1 second by default). This restores the distinction already used by the historical client; it adds no timeout retry loop and no new public configuration field.

An expired request still fails the file. Cancellation still sends `$/cancelRequest`, removes the pending request, and ignores a late response. Only a complete diagnostic report for the accepted document snapshot permits publication.

## Verification

Synthetic regressions cover duplicate enum/type/method names, Windows paths, initializer assignments, qualified references, legacy-ID replacement, rename/delete/relink, cancellation and diagnostic failure/retry. Real pinned-Trust tests cover extraction, storage publication, unchanged-source format upgrade, repeated indexing and a cold no-op. The source pin remains `6666e94ca8231ba45d951137b086dabe9f1ab66b`.

The reporter's six attached source files and separate minimal reproduction are used only for local acceptance. Their source text is not included in repository fixtures or CI artifacts. A successful run on these seven inputs is not evidence that the complete 102-file private workspace has been checked.

Cross-runtime acceptance checks validate each executable's exact extraction format before normalizing that field for semantic comparison. The upgrade probe requires one same-source rebuild from format 1 to 2, unchanged top-level facts and IDs, valid publication clocks and revisions, an exact subsequent no-op, and an untouched backup that can be restored with the old executable. Native incremental measurements seed the current format of each measured executable so that their cold no-op still proves no analyzer is launched.

The legacy variable-scanner projection shares one streaming scan with the per-declaration projection. A focused [DHAT allocation probe](evidence/issue-12/variable-allocations.json) measured 2,680 allocation requests and 556,986 requested bytes for both the current scanner and `main` on the existing 102,544-byte `variables_ascii` input. All three samples per implementation and the output digest matched. This removes the intermediate scope-vector overhead introduced by the initial fix; the debug-profile observation is not a CPU speed claim or a substitute for the complete CI benchmark.

[Local acceptance evidence](evidence/issue-12/local-acceptance.json): the previous executable rejected all seven supplied inputs; the corrected executable processed 7/7 without indexing failures, stored 173 entities and 59 relationships with no dangling endpoints, then skipped all seven unchanged files. Analyzer diagnostics remain stored. The Linux development-profile checks passed 219 ordinary tests and all five explicitly enabled pinned-Trust tests, formatting and all-target Clippy with warnings denied. The final executable also passed 637 product checks and all 47 upgrade/rollback checks against the independent immutable Bun executable; Python acceptance tests passed 79 cases with five Windows-only skips. The Windows upgrade verifier uses the same precise wall-clock API as Rust, with integer millisecond conversion and no timestamp tolerance. These local observations are separate from the PR's Windows/Linux CI and package gates.
