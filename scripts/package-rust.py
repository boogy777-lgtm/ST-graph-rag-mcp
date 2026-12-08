#!/usr/bin/env python3
"""Package the verified native application and exact pinned Trust LSP without Bun or Python runtime files."""

from __future__ import annotations

import argparse
import copy
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import tempfile
import time
import zipfile


ROOT = Path(__file__).resolve().parent.parent
PLATFORMS = {"x86_64-unknown-linux-gnu": "linux-x64", "x86_64-pc-windows-msvc": "win-x64"}


def digest(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def git(*arguments: str, cwd: Path = ROOT) -> str:
    return subprocess.check_output(["git", *arguments], cwd=cwd, text=True, encoding="utf-8").strip()


def write_entry(archive: zipfile.ZipFile, name: str, content: bytes, timestamp: tuple[int, ...], executable: bool = False) -> None:
    entry = zipfile.ZipInfo(name, timestamp[:6])
    entry.create_system = 3
    entry.external_attr = ((stat.S_IFREG | (0o755 if executable else 0o644)) << 16)
    entry.compress_type = zipfile.ZIP_DEFLATED
    archive.writestr(entry, content, compresslevel=9)


def native_profiles(binaries: dict[str, Path]) -> dict:
    specification = importlib.util.spec_from_file_location("stgraph_package_gate", ROOT / "scripts/verify-rust-package.py")
    if specification is None or specification.loader is None:
        raise RuntimeError("Native dependency verifier is unavailable")
    verifier = importlib.util.module_from_spec(specification)
    specification.loader.exec_module(verifier)
    profiles = {}
    for role, binary in binaries.items():
        profile = verifier.native_dependencies(binary, role=role)
        if profile["unexpected"] or profile.get("unresolved") or profile.get("searchPaths") or profile.get("outsideSystem"):
            raise RuntimeError(f"{role} has unresolved, non-system, or unexpected native dependencies: {profile}")
        if "resolution" in profile:
            # ASLR addresses describe this probe, not the packaged dependencies.
            profile["resolution"] = re.sub(r"\s+\(0x[0-9a-fA-F]+\)", "", profile["resolution"])
        profiles[role] = profile
    return profiles


def verify_dashboard_assets(build: dict) -> None:
    specification = importlib.util.spec_from_file_location("stgraph_package_ui", ROOT / "scripts/build-ui.py")
    if specification is None or specification.loader is None:
        raise RuntimeError("Dashboard provenance verifier is unavailable")
    verifier = importlib.util.module_from_spec(specification)
    specification.loader.exec_module(verifier)
    verifier.verify_report(ROOT, build["ui"], profile="release")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build-manifest", type=Path, default=ROOT / "artifacts/build-artifacts.json")
    parser.add_argument("--output", type=Path, default=ROOT / "dist-release")
    parser.add_argument("--require-clean", action="store_true")
    args = parser.parse_args()
    build = json.loads(args.build_manifest.read_text(encoding="utf-8"))
    if build.get("formatVersion") != 1 or build.get("target") not in PLATFORMS:
        raise RuntimeError("Unsupported build manifest or target; run scripts/build-rust.py first")
    if build.get("profile") != "release":
        raise RuntimeError("Product archives require a release build; rerun scripts/build-rust.py --release")
    verify_dashboard_assets(build)
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+(?:[-+][A-Za-z0-9.-]+)?", build.get("version", "")):
        raise RuntimeError("Invalid product version in build manifest")
    if args.require_clean and (build["source"]["dirty"] or git("status", "--porcelain", "--untracked-files=no") or build["source"]["revision"] != git("rev-parse", "HEAD")):
        raise RuntimeError("Release packaging requires a clean application build of the current commit")
    trust = ROOT / "trust-platform"
    recorded = git("ls-tree", "HEAD", "trust-platform").split()
    if len(recorded) != 4 or recorded[0] != "160000" or recorded[2] != build["trust"]["revision"]:
        raise RuntimeError("Build manifest Trust revision differs from this checkout's exact gitlink")
    if build["trust"].get("dirty") or build["trust"].get("gitlink") != recorded[2] or git("rev-parse", "HEAD", cwd=trust) != recorded[2] or git("status", "--porcelain", "--untracked-files=normal", cwd=trust):
        raise RuntimeError("Trust provenance is not the clean pinned checkout; no reset or source modification was performed")
    binaries: dict[str, Path] = {}
    extension = ".exe" if build["target"].endswith("windows-msvc") else ""
    names = {"application": f"st-graph-rag-mcp{extension}", "dashboard": f"stgraph-dashboard{extension}", "trustLsp": f"trust-lsp{extension}"}
    for role in names:
        item = build[role]
        path = Path(item["path"]).resolve(strict=True)
        if path.name != names[role] or item["name"] != names[role] or path.stat().st_size != item["bytes"] or digest(path) != item["sha256"]:
            raise RuntimeError(f"{role} differs from the verified build manifest; rebuild before packaging")
        binaries[role] = path
    profiles = native_profiles(binaries)
    release = copy.deepcopy(build)
    for role in binaries:
        release[role].pop("path", None)
    release["nativeDependencies"] = profiles
    release["runtime"] = {"application": "native Rust", "dashboard": "native egui/eframe; connects to an existing server; requires a system display and OpenGL", "browserDashboard": "embedded Rust WebAssembly and wasm-bindgen JavaScript glue", "analyzer": "pinned native Trust LSP", "bunRequired": False, "nodeRequired": False, "pythonRequired": False}
    source_epoch = int(os.environ.get("SOURCE_DATE_EPOCH", git("show", "-s", "--format=%ct", build["source"]["revision"])))
    timestamp = time.gmtime(max(315532800, source_epoch))
    platform = PLATFORMS[build["target"]]
    name = f"st-graph-rag-mcp-{build['version']}-{platform}"
    args.output.mkdir(parents=True, exist_ok=True)
    archive_path = args.output / f"{name}.zip"
    report_path = args.output / f"{name}.build.json"
    checksum_path = args.output / f"{name}.sha256"
    metadata_bytes = (json.dumps(release, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    descriptor, temporary_name = tempfile.mkstemp(prefix=f".{name}-", suffix=".zip", dir=args.output)
    os.close(descriptor)
    temporary = Path(temporary_name)
    try:
        with zipfile.ZipFile(temporary, "w") as archive:
            for binary in binaries.values():
                write_entry(archive, binary.name, binary.read_bytes(), timestamp, executable=True)
            for source, target in [
                (ROOT / "README.md", "README.md"),
                (ROOT / "LICENSE", "LICENSE"),
                (ROOT / "CHANGELOG.md", "CHANGELOG.md"),
                (ROOT / "docs/RUST-CUTOVER.md", "RUST-CUTOVER.md"),
                (trust / "LICENSE-MIT", "licenses/trust-LICENSE-MIT"),
                (trust / "LICENSE-APACHE", "licenses/trust-LICENSE-APACHE"),
            ]:
                write_entry(archive, target, source.read_bytes(), timestamp)
            write_entry(archive, "BUILD.json", metadata_bytes, timestamp)
        with zipfile.ZipFile(temporary) as archive:
            corrupt = archive.testzip()
            if corrupt is not None:
                raise RuntimeError(f"Archive verification failed at {corrupt}")
            for role, binary in binaries.items():
                if hashlib.sha256(archive.read(binary.name)).hexdigest() != build[role]["sha256"]:
                    raise RuntimeError(f"Packaged {role} hash differs from the verified executable")
        os.replace(temporary, archive_path)
    finally:
        temporary.unlink(missing_ok=True)
    report_path.write_bytes(metadata_bytes)
    checksum = digest(archive_path)
    checksum_path.write_text(f"{checksum}  {archive_path.name}\n", encoding="utf-8")
    print(json.dumps({"archive": str(archive_path.resolve()), "sha256": checksum, "bytes": archive_path.stat().st_size, "target": build["target"], "applicationSha256": build["application"]["sha256"], "dashboardSha256": build["dashboard"]["sha256"], "trustSha256": build["trustLsp"]["sha256"], "trustRevision": build["trust"]["revision"]}))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, RuntimeError, KeyError, ValueError, subprocess.CalledProcessError) as error:
        print(f"Native packaging failed: {error}", file=sys.stderr)
        raise SystemExit(1)
