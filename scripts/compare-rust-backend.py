#!/usr/bin/env python3
"""Paired native/Bun measurements and persisted-fact comparison with one pinned Trust."""
from __future__ import annotations

import argparse
from contextlib import closing
import hashlib
import importlib.util
import json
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
TABLES = ["st_files", "st_pous", "st_types", "st_variables", "st_variable_lists", "st_fields", "st_relationships", "st_symbolic_references", "st_diagnostics"]
CLOCK_COLUMNS = {"created_at", "updated_at", "last_indexed"}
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


def close(server):
    result = server.close()
    if result.get("exitCode") != 0 or result.get("forcedKill") or result.get("readerError") or not result.get("readerThreadsStopped"):
        raise RuntimeError(f"Unclean shutdown: {result}")
    return result


children = transport.child_process_ids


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
    output = {"sample": number, "runtime": label, "passed": False}
    snapshots = {}
    with tempfile.TemporaryDirectory(prefix=f"stgraph-pair-{label}-") as temporary:
        workspace = Path(temporary).resolve()
        for name, content in SOURCES.items():
            (workspace / name).write_text(content, encoding="utf-8", newline="")
        server = transport.Server(binary, workspace, 60, environment_overrides={"TRUST_LSP_PATH": str(trust)})
        try:
            output["launchToCatalogMs"] = initialize(server)
            output["fullIndexMs"], full = call(server, "index", {"lspPath": str(trust)})
            if not full.get("success") or full["stats"]["indexedFiles"] != len(SOURCES):
                raise RuntimeError(full)
            snapshots["full"] = facts(workspace)
            full_children = children(server.process.pid)
            if len(full_children) != 1:
                raise RuntimeError(f"Expected one retained Trust child after full indexing: {full_children}")
            output["memoryAfterFullIndex"] = {"application": process_metrics.resident_memory(server.process.pid),
                                             "children": [process_metrics.resident_memory(pid) for pid in full_children],
                                             "phase": "Immediately after full indexing, before query/export samples"}
            output["querySamplesMs"] = {}
            for name, arguments in [("search", {"query": "FB_Motor"}), ("references", {"entityName": "FB_Motor"}), ("get_graph", {})]:
                output["querySamplesMs"][name] = [call(server, name, arguments)[0] for _ in range(20)]
            vault = workspace / "benchmark-vault"
            output["firstExportMs"], output["firstExportStats"] = call(server, "obsidian_export", {"vaultPath": str(vault), "mode": "full"})
            output["incrementalExportSamplesMs"] = []
            output["incrementalExportServerSamplesMs"] = []
            for _ in range(20):
                elapsed, exported = call(server, "obsidian_export", {"vaultPath": str(vault)})
                output["incrementalExportSamplesMs"].append(elapsed)
                output["incrementalExportServerSamplesMs"].append(exported["durationMs"])
            output["warmNoopMs"], unchanged, output["warmNoopDatabase"] = noop(server, trust, workspace)
            if unchanged["stats"]["indexedFiles"] != 0 or unchanged["stats"]["skippedFiles"] != len(SOURCES):
                raise RuntimeError(unchanged)
            (workspace / "Motor.st").write_text(SOURCES["Motor.st"].replace("Running := Enable;", "Running := NOT Enable;"), encoding="utf-8", newline="")
            output["oneFileEditMs"], edited = call(server, "index", {"lspPath": str(trust)})
            if edited["stats"]["indexedFiles"] != 1:
                raise RuntimeError(edited)
            snapshots["edit"] = facts(workspace)
            (workspace / "Types.st").unlink()
            output["deleteMs"], deleted = call(server, "index", {"lspPath": str(trust)})
            if len(deleted["stats"]["removedFiles"]) != 1:
                raise RuntimeError(deleted)
            snapshots["delete"] = facts(workspace)
            output["memoryAfterIndex"] = process_metrics.resident_memory(server.process.pid)
            output["shutdown"] = close(server)
            server = transport.Server(binary, workspace, 60, environment_overrides={"TRUST_LSP_PATH": str(trust)})
            initialize(server)
            before = facts(workspace)
            output["coldNoopMs"], cold, output["coldNoopDatabase"] = noop(server, trust, workspace)
            if cold["stats"]["indexedFiles"] != 0 or cold["stats"]["skippedFiles"] != len(SOURCES) - 1:
                raise RuntimeError(cold)
            if facts(workspace) != before:
                raise RuntimeError("Cold no-op changed persisted semantic facts")
            output["childrenAfterColdNoop"] = children(server.process.pid)
            if output["childrenAfterColdNoop"]:
                raise RuntimeError("Cold no-op started an analyzer child")
            output["coldNoopStats"] = cold["stats"]
            output["passed"] = True
        finally:
            output["lastShutdown"] = close(server)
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
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--pairs", type=int, default=3)
    parser.add_argument("--startup-samples", type=int, default=20)
    args = parser.parse_args()
    binaries = {"rust": args.rust.resolve(), "bun": args.baseline_binary.resolve()}
    report = {"platform": platform.platform(), "clock": "time.perf_counter", "scope": "Same machine, same exact Trust binary, alternating artifact order; three-file semantic corpus, full/edit/delete/warm and cold no-op; graph facts normalized only for temporary workspace and database timestamps", "artifacts": {key: {"bytes": path.stat().st_size, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()} for key,path in binaries.items()}, "trust": {"path": str(args.trust_lsp.resolve()), "sha256": hashlib.sha256(args.trust_lsp.read_bytes()).hexdigest()}, "samples": [], "comparisons": [], "startup": {}}
    passed = True
    for number in range(args.pairs):
        facts_by_runtime = {}
        for label in (["bun", "rust"] if number % 2 == 0 else ["rust", "bun"]):
            result, snapshots = sample(binaries[label], args.trust_lsp.resolve(), number, label)
            report["samples"].append(result)
            facts_by_runtime[label] = snapshots
        for stage in ["full", "edit", "delete"]:
            before, after = facts_by_runtime["bun"][stage], facts_by_runtime["rust"][stage]
            comparison = {"pair": number, "stage": stage, "passed": before == after}
            if before != after:
                comparison["differences"] = {table: {"bun": before[table], "rust": after[table]} for table in TABLES if before[table] != after[table]}
            report["comparisons"].append(comparison)
            passed &= comparison["passed"]
    for label, binary in binaries.items():
        report["startup"][label] = startup(binary, args.startup_samples)
    metrics = ["launchToCatalogMs", "fullIndexMs", "warmNoopMs", "oneFileEditMs", "deleteMs", "coldNoopMs", "firstExportMs"]
    report["medians"] = {label: {metric: statistics.median(row[metric] for row in report["samples"] if row["runtime"] == label) for metric in metrics} for label in binaries}
    report["queryDistributions"] = {label: {name: distribution([sample for row in report["samples"] if row["runtime"] == label for sample in row["querySamplesMs"][name]]) for name in ("search", "references", "get_graph")} for label in binaries}
    report["incrementalExport"] = {label: distribution([sample for row in report["samples"] if row["runtime"] == label for sample in row["incrementalExportSamplesMs"]]) for label in binaries}
    report["incrementalExportServer"] = {label: distribution([sample for row in report["samples"] if row["runtime"] == label for sample in row["incrementalExportServerSamplesMs"]]) for label in binaries}
    report["passed"] = passed
    args.evidence.parent.mkdir(parents=True, exist_ok=True)
    args.evidence.write_text(json.dumps(report, ensure_ascii=False, indent=2)+"\n", encoding="utf-8")
    print(json.dumps({"passed": passed, "comparisons": len(report["comparisons"]), "medians": report["medians"], "startup": {key: {"medianMs": value["medianMs"], "p95Ms": value["p95Ms"]} for key,value in report["startup"].items()}}))
    raise SystemExit(0 if passed else 1)


if __name__ == "__main__":
    main()
