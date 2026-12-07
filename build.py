#!/usr/bin/env python3
"""Forward the historical build entry point to the native Rust builder."""

import subprocess
import sys
from pathlib import Path


if __name__ == "__main__":
    builder = Path(__file__).resolve().parent / "scripts" / "build-rust.py"
    raise SystemExit(subprocess.call([sys.executable, str(builder), *sys.argv[1:]]))
