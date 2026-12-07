#!/usr/bin/env python3

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import shutil
import subprocess
import tempfile
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent


def command(*args: str) -> str:
    return subprocess.check_output(args, cwd=ROOT, text=True, encoding="utf-8").strip()


def digest(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main() -> None:
    parser = argparse.ArgumentParser(description="Verify and measure typed Rust graph queries and per-file SQLite writes.")
    parser.add_argument("--cargo", default="cargo")
    parser.add_argument("--profile", choices=["debug", "release"], default="release")
    parser.add_argument("--target", help="Native Cargo target triple matching the current runner")
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--test-timeout", type=float, default=180)
    args = parser.parse_args()
    cargo = shutil.which(args.cargo)
    if cargo is None:
        raise SystemExit(f"Cargo executable not found: {args.cargo}")
    build = [cargo, "test", "--locked", "-p", "stgraph-app", "--lib", "--no-run", "--message-format=json"]
    if args.profile == "release":
        build.append("--release")
    if args.target:
        build.extend(["--target", args.target])
    print(f"Building {args.profile} native store verifier", flush=True)
    result = subprocess.run(build, cwd=ROOT, stdout=subprocess.PIPE, text=True, encoding="utf-8", check=True)
    artifacts = []
    for line in result.stdout.splitlines():
        message = json.loads(line)
        if message.get("reason") == "compiler-artifact" and message.get("executable") and message["target"]["name"] == "stgraph_app":
            artifacts.append(Path(message["executable"]))
    if len(artifacts) != 1:
        raise SystemExit(f"Expected one stgraph_app library-test artifact, found {artifacts}")
    artifact = artifacts[0].resolve(strict=True)
    run = [str(artifact), "cost", "--nocapture", "--test-threads=1"]
    with tempfile.TemporaryDirectory(prefix="stgraph-store-evidence-") as temporary:
        graph = Path(temporary) / "graph.json"
        publication = Path(temporary) / "publication.json"
        environment = os.environ | {"STGRAPH_GRAPH_EVIDENCE": str(graph), "STGRAPH_WRITE_EVIDENCE": str(publication)}
        print("Running exact-cardinality, active-cancellation and write-boundary checks", flush=True)
        completed = subprocess.run(run, cwd=ROOT, env=environment, text=True, encoding="utf-8", stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=args.test_timeout)
        print(completed.stdout, end="", flush=True)
        completed.check_returncode()
        inputs = sorted((ROOT / "crates/stgraph-app/src/store").rglob("*"))
        inputs.extend(ROOT / name for name in ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "crates/stgraph-app/Cargo.toml", "scripts/measure-rust-store.py"])
        rustc = Path(cargo).parent / ("rustc.exe" if os.name == "nt" else "rustc")
        report = {
            "scope": "Native typed store cost and correctness evidence; synthetic corpus, not product/LSP/HTTP throughput",
            "revision": command("git", "rev-parse", "HEAD"),
            "workingTree": command("git", "status", "--porcelain"),
            "profile": args.profile,
            "target": args.target,
            "platform": {"system": platform.system(), "release": platform.release(), "machine": platform.machine(), "logicalCpus": os.cpu_count()},
            "rustc": command(str(rustc) if rustc.is_file() else "rustc", "--version", "--verbose"),
            "cargo": command(cargo, "--version"),
            "artifact": {"name": artifact.name, "bytes": artifact.stat().st_size, "sha256": digest(artifact)},
            "buildCommand": build,
            "testCommand": run,
            "harnessTimeoutSeconds": args.test_timeout,
            "timeoutQualification": "Harness watchdog only; production queries have cancellation checkpoints and finite traversal depth, not an automatic wall-clock timeout",
            "inputs": [{"path": path.relative_to(ROOT).as_posix(), "sha256": digest(path)} for path in inputs if path.is_file()],
            "graph": json.loads(graph.read_text(encoding="utf-8")),
            "publication": json.loads(publication.read_text(encoding="utf-8")),
            "testOutput": completed.stdout,
        }
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"output": str(args.output), "queries": len(report["graph"]["measurements"]), "cancellationCases": len(report["graph"]["cancellation"]), "writeCorpora": len(report["publication"]["corpora"])}))


if __name__ == "__main__":
    main()
