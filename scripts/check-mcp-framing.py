import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import queue
import subprocess
import tempfile
import threading
import time


ROOT = Path(__file__).resolve().parents[1]
CORPUS = ROOT / "test/fixtures/rust-migration/mcp-framing.json"
BASELINE = "85296773d02bd1dd9ac0df482e27b785be55faa1"
LIMIT = 16 * 1024 * 1024
DEADLINE = 15


def encoded(value):
    return json.dumps(value, separators=(",", ":"), ensure_ascii=True).encode()


def ping(name, **extra):
    return {"jsonrpc": "2.0", "id": name, "method": "ping", **extra}


def frame(spec):
    if "hex" in spec:
        return bytes.fromhex(spec["hex"])
    value = spec["json"]
    line = encoded(value)
    if "lineBytes" in spec:
        value = {**value, "params": {"padding": ""}}
        padding = spec["lineBytes"] - len(encoded(value))
        assert padding >= 0
        value["params"]["padding"] = "x" * padding
        line = encoded(value)
        assert len(line) == spec["lineBytes"]
    return line + spec.get("ending", "\n").encode()


def cases():
    entries = []

    def raw(name, payload, **extra):
        entries.append({"name": name, "frame": {"hex": payload.hex()}, **extra})

    def message(name, value, **extra):
        entries.append({"name": name, "frame": {"json": value}, **extra})

    for name, payload in [
        ("empty-line", b"\n"),
        ("whitespace", b" \t\r\n"),
        ("invalid-json", b'{"jsonrpc":\n'),
        ("trailing-json", b'{}{}\n'),
        ("array", b"[]\n"),
        ("null", b"null\n"),
        ("number", b"12\n"),
        ("missing-envelope", b'{}\n'),
        ("bom", b'\xef\xbb\xbf' + encoded(ping("bom")) + b"\n"),
        ("invalid-utf8-raw", b"\xff\n"),
        ("invalid-utf8-string", b'{"jsonrpc":"2.0","id":"\xff","method":"ping"}\n'),
    ]:
        raw(name, payload)
    message("missing-version", {"id": "missing-version", "method": "ping"})
    message("wrong-version", {**ping("wrong-version"), "jsonrpc": "1.0"})
    message("null-id", {**ping("null-id"), "id": None})
    message("boolean-id", {**ping("boolean-id"), "id": True})
    message("fractional-id", {**ping("fractional-id"), "id": 0.5})
    message("missing-method", {"jsonrpc": "2.0", "id": "missing-method"})
    message("numeric-method", {**ping("numeric-method"), "method": 12})
    message("unknown-envelope-field", ping("unknown-envelope-field", unexpected=True))
    message("null-params", ping("null-params", params=None))
    message("array-params", ping("array-params", params=[]))
    message("string-params", ping("string-params", params="bad"))
    message("null-meta", ping("null-meta", params={"_meta": None}))
    message("invalid-progress-token", ping("invalid-progress-token", params={"_meta": {"progressToken": []}}))
    for name, value in [("null", None), ("empty", {}), ("numeric", {"taskId": 123}), ("valid", {"taskId": "task"})]:
        message(f"related-task-{name}", ping(f"related-task-{name}", params={"_meta": {"io.modelcontextprotocol/related-task": value}}))
    for token in ["9007199254740991", "-9007199254740991", "9007199254740992", "-9007199254740992", "1.0", "1e0", "-1.0", "-1e0", "-0.0"]:
        raw(f"numeric-id-{token}", b'{"jsonrpc":"2.0","id":' + token.encode() + b',"method":"ping"}\n')
        name = f"numeric-progress-{token}"
        raw(name, b'{"jsonrpc":"2.0","id":' + encoded(name) + b',"method":"ping","params":{"_meta":{"progressToken":' + token.encode() + b'}}}\n')
    message("valid-unicode", ping("насос-🚰"))
    message("escaped-newline", ping("line\ninside-id"))
    raw("crlf", encoded(ping("crlf")) + b"\r\n")
    raw("lone-high-surrogate", encoded(ping("\ud800")) + b"\n", correction="D-MCP-SCALAR")
    raw("lone-low-surrogate", encoded(ping("\udc00")) + b"\n", correction="D-MCP-SCALAR")
    for token in ["1e309", "-1e309", "9007199254740992"]:
        name = f"numeric-argument-{token}"
        raw(name, b'{"jsonrpc":"2.0","id":' + encoded(name) + b',"method":"tools/call","params":{"name":"references","arguments":{"entityName":' + token.encode() + b'}}}\n', expectLegacyResponse=True, **({"correction": "D-MCP-SCALAR"} if token in ("1e309", "-1e309") else {}))
    entries.append({"name": "maximum-line", "frame": {"json": ping("maximum-line"), "lineBytes": LIMIT}})
    entries.append({"name": "oversized-line", "frame": {"json": ping("oversized-line"), "lineBytes": LIMIT + 1}, "correction": "D-MCP-FRAME-LIMIT"})
    entries.append({"name": "long-oversized-line", "frame": {"json": ping("long-oversized-line"), "lineBytes": LIMIT * 3}, "correction": "D-MCP-FRAME-LIMIT"})
    for depth in [64, 256]:
        name = f"nested-{depth}"
        raw(name, b'{"jsonrpc":"2.0","id":' + encoded(name) + b',"method":"ping","params":{"nested":' + b'[' * depth + b'0' + b']' * depth + b'}}\n', **({"correction": "D-MCP-FRAME-LIMIT"} if depth > 128 else {}))
    raw("invalid-flood", b'{\n' * 4096)
    return entries


class Session:
    def __init__(self, command, workspace):
        self.messages = queue.Queue()
        self.delivered = []
        self.stderr = bytearray()
        self.stderr_bytes = 0
        self.process = subprocess.Popen(
            command, cwd=workspace, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
            stderr=subprocess.PIPE, env={**os.environ, "TRUST_LSP_PATH": str(Path(workspace) / "absent-trust"), "RUST_LOG": "warn"},
        )

        def stdout():
            try:
                for line in self.process.stdout:
                    self.messages.put((json.loads(line), line.decode("utf8")))
            except Exception as error:
                self.messages.put(error)
            finally:
                self.messages.put(None)

        def stderr():
            while chunk := self.process.stderr.read(8192):
                self.stderr_bytes += len(chunk)
                self.stderr.extend(chunk[:max(0, 16384 - len(self.stderr))])

        self.readers = [threading.Thread(target=stdout, daemon=True), threading.Thread(target=stderr, daemon=True)]
        for reader in self.readers:
            reader.start()

    def send(self, data, fragments=False):
        failures = []

        def write():
            try:
                chunk_size = 4093 if fragments else len(data)
                for offset in range(0, len(data), chunk_size):
                    self.process.stdin.write(data[offset:offset + chunk_size])
                    self.process.stdin.flush()
            except Exception as error:
                failures.append(error)

        writer = threading.Thread(target=write, daemon=True)
        writer.start()
        writer.join(timeout=DEADLINE)
        if writer.is_alive():
            self.process.kill()
            self.process.wait(timeout=DEADLINE)
            writer.join(timeout=DEADLINE)
            raise AssertionError("MCP write timed out")
        if failures:
            raise failures[0]

    def receive(self):
        try:
            message = self.messages.get(timeout=DEADLINE)
        except queue.Empty as error:
            raise AssertionError(f"MCP response timed out: {bytes(self.stderr)!r}") from error
        if isinstance(message, Exception):
            raise message
        assert message is not None, f"Unexpected process EOF: {bytes(self.stderr)!r}"
        value, raw = message
        self.delivered.append(raw)
        return value

    def until(self, identifier):
        messages = []
        while True:
            message = self.receive()
            messages.append(message)
            if message.get("id") == identifier:
                return messages

    def finish(self):
        self.process.stdin.close()
        self.process.wait(timeout=DEADLINE)
        for reader in self.readers:
            reader.join(timeout=DEADLINE)
            assert not reader.is_alive(), "Process reader did not finish"
        assert self.process.returncode == 0, f"Process exit {self.process.returncode}: {bytes(self.stderr)!r}"
        remaining = []
        while not self.messages.empty():
            value = self.messages.get_nowait()
            if value is not None:
                remaining.append(value)
        return remaining

    def abort(self):
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait(timeout=DEADLINE)
        for reader in self.readers:
            reader.join(timeout=DEADLINE)


def normalized(messages):
    return sorted(json.dumps(value, sort_keys=True, ensure_ascii=True) for value in messages)


def run(command, entries, capture):
    results = []
    with tempfile.TemporaryDirectory(prefix="st-mcp-framing-") as workspace:
        session = Session(command, workspace)
        try:
            initialize = {"jsonrpc": "2.0", "id": "initialize", "method": "initialize", "params": {"protocolVersion": "2024-11-05", "capabilities": {}, "clientInfo": {"name": "r1-framing-corpus", "version": "1"}}}
            session.send(b'{\nnull\n[]\n\xff\n' + encoded(initialize) + b"\n", fragments=True)
            replies = session.until("initialize")
            assert len(replies) == 1 and "result" in replies[0], replies
            session.send(encoded({"jsonrpc": "2.0", "method": "notifications/initialized"}) + b"\n")
            for entry in entries:
                barrier = f"after-{entry['name']}"
                data = frame(entry["frame"])
                session.send(data + encoded(ping(barrier)) + b"\n", fragments=True)
                if capture:
                    first_reply = len(session.delivered)
                    pending = {barrier}
                    if entry.get("expectLegacyResponse"):
                        pending.add(entry["name"])
                    actual = []
                    while pending:
                        message = session.receive()
                        actual.append(message)
                        pending.discard(message.get("id"))
                    entry["legacyWire"] = session.delivered[first_reply:]
                    entry["rustResponses"] = [value for value in actual if value.get("id") == barrier] if entry.get("correction") else actual
                    entry["frameBytes"] = len(data)
                    entry["frameSha256"] = hashlib.sha256(data).hexdigest()
                else:
                    expected = entry["rustResponses"]
                    actual = [session.receive() for _ in expected]
                    assert normalized(actual) == normalized(expected), f"{entry['name']}: {actual!r} != {expected!r}"
                    assert len(data) == entry["frameBytes"]
                    assert hashlib.sha256(data).hexdigest() == entry["frameSha256"]
                results.append({"name": entry["name"], "passed": True, "correction": entry.get("correction")})
            session.send(encoded(ping("unterminated-eof")))
            assert session.finish() == [], "Unterminated EOF frame must not execute"
            if not capture:
                assert session.stderr_bytes < 16384, f"Malformed-frame diagnostics were unbounded: {session.stderr_bytes} bytes"
            results.extend([{"name": "pre-initialize-recovery", "passed": True}, {"name": "unterminated-eof-dropped", "passed": True}])
            return {"cases": results, "stderrBytes": session.stderr_bytes, "exitCode": session.process.returncode}
        finally:
            session.abort()


def main():
    parser = argparse.ArgumentParser(description="Capture Bun malformed stdio frames or replay their bounded Rust contract")
    operation = parser.add_mutually_exclusive_group(required=True)
    operation.add_argument("--capture", metavar="BUN")
    operation.add_argument("--verify", metavar="RUST_EXECUTABLE")
    parser.add_argument("--baseline-root", type=Path, help="Separate pinned TypeScript checkout required with --capture")
    parser.add_argument("--evidence", type=Path)
    args = parser.parse_args()
    if args.capture and args.baseline_root is None:
        parser.error("--capture requires --baseline-root pointing to a separate pinned baseline checkout")
    if args.verify and args.baseline_root is not None:
        parser.error("--baseline-root is only valid with --capture")
    started = time.monotonic()
    if args.capture:
        baseline_root = args.baseline_root.resolve(strict=True)
        if baseline_root == ROOT or not (baseline_root / "src/index.ts").is_file():
            parser.error("--baseline-root must contain the old server in a separate pinned checkout")
        subprocess.run(["git", "diff", "--exit-code", BASELINE, "--", "src", "package.json", "bun.lock"], cwd=baseline_root, check=True, stdout=subprocess.PIPE)
        bun = str(Path(args.capture).resolve())
        entries = cases()
        result = run([bun, str(baseline_root / "src/index.ts")], entries, capture=True)
        sources = ["src/cli/serve.ts", "node_modules/@modelcontextprotocol/sdk/dist/esm/shared/stdio.js", "node_modules/@modelcontextprotocol/sdk/dist/esm/server/stdio.js", "node_modules/@modelcontextprotocol/sdk/dist/esm/types.js"]
        revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=baseline_root, text=True).strip()
        document = {"baseline": BASELINE, "captureRevision": revision, "bunVersion": subprocess.check_output([bun, "--version"], text=True).strip(), "platform": platform.platform(), "sourceHashes": {path: hashlib.sha256((baseline_root / path).read_bytes()).hexdigest() for path in sources}, "lineLimitBytes": LIMIT, "cases": entries, "capture": result}
        CORPUS.write_text(json.dumps(document, indent=2, ensure_ascii=True) + "\n")
    else:
        document = json.loads(CORPUS.read_text())
        binary = Path(args.verify).resolve()
        result = run([str(binary)], document["cases"], capture=False)
        result.update({"baseline": document["baseline"], "binarySha256": hashlib.sha256(binary.read_bytes()).hexdigest(), "corpusSha256": hashlib.sha256(CORPUS.read_bytes()).hexdigest(), "platform": platform.platform(), "elapsedSeconds": time.monotonic() - started})
    if args.evidence:
        args.evidence.parent.mkdir(parents=True, exist_ok=True)
        args.evidence.write_text(json.dumps(result, indent=2) + "\n")
    print(json.dumps({"passed": len(result["cases"]), "stderrBytes": result["stderrBytes"], "exitCode": result["exitCode"]}))


if __name__ == "__main__":
    main()
