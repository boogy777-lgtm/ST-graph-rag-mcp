from __future__ import annotations

import argparse
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent / "src/ui/dist"


class Handler(SimpleHTTPRequestHandler):
    extensions_map = {**SimpleHTTPRequestHandler.extensions_map, ".wasm": "application/wasm"}

    def __init__(self, *args, **kwargs):
        super().__init__(*args, directory=str(ROOT), **kwargs)

    def do_GET(self):
        if self.path == "/healthz":
            self.send_response(200)
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"ok":true,"preview":true}')
        else:
            super().do_GET()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description="Preview generated Rust UI assets; browser tests supply API fixtures.")
    parser.add_argument("--port", type=int, default=4173)
    args = parser.parse_args()
    if not (ROOT / "index.html").is_file():
        parser.error("Build the dashboard with python scripts/build-ui.py first")
    ThreadingHTTPServer(("127.0.0.1", args.port), Handler).serve_forever()
