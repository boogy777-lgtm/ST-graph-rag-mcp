# CODESYS fragment recovery and Trust process lifetime

## Report and confirmed mechanism

The reported symptom was a Trust process growing to 10–20 GB and timing out while
indexing CODESYS sources without POU closing keywords. That production file was
not available during the initial parser investigation. The follow-up below uses
three privately supplied source files. The reported memory size is not a local
measurement.

At the previous Trust pin `6666e94ca8231ba45d951137b086dabe9f1ab66b`, the parser
classified `ACTION` as an ordinary statement starter, but its statement dispatcher
did not handle it. Recovery stopped at that declaration boundary without consuming
it. A statement-list loop could then repeat at the same token while appending
diagnostics. Missing member terminators can expose that boundary inside the
preceding member. A missing `END_PROGRAM` at EOF alone already terminated and had
an existing syntax test; it is not sufficient evidence for this failure.

The Trust fix classifies ACTION as a declaration boundary. PROGRAM explicitly
retains its action dispatcher; FUNCTION_BLOCK already has one. Nested statement
lists return control to the owner, preserving the next member. No arbitrary token
skip, synthetic closing keyword, source rewrite, or global suppression of parse
diagnostics is introduced.

Fixed Trust revision: `d377d3b9685e917e2b0c55e43fa3bc3a64361c56`
([Trust PR #3](https://github.com/boogy777-lgtm/Trust-platform/pull/3)).

## Application contract

The application still passes the decoded source directly to `didOpen`. Source
coordinates, UTF-16 conversions and source hashes retain their existing contract.
Both request-timeout outcomes, exhausted symbol readiness and missing current
push diagnostics now mark the session unusable. Existing indexer
cleanup shuts down the old child, force-stops it if necessary and waits for exit
before proceeding with a new child. Cooperative user cancellation remains
separate. See `D-LSP-TIMEOUT-RETIRE` in the [target contract](RUST-R1-TARGET-CONTRACT.md).

When an empty symbol result requires pull diagnostics for confirmation, the nested
request shares the remaining readiness deadline. It cannot reset the enclosing
budget to the standalone request timeout. Confirmed empty results are accepted and
keep a healthy process reusable. Document cleanup and process shutdown have their
own deadlines; the readiness budget is not a bound on total operation duration.

The failed file keeps its previous committed facts and diagnostics, with
`index_version = 0` so a retry is not skipped. No database schema or extraction
format bump is needed: the parser correction addresses previously nonterminating
inputs, and the timeout correction changes process lifetime rather than successful
extraction semantics.

## Validation

Local validation used Linux x86_64 and Rust 1.100.1. Trust was built in the dev
profile with debug information and incremental compilation disabled; application
contract tests used the debug profile.

| Check | Result |
|---|---|
| `trust-syntax` complete package tests, including doctest | 158 passed |
| New POU boundary regression tests within that package | 7 passed |
| Application `indexing_contract`, `lsp_process`, `lsp_protocol` | 35 passed |
| Application `indexing_real_trust`, `indexing_scoped_identity`, with real Trust | 6 passed |
| Formatting for the touched Rust packages | passed |
| Application Clippy for the library and changed integration tests, `-D warnings` | passed |

Trust's strict Clippy run on Rust 1.100.1 reports 11 existing
`clippy::duplicated_attributes` findings in unchanged Logos attributes in
`token_kind.rs`. The same scoped run passes with only that lint allowed:
`cargo clippy -p trust-syntax --all-targets --locked -- -D warnings -A clippy::duplicated_attributes`.
The allowance was a validation command option; no repository lint policy was changed.

The parser tests check sibling declarations, original token byte ranges, CRLF and
Unicode, required IF/CASE diagnostics and existing EOF diagnostics. The real-Trust
test indexes representative `.st` and `.pou` fragments without POU/member closing
tokens, checks seven scoped declarations and three variables, preserves original
line numbers and file bytes, then checks unchanged-file skipping and one-file
incremental editing without an analyzer restart. These are small representative
fixtures, not an export captured from the reported production project.

The unresponsive-child lifecycle test parks its fake server without allocating
memory. It verifies timeout, child termination, a new process for the next file
and preservation of the failed file's previous snapshot. It does not induce
memory exhaustion.

## Follow-up with real source fragments

The three supplied files do not contain ACTION declarations. The earlier parser
fix remains valid, but that mechanism cannot directly explain their token streams.
The sources also represent different document shapes:

| Shape | Source bytes | Recognized declarations before/after this follow-up | Unrecognized method declarations |
|---|---:|---|---:|
| A closed FUNCTION_BLOCK followed by standalone METHOD sections | 9,544 | 1 FB and 18 variables | 7 |
| PROGRAM followed by METHOD sections, ending inside a call argument list | 46,756 | 1 PROGRAM and 75 variables | 54 |
| Statements without a POU, variable-section or method header | 72,806 | no definitions | 0 |

The final source above has no owner/name metadata from which to establish a POU.
The second source is truncated within an expression, beyond simply omitting a POU
terminator. Successful file processing therefore must not be presented as complete
semantic coverage of these documents. This follow-up does not infer owners or add
a CODESYS import model.

Two application lifecycle gaps were covered: terminal `NotReady` and
`DiagnosticsMissing` previously left the analyzer reusable, and confirming an empty
outline could start a fresh, longer pull-diagnostic timeout. The new regressions
check process retirement, preserved committed facts and diagnostics, dirty retry,
and the shared readiness budget. A separate real-Trust regression uses original,
neutral fixtures to check a headerless body between declarations and a consumer,
then reverse indexing order with the same healthy PID. It checks hashes, original
bytes, scoped identities, correctly attributed calls and final child exit.

The real-source probe then exposed repeated whole-source prefix scans inside Trust
diagnostic range conversion and syntax hints. The updated Trust uses a borrowed,
collection-local index of line starts and non-ASCII scalar offsets. It preserves
diagnostics and existing position semantics. The change removes repeated mapping
work; it does not change parser recovery, suppress diagnostics or increase timeouts.

Updated Trust pin: `1c5fd0cb58d4697f4fedef9f07a49dd0593b0ab1`
([Trust PR #4](https://github.com/boogy777-lgtm/Trust-platform/pull/4)). The index
mechanism, storage tradeoff and position-equivalence checks are recorded in the
dependency's `docs/reports/diagnostic-position-index.md`.

### Local observation

Both runs used the same updated application executable, Linux x86_64 and Rust
1.100.1 debug builds. The preceding Trust executable already contained the ACTION
fix (`d377d3b`). Sequential execution reused a process across the three files; each
batch run started a fresh workspace and process. A sampled watchdog limited each
probe to 512 MiB RSS and 45 seconds. Neither limit was reached.

| Probe | Before position indexing | After position indexing |
|---|---|---|
| Sequential processing | 2/3 completed, 19.281 s; body diagnostic timeout | 3/3 completed, 4.262 s |
| Full-scan batch | 2/3 completed, 19.097 s; body diagnostic timeout | 3/3 completed, 5.191 s |
| Sampled peak Trust RSS, sequential / batch | 52.9 / 52.2 MiB, incomplete workload | 87.5 / 90.3 MiB, complete workload |

The completed runs retain 689, 5,310 and 9,471 diagnostics respectively. The first
two counts match the earlier executable; ordered persisted diagnostic rows match
between the two completed modes. Both retain unchanged source bytes, one Trust
PID per run and successful child cleanup. The process did not reach 10–20 GB.
The source corpus has three files; no claim is made about a larger Windows corpus.
These timings are local functional observations, not a release benchmark, and the
incomplete earlier run is not a comparable peak-memory workload.

Measured executable SHA-256 values:

- Application: `9cc220b1c19730713fda46bd08231a26f82aee712d57514b67ac84dfbf17513f`
- Preceding Trust: `2e1f1ae7be5672923ac75cac23c106bc76a65a2851e8744db3f4148478359ba1`
- Updated Trust: `e75542d23f8e4e6bb2accb13e5f6a30570db6011b7bd6d1b2ea0cd91e4a76628`

The follow-up passed 37 application indexing/process/protocol tests and 7
real-Trust/scoped-identity tests using the updated analyzer. Application formatting
and scoped Clippy with `-D warnings` passed. Trust passed 3 new position-equivalence
tests, 26 selected diagnostic tests and 1 specification-drift test; its ignored
performance-budget test was not run. The existing Logos lint exception described
above remains command-local. No private source content or source identifiers are
included in repository fixtures.

## Deployment and limits

Build the application together with the exact updated `trust-platform` gitlink.
Replacing only the application leaves the old parser in use; replacing only Trust
leaves the old timeout lifecycle in use. Restart the affected host session after
replacing executables. For an explicitly configured or saved analyzer path, verify
that it selects the updated executable. Same-path executable replacement is not
fingerprinted by the index; force reindex when applying the updated pair to an
existing workspace.

This change does not add a CODESYS dialect mode. Existing missing-POU-end diagnostics
remain visible, and standalone METHOD/ACTION/PROPERTY documents are not newly
supported at the parser root. Full-production-corpus memory behavior and Windows
execution require separate validation; the local results do not establish those
claims.
