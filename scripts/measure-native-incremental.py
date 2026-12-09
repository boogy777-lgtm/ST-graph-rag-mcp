#!/usr/bin/env python3
"""Paired native no-op indexing and incremental export on seeded synthetic corpora."""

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
import sys
import tempfile
import time


ROOT = Path(__file__).resolve().parent.parent
SPEC = importlib.util.spec_from_file_location("paired_backend", ROOT / "scripts/compare-rust-backend.py")
assert SPEC is not None and SPEC.loader is not None
BASE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BASE)
FIXED_CLOCK = 1735689600000
INDEX_VERSION = 1


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, ensure_ascii=False, separators=(",", ":")).encode()).hexdigest()


def artifact(path):
    return {"path": str(path), "bytes": path.stat().st_size, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}


def database_path(workspace):
    return workspace / ".code-graph-rag/st-graph.db"


def persisted(workspace):
    rows = BASE.facts(workspace, omit_clocks=False)
    with closing(sqlite3.connect(database_path(workspace))) as connection:
        rows["st_meta"] = [BASE.transport.normalized(list(row), workspace) for row in connection.execute("SELECT key,value FROM st_meta ORDER BY key")]
    return rows


def snapshot_evidence(rows):
    return {"sha256": digest(rows), "rows": {name: len(values) for name, values in rows.items()}}


def mount_profile(path):
    result = {"path": str(path)}
    if sys.platform.startswith("linux"):
        matches = []
        for line in Path("/proc/self/mountinfo").read_text().splitlines():
            fields = line.split()
            mount = fields[4].replace("\\040", " ").replace("\\134", "\\")
            if str(path) == mount or str(path).startswith(mount.rstrip("/") + "/"):
                separator = fields.index("-")
                matches.append((len(mount), {"mountPoint": mount, "filesystem": fields[separator + 1], "source": fields[separator + 2], "options": fields[5]}))
        if matches:
            result.update(max(matches, key=lambda item: item[0])[1])
    return result


def make_corpus(workspace, size, workload):
    sources = {}
    records = []
    combined = []
    for index in range(size):
        name = f"Fn{index:05}"
        expression = "Value" if index == 0 or workload == "index" else f"Fn{index - 1:05}(Value := Value)"
        source = f"FUNCTION {name} : DINT\nVAR_INPUT\n    Value : DINT;\nEND_VAR\n{name} := {expression};\nEND_FUNCTION\n\n"
        relative = f"Unit{index:05}.st" if workload == "index" else "Combined.st"
        line = 1 if workload == "index" else 7 * index + 1
        records.append({"name": name, "relative": relative, "line": line, "assignment": f"{name} := {expression};"})
        if workload == "index":
            sources[relative] = source
        else:
            combined.append(source)
    if workload == "export":
        sources["Combined.st"] = "".join(combined)
    for relative, source in sources.items():
        (workspace / relative).write_text(source, encoding="utf-8", newline="")
    return sources, records


def seed(workspace, size, workload, index_version=INDEX_VERSION):
    if type(index_version) is not int or index_version < 1:
        raise ValueError(f"Expected a positive extraction version, got {index_version!r}")
    sources, records = make_corpus(workspace, size, workload)
    counts = {}
    with closing(sqlite3.connect(database_path(workspace))) as connection, connection:
        connection.execute("PRAGMA foreign_keys=ON")
        for record in records:
            path = str(workspace / record["relative"])
            pou_id = f"st:{path}:{record['name']}"
            record["id"] = pou_id
            record["path"] = path
            line = record["line"]
            connection.execute("INSERT INTO st_pous(id,name,pou_type,file_path,start_line,end_line,signature,created_at,updated_at) VALUES(?,?,'FUNCTION',?,?,?,'DINT',?,?)", (pou_id, record["name"], path, line, line + 5, FIXED_CLOCK, FIXED_CLOCK))
            connection.execute("INSERT INTO st_variables(id,pou_id,name,direction,var_type,start_line,end_line) VALUES(?,?,'Value','VAR_INPUT','DINT',?,?)", (f"st:var:{pou_id}:Value", pou_id, line + 2, line + 2))
            counts[path] = counts.get(path, 0) + 1
        if workload == "export":
            for index in range(1, size):
                current, previous = records[index], records[index - 1]
                edge_id = f"synthetic-call-{index:05}"
                connection.execute("INSERT INTO st_relationships(id,from_id,to_id,type,file_path,line) VALUES(?,?,?,'CALLS',?,?)", (edge_id, current["id"], previous["id"], current["path"], current["line"] + 4))
                connection.execute("INSERT INTO st_symbolic_references(id,from_id,target_name,target_kind,target_file,type,file_path,line) VALUES(?,?,?,'pou',?,'CALLS',?,?)", (edge_id, current["id"], previous["name"], previous["path"], current["path"], current["line"] + 4))
        for relative, source in sources.items():
            path = str(workspace / relative)
            connection.execute("INSERT INTO st_files(path,hash,last_indexed,pou_count,var_count,index_version) VALUES(?,?,?,?,?,?)", (path, hashlib.sha256(source.encode()).hexdigest(), FIXED_CLOCK, counts[path], counts[path], index_version))
        connection.execute("INSERT INTO st_meta(key,value) VALUES('lspPath',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value", (str(workspace / "missing-trust-lsp"),))
        connection.execute("INSERT INTO st_meta(key,value) VALUES('graph_revision','1') ON CONFLICT(key) DO UPDATE SET value=excluded.value")
        if connection.execute("PRAGMA foreign_key_check").fetchall():
            raise RuntimeError("Invalid seeded foreign keys")
        schema = [list(row) for row in connection.execute("SELECT type,name,sql FROM sqlite_master WHERE sql IS NOT NULL ORDER BY type,name")]
    BASE.assert_index_version(persisted(workspace), index_version)
    return records, {"schemaSha256": digest(schema), "schemaCreatedByExecutable": True, "sourceFiles": len(sources), "sourceBytes": sum(len(source.encode()) for source in sources.values()), "sourceManifestSha256": digest({name: hashlib.sha256(source.encode()).hexdigest() for name, source in sources.items()}), "pous": size, "variables": size, "relationships": size - 1 if workload == "export" else 0, "indexVersion": index_version, "fixedClock": FIXED_CLOCK}


def edit_source(workspace, records, size):
    record = records[size // 2]
    path = Path(record["path"])
    source = path.read_text(encoding="utf-8")
    changed = record["assignment"][:-1] + " + 1;"
    if source.count(record["assignment"]) != 1:
        raise RuntimeError("Source edit is not uniquely anchored")
    path.write_text(source.replace(record["assignment"], changed), encoding="utf-8", newline="")
    with closing(sqlite3.connect(database_path(workspace))) as connection, connection:
        connection.execute("UPDATE st_files SET hash=?,last_indexed=? WHERE path=?", (hashlib.sha256(path.read_bytes()).hexdigest(), FIXED_CLOCK + 1, str(path)))
        connection.execute("UPDATE st_pous SET updated_at=? WHERE id=?", (FIXED_CLOCK + 1, record["id"]))
        connection.execute("UPDATE st_meta SET value=CAST(value AS INTEGER)+1 WHERE key='graph_revision'")
    return {"entity": record["name"], "source": record["relative"], "assignment": changed}


def vault_snapshot(vault, workspace, expected_pages):
    manifest = json.loads((vault / ".code-graph-rag-manifest.json").read_text(encoding="utf-8"))
    cache = json.loads((vault / ".code-graph-rag-cache.json").read_text(encoding="utf-8"))
    normalized_pages = {}
    expected_cache = {}
    semantic_manifest = {}
    for key, page in manifest["pages"].items():
        path = vault / page["relativePath"]
        data = path.read_bytes()
        if hashlib.sha256(data).hexdigest() != page["publishedHash"]:
            raise RuntimeError(f"Manifest hash disagrees with page bytes: {path.name}")
        normalized = BASE.transport.normalized(data.decode("utf-8"), workspace).encode("utf-8")
        normalized_pages[page["relativePath"]] = hashlib.sha256(normalized).hexdigest()
        entry = {field: value for field, value in page.items() if field not in {"timestamp", "publishedHash"}}
        entry["normalizedContentSha256"] = normalized_pages[page["relativePath"]]
        semantic_manifest[BASE.transport.normalized(key, workspace)] = BASE.transport.normalized(entry, workspace)
        if page["active"] and page["kind"] != "index":
            expected_cache[page["stableId"]] = {"hash": page["publishedHash"], "timestamp": page["timestamp"]}
    if cache != expected_cache:
        raise RuntimeError("Export cache is not the exact manifest projection")
    actual_paths = {path.relative_to(vault).as_posix() for path in vault.rglob("*.md")}
    if actual_paths != set(normalized_pages) or len(actual_paths) != expected_pages:
        raise RuntimeError(f"Unexpected page inventory: {len(actual_paths)} instead of {expected_pages}")
    if (vault / ".code-graph-rag-export/intent.json").exists():
        raise RuntimeError("Successful export retained pending intent")
    return {"pages": normalized_pages, "manifest": semantic_manifest}


def normalized_export_stats(payload):
    return {key: value for key, value in payload.items() if key not in {"durationMs", "vaultPath"}}


def unchanged_index(server, workspace, size, index_version=INDEX_VERSION):
    before = persisted(workspace)
    BASE.assert_index_version(before, index_version)
    wal = database_path(workspace).with_name("st-graph.db-wal")
    with closing(sqlite3.connect(database_path(workspace))) as observer:
        data_before = observer.execute("PRAGMA data_version").fetchone()[0]
        wal_before = hashlib.sha256(wal.read_bytes()).hexdigest() if wal.exists() else None
        elapsed, payload = BASE.call(server, "index", {})
        data_after = observer.execute("PRAGMA data_version").fetchone()[0]
        wal_after = hashlib.sha256(wal.read_bytes()).hexdigest() if wal.exists() else None
    after = persisted(workspace)
    observed_format = BASE.assert_index_version(after, index_version)
    stats = payload.get("stats", {})
    checks = {"success": payload.get("success") is True, "allSkipped": stats.get("skippedFiles") == size, "noneIndexed": stats.get("indexedFiles") == 0, "totalFiles": stats.get("totalFiles") == size, "factsIncludingClocksAndMetaEqual": before == after, "dataVersionEqual": data_before == data_after, "walEqual": wal_before == wal_after}
    result = {"elapsedMs": elapsed, "response": payload, "checks": checks, "dataVersion": [data_before, data_after], "walSha256": [wal_before, wal_after], "facts": snapshot_evidence(after), "extractionFormat": observed_format}
    return result


def change_analyzer(server, workspace, observation):
    before = persisted(workspace)
    path = workspace / "another-missing-trust-lsp"
    responses = observation.setdefault("batchResponses", [])
    observation["pollIntervalMs"] = 1
    started = time.perf_counter()
    try:
        _, payload = BASE.call(server, "batch_index", {"excludePatterns": ["*"]})
        responses.append(payload)
        while payload.get("status") in {"pending", "running", "processing"}:
            if time.perf_counter() - started > server.timeout:
                raise TimeoutError("Analyzer-change batch did not complete")
            time.sleep(0.001)
            _, payload = BASE.call(server, "batch_index", {"sessionId": payload["sessionId"], "statusOnly": True})
            responses.append(payload)
    finally:
        observation["elapsedMs"] = (time.perf_counter() - started) * 1000
    after = persisted(workspace)
    before_meta, after_meta = dict(before["st_meta"]), dict(after["st_meta"])
    expected = copy.deepcopy(before)
    for row in expected["st_files"]:
        row["index_version"] = 0
    expected_meta = dict(expected["st_meta"])
    expected_meta["lspPath"] = BASE.transport.normalized(str(path), workspace)
    expected_meta["graph_revision"] = after_meta.get("graph_revision")
    expected["st_meta"] = [list(row) for row in sorted(expected_meta.items())]
    stats = payload.get("result", {})
    checks = {"success": payload.get("status") == "completed" and stats.get("errors") == 0, "noFilesRequested": payload.get("progress", {}).get("totalFiles") == 0, "noneIndexed": stats.get("indexedFiles") == 0, "onlyVersionPathRevisionChanged": after == expected, "revisionAdvanced": int(after_meta["graph_revision"]) > int(before_meta["graph_revision"])}
    comparable = copy.deepcopy(after)
    comparable["st_meta"] = [[key, "advanced" if key == "graph_revision" else value] for key, value in comparable["st_meta"]]
    observation.update(response=payload, checks=checks, revisionBefore=before_meta["graph_revision"], revisionAfter=after_meta["graph_revision"], comparableFacts=snapshot_evidence(comparable))
    return observation


def run_case(binary, label, size, workload, pair, args, report, save):
    case = {"runtime": label, "size": size, "workload": workload, "pair": pair, "passed": False, "phase": "setup", "samples": {}, "checks": {}}
    index_version = getattr(args, label + "_index_version")
    case["expectedIndexVersion"] = index_version
    report["cases"].append(case)
    save()
    server = None
    started = time.monotonic()
    temporary = tempfile.TemporaryDirectory(prefix=f"stgraph-{workload}-{label}-", dir=args.temp_dir)
    try:
        workspace = Path(temporary.name).resolve()
        case["filesystem"] = mount_profile(workspace)
        case["phase"] = "schema"
        server = BASE.transport.Server(binary, workspace, args.timeout)
        BASE.initialize(server)
        _, case["version"] = BASE.call(server, "get_version", {})
        BASE.call(server, "get_graph", {})
        case["schemaShutdown"] = BASE.close(server)
        server = None
        records, case["seed"] = seed(workspace, size, workload, index_version)
        seeded_facts = persisted(workspace)
        case["seedFacts"] = snapshot_evidence(seeded_facts)
        case["comparableSeedFacts"] = snapshot_evidence(BASE.comparable_facts(seeded_facts, index_version))
        save()
        server = BASE.transport.Server(binary, workspace, args.timeout)
        BASE.initialize(server)
        if workload == "index":
            for phase, count in [("coldNoop", 1), ("warmNoop", args.samples)]:
                case["phase"] = phase
                case["samples"][phase] = []
                for _ in range(count):
                    observation = unchanged_index(server, workspace, size, index_version)
                    case["samples"][phase].append(observation)
                    save()
                    if not all(observation["checks"].values()):
                        raise RuntimeError(f"No-op violated its contract: {observation['checks']}")
                if phase == "coldNoop":
                    case["childrenAfterColdNoop"] = BASE.observed_children(case, "processesAfterColdNoop", server.process.pid)
                    case["checks"]["noAnalyzerChildAfterColdNoop"] = not case["childrenAfterColdNoop"]
                    save()
                    if case["childrenAfterColdNoop"]:
                        raise RuntimeError("Cold no-op started an analyzer child")
            current_facts = persisted(workspace)
            case["observedFacts"] = snapshot_evidence(current_facts)
            case["result"] = {"facts": snapshot_evidence(BASE.comparable_facts(current_facts, index_version))}
            case["phase"] = "analyzerChange"
            case["beforeAnalyzerChangeShutdown"] = BASE.close(server)
            server = None
            server = BASE.transport.Server(binary, workspace, args.timeout, environment_overrides={"TRUST_LSP_PATH": str(workspace / "another-missing-trust-lsp")})
            BASE.initialize(server)
            changed_analyzer = {}
            case["samples"]["analyzerChange"] = [changed_analyzer]
            change_analyzer(server, workspace, changed_analyzer)
            save()
            if not all(changed_analyzer["checks"].values()):
                raise RuntimeError(f"Analyzer change violated its contract: {changed_analyzer['checks']}")
            case["childrenAfterAnalyzerChange"] = BASE.observed_children(case, "processesAfterAnalyzerChange", server.process.pid)
            case["checks"]["noAnalyzerChildAfterChange"] = not case["childrenAfterAnalyzerChange"]
            case["result"]["analyzerChange"] = changed_analyzer["comparableFacts"]
        else:
            vault = workspace / "vault"
            case["phase"] = "firstExport"
            elapsed, payload = BASE.call(server, "obsidian_export", {"vaultPath": str(vault), "mode": "full"})
            case["samples"]["firstExport"] = [{"elapsedMs": elapsed, "response": payload}]
            original = vault_snapshot(vault, workspace, size + 1)
            case["checks"]["firstExportAllPages"] = payload["filesWritten"] == size + 1 and payload["pousExported"] == size and payload["indexWritten"]
            original_stats = normalized_export_stats(payload)
            before = persisted(workspace)
            save()
            case["phase"] = "incrementalExport"
            case["samples"]["incrementalExport"] = []
            incremental_stats = []
            for _ in range(args.samples):
                elapsed, payload = BASE.call(server, "obsidian_export", {"vaultPath": str(vault)})
                case["samples"]["incrementalExport"].append({"elapsedMs": elapsed, "response": payload})
                save()
                if payload["filesWritten"] != 1 or payload["filesSkipped"] != size or not payload["indexWritten"]:
                    raise RuntimeError(f"Unchanged export did not write only the index: {payload}")
                if vault_snapshot(vault, workspace, size + 1) != original:
                    raise RuntimeError("Unchanged export changed page bytes or semantic manifest")
                incremental_stats.append(normalized_export_stats(payload))
            case["checks"]["exportPreservesDatabase"] = persisted(workspace) == before
            case["phase"] = "editSeed"
            case["initialShutdown"] = BASE.close(server)
            server = None
            case["edit"] = edit_source(workspace, records, size)
            edited_facts = persisted(workspace)
            server = BASE.transport.Server(binary, workspace, args.timeout)
            BASE.initialize(server)
            case["phase"] = "oneSourceEditExport"
            elapsed, payload = BASE.call(server, "obsidian_export", {"vaultPath": str(vault)})
            case["samples"]["oneSourceEditExport"] = [{"elapsedMs": elapsed, "response": payload}]
            edited = vault_snapshot(vault, workspace, size + 1)
            changed = sorted(name for name, value in edited["pages"].items() if original["pages"].get(name) != value)
            case["changedPages"] = changed
            case["checks"]["editPublishesOneEntityAndIndex"] = payload["filesWritten"] == 2 and payload["filesSkipped"] == size - 1 and changed == ["pous/" + case["edit"]["entity"] + ".md"]
            edited_stats = normalized_export_stats(payload)
            save()
            case["phase"] = "freshExportOracle"
            fresh = workspace / "fresh-vault"
            _, fresh_stats = BASE.call(server, "obsidian_export", {"vaultPath": str(fresh), "mode": "full"})
            case["checks"]["incrementalEqualsFreshFullExport"] = vault_snapshot(fresh, workspace, size + 1) == edited
            case["checks"]["editedExportPreservesDatabase"] = persisted(workspace) == edited_facts
            case["observedEditedFacts"] = snapshot_evidence(edited_facts)
            case["result"] = {"initialVault": digest(original), "editedVault": digest(edited), "editedFacts": snapshot_evidence(BASE.comparable_facts(edited_facts, index_version)), "firstStats": original_stats, "incrementalStats": incremental_stats, "editStats": edited_stats, "freshStats": normalized_export_stats(fresh_stats)}
        case["phase"] = "shutdown"
        case["stderrTail"] = "".join(server.stderr)[-8192:]
        case["shutdown"] = BASE.close(server)
        server = None
        case["passed"] = all(case["checks"].values())
        if not case["passed"]:
            raise RuntimeError(f"Correctness check failed: {case['checks']}")
        case["phase"] = "complete"
    except Exception as error:
        case["failure"] = {"type": type(error).__name__, "message": str(error), "phase": case["phase"]}
        raise
    finally:
        if server is not None:
            case["stderrTail"] = "".join(server.stderr)[-8192:]
            try:
                case["cleanup"] = BASE.close(server)
            except Exception as error:
                case["cleanupFailure"] = {"type": type(error).__name__, "message": str(error)}
                case["passed"] = False
        try:
            temporary.cleanup()
        except Exception as error:
            case["workspaceCleanupFailure"] = {"type": type(error).__name__, "message": str(error)}
            case["passed"] = False
        case["wallSeconds"] = time.monotonic() - started
        save()
    return case


def summarize(report):
    groups = {}
    for case in report["cases"]:
        for phase, samples in case["samples"].items():
            if not samples:
                continue
            key = (case["workload"], case["size"], phase)
            times = [sample["elapsedMs"] for sample in samples if "elapsedMs" in sample]
            if times:
                groups.setdefault(key, {}).setdefault(case["runtime"], []).extend(times)
    summary = []
    for (workload, size, phase), runtimes in sorted(groups.items()):
        distributions = {}
        for name, values in runtimes.items():
            observed = BASE.distribution(values)
            observed.update(sampleCount=len(values), minMs=min(values), maxMs=max(values))
            if len(values) < 20:
                observed["p95Ms"] = None
                observed["p95UnavailableReason"] = "Fewer than 20 observations"
            distributions[name] = observed
        item = {"workload": workload, "size": size, "phase": phase, "runtimes": distributions}
        if "baseline" in runtimes and "candidate" in runtimes:
            before, after = item["runtimes"]["baseline"], item["runtimes"]["candidate"]
            item["candidateMedianChangePercent"] = (after["medianMs"] / before["medianMs"] - 1) * 100
            item["medianSpeedup"] = before["medianMs"] / after["medianMs"]
        summary.append(item)
    return summary


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", required=True, type=Path)
    parser.add_argument("--candidate", required=True, type=Path)
    parser.add_argument("--baseline-ref", default="50f94c8")
    parser.add_argument("--candidate-ref", default="unspecified")
    parser.add_argument("--baseline-index-version", type=int, default=BASE.BASELINE_INDEX_VERSION)
    parser.add_argument("--candidate-index-version", type=int, default=BASE.CANDIDATE_INDEX_VERSION)
    parser.add_argument("--sizes", default="100,1000")
    parser.add_argument("--pairs", type=int, default=3)
    parser.add_argument("--samples", type=int, default=7)
    parser.add_argument("--workloads", default="index,export")
    parser.add_argument("--timeout", type=float, default=120)
    parser.add_argument("--temp-dir", type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    args = parser.parse_args(argv)
    if args.baseline_index_version < 1 or args.candidate_index_version < 1:
        parser.error("Extraction versions must be positive integers")
    sizes = [int(value) for value in args.sizes.split(",")]
    workloads = args.workloads.split(",")
    if not sizes or any(size < 2 for size in sizes) or args.pairs < 1 or args.samples < 1 or set(workloads) - {"index", "export"}:
        parser.error("Require sizes >= 2, positive pairs/samples, and index/export workloads")
    if args.temp_dir:
        args.temp_dir = args.temp_dir.resolve()
        args.temp_dir.mkdir(parents=True, exist_ok=True)
    evidence = args.evidence.resolve()
    binaries = {name: getattr(args, name).resolve() for name in ("baseline", "candidate")}
    report = {"formatVersion": 1, "passed": False, "complete": False, "method": "Independent native executables; alternating AB/BA runtime order; synthetic SQLite seed created after each executable initializes its real schema. No LSP/extraction throughput is measured. Warm samples follow one cold request/full export. Source edit is applied to source and a stopped database atomically per database transaction, then the server restarts. Filesystem caches are not flushed. Timing is descriptive, not an acceptance threshold.", "normalization": "Persisted facts include all clocks and st_meta; only temporary workspace prefixes differ. Markdown compares all UTF-8 bytes after workspace-prefix normalization, without dropping code or timestamps. Manifest timestamp/revision are excluded from cross-vault equivalence; each publishedHash and cache timestamp is separately checked against actual bytes and manifest. Seed clock is fixed.", "percentile": "Nearest-rank p95; default warm series has 21 observations per size/runtime; cold/full/edit have three. These are descriptive synthetic samples, not an industrial tail SLA.", "arguments": {key: str(value) if isinstance(value, Path) else value for key, value in vars(args).items()}, "host": {"platform": platform.platform(), "machine": platform.machine(), "python": platform.python_version(), "cpuCount": os.cpu_count(), "pythonSqlite": sqlite3.sqlite_version}, "harness": artifact(Path(__file__).resolve()), "seedReferences": ["crates/stgraph-app/src/store/sql/base.sql", "crates/stgraph-app/src/store/sql/v5.sql", "crates/stgraph-core/src/source.rs", "crates/stgraph-app/src/export/tests.rs"], "artifacts": {}, "cases": [], "comparisons": []}

    report["analyzerChangeMethod"] = "Restart with a new explicitly missing TRUST_LSP_PATH, start batch_index(excludePatterns=['*']), then poll at 1 ms until completed. Timer excludes startup and includes batch admission/polling, analyzer invalidation, zero-source scan and existence checks of known files. All index_version values become 0; hashes/clocks/facts remain identical. Only graph_revision is normalized to 'advanced' for artifact comparison, after separately proving strict monotonic increase and preserving both raw values. No analyzer child is permitted."
    report["percentile"] = "Nearest-rank p95 is reported only with at least 20 observations; otherwise null with sample count/min/max. Default warm series has 21 observations per size/runtime; cold/full/edit/analyzer-change have three. These are descriptive synthetic samples, not an industrial tail SLA."
    report["extractionVersions"] = {"baseline": args.baseline_index_version, "candidate": args.candidate_index_version}
    report["normalization"] = report["normalization"].replace("only temporary workspace prefixes differ.", "temporary workspace prefixes and independently validated per-runtime extraction versions are normalized only for cross-runtime comparison.")
    report["normalization"] += " Each seed and no-op must retain that runtime's exact declared extraction version. Only cross-runtime comparable facts map this validated value to a shared current-format marker; raw seed/final facts evidence and within-runtime equality/WAL checks retain the actual value."
    report["seedReferenceArtifacts"] = [artifact(ROOT / path) for path in report["seedReferences"]]
    report["harnessHelperArtifacts"] = [artifact(ROOT / "scripts" / path) for path in ["compare-rust-backend.py", "verify-rust-r1.py", "measure-rust-r1.py", "process-observation.py"]]

    def save():
        report["summary"] = summarize(report)
        BASE.persist_report(report, evidence)

    save()
    try:
        for name, binary in binaries.items():
            report["artifacts"][name] = {**artifact(binary), "callerDeclaredGitRef": getattr(args, name + "_ref")}
        for size in sizes:
            for workload in workloads:
                for pair in range(args.pairs):
                    order = ("baseline", "candidate") if pair % 2 == 0 else ("candidate", "baseline")
                    observed = {}
                    for label in order:
                        print(f"{workload} size={size} pair={pair + 1}/{args.pairs} runtime={label}", flush=True)
                        observed[label] = run_case(binaries[label], label, size, workload, pair, args, report, save)
                    equality = observed["baseline"]["result"] == observed["candidate"]["result"] and observed["baseline"]["comparableSeedFacts"] == observed["candidate"]["comparableSeedFacts"]
                    report["comparisons"].append({"size": size, "workload": workload, "pair": pair, "order": list(order), "passed": equality, "baseline": observed["baseline"]["result"], "candidate": observed["candidate"]["result"]})
                    save()
                    if not equality:
                        raise RuntimeError(f"Baseline/candidate correctness differs: {workload} size={size} pair={pair}")
        report["complete"] = True
        report["passed"] = all(case["passed"] for case in report["cases"]) and all(item["passed"] for item in report["comparisons"])
    except Exception as error:
        report["failure"] = {"type": type(error).__name__, "message": str(error)}
    finally:
        save()
    print(json.dumps({"passed": report["passed"], "complete": report["complete"], "evidence": str(evidence), "failure": report.get("failure")}, ensure_ascii=False), flush=True)
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
