#!/usr/bin/env python3

from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess


ROOT = Path(__file__).resolve().parent.parent
OVERLAYS = ["Cargo.toml", "Cargo.lock", "crates/stgraph-core/Cargo.toml", "crates/stgraph-app/Cargo.toml", "crates/stgraph-app/examples/perf_hotpaths.rs"]


def git(root, *arguments):
    return subprocess.run(["git", "-C", str(root), *arguments], capture_output=True, text=True, check=True).stdout.strip()


def overlay_paths(candidate):
    paths = list(OVERLAYS)
    ui = candidate / "crates/stgraph-ui"
    if ui.is_dir():
        paths.append("crates/stgraph-ui/Cargo.toml")
        for directory in (ui / "src", ui / "web"):
            paths.extend(path.relative_to(candidate).as_posix() for path in directory.rglob("*") if path.is_file())
    for path in paths:
        source = candidate / path
        if not source.is_file() or source.is_symlink() or not source.resolve().is_relative_to(candidate.resolve()):
            raise ValueError(f"Invalid benchmark overlay input: {path}")
    return sorted(paths)


def verify_sources(root, revision, overlays=OVERLAYS):
    if git(root, "rev-parse", "HEAD") != git(root, "rev-parse", revision):
        raise ValueError("Baseline checkout must remain at the requested immutable revision")
    changed = set(filter(None, git(root, "diff", "--name-only", revision).splitlines()))
    untracked = set(filter(None, git(root, "ls-files", "--others", "--exclude-standard").splitlines()))
    if (changed | untracked) - set(overlays):
        raise ValueError(f"Baseline contains unrelated edits: {sorted((changed | untracked) - set(overlays))}")
    files = git(root, "ls-files", "crates/**/*.rs").splitlines()
    hashes = {path: hashlib.sha256((root / path).read_bytes()).hexdigest() for path in files if path not in overlays}
    return {"files": len(hashes), "sha256": hashlib.sha256(json.dumps(hashes, sort_keys=True, separators=(",", ":")).encode()).hexdigest()}


def main(argv=None):
    parser = argparse.ArgumentParser(description="Overlay the identical benchmark/dependency graph onto an unchanged historical Rust implementation")
    parser.add_argument("--baseline-dir", type=Path, required=True)
    parser.add_argument("--candidate-dir", type=Path, default=ROOT)
    parser.add_argument("--baseline-ref", required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args(argv)
    baseline, candidate = args.baseline_dir.resolve(), args.candidate_dir.resolve()
    if baseline == candidate:
        parser.error("Baseline and candidate must be independent checkouts")
    paths = overlay_paths(candidate)
    before = verify_sources(baseline, args.baseline_ref, paths)
    overlays = {}
    for path in paths:
        source, target = candidate / path, baseline / path
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
        overlays[path] = {"sha256": hashlib.sha256(target.read_bytes()).hexdigest(), "bytes": target.stat().st_size}
    after = verify_sources(baseline, args.baseline_ref, paths)
    if before != after:
        raise RuntimeError("Historical Rust implementation changed during preparation")
    report = {
        "baselineRef": git(baseline, "rev-parse", "HEAD"),
        "candidateRef": git(candidate, "rev-parse", "HEAD"),
        "method": "Identical example plus Cargo manifests/lockfile copied from candidate. The candidate UI workspace member is copied for workspace/dependency resolution and is not built by the backend benchmark. Historical backend Rust implementation is unchanged. This compares code with one dependency graph; it is not the historical release artifact.",
        "unmeasuredWorkspaceMembers": ["stgraph-ui"] if any(path.startswith("crates/stgraph-ui/") for path in paths) else [],
        "sourceBefore": before, "sourceAfter": after,
        "overlays": overlays, "passed": True,
    }
    args.evidence.parent.mkdir(parents=True, exist_ok=True)
    args.evidence.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
