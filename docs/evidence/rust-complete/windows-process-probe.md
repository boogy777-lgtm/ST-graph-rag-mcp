# Windows child-process observation

## Evidence and scope

The Windows push job in [CI #67](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47867276427) failed at the full-index child-count assertion for source `3de2deb`. [The unchanged failed report and complete job log](ci-47867276427-windows-failed/README.md) retain Rust pair 0, parent PID 3472 and candidates 3740/5304. The same log later names 5304 as `vctip`, but the failed sample lacks creation times and authoritative process-identity observations. Its cause is not established by that name match.

The independently triggered [PR CI #68](https://github.com/boogy777-lgtm/ST-graph-rag-mcp/actions/runs/47867289549) completed successfully on both platforms for the same head. That success does not change the failed verdict or supply its missing observations. The earlier cold-no-op failure at `352c9ed` is another incomplete historical observation; neither incident is retrospectively labelled a proven PID-reuse event.

The follow-up corrects a separate, demonstrable defect in the probe model: a matching numeric parent PID was treated as sufficient evidence of current parent identity. Microsoft documents that the stored parent PID can refer to an earlier process generation after PID reuse, and describes comparing process creation times to identify a candidate that predates the current parent. See [the Toolhelp parent-PID explanation](https://devblogs.microsoft.com/oldnewthing/20150403-00/?p=44313), [process handle/identifier lifetime](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/ns-processthreadsapi-process_information) and [GetProcessTimes](https://learn.microsoft.com/en-us/windows/win32/api/processthreadsapi/nf-processthreadsapi-getprocesstimes).

## Probe contract

The shared Windows probe pins a parent process handle before taking the Toolhelp snapshot and retains candidate process handles during classification. It uses integer FILETIME creation values. Only a candidate with successfully established `child_creation < parent_creation` is excluded as `creation_time_before_parent`; both times and the original snapshot entry remain in the report. Equal/newer candidates are retained. Image names, executable paths and process liveness are not exclusion criteria.

Mandatory snapshot, OpenProcess, GetProcessTimes and handle-cleanup errors fail the probe explicitly after preserving its observations. Unknown candidates are not converted into a successful empty result. Diagnostic image/state errors remain visible. A parent which has exited but still has its owned process handle is valid, because the product verifier also inspects children after EOF. A live process's undefined exit time is not used for classification.

The benchmark preserves the same observation used by the decision before asserting cardinality, including full-index failures: raw snapshot, raw/effective child PIDs, parent/child identities, excluded older candidates and API errors. Full index still requires exactly one child; cold no-op still requires zero. The probe runs outside measured tool-call intervals. No runtime fallback, executable-name allowlist, retry, timeout extension or conversion of failed samples into success is introduced.

This is a conservative correction of the known parent-generation ambiguity, not a claim of complete Windows ancestry tracing. A newly captured unclassified candidate or API failure remains a failed acceptance result.

## Regression coverage and platform gate

Regression coverage exercises retained equal/newer candidates, explicit query failures, cleanup of opened handles and observation of an exited parent. Windows fixtures query real process creation times and retain real child processes; a recycled-parent fixture changes only the candidate's snapshot PPID, rather than inventing the creation-time result or waiting for random PID reuse. Separate benchmark regressions require an extra-child refusal and an identity-query refusal to preserve their authoritative full-index observations before cleanup.

These tests support the probe mechanism. They do not reconstruct timestamps missing from CI #67. The corrected source receives its own Windows/Linux acceptance run; successful older artifacts retain their original revisions and hashes.
