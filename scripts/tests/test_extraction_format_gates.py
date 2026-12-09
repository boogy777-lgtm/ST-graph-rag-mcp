import copy
import importlib.util
from pathlib import Path
import sys
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("upgrade_format_gates", ROOT / "scripts/verify-rust-upgrade.py")
assert SPEC is not None and SPEC.loader is not None
UPGRADE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(UPGRADE)
PAIR = UPGRADE.PAIR


class UpgradeClock(unittest.TestCase):
    def test_filetime_epoch_and_millisecond_boundaries_are_exact(self):
        for low, high, expected in (
            (0, 0, -11_644_473_600_000),
            (0xD53E8000, 0x019DB1DE, 0),
            (0xD53EA70F, 0x019DB1DE, 0),
            (0xD53EA710, 0x019DB1DE, 1),
            (0xD53E7FFF, 0x019DB1DE, -1),
        ):
            with self.subTest(low=low, high=high):
                self.assertEqual(UPGRADE.filetime_to_unix_ms(UPGRADE.FileTime(low, high)), expected)
        self.assertEqual(UPGRADE.ctypes.sizeof(UPGRADE.FileTime), 8)
        self.assertEqual(UPGRADE.FileTime.dwHighDateTime.offset, 4)

    def test_non_windows_clock_uses_integer_nanoseconds(self):
        with patch.object(UPGRADE.sys, "platform", "linux"), patch.object(UPGRADE.time, "time_ns", return_value=1_796_750_823_871_999_999):
            self.assertEqual(UPGRADE.system_time_ms(), 1_796_750_823_871)
            self.assertEqual(UPGRADE.clock_method(), "time.time_ns")

    def test_windows_clock_uses_precise_api_and_integer_conversion(self):
        def write_time(pointer):
            value = UPGRADE.ctypes.cast(pointer, UPGRADE.ctypes.POINTER(UPGRADE.FileTime)).contents
            value.dwLowDateTime = 0xD53EA710
            value.dwHighDateTime = 0x019DB1DE

        clock = Mock(side_effect=write_time)
        library = SimpleNamespace(GetSystemTimePreciseAsFileTime=clock)
        with patch.object(UPGRADE.sys, "platform", "win32"), patch.object(UPGRADE.ctypes, "WinDLL", create=True, return_value=library), patch.object(UPGRADE.time, "time_ns") as coarse_clock:
            self.assertEqual(UPGRADE.system_time_ms(), 1)
            self.assertEqual(UPGRADE.clock_method(), "GetSystemTimePreciseAsFileTime")
            coarse_clock.assert_not_called()
        self.assertEqual(clock.argtypes, [UPGRADE.ctypes.POINTER(UPGRADE.FileTime)])
        self.assertIsNone(clock.restype)

    def test_missing_precise_api_fails_without_coarse_fallback(self):
        with patch.object(UPGRADE.sys, "platform", "win32"), patch.object(UPGRADE.ctypes, "WinDLL", create=True, return_value=SimpleNamespace()), patch.object(UPGRADE.time, "time_ns") as coarse_clock:
            with self.assertRaises(AttributeError):
                UPGRADE.system_time_ms()
            coarse_clock.assert_not_called()

    @unittest.skipUnless(sys.platform == "win32", "Windows precise-clock API")
    def test_real_windows_api_brackets_helper_with_raw_filetime(self):
        clock = UPGRADE.ctypes.WinDLL("kernel32", use_last_error=True).GetSystemTimePreciseAsFileTime
        clock.argtypes = [UPGRADE.ctypes.POINTER(UPGRADE.ctypes.c_uint64)]
        clock.restype = None
        before, after = UPGRADE.ctypes.c_uint64(), UPGRADE.ctypes.c_uint64()
        clock(UPGRADE.ctypes.byref(before))
        actual = UPGRADE.system_time_ms()
        clock(UPGRADE.ctypes.byref(after))
        self.assertIs(type(actual), int)
        self.assertGreaterEqual(actual, (before.value - 116_444_736_000_000_000) // 10_000)
        self.assertLessEqual(actual, (after.value - 116_444_736_000_000_000) // 10_000)


def migration_snapshots():
    tables = {name: [] for name in PAIR.TABLES}
    tables.update({
        "st_files": [
            {"path": "Main.st", "hash": "main-hash", "last_indexed": 100, "index_version": 1},
            {"path": "Types.st", "hash": "types-hash", "last_indexed": 100, "index_version": 1},
        ],
        "st_pous": [{"id": "st:Main.st:Main", "name": "Main", "created_at": 50, "updated_at": 100}],
        "st_types": [{"id": "st:type:Types.st:Settings", "name": "Settings", "created_at": 50}],
        "st_fields": [{"id": "field", "type_id": "st:type:Types.st:Settings", "name": "Speed", "field_type": "REAL"}],
        "st_diagnostics": [{"id": "diagnostic", "message": "diagnostic text", "created_at": 100}],
        "st_meta": [{"key": "graph_revision", "value": "5"}, {"key": "lspPath", "value": "pinned-trust"}],
    })
    before = {"schema": [{"name": "st_files", "sql": "schema"}], "userVersion": 0, "tables": tables}
    after = copy.deepcopy(before)
    for row in after["tables"]["st_files"]:
        row.update(index_version=2, last_indexed=200)
    after["tables"]["st_pous"][0]["updated_at"] = 200
    after["tables"]["st_diagnostics"][0]["created_at"] = 200
    after["tables"]["st_meta"][0]["value"] = "7"
    return before, after


class ExtractionFormatComparison(unittest.TestCase):
    def test_exact_formats_normalize_without_changing_observations(self):
        before, _ = migration_snapshots()
        baseline = before["tables"]
        candidate = copy.deepcopy(baseline)
        for row in candidate["st_files"]:
            row["index_version"] = 2
        original = copy.deepcopy((baseline, candidate))
        self.assertEqual(PAIR.comparable_facts(baseline, 1), PAIR.comparable_facts(candidate, 2))
        self.assertEqual((baseline, candidate), original)
        self.assertNotEqual(baseline, candidate)
        self.assertEqual(PAIR.assert_index_version(candidate, 2), {"expected": 2, "observed": [2], "files": 2})

    def test_wrong_or_missing_format_cannot_be_normalized(self):
        for invalid in (0, 1, 3, True, 2.0, "2", None):
            with self.subTest(version=invalid):
                _, after = migration_snapshots()
                after["tables"]["st_files"][1]["index_version"] = invalid
                with self.assertRaisesRegex(RuntimeError, "Extraction version mismatch"):
                    PAIR.comparable_facts(after["tables"], 2)
        _, after = migration_snapshots()
        del after["tables"]["st_files"][1]["index_version"]
        with self.assertRaisesRegex(RuntimeError, "Extraction version mismatch"):
            PAIR.comparable_facts(after["tables"], 2)

    def test_invalid_expected_format_is_rejected(self):
        before, _ = migration_snapshots()
        for invalid in (0, -1, True, 1.0, "1"):
            with self.subTest(version=invalid), self.assertRaises(ValueError):
                PAIR.comparable_facts(before["tables"], invalid)

    def test_explicit_same_format_comparison_remains_supported(self):
        before, _ = migration_snapshots()
        self.assertEqual(PAIR.comparable_facts(before["tables"], 1), PAIR.comparable_facts(before["tables"], 1))

    def test_format_normalization_preserves_hashes_ids_metadata_and_rows(self):
        baseline, _ = migration_snapshots()
        for table, field, value in (
            ("st_files", "hash", "changed-hash"),
            ("st_pous", "id", "changed-id"),
            ("st_meta", "value", "changed-revision"),
            ("st_fields", "field_type", "DINT"),
        ):
            with self.subTest(table=table, field=field):
                candidate = copy.deepcopy(baseline["tables"])
                candidate[table][0][field] = value
                self.assertNotEqual(PAIR.comparable_facts(baseline["tables"], 1), PAIR.comparable_facts(candidate, 1))
        candidate = copy.deepcopy(baseline["tables"])
        candidate["st_fields"].clear()
        self.assertNotEqual(PAIR.comparable_facts(baseline["tables"], 1), PAIR.comparable_facts(candidate, 1))


class ExtractionFormatUpgrade(unittest.TestCase):
    def check_reindex(self, before, after):
        checks = PAIR.transport.Checks()
        evidence = UPGRADE.verify_reindex(before, after, 1, 2, 150, 250, checks)
        return checks.items, evidence

    def test_same_hash_reindex_preserves_facts_ids_creation_times_and_advances_revision(self):
        before, after = migration_snapshots()
        checks, evidence = self.check_reindex(before, after)
        self.assertTrue(all(item["passed"] for item in checks), checks)
        self.assertEqual(evidence["revisionAfter"] - evidence["revisionBefore"], 2)
        self.assertEqual(evidence["candidate"]["expected"], 2)

    def test_reindex_comparison_is_independent_of_timestamp_row_sort_order(self):
        before, after = migration_snapshots()
        after["tables"]["st_files"].reverse()
        checks, _ = self.check_reindex(before, after)
        self.assertTrue(all(item["passed"] for item in checks), checks)

    def test_refreshed_timestamp_bounds_remain_exact_without_tolerance(self):
        for timestamp, passed in ((149, False), (150, True), (250, True), (251, False)):
            with self.subTest(timestamp=timestamp):
                before, after = migration_snapshots()
                after["tables"]["st_files"][0]["last_indexed"] = timestamp
                checks, _ = self.check_reindex(before, after)
                observed = next(item for item in checks if item["name"] == "upgrade/st_files-last_indexed-refreshed")
                self.assertEqual(observed["passed"], passed)

    def test_legacy_absent_revision_starts_at_zero_and_must_be_persisted_after_reindex(self):
        before, after = migration_snapshots()
        before["tables"]["st_meta"] = [row for row in before["tables"]["st_meta"] if row["key"] != "graph_revision"]
        after["tables"]["st_meta"][0]["value"] = "2"
        checks, evidence = self.check_reindex(before, after)
        self.assertTrue(all(item["passed"] for item in checks), checks)
        self.assertEqual(evidence["revisionBefore"], 0)
        self.assertEqual(evidence["revisionAfter"], 2)
        after["tables"]["st_meta"] = copy.deepcopy(before["tables"]["st_meta"])
        with self.assertRaisesRegex(RuntimeError, "Invalid persisted graph revision"):
            self.check_reindex(before, after)

    def test_malformed_persisted_revision_cannot_be_normalized(self):
        for invalid in (None, 1, True, "-1", "1.5", "broken", str(2**64)):
            with self.subTest(revision=invalid):
                before, after = migration_snapshots()
                after["tables"]["st_meta"][0]["value"] = invalid
                with self.assertRaisesRegex(RuntimeError, "Invalid persisted graph revision"):
                    self.check_reindex(before, after)

    def test_reindex_rejects_unexpected_semantics_revision_and_clock_changes(self):
        cases = (
            ("st_files", "hash", "changed", "upgrade/reindex-preserves-semantic-facts-and-top-level-ids"),
            ("st_types", "id", "replacement", "upgrade/reindex-preserves-semantic-facts-and-top-level-ids"),
            ("st_meta", "value", "8", "upgrade/one-revision-per-reindexed-file"),
            ("st_pous", "created_at", 200, "upgrade/st_pous-created_at-preserved"),
            ("st_types", "created_at", 200, "upgrade/st_types-created_at-preserved"),
            ("st_pous", "updated_at", 100, "upgrade/st_pous-updated_at-refreshed"),
            ("st_files", "last_indexed", 300, "upgrade/st_files-last_indexed-refreshed"),
            ("st_diagnostics", "created_at", True, "upgrade/st_diagnostics-created_at-refreshed"),
        )
        for table, field, value, failed_check in cases:
            with self.subTest(table=table, field=field):
                before, after = migration_snapshots()
                after["tables"][table][0][field] = value
                checks, _ = self.check_reindex(before, after)
                self.assertIn(failed_check, [item["name"] for item in checks if not item["passed"]])

    def test_reindex_rejects_schema_and_user_version_changes(self):
        for field, value, failed_check in (
            ("schema", [], "upgrade/schema-unchanged"),
            ("userVersion", 1, "upgrade/sqlite-user-version-unchanged"),
        ):
            with self.subTest(field=field):
                before, after = migration_snapshots()
                after[field] = value
                checks, _ = self.check_reindex(before, after)
                self.assertIn(failed_check, [item["name"] for item in checks if not item["passed"]])

    def test_reindex_rejects_any_file_left_on_old_format(self):
        before, after = migration_snapshots()
        after["tables"]["st_files"][1]["index_version"] = 1
        with self.assertRaisesRegex(RuntimeError, "Extraction version mismatch"):
            self.check_reindex(before, after)


if __name__ == "__main__":
    unittest.main()
