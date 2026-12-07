#!/usr/bin/env python3
"""Run the locally built native executable; used by source-tree command aliases."""

import os
import subprocess
import sys
from pathlib import Path

binary = Path(__file__).resolve().parent.parent / "bin" / ("st-graph-rag-mcp.exe" if os.name == "nt" else "st-graph-rag-mcp")
if not binary.is_file():
    print("Build the native executable first with python scripts/build-rust.py", file=sys.stderr)
    raise SystemExit(1)
raise SystemExit(subprocess.call([str(binary), *sys.argv[1:]]))
