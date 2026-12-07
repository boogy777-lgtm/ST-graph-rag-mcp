#!/usr/bin/env python3
"""Exercise a closed Bun database backup, native upgrade, and restored-backup rollback."""
from __future__ import annotations

import argparse
from contextlib import closing
import hashlib
import importlib.util
import json
from pathlib import Path
import platform
import sqlite3
import tempfile

ROOT = Path(__file__).resolve().parent.parent
SPEC = importlib.util.spec_from_file_location("paired_backend", ROOT / "scripts/compare-rust-backend.py")
assert SPEC and SPEC.loader
PAIR = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PAIR)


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


def verify(rust: Path, baseline: Path, trust: Path, checks) -> dict:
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
        backup(database, snapshot_file)
        checks.equal("backup/exact-schema-rows-meta", database_snapshot(snapshot_file), before)

        def upgraded_run(server):
            checks.equal("upgrade/legacy-queries", queries(server), old_queries)
            prior_noop = database_snapshot(database)
            noop = PAIR.call(server, "index", {"lspPath": str(trust)})[1]
            checks.equal("upgrade/noop-indexed", noop["stats"]["indexedFiles"], 0)
            checks.equal("upgrade/noop-skipped", noop["stats"]["skippedFiles"], len(PAIR.SOURCES))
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
                "backupSha256": hashlib.sha256(snapshot_file.read_bytes()).hexdigest()}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("rust", type=Path)
    parser.add_argument("--baseline-binary", type=Path, required=True)
    parser.add_argument("--trust-lsp", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    binaries = {"rust": args.rust.resolve(strict=True), "bun": args.baseline_binary.resolve(strict=True),
                "trust": args.trust_lsp.resolve(strict=True)}
    checks = PAIR.transport.Checks()
    report = {"platform": platform.platform(), "scope": "Closed SQLite backup; existing Bun v5 DB queries/no-op/edit/delete/export under Rust; explicit backup restore and original Bun queries/no-op. Source files are restored independently. No live dual writer.",
              "artifacts": {key: {"bytes": path.stat().st_size, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()} for key, path in binaries.items()}}
    try:
        report["database"] = verify(binaries["rust"], binaries["bun"], binaries["trust"], checks)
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
