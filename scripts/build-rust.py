#!/usr/bin/env python3
"""Build the native product and its exact pinned Trust dependency; stage both in bin/."""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tomllib


ROOT = Path(__file__).resolve().parent.parent
TRUST = ROOT / "trust-platform"
TARGETS = ("x86_64-unknown-linux-gnu", "x86_64-pc-windows-msvc")


def command(arguments: list[str], *, cwd: Path = ROOT, environment: dict[str, str] | None = None) -> str:
    return subprocess.check_output(arguments, cwd=cwd, env=environment, text=True, encoding="utf-8", errors="replace").strip()


def run(arguments: list[str], *, cwd: Path = ROOT, environment: dict[str, str] | None = None) -> None:
    print("+ " + subprocess.list2cmdline(arguments), flush=True)
    subprocess.run(arguments, cwd=cwd, env=environment, check=True)


def sha256(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def git(*arguments: str, cwd: Path = ROOT) -> str:
    return command(["git", *arguments], cwd=cwd)


def pinned_trust() -> str:
    entry = git("ls-tree", "HEAD", "trust-platform")
    match = re.fullmatch(r"160000 commit ([0-9a-f]{40})\ttrust-platform", entry)
    if match is None:
        raise RuntimeError("The checkout must contain an exact trust-platform gitlink")
    return match.group(1)


def verify_trust(expected: str) -> None:
    if not (TRUST / ".git").exists():
        if TRUST.exists() and any(TRUST.iterdir()):
            raise RuntimeError("trust-platform is not an initialized submodule and is not empty; preserve it and use a clean checkout")
        run(["git", "submodule", "update", "--init", "--recursive", "--", "trust-platform"])
    actual = git("rev-parse", "HEAD", cwd=TRUST)
    if actual != expected:
        raise RuntimeError(f"trust-platform is at {actual}; this application requires {expected}. No reset was performed; use a clean checkout of the recorded gitlink")
    if git("status", "--porcelain", "--untracked-files=normal", cwd=TRUST):
        raise RuntimeError("trust-platform has local changes. No files were reset or overwritten; preserve those changes and build from a clean checkout of the pinned revision")


def artifact(path: Path) -> dict:
    return {"path": str(path.resolve()), "name": path.name, "bytes": path.stat().st_size, "sha256": sha256(path)}


def ui_provenance(evidence: Path, profile: str) -> dict:
    specification = importlib.util.spec_from_file_location("stgraph_ui_builder", ROOT / "scripts/build-ui.py")
    if specification is None or specification.loader is None:
        raise RuntimeError("The Rust dashboard builder is unavailable")
    builder = importlib.util.module_from_spec(specification)
    specification.loader.exec_module(builder)
    return builder.verify_evidence(ROOT, evidence, profile=profile)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--release", dest="profile", action="store_const", const="release")
    mode.add_argument("--debug", dest="profile", action="store_const", const="debug")
    parser.set_defaults(profile="release")
    parser.add_argument("--target", choices=TARGETS)
    parser.add_argument("--cargo", default=os.environ.get("CARGO", "cargo"))
    parser.add_argument("--install-ui-tools", action="store_true", help="Install the pinned Wasm target and locked wasm-bindgen CLI when needed")
    parser.add_argument("--init-submodules", action="store_true", help="Initialize pinned nested submodules after verifying the existing Trust checkout")
    parser.add_argument("--skip-ui", action="store_true", help="Reuse an already built src/ui/dist; never build a product without embedded assets")
    parser.add_argument("--ui-evidence", type=Path, default=ROOT / "artifacts/ui-build.json")
    parser.add_argument("--require-clean", action="store_true", help="Reject tracked application changes; Trust must always be clean")
    parser.add_argument("--evidence", type=Path, default=ROOT / "artifacts/build-artifacts.json")
    args = parser.parse_args()
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    package_version = json.loads((ROOT / "package.json").read_text(encoding="utf-8"))["version"]
    if version != package_version:
        raise RuntimeError(f"Cargo/package.json versions differ: {version} / {package_version}")
    rust_version = tomllib.loads((ROOT / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    environment = os.environ.copy()
    environment["RUSTUP_TOOLCHAIN"] = rust_version
    cargo = shutil.which(args.cargo)
    if cargo is None:
        raise RuntimeError(f"Cargo executable not found: {args.cargo}; install Rust {rust_version}")
    environment["PATH"] = str(Path(cargo).parent) + os.pathsep + environment.get("PATH", "")
    rustc = command(["rustc", "--version", "--verbose"], environment=environment)
    cargo_version = command([cargo, "--version"], environment=environment)
    if re.search(rf"^release: {re.escape(rust_version)}$", rustc, re.MULTILINE) is None:
        raise RuntimeError(f"This build requires rustc {rust_version}; selected compiler:\n{rustc}")
    if not cargo_version.startswith(f"cargo {rust_version} "):
        raise RuntimeError(f"This build requires cargo {rust_version}; selected: {cargo_version}")
    host = re.search(r"^host: (.+)$", rustc, re.MULTILINE)
    if host is None:
        raise RuntimeError("rustc did not report its host target")
    target = args.target or host.group(1)
    if target not in TARGETS:
        raise RuntimeError(f"Native product packages currently support {', '.join(TARGETS)}; selected {target}")
    if target != host.group(1):
        raise RuntimeError(f"Build each supported package on its native runner: host {host.group(1)}, requested {target}")
    revision = git("rev-parse", "HEAD")
    dirty = bool(git("status", "--porcelain", "--untracked-files=no"))
    if args.require_clean and dirty:
        raise RuntimeError("Tracked application files differ from HEAD; commit the reviewed source before a release build")
    trust_revision = pinned_trust()
    verify_trust(trust_revision)
    if args.init_submodules:
        run(["git", "submodule", "update", "--init", "--recursive", "--", "trust-platform"])
        verify_trust(trust_revision)
    if not args.skip_ui:
        tools_flags = ["--install-tools"] if args.install_ui_tools else []
        run([sys.executable, str(ROOT / "scripts/build-ui.py"), f"--{args.profile}", "--cargo", cargo, "--evidence", str(args.ui_evidence.resolve()), *tools_flags], environment=environment)
    ui_build = ui_provenance(args.ui_evidence, args.profile)
    profile_flags = ["--release"] if args.profile == "release" else []
    target_flags = ["--target", target]
    target_subdirectory = Path(target)
    run([cargo, "build", "--locked", *profile_flags, *target_flags, "--target-dir", str(ROOT / "target"), "-p", "stgraph-app", "--bin", "st-graph-rag-mcp"], environment=environment)
    run([cargo, "build", "--locked", *profile_flags, *target_flags, "--target-dir", str(ROOT / "target"), "-p", "stgraph-ui", "--bin", "stgraph-dashboard"], environment=environment)
    run([cargo, "build", "--locked", *profile_flags, *target_flags, "--target-dir", str(TRUST / "target"), "-p", "trust-lsp"], cwd=TRUST, environment=environment)
    verify_trust(trust_revision)
    extension = ".exe" if target.endswith("windows-msvc") else ""
    stage = ROOT / "bin"
    stage.mkdir(exist_ok=True)
    application = stage / f"st-graph-rag-mcp{extension}"
    dashboard = stage / f"stgraph-dashboard{extension}"
    trust_lsp = stage / f"trust-lsp{extension}"
    shutil.copy2(ROOT / "target" / target_subdirectory / args.profile / application.name, application)
    shutil.copy2(ROOT / "target" / target_subdirectory / args.profile / dashboard.name, dashboard)
    shutil.copy2(TRUST / "target" / target_subdirectory / args.profile / trust_lsp.name, trust_lsp)
    observed_version = command([str(application), "--version"], environment=environment)
    if observed_version != version:
        raise RuntimeError(f"Staged native executable reports {observed_version!r}, expected {version!r}")
    dashboard_version = command([str(dashboard), "--version"], environment=environment)
    if dashboard_version != version:
        raise RuntimeError(f"Staged dashboard reports {dashboard_version!r}, expected {version!r}")
    ui_provenance(args.ui_evidence, args.profile)
    report = {
        "formatVersion": 1,
        "version": version,
        "target": target,
        "profile": args.profile,
        "source": {"revision": revision, "dirty": dirty, "cargoLockSha256": sha256(ROOT / "Cargo.lock")},
        "trust": {"revision": trust_revision, "gitlink": trust_revision, "dirty": False, "cargoLockSha256": sha256(TRUST / "Cargo.lock")},
        "toolchain": {"rustc": rustc, "cargo": cargo_version, "wasmBindgen": ui_build["toolchain"]["wasmBindgen"], "rustToolchainSha256": sha256(ROOT / "rust-toolchain.toml")},
        "application": artifact(application),
        "dashboard": artifact(dashboard),
        "trustLsp": artifact(trust_lsp),
        "ui": ui_build,
    }
    args.evidence.parent.mkdir(parents=True, exist_ok=True)
    args.evidence.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"version": version, "target": target, "profile": args.profile, "trustRevision": trust_revision, "application": str(application), "dashboard": str(dashboard), "trustLsp": str(trust_lsp), "evidence": str(args.evidence)}, ensure_ascii=False))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, RuntimeError, subprocess.CalledProcessError) as error:
        print(f"Native build failed: {error}", file=sys.stderr)
        raise SystemExit(1)
