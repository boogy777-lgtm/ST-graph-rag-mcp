import importlib.util
from pathlib import Path, PurePosixPath, PureWindowsPath
import unittest


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("rust_contract_transport", ROOT / "scripts/verify-rust-r1.py")
assert SPEC is not None and SPEC.loader is not None
BASE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BASE)


class WorkspaceFactNormalization(unittest.TestCase):
    def test_observed_trust_paths_match_only_their_temporary_workspace(self):
        roots = [
            PureWindowsPath(r"C:\Users\runneradmin\AppData\Local\Temp\st-product-paired-bun-y9ykj3d3"),
            PureWindowsPath(r"C:\Users\runneradmin\AppData\Local\Temp\st-product-paired-rust-ohwq0su6"),
        ]
        observed = [
            r"c:\users\runneradmin\appdata\local\temp\st-product-paired-bun-y9ykj3d3\_common.st",
            r"c:\users\runneradmin\appdata\local\temp\st-product-paired-rust-ohwq0su6\_common.st",
        ]
        for field in ("path", "file_path", "target_file"):
            with self.subTest(field=field):
                self.assertEqual(
                    [BASE.normalized_fact_field(field, value, root) for value, root in zip(observed, roots)],
                    [r"$WORKSPACE\_common.st"] * 2,
                )

    def test_relative_suffix_case_and_separator_style_are_preserved(self):
        root = PureWindowsPath(r"C:\Projects\WorkSpace")
        for value, expected in (
            (r"c:\projects\workspace\Types\Motor.ST", r"$WORKSPACE\Types\Motor.ST"),
            ("c:/projects/workspace/Types/Motor.ST", "$WORKSPACE/Types/Motor.ST"),
            (r"c:\projects\workspace\types\motor.st", r"$WORKSPACE\types\motor.st"),
        ):
            with self.subTest(value=value):
                self.assertEqual(BASE.normalized_fact_field("target_file", value, root), expected)
        self.assertNotEqual(
            BASE.normalized_fact_field("path", r"c:\projects\workspace\Motor.st", root),
            BASE.normalized_fact_field("path", r"c:\projects\workspace\motor.st", root),
        )

    def test_neighboring_and_unknown_roots_are_not_rewritten(self):
        root = PureWindowsPath(r"C:\Projects\WorkSpace")
        for value in (
            r"C:\Projects\WorkSpace-other\Motor.st",
            r"c:\projects\workspace-other\Motor.st",
            r"C:\Projects\Elsewhere\Motor.st",
            r"D:\Projects\WorkSpace\Motor.st",
            r"C:\Projects\WorkSpace\..\Elsewhere\Motor.st",
            r"C:\PROJEC~1\WORKSP~1\Motor.st",
        ):
            with self.subTest(value=value):
                self.assertEqual(BASE.normalized_fact_field("file_path", value, root), value)

    def test_exact_raw_suffix_is_preserved_for_drive_and_unc_roots(self):
        suffixes = [r"Types\Motor.st", r"Types\.\Motor.st", r"Types\\Motor.st", "Types/Motor.st"]
        for root, raw_prefix in (
            (PureWindowsPath(r"C:\Projects\WorkSpace"), r"c:\projects\workspace"),
            (PureWindowsPath("C:/"), "c:"),
            (PureWindowsPath(r"\\Server\Share"), r"\\server\share"),
        ):
            with self.subTest(root=root):
                values = [raw_prefix + "\\" + suffix for suffix in suffixes]
                results = [BASE.normalized_fact_field("target_file", value, root) for value in values]
                self.assertEqual(results, ["$WORKSPACE\\" + suffix for suffix in suffixes])
                self.assertEqual(len(set(results)), len(suffixes))

    def test_opaque_ids_and_metadata_do_not_gain_case_insensitive_matching(self):
        root = PureWindowsPath(r"C:\Projects\WorkSpace")
        value = r"st:c:\projects\workspace\Motor.st:Main"
        for field in ("id", "from_id", "target_name", "metadata", "description"):
            with self.subTest(field=field):
                self.assertEqual(BASE.normalized_fact_field(field, value, root), value)
        metadata = {"target": r"c:\projects\workspace\Motor.st", "name": "Main"}
        self.assertEqual(BASE.normalized_fact_field("metadata", metadata, root), metadata)
        self.assertEqual(BASE.normalized(value, root), value)
        self.assertNotEqual(
            BASE.normalized_fact_field("id", r"st:C:\Projects\WorkSpace\Motor.st:Main", root),
            BASE.normalized_fact_field("id", r"st:C:\Projects\WorkSpace\Motor.st:main", root),
        )

    def test_posix_roots_and_non_path_values_keep_existing_behavior(self):
        root = PurePosixPath("/tmp/WorkSpace")
        for field, value in (
            ("path", "/tmp/workspace/Motor.st"),
            ("path", "/tmp/WorkSpace/Motor.st"),
            ("id", "st:/tmp/WorkSpace/Motor.st:Main"),
            ("target_file", None),
            ("line", 7),
        ):
            with self.subTest(field=field, value=value):
                self.assertEqual(BASE.normalized_fact_field(field, value, root), BASE.normalized(value, root))


if __name__ == "__main__":
    unittest.main()
