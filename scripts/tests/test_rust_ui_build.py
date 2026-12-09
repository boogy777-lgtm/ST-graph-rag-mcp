import hashlib
import importlib.util
import json
from pathlib import Path
import tempfile
import stat
import sys
from types import SimpleNamespace
import unittest
from unittest import mock
import zipfile


SCRIPTS = Path(__file__).resolve().parents[1]


def load(name, filename):
    specification = importlib.util.spec_from_file_location(name, SCRIPTS / filename)
    module = importlib.util.module_from_spec(specification)
    specification.loader.exec_module(module)
    return module


UI = load("ui_build_tests", "build-ui.py")
BASELINE = load("ui_baseline_tests", "prepare-hotpath-baseline.py")
PACKAGE = load("ui_package_tests", "verify-rust-package.py")
PROVENANCE = load("ui_provenance_tests", "record-rust-build.py")
ARCHIVE = load("ui_archive_tests", "verify-rust-archive.py")


def checkout(root):
    files = {
        "Cargo.toml": '[workspace]\nmembers = ["crates/stgraph-ui"]\n',
        "Cargo.lock": 'version = 4\n[[package]]\nname = "wasm-bindgen"\nversion = "0.2.130"\n',
        "rust-toolchain.toml": '[toolchain]\nchannel = "1.100.1"\n',
        ".cargo/config.toml": "",
        "scripts/build-ui.py": "build shared dashboard\n",
        "crates/stgraph-ui/Cargo.toml": '[package]\nname = "stgraph-ui"\nversion = "1.0.0"\n',
        "crates/stgraph-ui/src/lib.rs": "pub fn app() {}\n",
        "crates/stgraph-ui/web/index.html": '<script type="module" src="./assets/stgraph_ui.js"></script>',
        "src/ui/dist/index.html": '<script type="module" src="./assets/stgraph_ui.js"></script>',
        "src/ui/dist/assets/stgraph_ui.js": "export default async function init() {}\n",
    }
    for name, value in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(value, encoding="utf-8")
    (root / "src/ui/dist/assets/stgraph_ui_bg.wasm").write_bytes(b"\x00asm\x01\x00\x00\x00")
    return {
        "formatVersion": 1,
        "frontend": "egui-eframe",
        "target": UI.WASM_TARGET,
        "profile": "release",
        "sourceInputs": UI.source_inputs(root),
        "toolchain": {"wasmBindgen": "wasm-bindgen 0.2.130"},
        "cargoConfigOverrides": {"profile.release.strip": "debuginfo"},
        "assets": UI.asset_manifest(root / "src/ui/dist"),
    }


class DashboardBuildTests(unittest.TestCase):
    def test_exact_inputs_assets_and_tool_allow_reuse(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            report = checkout(root)
            evidence = root / "ui-build.json"
            evidence.write_text(json.dumps(report), encoding="utf-8")
            self.assertEqual(UI.verify_evidence(root, evidence, profile="release"), report)

    def test_changed_ui_input_rejects_reuse(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            report = checkout(root)
            (root / "crates/stgraph-ui/src/lib.rs").write_text("pub fn changed() {}", encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "inputs changed"):
                UI.verify_report(root, report)

    def test_changed_asset_rejects_reuse(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            report = checkout(root)
            (root / "src/ui/dist/assets/stgraph_ui.js").write_text("stale", encoding="utf-8")
            with self.assertRaisesRegex(RuntimeError, "assets differ"):
                UI.verify_report(root, report)

    def test_generated_javascript_is_not_accepted_as_wasm(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            checkout(root)
            (root / "src/ui/dist/assets/stgraph_ui_bg.wasm").write_bytes(b"not wasm")
            with self.assertRaisesRegex(RuntimeError, "module header"):
                UI.asset_manifest(root / "src/ui/dist")

    def test_legacy_or_incomplete_assets_are_rejected(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            checkout(root)
            (root / "src/ui/dist/assets/stgraph_ui_bg.wasm").unlink()
            with self.assertRaisesRegex(RuntimeError, "incomplete"):
                UI.asset_manifest(root / "src/ui/dist")

    def test_profile_and_bindgen_mismatch_are_rejected(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            report = checkout(root)
            with self.assertRaisesRegex(RuntimeError, "matching UI profile"):
                UI.verify_report(root, report, profile="debug")
            report["toolchain"]["wasmBindgen"] = "wasm-bindgen 0.2.99"
            with self.assertRaisesRegex(RuntimeError, "does not match Cargo.lock"):
                UI.verify_report(root, report)

    def test_ambiguous_bindgen_lockfile_is_rejected(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            checkout(root)
            with (root / "Cargo.lock").open("a", encoding="utf-8") as output:
                output.write('[[package]]\nname = "wasm-bindgen"\nversion = "0.2.99"\n')
            with self.assertRaisesRegex(RuntimeError, "exactly one"):
                UI.bindgen_version(root)

    def test_failed_publication_restores_previous_assets(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            old, new, backup = root / "dist", root / "staged", root / "backup"
            old.mkdir()
            new.mkdir()
            (old / "index.html").write_text("old", encoding="utf-8")
            (new / "index.html").write_text("new", encoding="utf-8")
            replace = UI.os.replace

            def failing_replace(source, target):
                if source == new:
                    raise OSError("publication denied")
                replace(source, target)

            with mock.patch.object(UI.os, "replace", side_effect=failing_replace):
                with self.assertRaisesRegex(OSError, "publication denied"):
                    UI.replace_directory(new, old, backup)
            self.assertEqual((old / "index.html").read_text(encoding="utf-8"), "old")
            self.assertEqual((new / "index.html").read_text(encoding="utf-8"), "new")


class DashboardBaselineTests(unittest.TestCase):
    def test_overlay_contains_new_member_without_backend_implementation(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            checkout(root)
            for name in BASELINE.OVERLAYS:
                path = root / name
                if not path.exists():
                    path.parent.mkdir(parents=True, exist_ok=True)
                    path.write_text("benchmark", encoding="utf-8")
            paths = BASELINE.overlay_paths(root)
            self.assertIn("crates/stgraph-ui/src/lib.rs", paths)
            self.assertIn("crates/stgraph-ui/Cargo.toml", paths)
            self.assertNotIn("crates/stgraph-app/src/lib.rs", paths)

    def test_modified_historical_backend_still_fails_overlay_guard(self):
        def git(root, *arguments):
            if arguments[0] == "rev-parse":
                return "a" * 40
            if arguments[0] == "diff":
                return "crates/stgraph-app/src/lib.rs"
            return ""

        with mock.patch.object(BASELINE, "git", side_effect=git):
            with self.assertRaisesRegex(ValueError, "unrelated edits"):
                BASELINE.verify_sources(Path("unused"), "a" * 40, [*BASELINE.OVERLAYS, "crates/stgraph-ui/src/lib.rs"])


class DashboardPackagingTests(unittest.TestCase):
    def archive(self, path, *, dashboard=True, tamper=False):
        extension = ".exe" if sys.platform == "win32" else ""
        names = {"application": f"st-graph-rag-mcp{extension}", "dashboard": f"stgraph-dashboard{extension}", "trustLsp": f"trust-lsp{extension}"}
        build = {
            "formatVersion": 1,
            "target": ARCHIVE.TARGETS[sys.platform],
            "profile": "release",
            "trust": {"revision": "a" * 40, "gitlink": "a" * 40, "dirty": False},
            "source": {"revision": "b" * 40},
            "runtime": {"bunRequired": False, "nodeRequired": False, "pythonRequired": False},
        }
        for role, name in names.items():
            build[role] = {"name": name, "bytes": len(role), "sha256": hashlib.sha256(role.encode()).hexdigest()}
        entries = {name: role.encode() for role, name in names.items() if dashboard or role != "dashboard"}
        if tamper:
            entries[names["dashboard"]] = b"different"
        entries["BUILD.json"] = json.dumps(build).encode()
        for name in ("README.md", "RUST-CUTOVER.md", "CHANGELOG.md", "LICENSE", "licenses/trust-LICENSE-MIT", "licenses/trust-LICENSE-APACHE"):
            entries[name] = b"fixture"
        with zipfile.ZipFile(path, "w") as archive:
            for name, value in entries.items():
                entry = zipfile.ZipInfo(name)
                entry.external_attr = (stat.S_IFREG | (0o755 if name in names.values() else 0o644)) << 16
                archive.writestr(entry, value)

    def test_archive_requires_and_hashes_desktop_dashboard(self):
        for dashboard, tamper, expected_error in ((False, False, "file set"), (True, True, "dashboard differs")):
            with self.subTest(dashboard=dashboard, tamper=tamper), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                archive = root / "product.zip"
                self.archive(archive, dashboard=dashboard, tamper=tamper)
                destination = root / "extracted"
                destination.mkdir()
                with self.assertRaisesRegex(ValueError, expected_error):
                    ARCHIVE.extract(archive, destination)

    def test_archive_preserves_three_verified_executables(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            archive = root / "product.zip"
            self.archive(archive)
            destination = root / "extracted"
            destination.mkdir()
            _, binaries = ARCHIVE.extract(archive, destination)
            self.assertEqual(set(binaries), {"application", "dashboard", "trustLsp"})

    def test_display_dependencies_do_not_expand_server_allowlist(self):
        def command(*arguments):
            if "--dynamic" in arguments:
                return "(NEEDED) Shared library: [libX11.so.6]\n(NEEDED) Shared library: [libc.so.6]"
            if arguments[0] == "ldd":
                return "libX11.so.6 => /usr/lib/libX11.so.6 (0x1234)\nlibc.so.6 => /usr/lib/libc.so.6 (0x5678)"
            return "GLIBC_2.34"

        with mock.patch.object(PACKAGE, "os", SimpleNamespace(name="posix")), mock.patch.object(PACKAGE.platform, "system", return_value="Linux"), mock.patch.object(PACKAGE, "command", side_effect=command):
            self.assertEqual(PACKAGE.native_dependencies(Path("app"))["unexpected"], ["libX11.so.6"])
            self.assertEqual(PACKAGE.native_dependencies(Path("ui"), role="dashboard")["unexpected"], [])
            self.assertEqual(PACKAGE.native_dependencies(Path("trust"), role="trustLsp")["unexpected"], ["libX11.so.6"])

        for unrelated in (False, True):
            raw = "Image has the following dependencies:\n    KERNEL32.dll\n    ComBase.dll\n    UIAutomationCore.dll\n"
            extra = ["sqlite3.dll"] if unrelated else []
            if unrelated:
                raw += "    sqlite3.dll\n"
            with self.subTest(unrelated=unrelated), mock.patch.object(PACKAGE, "os", SimpleNamespace(name="nt")), mock.patch.object(PACKAGE.shutil, "which", return_value="dumpbin"), mock.patch.object(PACKAGE, "command", return_value=raw):
                self.assertEqual(PACKAGE.native_dependencies(Path("ui.exe"), role="dashboard")["unexpected"], extra)
                for role in ("application", "trustLsp"):
                    self.assertEqual(PACKAGE.native_dependencies(Path("server.exe"), role=role)["unexpected"], sorted(["combase.dll", "uiautomationcore.dll", *extra]))

    def test_package_provenance_excludes_unrelated_workspace_crate(self):
        metadata = {
            "workspace_members": ["server", "ui"],
            "packages": [{"id": "server", "name": "stgraph-app"}, {"id": "ui", "name": "stgraph-ui"}],
            "resolve": {"nodes": [{"id": "server", "dependencies": ["serde"]}, {"id": "ui", "dependencies": ["serde", "egui"]}, {"id": "serde", "dependencies": []}, {"id": "egui", "dependencies": ["serde"]}]},
        }
        self.assertEqual(PROVENANCE.dependency_ids(metadata, "stgraph-app"), {"server", "serde"})
        self.assertEqual(PROVENANCE.dependency_ids(metadata, "stgraph-ui"), {"ui", "serde", "egui"})
        with self.assertRaisesRegex(ValueError, "exactly one"):
            PROVENANCE.dependency_ids(metadata, "missing")


if __name__ == "__main__":
    unittest.main()
