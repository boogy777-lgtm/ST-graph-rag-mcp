#!/usr/bin/env python3

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import tomllib


ROOT = Path(__file__).resolve().parent.parent
WASM_TARGET = "wasm32-unknown-unknown"


def sha256(path: Path) -> str:
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def command(arguments: list[str], *, root: Path, environment: dict[str, str]) -> str:
    return subprocess.check_output(arguments, cwd=root, env=environment, text=True, encoding="utf-8", errors="replace").strip()


def run(arguments: list[str], *, root: Path, environment: dict[str, str]) -> None:
    print("+ " + subprocess.list2cmdline(arguments), flush=True)
    subprocess.run(arguments, cwd=root, env=environment, check=True)


def bindgen_version(root: Path) -> str:
    packages = tomllib.loads((root / "Cargo.lock").read_text(encoding="utf-8"))["package"]
    versions = {package["version"] for package in packages if package["name"] == "wasm-bindgen"}
    if len(versions) != 1:
        raise RuntimeError("The UI build requires exactly one locked wasm-bindgen version")
    version = versions.pop()
    if re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version) is None:
        raise RuntimeError(f"Unsupported locked wasm-bindgen version: {version}")
    return version


def source_inputs(root: Path) -> dict[str, str]:
    crate = root / "crates/stgraph-ui"
    paths = [root / "Cargo.toml", root / "Cargo.lock", root / "rust-toolchain.toml", root / ".cargo/config.toml", root / "scripts/build-ui.py", crate / "Cargo.toml"]
    for directory in (crate / "src", crate / "web"):
        paths.extend(path for path in directory.rglob("*") if path.is_file())
    if not (crate / "src/lib.rs").is_file() or not (crate / "web/index.html").is_file():
        raise RuntimeError("The Rust dashboard sources and web/index.html are required")
    if any(path.is_symlink() or not path.resolve().is_relative_to(root.resolve()) for path in paths):
        raise RuntimeError("UI build inputs must be regular files inside the source checkout")
    return {path.relative_to(root).as_posix(): sha256(path) for path in sorted(paths)}


def asset_manifest(directory: Path) -> list[dict]:
    expected = (directory / "index.html", directory / "assets/stgraph_ui.js", directory / "assets/stgraph_ui_bg.wasm")
    if not all(path.is_file() and path.stat().st_size for path in expected):
        raise RuntimeError("Rust dashboard assets are incomplete; run python scripts/build-ui.py")
    with expected[2].open("rb") as module:
        if module.read(8) != b"\x00asm\x01\x00\x00\x00":
            raise RuntimeError("Dashboard WebAssembly asset has an invalid module header")
    if "assets/stgraph_ui.js" not in expected[0].read_text(encoding="utf-8"):
        raise RuntimeError("Dashboard index.html does not load its generated wasm-bindgen module")
    paths = sorted(path for path in directory.rglob("*") if path.is_file())
    if any(path.is_symlink() or not path.resolve().is_relative_to(directory.resolve()) for path in paths):
        raise RuntimeError("Dashboard assets must be regular files inside dist")
    return [{"path": path.relative_to(directory).as_posix(), "bytes": path.stat().st_size, "sha256": sha256(path)} for path in paths]


def verify_report(root: Path, report: dict, *, profile: str | None = None) -> dict:
    if report.get("formatVersion") != 1 or report.get("frontend") != "egui-eframe" or report.get("target") != WASM_TARGET:
        raise RuntimeError("UI provenance does not describe the Rust WebAssembly dashboard")
    if profile is not None and report.get("profile") != profile:
        raise RuntimeError(f"The native {profile} build requires a matching UI profile")
    if report.get("sourceInputs") != source_inputs(root):
        raise RuntimeError("UI build inputs changed; rebuild the dashboard before reusing its assets")
    if report.get("assets") != asset_manifest(root / "src/ui/dist"):
        raise RuntimeError("UI assets differ from their build provenance; rebuild the dashboard")
    if report.get("toolchain", {}).get("wasmBindgen") != f"wasm-bindgen {bindgen_version(root)}":
        raise RuntimeError("UI wasm-bindgen tool does not match Cargo.lock")
    if report.get("cargoConfigOverrides") != {"profile.release.strip": "debuginfo"}:
        raise RuntimeError("UI provenance does not preserve Wasm target-feature metadata")
    return report


def verify_evidence(root: Path, evidence: Path, *, profile: str | None = None) -> dict:
    return verify_report(root, json.loads(evidence.read_text(encoding="utf-8")), profile=profile)


def replace_directory(staged: Path, destination: Path, backup: Path) -> None:
    if destination.exists() and (destination.is_symlink() or not destination.is_dir()):
        raise RuntimeError("Dashboard destination must be a regular directory")
    previous = destination.exists()
    if previous:
        os.replace(destination, backup)
    try:
        os.replace(staged, destination)
    except OSError:
        if previous:
            os.replace(backup, destination)
        raise


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Build the shared Rust dashboard for browsers using the locked wasm-bindgen toolchain.")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--release", dest="profile", action="store_const", const="release")
    mode.add_argument("--debug", dest="profile", action="store_const", const="debug")
    parser.set_defaults(profile="release")
    parser.add_argument("--cargo", default=os.environ.get("CARGO", "cargo"))
    parser.add_argument("--wasm-bindgen", default=os.environ.get("WASM_BINDGEN", "wasm-bindgen"))
    parser.add_argument("--install-tools", action="store_true", help="Install the pinned Wasm target and exact Cargo.lock wasm-bindgen CLI when missing")
    parser.add_argument("--evidence", type=Path, default=ROOT / "artifacts/ui-build.json")
    args = parser.parse_args(argv)
    inputs = source_inputs(ROOT)
    rust_version = tomllib.loads((ROOT / "rust-toolchain.toml").read_text(encoding="utf-8"))["toolchain"]["channel"]
    expected_bindgen = bindgen_version(ROOT)
    environment = os.environ.copy()
    environment["RUSTUP_TOOLCHAIN"] = rust_version
    cargo = shutil.which(args.cargo)
    if cargo is None:
        raise RuntimeError(f"Cargo executable not found: {args.cargo}; install Rust {rust_version}")
    environment["PATH"] = str(Path(cargo).parent) + os.pathsep + environment.get("PATH", "")
    rustc = command(["rustc", "--version", "--verbose"], root=ROOT, environment=environment)
    cargo_version = command([cargo, "--version"], root=ROOT, environment=environment)
    if re.search(rf"^release: {re.escape(rust_version)}$", rustc, re.MULTILINE) is None or not cargo_version.startswith(f"cargo {rust_version} "):
        raise RuntimeError(f"UI build requires Rust/Cargo {rust_version}; selected {cargo_version}\n{rustc}")
    target_libdir = Path(command(["rustc", "--print", "target-libdir", "--target", WASM_TARGET], root=ROOT, environment=environment))
    if not any(target_libdir.glob("libstd-*.rlib")):
        if not args.install_tools:
            raise RuntimeError(f"Missing Rust target; run rustup target add --toolchain {rust_version} {WASM_TARGET}, or python scripts/build-ui.py --install-tools")
        run(["rustup", "target", "add", "--toolchain", rust_version, WASM_TARGET], root=ROOT, environment=environment)
    bindgen = shutil.which(args.wasm_bindgen, path=environment["PATH"])
    actual_bindgen = command([bindgen, "--version"], root=ROOT, environment=environment) if bindgen else None
    if actual_bindgen != f"wasm-bindgen {expected_bindgen}":
        if not args.install_tools:
            raise RuntimeError(f"UI build requires wasm-bindgen {expected_bindgen}, found {actual_bindgen!r}; run cargo install --locked wasm-bindgen-cli --version {expected_bindgen}, or python scripts/build-ui.py --install-tools")
        run([cargo, "install", "--locked", "wasm-bindgen-cli", "--version", expected_bindgen], root=ROOT, environment=environment)
        bindgen = shutil.which(args.wasm_bindgen, path=environment["PATH"])
        actual_bindgen = command([bindgen, "--version"], root=ROOT, environment=environment) if bindgen else None
        if actual_bindgen != f"wasm-bindgen {expected_bindgen}":
            raise RuntimeError("Installed wasm-bindgen does not match Cargo.lock; check WASM_BINDGEN and PATH")
    profile_flags = ["--release"] if args.profile == "release" else []
    run([cargo, "build", "--locked", *profile_flags, "--config", 'profile.release.strip="debuginfo"', "--target", WASM_TARGET, "--target-dir", str(ROOT / "target"), "-p", "stgraph-ui", "--lib"], root=ROOT, environment=environment)
    module = ROOT / "target" / WASM_TARGET / args.profile / "stgraph_ui.wasm"
    dist = ROOT / "src/ui/dist"
    dist.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".stgraph-ui-", dir=dist.parent) as temporary:
        stage = Path(temporary) / "dist"
        shutil.copytree(ROOT / "crates/stgraph-ui/web", stage)
        run([bindgen, "--target", "web", "--no-typescript", "--out-name", "stgraph_ui", "--out-dir", str(stage / "assets"), str(module)], root=ROOT, environment=environment)
        assets = asset_manifest(stage)
        if inputs != source_inputs(ROOT):
            raise RuntimeError("UI build inputs changed during compilation; no assets were published")
        report = {
            "formatVersion": 1,
            "frontend": "egui-eframe",
            "target": WASM_TARGET,
            "profile": args.profile,
            "sourceRevision": command(["git", "rev-parse", "HEAD"], root=ROOT, environment=environment),
            "sourceInputs": inputs,
            "toolchain": {"rustc": rustc, "cargo": cargo_version, "wasmBindgen": actual_bindgen},
            "cargoConfigOverrides": {"profile.release.strip": "debuginfo"},
            "assets": assets,
        }
        replace_directory(stage, dist, Path(temporary) / "previous-dist")
    args.evidence.parent.mkdir(parents=True, exist_ok=True)
    args.evidence.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"frontend": report["frontend"], "target": WASM_TARGET, "profile": args.profile, "assets": len(assets), "evidence": str(args.evidence)}))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, RuntimeError, KeyError, ValueError, subprocess.CalledProcessError) as error:
        print(f"Dashboard build failed: {error}", file=sys.stderr)
        raise SystemExit(1)
