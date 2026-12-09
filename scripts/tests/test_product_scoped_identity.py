import copy
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import unittest


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("product_scoped_identity", ROOT / "scripts/verify-rust-product.py")
assert SPEC is not None and SPEC.loader is not None
PRODUCT = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PRODUCT)


def fixture(runtime, stage="full"):
    rows = {table: [] for table in PRODUCT.FACT_TABLES}
    paths = {name: "$WORKSPACE" + os.sep + name for name in PRODUCT.SOURCES}
    version = {"bun": 1, "rust": 2}[runtime]
    for name, source in PRODUCT.SOURCES.items():
        if stage == "delete" and name == "types.st":
            continue
        rows["st_files"].append({
            "path": paths[name], "hash": hashlib.sha256(source.encode()).hexdigest(),
            "pou_count": 2 if name == "types.st" else 1, "var_count": 0, "index_version": version,
        })
    main = f"st:{paths['main.st']}:Main"
    child = f"st:{paths['_common.st']}:Child"
    rows["st_pous"].extend([
        {"id": main, "name": "Main", "pou_type": "PROGRAM", "file_path": paths["main.st"], "namespace": None, "start_line": 1, "end_line": 6},
        {"id": child, "name": "Child", "pou_type": "FUNCTION_BLOCK", "file_path": paths["_common.st"], "namespace": None, "start_line": 1, "end_line": 5},
    ])
    rows["st_variables"].append({"id": f"st:var:{main}:instance", "pou_id": main, "name": "instance", "var_type": "Child"})
    rows["st_relationships"].append({"id": "call", "file_path": paths["main.st"], "type": "CALLS", "from_id": main, "to_id": child, "metadata": {"context": "lsp_callHierarchy"}})
    rows["st_symbolic_references"].append({"id": "ref", "file_path": paths["main.st"], "from_id": main, "target_name": "Child", "target_file": paths["_common.st"]})
    rows["st_diagnostics"].append({"id": "diagnostic", "file_path": paths["main.st"], "line": 1, "severity": 2, "message": "fixture", "source": None})
    if stage != "delete":
        enum_file = paths["types.st"]
        owner_id = f"st:type:{enum_file}:T_Mode"
        rows["st_types"].append({"id": owner_id, "name": "T_Mode", "type_kind": "ENUM", "file_path": enum_file, "start_line": 1, "definition": None})
        for name in ("Idle", "Running"):
            identity = f"st:{enum_file}:" + ("T_Mode." if runtime == "rust" else "") + name
            rows["st_pous"].append({"id": identity, "name": name, "pou_type": "ENUM_MEMBER", "file_path": enum_file, "namespace": "T_Mode", "start_line": 1, "end_line": None})
            rows["st_relationships"].append({"id": f"st:rel:{enum_file}:T_Mode->{enum_file}:T_Mode.{name}", "file_path": enum_file, "type": "CONTAINS", "from_id": owner_id, "to_id": identity, "line": None, "metadata": None})
    for entries in rows.values():
        entries.sort(key=lambda row: json.dumps(row, ensure_ascii=False, sort_keys=True))
    return rows


class ProductScopedIdentity(unittest.TestCase):
    def test_only_declared_delta_compares_equal_and_raw_snapshots_remain_unchanged(self):
        self.assertEqual(PRODUCT.PAIR.BASELINE_INDEX_VERSION, 1)
        self.assertEqual(PRODUCT.PAIR.CANDIDATE_INDEX_VERSION, 2)
        for stage in ("full", "edit", "delete"):
            with self.subTest(stage=stage):
                baseline, candidate = fixture("bun", stage), fixture("rust", stage)
                before = copy.deepcopy((baseline, candidate))
                expected = PRODUCT.paired_comparable_facts(baseline, "bun", stage)
                actual = PRODUCT.paired_comparable_facts(candidate, "rust", stage)
                self.assertEqual(actual, expected)
                self.assertEqual((baseline, candidate), before)

    def test_each_runtime_requires_its_exact_integer_extraction_version(self):
        for runtime, invalid_versions in (
            ("bun", [0, 2, 3, True, 1.0, "1", None]),
            ("rust", [0, 1, 3, True, 2.0, "2", None]),
        ):
            for value in invalid_versions:
                with self.subTest(runtime=runtime, value=value):
                    rows = fixture(runtime)
                    rows["st_files"][0]["index_version"] = value
                    with self.assertRaisesRegex(RuntimeError, "Extraction version mismatch"):
                        PRODUCT.paired_comparable_facts(rows, runtime, "full")
            rows = fixture(runtime)
            rows["st_files"][0].pop("index_version")
            with self.assertRaisesRegex(RuntimeError, "Extraction version mismatch"):
                PRODUCT.paired_comparable_facts(rows, runtime, "full")

    def test_wrong_owner_member_id_namespace_or_kind_is_not_normalized(self):
        for runtime in ("bun", "rust"):
            for field, value in (("id", "wrong-owner:Idle"), ("namespace", "WrongOwner"), ("name", "Other"), ("pou_type", "METHOD")):
                with self.subTest(runtime=runtime, field=field):
                    rows = fixture(runtime)
                    member = next(row for row in rows["st_pous"] if row["name"] == "Idle")
                    member[field] = value
                    with self.assertRaisesRegex(RuntimeError, "member-identities"):
                        PRODUCT.paired_comparable_facts(rows, runtime, "full")
            rows = fixture(runtime)
            rows["st_types"][0]["id"] = "wrong-owner"
            with self.assertRaisesRegex(RuntimeError, "owner-identity"):
                PRODUCT.paired_comparable_facts(rows, runtime, "full")

    def test_using_the_other_runtime_member_id_is_rejected(self):
        for runtime, other in (("bun", "rust"), ("rust", "bun")):
            rows = fixture(runtime)
            member = next(row for row in rows["st_pous"] if row["name"] == "Idle")
            member["id"] = next(row["id"] for row in fixture(other)["st_pous"] if row["name"] == "Idle")
            with self.assertRaisesRegex(RuntimeError, "member-identities"):
                PRODUCT.paired_comparable_facts(rows, runtime, "full")

    def test_contains_identity_source_target_and_type_are_all_checked(self):
        for runtime in ("bun", "rust"):
            for field in ("id", "from_id", "to_id", "type"):
                with self.subTest(runtime=runtime, field=field):
                    rows = fixture(runtime)
                    edge = next(row for row in rows["st_relationships"] if row["type"] == "CONTAINS")
                    edge[field] = "wrong"
                    with self.assertRaisesRegex(RuntimeError, "contains-identities"):
                        PRODUCT.paired_comparable_facts(rows, runtime, "full")

    def test_missing_and_duplicate_members_or_containment_edges_fail(self):
        for table, field, value in (("st_pous", "name", "Idle"), ("st_relationships", "type", "CONTAINS")):
            for duplicate in (False, True):
                with self.subTest(table=table, duplicate=duplicate):
                    rows = fixture("rust")
                    entry = next(row for row in rows[table] if row[field] == value)
                    if duplicate:
                        rows[table].append(copy.deepcopy(entry))
                    else:
                        rows[table].remove(entry)
                    with self.assertRaises(RuntimeError):
                        PRODUCT.paired_comparable_facts(rows, "rust", "full")

    def test_all_remaining_facts_and_edges_stay_visible_to_exact_comparison(self):
        expected = PRODUCT.paired_comparable_facts(fixture("bun"), "bun", "full")
        for table, key, selection, field, value in (
            ("st_files", "path", None, "hash", "wrong"),
            ("st_pous", "name", "Idle", "start_line", 99),
            ("st_pous", "name", "Main", "id", "wrong-top-level"),
            ("st_pous", "name", "Main", "namespace", "WrongOwner"),
            ("st_types", "name", "T_Mode", "definition", "wrong definition"),
            ("st_variables", "name", "instance", "var_type", "WrongType"),
            ("st_relationships", "type", "CONTAINS", "metadata", {"unexpected": [None, False, 2, 1]}),
            ("st_relationships", "type", "CALLS", "to_id", "wrong-callee"),
            ("st_symbolic_references", "id", "ref", "target_name", "WrongType"),
            ("st_diagnostics", "id", "diagnostic", "message", "different"),
        ):
            with self.subTest(table=table, field=field):
                rows = fixture("rust")
                row = rows[table][0] if selection is None else next(row for row in rows[table] if row[key] == selection)
                row[field] = value
                self.assertNotEqual(PRODUCT.paired_comparable_facts(rows, "rust", "full"), expected)

    def test_deleted_source_and_its_rows_cannot_survive_the_delete_stage(self):
        rows = fixture("rust", "delete")
        rows["st_files"] = []
        with self.assertRaisesRegex(RuntimeError, "source-files"):
            PRODUCT.paired_comparable_facts(rows, "rust", "delete")
        for table in ("st_pous", "st_types", "st_relationships"):
            with self.subTest(table=table):
                rows = fixture("rust", "delete")
                rows[table].extend(row for row in fixture("rust")[table] if row.get("file_path", "").endswith("types.st"))
                with self.assertRaisesRegex(RuntimeError, "deleted-owner"):
                    PRODUCT.paired_comparable_facts(rows, "rust", "delete")


if __name__ == "__main__":
    unittest.main()
