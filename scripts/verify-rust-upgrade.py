#!/usr/bin/env python3
"""Exercise a closed Bun database backup, native upgrade, and restored-backup rollback."""
from __future__ import annotations

import argparse
from contextlib import closing
import ctypes
import hashlib
import importlib.util
import json
from pathlib import Path
import platform
import sqlite3
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
SPEC = importlib.util.spec_from_file_location("paired_backend", ROOT / "scripts/compare-rust-backend.py")
assert SPEC and SPEC.loader
PAIR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PAIR)


class FileTime(ctypes.Structure):
    _fields_ = [("dwLowDateTime", ctypes.c_uint32), ("dwHighDateTime", ctypes.c_uint32)]


def filetime_to_unix_ms(value):
    ticks = (value.dwHighDateTime << 32) | value.dwLowDateTime
    return (ticks - 116_444_736_000_000_000) // 10_000


def clock_method():
    return "GetSystemTimePreciseAsFileTime" if sys.platform == "win32" else "time.time_ns"


def system_time_ms():
    if sys.platform != "win32":
        return time.time_ns() // 1_000_000
    value = FileTime()
    clock = ctypes.WinDLL("kernel32", use_last_error=True).GetSystemTimePreciseAsFileTime
    clock.argtypes = [ctypes.POINTER(FileTime)]
    clock.restype = None
    clock(ctypes.byref(value))
    return filetime_to_unix_ms(value)


def database_snapshot(path: Path) -> dict:
    with closing(sqlite3.connect(path)) as connection:
        connection.row_factory = sqlite3.Row
        schema = [dict(row) for row in connection.execute(
            "SELECT type,name,tbl_name,sql FROM sqlite_master WHERE name LIKE 'st_%' ORDER BY type,name"
        )]
        tables = [row["name"] for row in schema if row["type"] == "table"]
        rows = {}
        for table in tables:
            if not all(char.isascii() and (char.isalnum() or char == "_") for char in table):
                raise ValueError(f"Unexpected table: {table}")
            rows[table] = sorted(
                [dict(row) for row in connection.execute(f"SELECT * FROM {table}")],
                key=lambda row: json.dumps(row, sort_keys=True, ensure_ascii=False),
            )
        integrity = connection.execute("PRAGMA integrity_check").fetchall()
        if [tuple(row) for row in integrity] != [("ok",)]:
            raise RuntimeError(f"Database integrity: {integrity}")
        version = connection.execute("PRAGMA user_version").fetchone()[0]
    return {"schema": schema, "tables": rows, "userVersion": version}


def backup(source: Path, destination: Path) -> None:
    # All application owners have exited before this consistent SQLite backup.
    with closing(sqlite3.connect(source)) as source_connection:
        with closing(sqlite3.connect(destination)) as destination_connection:
            source_connection.backup(destination_connection)


def run_server(binary: Path, workspace: Path, checks, label: str, action):
    server = PAIR.transport.Server(binary, workspace, 60)
    try:
        PAIR.initialize(server)
        return action(server)
    finally:
        PAIR.transport.verify_close(server, checks, f"shutdown/{label}")


def queries(server) -> dict:
    return {
        "search": PAIR.call(server, "search", {"query": "FB_Motor"})[1],
        "references": PAIR.call(server, "references", {"entityName": "FB_Motor"})[1],
        "calls": PAIR.call(server, "call_hierarchy", {"entityName": "Main", "direction": "outgoing"})[1],
    }


def reindexed_facts(snapshot, expected_index_version):
    rows = PAIR.comparable_facts(snapshot["tables"], expected_index_version)
    if not any(row["key"] == "graph_revision" for row in rows["st_meta"]):
        rows["st_meta"].append({"key": "graph_revision", "value": "$VALIDATED_REVISION"})
    for table, records in rows.items():
        for row in records:
            for column in PAIR.CLOCK_COLUMNS:
                row.pop(column, None)
            if table == "st_meta" and row["key"] == "graph_revision":
                row["value"] = "$VALIDATED_REVISION"
        rows[table] = sorted(records, key=lambda row: json.dumps(row, sort_keys=True, ensure_ascii=False))
    return rows


def graph_revision(snapshot, allow_missing=False):
    metadata = {row["key"]: row["value"] for row in snapshot["tables"]["st_meta"]}
    if "graph_revision" not in metadata and allow_missing:
        return 0
    value = metadata.get("graph_revision")
    if not isinstance(value, str) or not value.isascii() or not value.isdecimal() or int(value) > 2**64 - 1:
        raise RuntimeError(f"Invalid persisted graph revision: {value!r}")
    return int(value)


def verify_reindex(before, after, baseline_version, candidate_version, started_ms, finished_ms, checks):
    baseline_format = PAIR.assert_index_version(before["tables"], baseline_version)
    candidate_format = PAIR.assert_index_version(after["tables"], candidate_version)
    checks.equal("upgrade/schema-unchanged", after["schema"], before["schema"])
    checks.equal("upgrade/sqlite-user-version-unchanged", after["userVersion"], before["userVersion"])
    prior_revision = graph_revision(before, allow_missing=True)
    next_revision = graph_revision(after)
    checks.equal("upgrade/one-revision-per-reindexed-file", next_revision,
                 prior_revision + len(after["tables"]["st_files"]))
    checks.equal("upgrade/reindex-preserves-semantic-facts-and-top-level-ids",
                 reindexed_facts(after, candidate_version), reindexed_facts(before, baseline_version))
    for table, columns in {
        "st_pous": ("created_at", "updated_at"),
        "st_types": ("created_at",),
        "st_files": ("last_indexed",),
        "st_diagnostics": ("created_at",),
    }.items():
        identity = "path" if table == "st_files" else "id"
        previous = {row[identity]: row for row in before["tables"][table]}
        for column in columns:
            invalid = []
            for row in after["tables"][table]:
                value = row.get(column)
                preserved = column == "created_at" and table in {"st_pous", "st_types"}
                valid = type(value) is int and 0 <= value <= finished_ms
                if preserved:
                    valid &= row[identity] in previous and value == previous.get(row[identity], {}).get(column)
                else:
                    valid &= type(value) is int and started_ms <= value
                if not valid:
                    invalid.append({"entity": row[identity], "value": value})
            checks.require(f"upgrade/{table}-{column}-{'preserved' if column == 'created_at' and table in {'st_pous', 'st_types'} else 'refreshed'}",
                           not invalid, {"invalid": invalid[:20], "rows": len(after["tables"][table]), "window": [started_ms, finished_ms]})
    return {"baseline": baseline_format, "candidate": candidate_format,
            "revisionBefore": prior_revision, "revisionAfter": next_revision,
            "clockWindowMs": [started_ms, finished_ms]}


def verify(rust: Path, baseline: Path, trust: Path, checks,
           baseline_version=PAIR.BASELINE_INDEX_VERSION, candidate_version=PAIR.CANDIDATE_INDEX_VERSION) -> dict:
    with tempfile.TemporaryDirectory(prefix="stgraph-upgrade-") as temporary:
        root = Path(temporary).resolve()
        workspace = root / "workspace"
        workspace.mkdir()
        for name, content in PAIR.SOURCES.items():
            (workspace / name).write_text(content, encoding="utf-8", newline="")
        database = workspace / ".code-graph-rag/st-graph.db"
        snapshot_file = root / "closed-baseline.db"
        vault = root / "rust-vault"

        def baseline_run(server):
            result = PAIR.call(server, "index", {"lspPath": str(trust)})[1]
            checks.equal("baseline/indexed-files", result["stats"]["indexedFiles"], len(PAIR.SOURCES))
            return queries(server)

        old_queries = run_server(baseline, workspace, checks, "baseline", baseline_run)
        before = database_snapshot(database)
        PAIR.assert_index_version(before["tables"], baseline_version)
        backup(database, snapshot_file)
        checks.equal("backup/exact-schema-rows-meta", database_snapshot(snapshot_file), before)
        backup_sha256 = hashlib.sha256(snapshot_file.read_bytes()).hexdigest()
        migration = {}

        def upgraded_run(server):
            checks.equal("upgrade/legacy-queries", queries(server), old_queries)
            prior_upgrade = database_snapshot(database)
            checks.equal("upgrade/read-only-open-preserves-legacy-snapshot", prior_upgrade, before)
            started_ms = system_time_ms()
            indexed = PAIR.call(server, "index", {"lspPath": str(trust)})[1]
            finished_ms = system_time_ms()
            expected_reindexed = len(PAIR.SOURCES) if baseline_version != candidate_version else 0
            checks.equal("upgrade/format-reindexed-files", indexed["stats"]["indexedFiles"], expected_reindexed)
            checks.equal("upgrade/format-skipped-files", indexed["stats"]["skippedFiles"], len(PAIR.SOURCES) - expected_reindexed)
            checks.equal("upgrade/format-reindex-errors", indexed["stats"]["errors"], 0)
            checks.require("upgrade/format-reindex-success", indexed.get("success") is True, indexed)
            after_upgrade = database_snapshot(database)
            if expected_reindexed:
                migration.update(verify_reindex(prior_upgrade, after_upgrade, baseline_version,
                                                candidate_version, started_ms, finished_ms, checks))
            else:
                PAIR.assert_index_version(after_upgrade["tables"], candidate_version)
                checks.equal("upgrade/same-format-preserves-snapshot", after_upgrade, prior_upgrade)
            checks.equal("upgrade/reindexed-query-results", queries(server), old_queries)
            prior_noop = database_snapshot(database)
            noop = PAIR.call(server, "index", {"lspPath": str(trust)})[1]
            checks.equal("upgrade/noop-indexed", noop["stats"]["indexedFiles"], 0)
            checks.equal("upgrade/noop-skipped", noop["stats"]["skippedFiles"], len(PAIR.SOURCES))
            checks.equal("upgrade/noop-errors", noop["stats"]["errors"], 0)
            checks.require("upgrade/noop-success", noop.get("success") is True, noop)
            checks.equal("upgrade/noop-preserves-schema-facts-timestamps", database_snapshot(database), prior_noop)
            (workspace / "Motor.st").write_text(
                PAIR.SOURCES["Motor.st"].replace("Running := Enable;", "Running := NOT Enable;"),
                encoding="utf-8", newline="",
            )
            (workspace / "Types.st").unlink()
            changed = PAIR.call(server, "index", {"lspPath": str(trust)})[1]
            checks.equal("upgrade/one-changed-file", changed["stats"]["indexedFiles"], 1)
            checks.equal("upgrade/one-deleted-file", len(changed["stats"]["removedFiles"]), 1)
            current = database_snapshot(database)
            checks.equal("upgrade/remaining-source-files", len(current["tables"]["st_files"]), 2)
            checks.require("upgrade/changed-snapshot-persisted", current != prior_noop)
            exported = PAIR.call(server, "obsidian_export", {"vaultPath": str(vault)})[1]
            checks.require("upgrade/export-success", exported.get("success") is True, exported)
            checks.require("upgrade/export-markdown", len(list(vault.rglob("*.md"))) >= 3)

        run_server(rust, workspace, checks, "rust-upgrade", upgraded_run)
        PAIR.transport.verify_database_release(database, checks)
        checks.equal("backup/preserved-through-upgrade", database_snapshot(snapshot_file), before)
        checks.equal("backup/bytes-preserved-through-upgrade", hashlib.sha256(snapshot_file.read_bytes()).hexdigest(), backup_sha256)

        # Rollback restores the retained baseline rather than asking the old writer
        # to interpret a possibly newer schema. Source restoration is explicit here.
        backup(snapshot_file, database)
        for name, content in PAIR.SOURCES.items():
            (workspace / name).write_text(content, encoding="utf-8", newline="")
        checks.equal("rollback/exact-restored-schema-rows-meta", database_snapshot(database), before)

        def rollback_run(server):
            checks.equal("rollback/legacy-query-results", queries(server), old_queries)
            noop = PAIR.call(server, "index", {"lspPath": str(trust)})[1]
            checks.equal("rollback/noop-indexed", noop["stats"]["indexedFiles"], 0)
            checks.equal("rollback/noop-skipped", noop["stats"]["skippedFiles"], len(PAIR.SOURCES))

        run_server(baseline, workspace, checks, "bun-rollback", rollback_run)
        checks.equal("rollback/old-runtime-keeps-restored-facts", database_snapshot(database), before)
        return {"baselineTables": {name: len(rows) for name, rows in before["tables"].items()},
                "backupSha256": backup_sha256, "extractionMigration": migration}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rust", type=Path)
    parser.add_argument("--baseline-binary", type=Path, required=True)
    parser.add_argument("--trust-lsp", type=Path, required=True)
    parser.add_argument("--baseline-index-version", type=int, default=PAIR.BASELINE_INDEX_VERSION)
    parser.add_argument("--candidate-index-version", type=int, default=PAIR.CANDIDATE_INDEX_VERSION)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    if args.baseline_index_version < 1 or args.candidate_index_version < 1:
        parser.error("Extraction versions must be positive integers")
    binaries = {"rust": args.rust.resolve(strict=True), "bun": args.baseline_binary.resolve(strict=True),
                "trust": args.trust_lsp.resolve(strict=True)}
    checks = PAIR.transport.Checks()
    report = {"platform": platform.platform(), "scope": "Closed SQLite backup; existing Bun v5 queries, one-time same-source extraction-format reindex, exact subsequent no-op, edit/delete/export under Rust; preserved backup restore and original Bun queries/no-op. Source files are restored independently. No live dual writer.",
              "clock": {"method": clock_method(), "unit": "Unix milliseconds", "conversion": "integer floor", "toleranceMs": 0},
              "extractionVersions": {"baseline": args.baseline_index_version, "candidate": args.candidate_index_version},
              "artifacts": {key: {"bytes": path.stat().st_size, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()} for key, path in binaries.items()}}
    try:
        report["database"] = verify(binaries["rust"], binaries["bun"], binaries["trust"], checks,
                                    args.baseline_index_version, args.candidate_index_version)
    except Exception as error:
        checks.failure("upgrade/exception", error)
    report["checks"] = checks.items
    report["passed"] = all(check["passed"] for check in checks.items)
    args.evidence.parent.mkdir(parents=True, exist_ok=True)
    args.evidence.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"passed": report["passed"], "checks": len(checks.items),
                      "failures": [check for check in checks.items if not check["passed"]]}, ensure_ascii=False))
    raise SystemExit(0 if report["passed"] else 1)


if __name__ == "__main__":
    main()
