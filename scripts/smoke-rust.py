#!/usr/bin/env python3
"""Package the built native product and verify the exact extracted archive."""

from __future__ import annotations

import argparse
import json
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parent.parent
PLATFORMS = {"x86_64-unknown-linux-gnu": "linux-x64", "x86_64-pc-windows-msvc": "win-x64"}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--build-manifest", type=Path, default=ROOT / "artifacts/build-artifacts.json")
    parser.add_argument("--output", type=Path, default=ROOT / "dist-release")
    parser.add_argument("--evidence", type=Path, default=ROOT / "artifacts/archive-contract.json")
    parser.add_argument("--require-clean", action="store_true")
    args = parser.parse_args()
    manifest = args.build_manifest.resolve(strict=True)
    output = args.output.resolve()
    command = [sys.executable, str(ROOT / "scripts/package-rust.py"), "--build-manifest", str(manifest), "--output", str(output)]
    if args.require_clean:
        command.append("--require-clean")
    subprocess.run(command, cwd=ROOT, check=True)
    build = json.loads(manifest.read_text(encoding="utf-8"))
    archive = output / f"st-graph-rag-mcp-{build['version']}-{PLATFORMS[build['target']]}.zip"
    return subprocess.call([sys.executable, str(ROOT / "scripts/verify-rust-archive.py"), str(archive), "--evidence", str(args.evidence.resolve())], cwd=ROOT)


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, KeyError, ValueError, subprocess.CalledProcessError) as error:
        print(f"Native smoke failed: {error}", file=sys.stderr)
        raise SystemExit(1)
