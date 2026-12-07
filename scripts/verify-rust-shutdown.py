#!/usr/bin/env python3
"""Exercise graceful process shutdown while the client's input is still open."""

from __future__ import annotations

import argparse
from contextlib import closing
import hashlib
import json
import os
from pathlib import Path
import platform
import queue
import signal
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import urllib.request

from discovery_reader import open_discovery


CASES = ("before-initialize", "initialized", "partial-frame", "blocked-output", "blocked-output-eof", "closed-output")
OLD_PORT = b"previous owner: port\r\n"
OLD_URL = b"previous owner: url\r\n"


def encoded(message: dict) -> bytes:
    return (json.dumps(message, separators=(",", ":")) + "\n").encode("utf-8")


def require(condition: bool, message: str) -> None:
    if not condition:
        raise AssertionError(message)


def run_case(binary: Path, case: str, timeout: float) -> dict:
    with tempfile.TemporaryDirectory(prefix="stgraph-shutdown-") as temp:
        workspace = Path(temp)
        state = workspace / ".code-graph-rag"
        state.mkdir()
        port_file = state / "ui.port"
        url_file = state / "ui.url.txt"
        port_file.write_bytes(OLD_PORT)
        url_file.write_bytes(OLD_URL)
        environment = os.environ.copy()
        environment.update(
            PATH=str(workspace / "no-runtime-on-path"),
            PORT_FILE=str(port_file),
            TRUST_LSP_PATH=str(workspace / "unavailable-trust-lsp"),
            RUST_LOG="warn",
        )
        console = open("CONIN$", "rb", buffering=0) if case == "console-input" else None
        child = subprocess.Popen(
            [str(binary), "serve"],
            cwd=workspace,
            env=environment,
            stdin=console if console is not None else subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            creationflags=subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0,
            start_new_session=os.name != "nt",
        )
        stderr = bytearray()
        responses: queue.Queue = queue.Queue(maxsize=32)
        reader_stop = threading.Event()
        writer = None
        stdout_reader = None
        result = {"case": case, "signal": "CTRL_BREAK_EVENT" if os.name == "nt" else "SIGTERM"}

        def drain_stderr() -> None:
            while chunk := child.stderr.read(4096):
                stderr.extend(chunk)
                del stderr[:-65536]

        def read_stdout() -> None:
            while True:
                line = child.stdout.readline(16 * 1024 * 1024 + 1)
                if not line:
                    responses.put_nowait(None)
                    return
                message = json.loads(line)
                responses.put_nowait(message)
                if reader_stop.is_set() and message.get("id") == 3:
                    return

        stderr_reader = threading.Thread(target=drain_stderr, daemon=True)
        stderr_reader.start()

        def request(message: dict) -> dict:
            child.stdin.write(encoded(message))
            child.stdin.flush()
            response = responses.get(timeout=timeout)
            require(response is not None and response.get("id") == message["id"], f"wrong response: {response}")
            return response

        forced = False
        try:
            deadline = time.monotonic() + timeout
            while True:
                require(child.poll() is None, f"exited during startup: {bytes(stderr)!r}")
                try:
                    with open_discovery(port_file) as stream:
                        port_info = json.load(stream)
                    if port_info.get("pid") == child.pid:
                        break
                except (ValueError, FileNotFoundError):
                    pass
                if time.monotonic() >= deadline:
                    raise TimeoutError("discovery file was not published")
                time.sleep(0.01)
            port = port_info["port"]
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            with opener.open(f"http://127.0.0.1:{port}/healthz", timeout=timeout) as response:
                require(response.status == 200, "HTTP health failed")
            if case not in ("before-initialize", "console-input"):
                stdout_reader = threading.Thread(target=read_stdout, daemon=True)
                stdout_reader.start()
                reply = request({
                    "jsonrpc": "2.0", "id": 1, "method": "initialize",
                    "params": {"protocolVersion": "2024-11-05", "capabilities": {},
                               "clientInfo": {"name": "r1-shutdown-proof", "version": "1"}},
                })
                require("result" in reply, f"initialize failed: {reply}")
                child.stdin.write(encoded({"jsonrpc": "2.0", "method": "notifications/initialized"}))
                child.stdin.flush()
                reply = request({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
                                 "params": {"name": "references", "arguments": {"entityName": "unresolved"}}})
                require("result" in reply, f"real DB operation failed: {reply}")
                database = state / "st-graph.db"
                require(database.exists(), "DB operation did not open SQLite")
                if case in ("blocked-output", "blocked-output-eof", "closed-output"):
                    reader_stop.set()
                    child.stdin.write(encoded({"jsonrpc": "2.0", "id": 3, "method": "ping"}))
                    child.stdin.flush()
                    stdout_reader.join(timeout)
                    require(not stdout_reader.is_alive(), "stdout observer did not stop")
                    require(responses.get(timeout=timeout).get("id") == 3, "stdout barrier failed")
                    request_count = {"blocked-output-eof": 64, "closed-output": 1}.get(case, 1024)
                    if case == "closed-output":
                        child.stdout.close()
                    messages = b"".join(encoded({"jsonrpc": "2.0", "id": i, "method": "tools/list"}) for i in range(10, 10 + request_count))
                    write_finished = threading.Event()

                    def fill_output() -> None:
                        try:
                            child.stdin.write(messages)
                            child.stdin.flush()
                        except (BrokenPipeError, OSError):
                            pass
                        finally:
                            write_finished.set()

                    writer = threading.Thread(target=fill_output, daemon=True)
                    writer.start()
                    time.sleep(0.3)
                    result["backpressureRequests"] = request_count
                    result["inputWriterCompleteBeforeSignal"] = write_finished.is_set()
                elif case == "partial-frame":
                    child.stdin.write(b'{"jsonrpc":"2.0","id":9,"method":')
                    child.stdin.flush()
            if case == "console-input":
                time.sleep(0.05)
            started = time.monotonic()
            if case == "closed-output":
                result["signal"] = "stdout peer closed; no signal sent"
            elif case == "blocked-output-eof":
                writer.join(timeout)
                require(not writer.is_alive(), "EOF case input must fit in the pipe")
                child.stdin.close()
                result["signal"] = "stdin EOF"
            else:
                child.send_signal(signal.CTRL_BREAK_EVENT if os.name == "nt" else signal.SIGTERM)
            exit_timeout = timeout + 5 if case == "blocked-output-eof" else timeout
            code = child.wait(timeout=exit_timeout)
            result.update(exitCode=code, signalToExitMs=(time.monotonic() - started) * 1000,
                          stdinOpenAtExit=console is not None or not child.stdin.closed)
            expected_code = 1 if case == "closed-output" else 0
            require(code == expected_code, f"exit code {code}, expected {expected_code}: {bytes(stderr)!r}")
            require(result["stdinOpenAtExit"] == (case != "blocked-output-eof"), "wrong stdin lifetime")
            if writer:
                writer.join(timeout)
                require(not writer.is_alive(), "client writer remained blocked after exit")
            if stdout_reader:
                stdout_reader.join(timeout)
                require(not stdout_reader.is_alive(), "client reader remained blocked after exit")
            stderr_reader.join(timeout)
            require(not stderr_reader.is_alive(), "stderr reader remained blocked after exit")
            if case == "blocked-output-eof":
                result["responseDelivery"] = "abandoned: client kept stdout unread"
                result["drainDeadlineObserved"] = b"timed out draining in-flight responses" in stderr
                result["closeDeadlineObserved"] = b"deadline" in stderr and b"fail to close sink" in stderr
                require(result["drainDeadlineObserved"] or result["closeDeadlineObserved"],
                        "abandoned output must have an explicit drain/close failure")
            if case == "closed-output":
                result["outputFailureReported"] = (
                    b"Windows stdio shutdown failed" in stderr or b"MCP stdout failed" in stderr
                )
                require(result["outputFailureReported"], "output worker failure was not reported")
            require(port_file.read_bytes() == OLD_PORT, "previous port file was not restored")
            require(url_file.read_bytes() == OLD_URL, "previous URL file was not restored")
            with socket.socket() as probe:
                require(probe.connect_ex(("127.0.0.1", port)) != 0, "HTTP listener is still active")
            database = state / "st-graph.db"
            if database.exists():
                with closing(sqlite3.connect(database, timeout=0.1)) as db:
                    db.execute("BEGIN IMMEDIATE")
                    db.rollback()
                renamed = database.with_suffix(".closed")
                database.rename(renamed)
                renamed.rename(database)
                result["databaseClosed"] = True
            result.update(discoveryRestored=True, listenerReleased=True, passed=True)
        finally:
            if child.poll() is None:
                forced = True
                child.kill()
                child.wait(timeout=timeout)
            if child.stdin is not None:
                try:
                    child.stdin.close()
                except BrokenPipeError:
                    pass
            if writer:
                writer.join(timeout)
            if stdout_reader:
                stdout_reader.join(timeout)
            stderr_reader.join(timeout)
            child.stdout.close()
            child.stderr.close()
            if console:
                console.close()
            result["forcedKill"] = forced
            result["stderr"] = stderr.decode("utf-8", errors="replace")
        return result


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--evidence", type=Path)
    parser.add_argument("--timeout", type=float, default=8)
    parser.add_argument("--windows-case", choices=(*CASES, "console-input"))
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    if args.windows_case:
        try:
            result = run_case(binary, args.windows_case, args.timeout)
        except Exception as error:
            result = {"case": args.windows_case, "passed": False, "error": repr(error)}
        print(json.dumps(result, ensure_ascii=False))
        return 0 if result["passed"] else 1
    cases = (*CASES, "console-input") if os.name == "nt" else CASES
    results = []
    for case in cases:
        try:
            if os.name == "nt":
                runner = subprocess.run(
                    [sys.executable, str(Path(__file__).resolve()), str(binary), "--windows-case", case,
                     "--timeout", str(args.timeout)],
                    stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                    creationflags=subprocess.CREATE_NEW_CONSOLE,
                    timeout=args.timeout * 5,
                )
                result = json.loads(runner.stdout)
                if runner.returncode and result.get("passed"):
                    raise AssertionError(f"console runner failed: {runner.stderr!r}")
            else:
                result = run_case(binary, case, args.timeout)
        except Exception as error:
            result = {"case": case, "passed": False, "error": repr(error)}
        results.append(result)
        print(f"{'PASS' if result['passed'] else 'FAIL'} {case}")
    report = {
        "platform": platform.platform(), "binary": str(binary),
        "sha256": hashlib.sha256(binary.read_bytes()).hexdigest(),
        "cases": results, "passed": sum(result["passed"] for result in results),
        "failed": sum(not result["passed"] for result in results),
        "scope": "OS signal with open stdin, pre-init/DB/partial-frame/output-backpressure, discovery and HTTP/DB close",
    }
    if args.evidence:
        args.evidence.parent.mkdir(parents=True, exist_ok=True)
        args.evidence.write_text(json.dumps(report, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    if report["failed"]:
        print(json.dumps([result for result in results if not result["passed"]], indent=2, ensure_ascii=False))
    return 1 if report["failed"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
