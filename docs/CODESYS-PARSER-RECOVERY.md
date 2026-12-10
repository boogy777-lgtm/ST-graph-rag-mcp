# CODESYS fragment recovery and Trust process lifetime

## Report and confirmed mechanism

The reported symptom was a Trust process growing to 10–20 GB and timing out while
indexing CODESYS sources without POU closing keywords. That production file was
not available during this investigation. The reported memory size is not a local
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
Both request-timeout outcomes now mark the session unusable. Existing indexer
cleanup shuts down the old child, force-stops it if necessary and waits for exit
before proceeding with a new child. Cooperative user cancellation remains
separate. See `D-LSP-TIMEOUT-RETIRE` in the [target contract](RUST-R1-TARGET-CONTRACT.md).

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
supported at the parser root. Production-corpus memory behavior and Windows
execution require separate validation; the local results do not establish those
claims.
