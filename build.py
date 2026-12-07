#!/usr/bin/env python3
"""Compatibility entry point for the native product build."""
from pathlib import Path
import runpy

runpy.run_path(str(Path(__file__).resolve().parent / "scripts/build-rust.py"), run_name="__main__")
