#!/usr/bin/env python3
"""Paired native/Bun measurements and persisted-fact comparison with one pinned Trust."""
from __future__ import annotations

import argparse
from contextlib import closing
import copy
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import platform
import sqlite3
import statistics
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("transport", ROOT / "scripts/verify-rust-r1.py")
assert spec and spec.loader
transport = importlib.util.module_from_spec(spec)
spec.loader.exec_module(transport)
metric_spec = importlib.util.spec_from_file_location("process_metrics", ROOT / "scripts/measure-rust-r1.py")
assert metric_spec and metric_spec.loader
process_metrics = importlib.util.module_from_spec(metric_spec)
metric_spec.loader.exec_module(process_metrics)
observation_spec = importlib.util.spec_from_file_location("process_observation", ROOT / "scripts/process-observation.py")
assert observation_spec and observation_spec.loader
process_observation = importlib.util.module_from_spec(observation_spec)
observation_spec.loader.exec_module(process_observation)
TABLES = ["st_files", "st_pous", "st_types", "st_variables", "st_variable_lists", "st_fields", "st_relationships", "st_symbolic_references", "st_diagnostics"]
CLOCK_COLUMNS = {"created_at", "updated_at", "last_indexed"}
BASELINE_INDEX_VERSION = 1
CANDIDATE_INDEX_VERSION = 2
SOURCES = {
    "Motor.st": "FUNCTION_BLOCK FB_Motor\nVAR_INPUT\n  Enable : BOOL;\nEND_VAR\nVAR_OUTPUT\n  Running : BOOL;\nEND_VAR\nRunning := Enable;\nEND_FUNCTION_BLOCK\n",
    "Main.st": "PROGRAM Main\nVAR\n  motor : FB_Motor;\nEND_VAR\nmotor(Enable := TRUE);\nEND_PROGRAM\n",
    "Types.st": "TYPE ST_Settings : STRUCT\n  Speed : REAL;\n  Enabled : BOOL;\nEND_STRUCT\nEND_TYPE\n",
}


def initialize(server):
    reply = server.request({"jsonrpc": "2.0", "id": "init", "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "paired-native-migration", "version": "1"}}})
    if "error" in reply:
        raise RuntimeError(reply)
    server.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    tools = server.request({"jsonrpc": "2.0", "id": "catalog", "method": "tools/list"})
    if len(tools["result"]["tools"]) != 21:
        raise RuntimeError("Both artifacts must register 21 tools")
    return (time.perf_counter() - server.started_at) * 1000


def call(server, name, arguments):
    server.benchmark_request_count = getattr(server, "benchmark_request_count", 0) + 1
    start = time.perf_counter()
    response = server.request({"jsonrpc": "2.0", "id": f"{name}-{server.benchmark_request_count}", "method": "tools/call", "params": {"name": name, "arguments": arguments}})
    elapsed = (time.perf_counter() - start) * 1000
    if "error" in response:
        raise RuntimeError(response)
    result = response["result"]
    payload = json.loads(result["content"][0]["text"])
    if result.get("isError") or payload.get("error"):
        raise RuntimeError(payload)
    return elapsed, payload


def facts(workspace, omit_clocks=True):
    with closing(sqlite3.connect(workspace / ".code-graph-rag/st-graph.db")) as connection:
        connection.row_factory = sqlite3.Row
        result = {}
        for table in TABLES:
            rows = []
            for row in connection.execute(f"SELECT * FROM {table}"):
                item = {key: transport.normalized_fact_field(key, row[key], workspace) for key in row.keys() if not omit_clocks or key not in CLOCK_COLUMNS}
                if isinstance(item.get("metadata"), str):
                    item["metadata"] = json.loads(item["metadata"])
                rows.append(item)
            result[table] = sorted(rows, key=lambda row: json.dumps(row, sort_keys=True, ensure_ascii=False))
        return result


def assert_index_version(rows, expected):
    if type(expected) is not int or expected < 1:
        raise ValueError(f"Expected a positive extraction version, got {expected!r}")
    files = rows["st_files"]
    for row in files:
        actual = row.get("index_version")
        if type(actual) is not int or actual != expected:
            raise RuntimeError(f"Extraction version mismatch for {row.get('path')}: expected {expected}, got {actual!r}")
    return {"expected": expected, "observed": [expected] if files else [], "files": len(files)}


def comparable_facts(rows, expected_index_version):
    assert_index_version(rows, expected_index_version)
    result = copy.deepcopy(rows)
    for row in result["st_files"]:
        row["index_version"] = "$CURRENT_INDEX_VERSION"
    return result


def close(server):
    result = server.close()
    if result.get("exitCode") != 0 or result.get("forcedKill") or result.get("readerError") or not result.get("readerThreadsStopped"):
        raise RuntimeError(f"Unclean shutdown: {result}")
    return result


children = transport.child_process_ids


def observed_children(output, field, parent_pid):
    observation = {}
    output[field] = observation
    return children(parent_pid, observation)


class SampleFailure(RuntimeError):
    def __init__(self, output, snapshots):
        self.output = output
        self.snapshots = snapshots
        detail = output["failure"]
        super().__init__(f"{detail['message']} (runtime={output['runtime']}, pair={output['sample']}, phase={detail['phase']}, parent={output.get('currentParentPid')})")


def sample_failure(output, error):
    output["passed"] = False
    output["failure"] = {**process_observation.failure("sample", error), "phase": output["phase"]}


def persist_report(report, path):
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = None
    try:
        with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", newline="\n", dir=path.parent, prefix=path.name + ".", suffix=".tmp", delete=False) as output:
            temporary = Path(output.name)
            json.dump(report, output, ensure_ascii=False, indent=2)
            output.write("\n")
            output.flush()
            os.fsync(output.fileno())
        temporary.replace(path)
    finally:
        if temporary is not None:
            temporary.unlink(missing_ok=True)


def noop(server, trust, workspace):
    database = workspace / ".code-graph-rag/st-graph.db"
    wal = database.with_name(database.name + "-wal")
    with closing(sqlite3.connect(database)) as observer:
        before_facts = facts(workspace, omit_clocks=False)
        before = observer.execute("PRAGMA data_version").fetchone()[0]
        before_wal = hashlib.sha256(wal.read_bytes()).hexdigest() if wal.exists() else None
        elapsed, result = call(server, "index", {"lspPath": str(trust)})
        after = observer.execute("PRAGMA data_version").fetchone()[0]
        after_wal = hashlib.sha256(wal.read_bytes()).hexdigest() if wal.exists() else None
    if facts(workspace, omit_clocks=False) != before_facts:
        raise RuntimeError("No-op changed persisted facts or database clock columns")
    if before != after or before_wal != after_wal:
        raise RuntimeError("No-op modified the database/WAL")
    return elapsed, result, {"dataVersionBefore": before, "dataVersionAfter": after,
                            "walSha256Before": before_wal, "walSha256After": after_wal}


def distribution(values):
    ordered = sorted(values)
    return {"samplesMs": values, "medianMs": statistics.median(values),
            "p95Ms": ordered[min(len(ordered)-1, max(0, (95 * len(ordered) + 99) // 100 - 1))]}


def sample(binary, trust, number, label):
    output = {"sample": number, "runtime": label, "passed": False, "phase": "workspace-setup"}
    snapshots = {}
    server = None
    caught = None
    try:
        with tempfile.TemporaryDirectory(prefix=f"stgraph-pair-{label}-") as temporary:
            workspace = Path(temporary).resolve()
            output["workspace"] = str(workspace)
            for name, content in SOURCES.items():
                (workspace / name).write_text(content, encoding="utf-8", newline="")
            server = transport.Server(binary, workspace, 60, environment_overrides={"TRUST_LSP_PATH": str(trust)})
            try:
                output["phase"] = "initialize"
                output["currentParentPid"] = server.process.pid
                output["launchToCatalogMs"] = initialize(server)
                output["phase"] = "full-index"
                output["fullIndexMs"], full = call(server, "index", {"lspPath": str(trust)})
                if not full.get("success") or full["stats"]["indexedFiles"] != len(SOURCES):
                    raise RuntimeError(full)
                snapshots["full"] = facts(workspace)
                full_children = observed_children(output, "processesAfterFullIndex", server.process.pid)
                output["childrenAfterFullIndex"] = full_children
                if len(full_children) != 1:
                    raise RuntimeError(f"Expected one retained Trust child after full indexing: {full_children}")
                output["memoryAfterFullIndex"] = {"application": process_metrics.resident_memory(server.process.pid),
                                                 "children": [process_metrics.resident_memory(pid) for pid in full_children],
                                                 "phase": "Immediately after full indexing, before query/export samples"}
                output["phase"] = "query-samples"
                output["querySamplesMs"] = {}
                for name, arguments in [("search", {"query": "FB_Motor"}), ("references", {"entityName": "FB_Motor"}), ("get_graph", {})]:
                    output["querySamplesMs"][name] = [call(server, name, arguments)[0] for _ in range(20)]
                output["phase"] = "export-samples"
                vault = workspace / "benchmark-vault"
                output["firstExportMs"], output["firstExportStats"] = call(server, "obsidian_export", {"vaultPath": str(vault), "mode": "full"})
                output["incrementalExportSamplesMs"] = []
                output["incrementalExportServerSamplesMs"] = []
                for _ in range(20):
                    elapsed, exported = call(server, "obsidian_export", {"vaultPath": str(vault)})
                    output["incrementalExportSamplesMs"].append(elapsed)
                    output["incrementalExportServerSamplesMs"].append(exported["durationMs"])
                output["phase"] = "warm-noop"
                output["warmNoopMs"], unchanged, output["warmNoopDatabase"] = noop(server, trust, workspace)
                if unchanged["stats"]["indexedFiles"] != 0 or unchanged["stats"]["skippedFiles"] != len(SOURCES):
                    raise RuntimeError(unchanged)
                output["phase"] = "one-file-edit"
                (workspace / "Motor.st").write_text(SOURCES["Motor.st"].replace("Running := Enable;", "Running := NOT Enable;"), encoding="utf-8", newline="")
                output["oneFileEditMs"], edited = call(server, "index", {"lspPath": str(trust)})
                if edited["stats"]["indexedFiles"] != 1:
                    raise RuntimeError(edited)
                snapshots["edit"] = facts(workspace)
                output["phase"] = "delete"
                (workspace / "Types.st").unlink()
                output["deleteMs"], deleted = call(server, "index", {"lspPath": str(trust)})
                if len(deleted["stats"]["removedFiles"]) != 1:
                    raise RuntimeError(deleted)
                snapshots["delete"] = facts(workspace)
                output["memoryAfterIndex"] = process_metrics.resident_memory(server.process.pid)
                output["phase"] = "initial-shutdown"
                output["previousParentPid"] = server.process.pid
                output["previousParent"] = process_observation.identity(server.process.pid)
                output["shutdown"] = close(server)
                output["phase"] = "cold-start"
                server = transport.Server(binary, workspace, 60, environment_overrides={"TRUST_LSP_PATH": str(trust)})
                output["currentParentPid"] = server.process.pid
                initialize(server)
                output["childrenBeforeColdNoop"] = observed_children(output, "processesBeforeColdNoop", server.process.pid)
                before = facts(workspace)
                output["phase"] = "cold-noop"
                output["coldNoopMs"], cold, output["coldNoopDatabase"] = noop(server, trust, workspace)
                output["coldNoopResponse"] = cold
                if cold["stats"]["indexedFiles"] != 0 or cold["stats"]["skippedFiles"] != len(SOURCES) - 1:
                    raise RuntimeError(cold)
                if facts(workspace) != before:
                    raise RuntimeError("Cold no-op changed persisted semantic facts")
                output["phase"] = "cold-noop-children"
                output["childrenAfterColdNoop"] = observed_children(output, "processesAfterColdNoop", server.process.pid)
                if output["childrenAfterColdNoop"]:
                    raise RuntimeError("Cold no-op started an analyzer child")
                output["coldNoopStats"] = cold["stats"]
                output["phase"] = "final-shutdown"
            except Exception as error:
                caught = error
                sample_failure(output, error)
            finally:
                output["stderrTail"] = "".join(server.stderr)[-16384:]
                try:
                    output["lastShutdown"] = close(server)
                except Exception as error:
                    output["cleanupFailure"] = process_observation.failure("close server", error)
                    if caught is None:
                        caught = error
                        sample_failure(output, error)
                output["stderrTail"] = "".join(server.stderr)[-16384:]
            if caught is not None:
                raise SampleFailure(output, snapshots) from caught
            output["phase"] = "workspace-cleanup"
    except SampleFailure:
        raise
    except Exception as error:
        if "failure" in output:
            output["workspaceCleanupFailure"] = process_observation.failure("TemporaryDirectory cleanup", error)
        else:
            sample_failure(output, error)
        raise SampleFailure(output, snapshots) from error
    output["phase"] = "complete"
    output["passed"] = True
    return output, snapshots


def startup(binary, samples):
    values = []
    for _ in range(samples):
        with tempfile.TemporaryDirectory(prefix="stgraph-startup-") as temporary:
            server = transport.Server(binary, Path(temporary).resolve(), 30)
            try:
                values.append(initialize(server))
            finally:
                close(server)
    return distribution(values)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rust", type=Path)
    parser.add_argument("--baseline-binary", type=Path, required=True)
    parser.add_argument("--trust-lsp", type=Path, required=True)
    parser.add_argument("--baseline-index-version", type=int, default=BASELINE_INDEX_VERSION)
    parser.add_argument("--candidate-index-version", type=int, default=CANDIDATE_INDEX_VERSION)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--pairs", type=int, default=3)
    parser.add_argument("--startup-samples", type=int, default=20)
    args = parser.parse_args()
    if args.baseline_index_version < 1 or args.candidate_index_version < 1:
        parser.error("Extraction versions must be positive integers")
    binaries = {"rust": args.rust.resolve(), "bun": args.baseline_binary.resolve()}
    index_versions = {"bun": args.baseline_index_version, "rust": args.candidate_index_version}
    report = {"platform": platform.platform(), "clock": "time.perf_counter", "scope": "Same machine, same exact Trust binary, alternating artifact order; three-file semantic corpus, full/edit/delete/warm and cold no-op; graph facts normalized for temporary workspace, database timestamps and independently validated per-runtime extraction versions", "artifacts": {key: {"bytes": path.stat().st_size, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()} for key,path in binaries.items()}, "trust": {"path": str(args.trust_lsp.resolve()), "sha256": hashlib.sha256(args.trust_lsp.read_bytes()).hexdigest()}, "samples": [], "comparisons": [], "startup": {}}
    report["extractionVersions"] = index_versions
    report["normalization"] = "Each runtime must persist its exact declared extraction version before comparison. Only then st_files.index_version uses a shared current-format marker for cross-runtime semantic comparison. Raw snapshots and all within-runtime no-op/WAL checks retain the actual version. Existing workspace/clock normalization remains unchanged."
    report.update(passed=False, incomplete=True, phase="paired-samples")
    persist_report(report, args.evidence)
    try:
        passed = True
        for number in range(args.pairs):
            facts_by_runtime = {}
            for label in (["bun", "rust"] if number % 2 == 0 else ["rust", "bun"]):
                result, snapshots = sample(binaries[label], args.trust_lsp.resolve(), number, label)
                result["extractionFormats"] = {
                    stage: assert_index_version(rows, index_versions[label])
                    for stage, rows in snapshots.items()
                }
                report["samples"].append(result)
                persist_report(report, args.evidence)
                facts_by_runtime[label] = snapshots
            for stage in ["full", "edit", "delete"]:
                before, after = facts_by_runtime["bun"][stage], facts_by_runtime["rust"][stage]
                baseline_facts = comparable_facts(before, index_versions["bun"])
                candidate_facts = comparable_facts(after, index_versions["rust"])
                comparison = {"pair": number, "stage": stage, "passed": baseline_facts == candidate_facts,
                              "extractionFormats": {"bun": assert_index_version(before, index_versions["bun"]), "rust": assert_index_version(after, index_versions["rust"])}}
                if baseline_facts != candidate_facts:
                    comparison["differences"] = {table: {"bun": before[table], "rust": after[table]} for table in TABLES if baseline_facts[table] != candidate_facts[table]}
                report["comparisons"].append(comparison)
                passed &= comparison["passed"]
        for label, binary in binaries.items():
            report["phase"] = f"startup/{label}"
            report["startup"][label] = startup(binary, args.startup_samples)
        metrics = ["launchToCatalogMs", "fullIndexMs", "warmNoopMs", "oneFileEditMs", "deleteMs", "coldNoopMs", "firstExportMs"]
        report["medians"] = {label: {metric: statistics.median(row[metric] for row in report["samples"] if row["runtime"] == label) for metric in metrics} for label in binaries}
        report["queryDistributions"] = {label: {name: distribution([sample for row in report["samples"] if row["runtime"] == label for sample in row["querySamplesMs"][name]]) for name in ("search", "references", "get_graph")} for label in binaries}
        report["incrementalExport"] = {label: distribution([sample for row in report["samples"] if row["runtime"] == label for sample in row["incrementalExportSamplesMs"]]) for label in binaries}
        report["incrementalExportServer"] = {label: distribution([sample for row in report["samples"] if row["runtime"] == label for sample in row["incrementalExportServerSamplesMs"]]) for label in binaries}
        report["passed"] = passed
    except Exception as error:
        report["passed"] = False
        report["failure"] = process_observation.failure(report["phase"], error)
        if isinstance(error, SampleFailure):
            report["samples"].append(error.output)
            report["partialSnapshots"] = error.snapshots
            report["failure"].update(runtime=error.output["runtime"], pair=error.output["sample"], phase=error.output["failure"]["phase"])
        persist_report(report, args.evidence)
        raise
    report.update(incomplete=False, phase="complete")
    persist_report(report, args.evidence)
    print(json.dumps({"passed": passed, "comparisons": len(report["comparisons"]), "medians": report["medians"], "startup": {key: {"medianMs": value["medianMs"], "p95Ms": value["p95Ms"]} for key,value in report["startup"].items()}}))
    raise SystemExit(0 if passed else 1)


if __name__ == "__main__":
    main()
