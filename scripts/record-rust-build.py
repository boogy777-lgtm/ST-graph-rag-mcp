#!/usr/bin/env python3

from __future__ import annotations

import argparse
import hashlib
import json
import platform
import subprocess
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent


def command(*args: str) -> str:
    return subprocess.check_output(args, cwd=ROOT, text=True, encoding="utf-8").strip()


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def dependency_ids(metadata: dict, package_name: str) -> set[str]:
    roots = [package["id"] for package in metadata["packages"] if package["name"] == package_name and package["id"] in metadata["workspace_members"]]
    if len(roots) != 1:
        raise ValueError(f"Expected exactly one workspace package named {package_name}")
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    selected = set()
    pending = list(roots)
    while pending:
        identifier = pending.pop()
        if identifier in selected:
            continue
        selected.add(identifier)
        pending.extend(nodes[identifier]["dependencies"])
    return selected


def main() -> None:
    parser = argparse.ArgumentParser(description="Record the native Rust build inputs and artifact identity.")
    parser.add_argument("binary", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--target", required=True)
    parser.add_argument("--package", default="stgraph-app")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    metadata = json.loads(command("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", args.target))
    nodes = {node["id"]: node for node in metadata["resolve"]["nodes"]}
    selected = dependency_ids(metadata, args.package)
    packages = [
        {
            "name": package["name"],
            "version": package["version"],
            "license": package["license"],
            "licenseFile": package["license_file"],
            "source": package["source"],
            "links": package["links"],
            "features": nodes.get(package["id"], {}).get("features", []),
        }
        for package in metadata["packages"] if package["id"] in selected
    ]
    report = {
        "scope": "Native Rust artifact build inputs and dependency inventory; functional acceptance is recorded separately",
        "revision": command("git", "rev-parse", "HEAD"),
        "target": args.target,
        "package": args.package,
        "workingTree": command("git", "status", "--porcelain"),
        "rustc": command("rustc", "--version", "--verbose"),
        "cargo": command("cargo", "--version"),
        "platform": {"system": platform.system(), "release": platform.release(), "machine": platform.machine()},
        "cargoLockSha256": digest(ROOT / "Cargo.lock"),
        "toolchainSha256": digest(ROOT / "rust-toolchain.toml"),
        "cargoConfigSha256": digest(ROOT / ".cargo" / "config.toml"),
        "trustGitlink": command("git", "ls-tree", "HEAD", "trust-platform"),
        "artifact": {"name": binary.name, "bytes": binary.stat().st_size, "sha256": digest(binary)},
        "uiAssets": [
            {"path": path.relative_to(ROOT / "src" / "ui" / "dist").as_posix(), "bytes": path.stat().st_size, "sha256": digest(path)}
            for path in sorted((ROOT / "src" / "ui" / "dist").rglob("*")) if path.is_file()
        ],
        "resolvedPackages": sorted(packages, key=lambda item: (item["name"], item["version"])),
    }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"artifact": report["artifact"], "resolvedPackages": len(packages), "revision": report["revision"]}))


if __name__ == "__main__":
    main()
