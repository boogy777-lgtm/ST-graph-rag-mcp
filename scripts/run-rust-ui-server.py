#!/usr/bin/env python3
"""Own a native Rust/Trust fixture for browser tests; keep MCP stdin open."""
from __future__ import annotations

import importlib.util
import json
import os
from pathlib import Path
import signal
import tempfile
import threading

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("mcp_transport", ROOT / "scripts/verify-rust-r1.py")
assert spec and spec.loader
transport = importlib.util.module_from_spec(spec)
spec.loader.exec_module(transport)


def main() -> None:
    binary = Path(os.environ["STGRAPH_TEST_BINARY"]).resolve()
    trust = Path(os.environ["STGRAPH_REAL_TRUST_LSP"]).resolve()
    stopped = threading.Event()
    signal.signal(signal.SIGTERM, lambda *_: stopped.set())
    signal.signal(signal.SIGINT, lambda *_: stopped.set())
    with tempfile.TemporaryDirectory(prefix="stgraph-browser-") as temporary:
        workspace = Path(temporary).resolve()
        (workspace / "Motor.st").write_text("FUNCTION_BLOCK FB_Motor\nVAR_INPUT\n  Enable : BOOL;\nEND_VAR\nVAR_OUTPUT\n  Running : BOOL;\nEND_VAR\nRunning := Enable;\nEND_FUNCTION_BLOCK\n", encoding="utf-8")
        (workspace / "Main.st").write_text("PROGRAM BrowserMain\nVAR\n  motor : FB_Motor;\nEND_VAR\nmotor(Enable := TRUE);\nEND_PROGRAM\n", encoding="utf-8")
        server = transport.Server(binary, workspace, 30, environment_overrides={"TRUST_LSP_PATH": str(trust)})
        try:
            initialized = server.request({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "native-browser-fixture", "version": "1"}}})
            if "error" in initialized:
                raise RuntimeError(initialized)
            server.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
            response = server.request({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "index", "arguments": {"lspPath": str(trust)}}})
            payload = json.loads(response["result"]["content"][0]["text"])
            if not payload.get("success"):
                raise RuntimeError(payload)
            port = server.wait_port()["port"]
            if port != 61131:
                raise RuntimeError(f"Browser fixture expected free port 61131, bound {port}")
            print(f"Native Rust browser fixture ready at http://127.0.0.1:{port}", flush=True)
            while not stopped.wait(0.2):
                if server.process.poll() is not None:
                    raise RuntimeError("Native server exited during browser tests")
        finally:
            outcome = server.close()
            if outcome.get("exitCode") != 0 or outcome.get("forcedKill"):
                raise RuntimeError(f"Native fixture shutdown failed: {outcome}")


if __name__ == "__main__":
    main()
