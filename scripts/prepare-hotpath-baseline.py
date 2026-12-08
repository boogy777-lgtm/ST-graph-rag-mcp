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


def verify_sources(root, revision):
    if git(root, "rev-parse", "HEAD") != git(root, "rev-parse", revision):
        raise ValueError("Baseline checkout must remain at the requested immutable revision")
    changed = set(filter(None, git(root, "diff", "--name-only", revision).splitlines()))
    untracked = set(filter(None, git(root, "ls-files", "--others", "--exclude-standard").splitlines()))
    if (changed | untracked) - set(OVERLAYS):
        raise ValueError(f"Baseline contains unrelated edits: {sorted((changed | untracked) - set(OVERLAYS))}")
    files = git(root, "ls-files", "crates/**/*.rs").splitlines()
    hashes = {path: hashlib.sha256((root / path).read_bytes()).hexdigest() for path in files if path not in OVERLAYS}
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
    before = verify_sources(baseline, args.baseline_ref)
    overlays = {}
    for path in OVERLAYS:
        source, target = candidate / path, baseline / path
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
        overlays[path] = {"sha256": hashlib.sha256(target.read_bytes()).hexdigest(), "bytes": target.stat().st_size}
    after = verify_sources(baseline, args.baseline_ref)
    if before != after:
        raise RuntimeError("Historical Rust implementation changed during preparation")
    report = {
        "baselineRef": git(baseline, "rev-parse", "HEAD"),
        "candidateRef": git(candidate, "rev-parse", "HEAD"),
        "method": "Identical example plus Cargo manifests/lockfile copied from candidate. Historical Rust implementation is unchanged. This compares code with one dependency graph; it is not the historical release artifact.",
        "sourceBefore": before, "sourceAfter": after,
        "overlays": overlays, "passed": True,
    }
    args.evidence.parent.mkdir(parents=True, exist_ok=True)
    args.evidence.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
