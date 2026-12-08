#!/usr/bin/env python3
"""Run the extracted native product outside its checkout, with no runtime on its PATH."""

from __future__ import annotations

import argparse
import contextlib
import hashlib
import importlib.util
import json
import os
from pathlib import Path, PurePosixPath
import re
import stat
import subprocess
import sys
import tempfile
import zipfile


ROOT = Path(__file__).resolve().parent.parent
MAX_ENTRIES = 64
MAX_FILE_BYTES = 256 * 1024 * 1024
MAX_ARCHIVE_BYTES = 512 * 1024 * 1024
TARGETS = {"linux": "x86_64-unknown-linux-gnu", "win32": "x86_64-pc-windows-msvc"}


def digest(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def extract(archive_path: Path, destination: Path) -> tuple[dict, dict[str, Path]]:
    with zipfile.ZipFile(archive_path) as archive:
        entries = archive.infolist()
        if len(entries) > MAX_ENTRIES or sum(entry.file_size for entry in entries) > MAX_ARCHIVE_BYTES:
            raise ValueError("Archive exceeds the entry or uncompressed-byte budget")
        names: set[str] = set()
        for entry in entries:
            path = PurePosixPath(entry.filename)
            mode = entry.external_attr >> 16
            if (
                not re.fullmatch(r"[A-Za-z0-9_./-]+", entry.filename)
                or path.is_absolute()
                or any(part in ("", ".", "..") for part in entry.filename.split("/"))
                or entry.is_dir()
                or stat.S_IFMT(mode) not in (0, stat.S_IFREG)
                or mode & 0o7000
                or entry.file_size > MAX_FILE_BYTES
                or entry.filename.casefold() in names
            ):
                raise ValueError(f"Unsafe, duplicate, or oversized archive entry: {entry.filename!r}")
            names.add(entry.filename.casefold())
        manifest_entry = archive.getinfo("BUILD.json")
        if manifest_entry.file_size > 1024 * 1024:
            raise ValueError("BUILD.json exceeds its byte budget")
        build = json.loads(archive.read(manifest_entry))
        if build.get("formatVersion") != 1 or build.get("target") != TARGETS.get(sys.platform) or build.get("profile") != "release":
            raise ValueError("Archive manifest must describe a release build for this native platform")
        extension = ".exe" if sys.platform == "win32" else ""
        binary_names = {"application": f"st-graph-rag-mcp{extension}", "dashboard": f"stgraph-dashboard{extension}", "trustLsp": f"trust-lsp{extension}"}
        expected = {*binary_names.values(), "BUILD.json", "README.md", "RUST-CUTOVER.md", "CHANGELOG.md", "LICENSE", "licenses/trust-LICENSE-MIT", "licenses/trust-LICENSE-APACHE"}
        if {entry.filename for entry in entries} != expected:
            raise ValueError("Archive file set differs from the native product contract")
        trust = build["trust"]
        if not re.fullmatch(r"[0-9a-f]{40}", trust["revision"]) or trust["revision"] != trust["gitlink"] or trust["dirty"]:
            raise ValueError("Archive does not record an exact clean Trust revision")
        if not re.fullmatch(r"[0-9a-f]{40}", build["source"]["revision"]):
            raise ValueError("Archive does not record the application revision")
        if any(build["runtime"].get(field) is not False for field in ("bunRequired", "nodeRequired", "pythonRequired")):
            raise ValueError("Archive runtime contract requires an external language runtime")
        for entry in entries:
            path = destination.joinpath(*PurePosixPath(entry.filename).parts)
            path.parent.mkdir(parents=True, exist_ok=True)
            count = 0
            with archive.open(entry) as source, path.open("xb") as output:
                while chunk := source.read(64 * 1024):
                    count += len(chunk)
                    if count > entry.file_size or count > MAX_FILE_BYTES:
                        raise ValueError(f"Archive entry exceeds its declared size: {entry.filename}")
                    output.write(chunk)
            if count != entry.file_size:
                raise ValueError(f"Archive entry is truncated: {entry.filename}")
            os.chmod(path, (entry.external_attr >> 16) & 0o777)
        binaries = {}
        for role, name in binary_names.items():
            path = destination / name
            item = build[role]
            if item["name"] != name or path.stat().st_size != item["bytes"] or digest(path) != item["sha256"]:
                raise ValueError(f"Extracted {role} differs from BUILD.json")
            if sys.platform != "win32" and not os.access(path, os.X_OK):
                raise ValueError(f"Extracted binary lacks executable mode: {name}")
            binaries[role] = path
    return build, binaries


def load_product_verifier():
    specification = importlib.util.spec_from_file_location("stgraph_archive_product", ROOT / "scripts/verify-rust-product.py")
    if specification is None or specification.loader is None:
        raise RuntimeError("Complete product verifier is unavailable")
    module = importlib.util.module_from_spec(specification)
    sys.modules[specification.name] = module
    specification.loader.exec_module(module)
    return module


def verify_sibling_lookup(product, binary: Path, workspace: Path) -> dict:
    workspace.mkdir()
    (workspace / "ArchiveMain.st").write_text("PROGRAM ArchiveMain\nVAR\n    count : INT;\nEND_VAR\ncount := count + 1;\nEND_PROGRAM\n", encoding="utf-8", newline="")
    checks = product.BASE.Checks()
    server = product.Server(binary, workspace, 60, environment_overrides={"TRUST_LSP_PATH": None})
    try:
        product.initialize(server)
        result = product.require_success(product.call(server, "index", {}, "archive-sibling-index"))
        checks.equal("sibling-trust/indexed-files", result["stats"]["indexedFiles"], 1)
        checks.equal("sibling-trust/no-index-errors", result["stats"]["errors"], 0)
        response = product.call(server, "search", {"query": "ArchiveMain"}, "archive-sibling-search")
        checks.require("sibling-trust/indexed-symbol-searchable", not response.get("result", {}).get("isError") and "ArchiveMain" in json.dumps(product.payload(response), ensure_ascii=False))
    except Exception as error:
        checks.failure("sibling-trust/verification", error)
    finally:
        product.BASE.verify_close(server, checks, "sibling-trust/shutdown")
    product.BASE.verify_database_release(workspace / ".code-graph-rag" / "st-graph.db", checks)
    return {"scope": "Fresh workspace, no lspPath or TRUST_LSP_PATH, PATH names a missing directory; analyzer resolves beside the extracted application", "checks": checks.items, "passed": all(item["passed"] for item in checks.items)}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive", type=Path)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    archive_path = args.archive.resolve(strict=True)
    evidence = args.evidence.resolve()
    evidence.parent.mkdir(parents=True, exist_ok=True)
    product_evidence = evidence.with_name(evidence.stem + ".product.json")
    product_log = evidence.with_name(evidence.stem + ".product.log")
    dashboard_evidence = evidence.with_name(evidence.stem + ".dashboard.json")
    report = {
        "scope": "Extracted archive execution outside the checkout; complete native MCP/HTTP/CLI acceptance, automatic sibling Trust discovery, and isolated desktop dashboard CLI/native imports",
        "archive": {"name": archive_path.name, "bytes": archive_path.stat().st_size, "sha256": digest(archive_path)},
        "platform": sys.platform,
        "runtimeIsolation": {"nativePath": "missing directory", "nativeWorkspaces": "temporary directories outside the source checkout", "harness": "Python and retained fixtures are acceptance tools; neither is packaged"},
        "passed": False,
    }
    try:
        with tempfile.TemporaryDirectory(prefix="stgraph-extracted-product-") as temporary:
            directory = Path(temporary).resolve()
            if directory.is_relative_to(ROOT):
                raise ValueError("Archive verification requires a temporary directory outside the checkout")
            extracted = directory / "product"
            extracted.mkdir()
            build, binaries = extract(archive_path, extracted)
            report["build"] = build
            report["extractedHashes"] = {role: digest(path) for role, path in binaries.items()}
            dashboard_check = subprocess.run(
                [sys.executable, str(ROOT / "scripts/verify-rust-package.py"), str(binaries["dashboard"]), "--role", "dashboard", "--evidence", str(dashboard_evidence)],
                cwd=directory, capture_output=True, text=True, encoding="utf-8", timeout=240,
            )
            report["dashboardProbe"] = {"exitCode": dashboard_check.returncode, "stdout": dashboard_check.stdout, "stderr": dashboard_check.stderr}
            if dashboard_evidence.is_file():
                report["dashboard"] = json.loads(dashboard_evidence.read_text(encoding="utf-8"))
            if dashboard_check.returncode != 0 or not report.get("dashboard", {}).get("passed"):
                raise RuntimeError("Extracted desktop dashboard verification failed")
            product = load_product_verifier()
            try:
                report["siblingTrust"] = verify_sibling_lookup(product, binaries["application"], directory / "sibling-workspace")
                previous_arguments, previous_directory = sys.argv, Path.cwd()
                leaked = []
                try:
                    sys.argv = [str(ROOT / "scripts/verify-rust-product.py"), str(binaries["application"]), "--trust-lsp", str(binaries["trustLsp"]), "--evidence", str(product_evidence)]
                    os.chdir(extracted)
                    with product_log.open("w", encoding="utf-8") as output, contextlib.redirect_stdout(output):
                        code = product.main()
                finally:
                    sys.argv = previous_arguments
                    os.chdir(previous_directory)
                    for process in product.BASE.OWNED_PROCESSES:
                        if process.poll() is None:
                            leaked.append(process.pid)
                            process.kill()
                            process.wait(timeout=60)
                report["product"] = json.loads(product_evidence.read_text(encoding="utf-8"))
                report["forcedCleanupPids"] = leaked
                for path in binaries.values():
                    closed = path.with_name(path.name + ".closed")
                    path.rename(closed)
                    closed.unlink()
                report["closedExecutableHandles"] = True
                report["passed"] = code == 0 and report["siblingTrust"]["passed"] and report["product"]["failed"] == 0 and not leaked
            finally:
                for process in product.BASE.OWNED_PROCESSES:
                    if process.poll() is None:
                        report.setdefault("forcedCleanupPids", []).append(process.pid)
                        report["passed"] = False
                        process.kill()
                        process.wait(timeout=60)
    except Exception as error:
        report["passed"] = False
        report["error"] = str(error)
    evidence.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"passed": report["passed"], "archive": report["archive"], "siblingTrustPassed": report.get("siblingTrust", {}).get("passed"), "productPassed": report.get("product", {}).get("passed"), "productFailed": report.get("product", {}).get("failed"), "error": report.get("error")}, ensure_ascii=False))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
