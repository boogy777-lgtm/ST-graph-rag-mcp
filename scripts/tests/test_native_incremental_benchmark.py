import importlib.util
from contextlib import closing
import json
from pathlib import Path
import sqlite3
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("native_incremental", ROOT / "scripts/measure-native-incremental.py")
assert SPEC is not None and SPEC.loader is not None
BENCHMARK = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BENCHMARK)


def create_database(workspace):
    database = BENCHMARK.database_path(workspace)
    database.parent.mkdir(parents=True, exist_ok=True)
    with closing(sqlite3.connect(database)) as connection, connection:
        connection.executescript((ROOT / "crates/stgraph-app/src/store/sql/base.sql").read_text())
        connection.executescript((ROOT / "crates/stgraph-app/src/store/sql/v5.sql").read_text())


class NativeIncrementalBenchmark(unittest.TestCase):
    def test_seed_uses_declared_runtime_format_and_preserves_raw_evidence(self):
        observed = {}
        with tempfile.TemporaryDirectory() as temporary:
            for version in (1, 2):
                workspace = Path(temporary).resolve() / str(version)
                workspace.mkdir()
                create_database(workspace)
                _, metadata = BENCHMARK.seed(workspace, 3, "index", version)
                observed[version] = BENCHMARK.persisted(workspace)
                self.assertEqual(metadata["indexVersion"], version)
                self.assertTrue(all(row["index_version"] == version for row in observed[version]["st_files"]))
        self.assertNotEqual(BENCHMARK.snapshot_evidence(observed[1]), BENCHMARK.snapshot_evidence(observed[2]))
        self.assertEqual(BENCHMARK.BASE.comparable_facts(observed[1], 1), BENCHMARK.BASE.comparable_facts(observed[2], 2))

    def test_seed_rejects_invalid_format_before_creating_sources(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary)
            for version in (0, -1, True, 2.0, "2"):
                with self.subTest(version=version), self.assertRaises(ValueError):
                    BENCHMARK.seed(workspace, 3, "index", version)
            self.assertEqual(list(workspace.iterdir()), [])

    def test_current_format_noop_keeps_all_persisted_facts(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary).resolve()
            create_database(workspace)
            BENCHMARK.seed(workspace, 3, "index", 2)
            payload = {"success": True, "stats": {"totalFiles": 3, "indexedFiles": 0, "skippedFiles": 3}}
            with patch.object(BENCHMARK.BASE, "call", return_value=(1, payload)):
                observation = BENCHMARK.unchanged_index(object(), workspace, 3, 2)
            self.assertTrue(all(observation["checks"].values()), observation)
            self.assertEqual(observation["extractionFormat"], {"expected": 2, "observed": [2], "files": 3})

    def test_noop_rejects_stale_seed_before_request(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary).resolve()
            create_database(workspace)
            BENCHMARK.seed(workspace, 3, "index", 1)
            with patch.object(BENCHMARK.BASE, "call") as call:
                with self.assertRaisesRegex(RuntimeError, "Extraction version mismatch"):
                    BENCHMARK.unchanged_index(object(), workspace, 3, 2)
                call.assert_not_called()

    def test_noop_rejects_reindex_statistics_even_with_equal_facts(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary).resolve()
            create_database(workspace)
            BENCHMARK.seed(workspace, 3, "index", 2)
            payload = {"success": True, "stats": {"totalFiles": 3, "indexedFiles": 1, "skippedFiles": 2}}
            with patch.object(BENCHMARK.BASE, "call", return_value=(1, payload)):
                observation = BENCHMARK.unchanged_index(object(), workspace, 3, 2)
            self.assertTrue(observation["checks"]["factsIncludingClocksAndMetaEqual"])
            self.assertFalse(observation["checks"]["noneIndexed"])
            self.assertFalse(observation["checks"]["allSkipped"])

    def test_noop_rejects_database_writes_even_with_noop_statistics(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary).resolve()
            create_database(workspace)
            BENCHMARK.seed(workspace, 3, "index", 2)

            def mutate(*_):
                with closing(sqlite3.connect(BENCHMARK.database_path(workspace))) as connection, connection:
                    connection.execute("UPDATE st_files SET last_indexed=last_indexed+1")
                return 1, {"success": True, "stats": {"totalFiles": 3, "indexedFiles": 0, "skippedFiles": 3}}

            with patch.object(BENCHMARK.BASE, "call", side_effect=mutate):
                observation = BENCHMARK.unchanged_index(object(), workspace, 3, 2)
            self.assertFalse(observation["checks"]["factsIncludingClocksAndMetaEqual"])
            self.assertFalse(observation["checks"]["dataVersionEqual"])

    def test_noop_rejects_format_changed_by_runtime(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary).resolve()
            create_database(workspace)
            BENCHMARK.seed(workspace, 3, "index", 2)

            def mutate(*_):
                with closing(sqlite3.connect(BENCHMARK.database_path(workspace))) as connection, connection:
                    connection.execute("UPDATE st_files SET index_version=1")
                return 1, {"success": True, "stats": {"totalFiles": 3, "indexedFiles": 0, "skippedFiles": 3}}

            with patch.object(BENCHMARK.BASE, "call", side_effect=mutate):
                with self.assertRaisesRegex(RuntimeError, "Extraction version mismatch"):
                    BENCHMARK.unchanged_index(object(), workspace, 3, 2)

    def test_seed_source_ranges_and_scoped_edit_match_database(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary).resolve()
            create_database(workspace)
            records, seed = BENCHMARK.seed(workspace, 12, "export")
            source = (workspace / "Combined.st").read_text()
            lines = source.splitlines()
            self.assertEqual(seed["sourceFiles"], 1)
            self.assertEqual(seed["relationships"], 11)
            for record in records:
                self.assertEqual(lines[record["line"] - 1], f"FUNCTION {record['name']} : DINT")
                self.assertEqual(lines[record["line"] + 4], "END_FUNCTION")
            before = BENCHMARK.persisted(workspace)
            edit = BENCHMARK.edit_source(workspace, records, 12)
            after = BENCHMARK.persisted(workspace)
            self.assertEqual(edit["entity"], "Fn00006")
            self.assertEqual(sum(a != b for a, b in zip(before["st_pous"], after["st_pous"])), 1)
            for table in set(before) - {"st_pous", "st_files", "st_meta"}:
                self.assertEqual(before[table], after[table])
            changed_source = (workspace / "Combined.st").read_text()
            self.assertEqual(len(changed_source.splitlines()), len(lines))
            self.assertEqual(sum(a != b for a, b in zip(source.splitlines(), changed_source.splitlines())), 1)

    def test_partial_report_keeps_raw_sample_when_next_request_fails(self):
        closed = []

        class FakeServer:
            def __init__(self, binary, workspace, timeout):
                self.workspace = workspace
                self.stderr = ["fixture stderr"]
                self.process = SimpleNamespace(pid=123)
                create_database(workspace)

        index_calls = 0

        def call(server, name, arguments):
            nonlocal index_calls
            if name == "index":
                index_calls += 1
                if index_calls == 2:
                    raise TimeoutError("injected second-request timeout")
                return 1.25, {"success": True, "stats": {"totalFiles": 5, "indexedFiles": 0, "skippedFiles": 5}}
            return 0.1, {}

        def close(server):
            self.assertTrue(server.workspace.exists())
            closed.append(server)
            return {"exitCode": 0}

        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            fake_binary = root / "fixture-binary"
            fake_binary.write_bytes(b"not executed")
            evidence = root / "partial.json"
            with patch.object(BENCHMARK.BASE.transport, "Server", FakeServer), patch.object(BENCHMARK.BASE, "initialize", return_value=0), patch.object(BENCHMARK.BASE, "call", side_effect=call), patch.object(BENCHMARK.BASE, "close", side_effect=close), patch.object(BENCHMARK.BASE, "observed_children", return_value=[]):
                status = BENCHMARK.main(["--baseline", str(fake_binary), "--candidate", str(fake_binary), "--sizes", "5", "--workloads", "index", "--pairs", "1", "--samples", "2", "--evidence", str(evidence)])
            report = json.loads(evidence.read_text())
            self.assertEqual(status, 1)
            self.assertFalse(report["complete"])
            self.assertFalse(report["passed"])
            case = report["cases"][0]
            self.assertEqual(case["samples"]["coldNoop"][0]["elapsedMs"], 1.25)
            self.assertTrue(all(case["samples"]["coldNoop"][0]["checks"].values()))
            self.assertEqual(case["failure"]["phase"], "warmNoop")
            self.assertIn("injected second-request timeout", case["failure"]["message"])
            self.assertEqual(case["stderrTail"], "fixture stderr")
            self.assertEqual(len(closed), 2)

    def test_byte_comparison_rejects_modified_source_in_exported_page(self):
        with tempfile.TemporaryDirectory() as temporary:
            workspace = Path(temporary)
            vault = workspace / "vault"
            vault.mkdir()
            page = vault / "_index.md"
            page.write_bytes(b"original source\n")
            page_hash = BENCHMARK.hashlib.sha256(page.read_bytes()).hexdigest()
            manifest = {"formatVersion": 1, "revision": 1, "pages": {"index\u0000_index": {"stableId": "_index", "name": "ST-Graph Index", "kind": "index", "relativePath": "_index.md", "publishedHash": page_hash, "timestamp": 0, "active": True}}}
            (vault / ".code-graph-rag-manifest.json").write_text(json.dumps(manifest))
            (vault / ".code-graph-rag-cache.json").write_text("{}")
            BENCHMARK.vault_snapshot(vault, workspace, 1)
            page.write_bytes(b"modified source\n")
            with self.assertRaisesRegex(RuntimeError, "Manifest hash disagrees"):
                BENCHMARK.vault_snapshot(vault, workspace, 1)


if __name__ == "__main__":
    unittest.main()
