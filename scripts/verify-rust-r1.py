#!/usr/bin/env python3
"""Replay the implemented Rust R1 surface against the captured Bun contract."""

from __future__ import annotations

import argparse
from contextlib import closing, contextmanager
import copy
import ctypes
import hashlib
import json
import os
import queue
import re
import signal
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from collections import deque
from pathlib import Path, PureWindowsPath
from typing import Any


ROOT = Path(__file__).resolve().parent.parent
FIXTURES = ROOT / "test" / "fixtures" / "rust-migration"
IMPLEMENTED = {"references", "call_hierarchy", "get_version", "reset_graph"}
MAX_LINE = 16 * 1024 * 1024
OWNED_PROCESSES: list[subprocess.Popen[bytes]] = []


def child_process_ids(pid: int) -> list[int]:
    if sys.platform.startswith("linux"):
        found = set()
        for path in Path(f"/proc/{pid}/task").glob("*/children"):
            try:
                found.update(map(int, path.read_text().split()))
            except FileNotFoundError:
                pass
        if not found:
            for path in Path("/proc").glob("[0-9]*/status"):
                try:
                    parent = re.search(r"^PPid:\s+(\d+)$", path.read_text(), re.MULTILINE)
                    if parent and int(parent.group(1)) == pid:
                        found.add(int(path.parent.name))
                except (FileNotFoundError, PermissionError):
                    pass
        return sorted(found)
    if os.name == "nt":
        from ctypes import wintypes

        class ProcessEntry(ctypes.Structure):
            _fields_ = [("size", wintypes.DWORD), ("usage", wintypes.DWORD),
                        ("pid", wintypes.DWORD), ("heap", ctypes.c_size_t),
                        ("module", wintypes.DWORD), ("threads", wintypes.DWORD),
                        ("parent", wintypes.DWORD), ("priority", wintypes.LONG),
                        ("flags", wintypes.DWORD), ("executable", wintypes.WCHAR * 260)]

        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        kernel.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
        kernel.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
        kernel.Process32FirstW.argtypes = [wintypes.HANDLE, ctypes.POINTER(ProcessEntry)]
        kernel.Process32FirstW.restype = wintypes.BOOL
        kernel.Process32NextW.argtypes = [wintypes.HANDLE, ctypes.POINTER(ProcessEntry)]
        kernel.Process32NextW.restype = wintypes.BOOL
        kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel.CloseHandle.restype = wintypes.BOOL
        snapshot = kernel.CreateToolhelp32Snapshot(2, 0)
        if snapshot == ctypes.c_void_p(-1).value:
            raise ctypes.WinError(ctypes.get_last_error())
        found = []
        try:
            entry = ProcessEntry()
            entry.size = ctypes.sizeof(entry)
            more = kernel.Process32FirstW(snapshot, ctypes.byref(entry))
            while more:
                if entry.parent == pid:
                    found.append(entry.pid)
                more = kernel.Process32NextW(snapshot, ctypes.byref(entry))
            if ctypes.get_last_error() != 18:  # ERROR_NO_MORE_FILES
                raise ctypes.WinError(ctypes.get_last_error())
        finally:
            kernel.CloseHandle(snapshot)
        return sorted(found)
    raise RuntimeError("Native process probes require Windows or Linux")


@contextmanager
def watch_process(pid: int):
    """Keep the Windows process handle until the exit assertion, excluding PID reuse."""
    if sys.platform.startswith("linux"):
        yield lambda: Path(f"/proc/{pid}").exists()
        return
    if os.name != "nt":
        raise RuntimeError("Native process probes require Windows or Linux")
    from ctypes import wintypes

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel.WaitForSingleObject.restype = wintypes.DWORD
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.CloseHandle.restype = wintypes.BOOL
    handle = kernel.OpenProcess(0x00100000, False, pid)  # SYNCHRONIZE
    if not handle:
        raise ctypes.WinError(ctypes.get_last_error())

    def running() -> bool:
        result = kernel.WaitForSingleObject(handle, 0)
        if result == 0:  # WAIT_OBJECT_0
            return False
        if result == 258:  # WAIT_TIMEOUT
            return True
        if result == 0xffffffff:  # WAIT_FAILED
            raise ctypes.WinError(ctypes.get_last_error())
        raise RuntimeError(f"Unexpected process wait result: {result}")

    try:
        yield running
    finally:
        kernel.CloseHandle(handle)


def load(name: str) -> Any:
    return json.loads((FIXTURES / name).read_text(encoding="utf-8"))


def expanded(value: Any, workspace: Path) -> Any:
    if isinstance(value, str):
        return value.replace("$WORKSPACE", workspace.as_posix())
    if isinstance(value, list):
        return [expanded(item, workspace) for item in value]
    if isinstance(value, dict):
        return {key: expanded(item, workspace) for key, item in value.items()}
    return value


def normalized(value: Any, workspace: Path) -> Any:
    if isinstance(value, str):
        for prefix in dict.fromkeys(
            [str(workspace).replace("\\", "\\\\"), workspace.as_posix(), str(workspace)]
        ):
            value = value.replace(prefix, "$WORKSPACE")
        return value
    if isinstance(value, list):
        return [normalized(item, workspace) for item in value]
    if isinstance(value, dict):
        return {key: normalized(item, workspace) for key, item in value.items()}
    return value


def normalized_fact_field(field: str, value: Any, workspace: Path | PureWindowsPath) -> Any:
    if field not in {"path", "file_path", "target_file"} or not isinstance(value, str) or not isinstance(workspace, PureWindowsPath):
        return normalized(value, workspace)
    candidate = PureWindowsPath(value)
    if not workspace.is_absolute() or not candidate.is_absolute():
        return value
    try:
        relative = candidate.relative_to(workspace)
    except ValueError:
        return value
    if ".." in relative.parts:
        return value
    prefix = re.escape(str(workspace).rstrip("\\/")).replace(r"\\", r"[\\/]")
    match = re.match(r"^" + prefix + r"(?=$|[\\/])", value, re.IGNORECASE)
    if match is None:
        return value
    return "$WORKSPACE" + value[match.end():]


def json_text(value: Any) -> str:
    return json.dumps(value, ensure_ascii=False, separators=(",", ":"))


def expected_response(exchange: dict[str, Any]) -> dict[str, Any]:
    result = copy.deepcopy(exchange["response"])
    method = exchange["method"]
    if method == "tools/list":
        result["result"]["tools"] = [
            tool for tool in result["result"]["tools"] if tool["name"] in IMPLEMENTED
        ]
    elif method == "resources/list":
        result["result"]["resources"] = [
            item for item in result["result"]["resources"]
            if item["uri"] == "st://files/list"
        ]
        result["result"]["resourceTemplates"] = []
    elif (
        method == "tools/call"
        and exchange.get("params", {}).get("name") == "get_version"
        and "result" in result
    ):
        content = result["result"]["content"][0]
        payload = json.loads(content["text"])
        if "features" in payload:
            payload["features"] = [name for name in payload["features"] if name in IMPLEMENTED]
            content["text"] = json_text(payload)
    return result


def selected(exchange: dict[str, Any]) -> bool:
    method = exchange["method"]
    if method in {"initialize", "tools/list", "resources/list", "stgraph/unknown"}:
        return True
    if method == "tools/call":
        params = exchange.get("params")
        return not isinstance(params, dict) or params.get("name") in IMPLEMENTED | {"stgraph_unknown"}
    if method == "resources/read":
        return exchange["params"]["uri"] == "st://files/list"
    return False


def restore_database(workspace: Path) -> Path:
    snapshot = load("database-v5.json")
    for relative, source in load("seed.json")["sourceFiles"].items():
        (workspace / relative).write_text(source, encoding="utf-8", newline="")
    database = workspace / ".code-graph-rag" / "st-graph.db"
    database.parent.mkdir(parents=True, exist_ok=True)
    with closing(sqlite3.connect(database)) as connection, connection:
        connection.execute("PRAGMA foreign_keys = ON")
        connection.execute("PRAGMA journal_mode = WAL")
        for kind in ("table", "index", "trigger", "view"):
            for entry in snapshot["schema"]:
                if entry["type"] == kind and entry["sql"] is not None:
                    connection.executescript(entry["sql"])
        for table, rows in snapshot["rows"].items():
            if not re.fullmatch(r"st_[a-z_]+", table):
                raise ValueError(f"Invalid fixture table: {table}")
            for row in rows:
                columns = list(row)
                if any(not re.fullmatch(r"[a-z_]+", name) for name in columns):
                    raise ValueError("Invalid fixture column")
                statement = f"INSERT INTO {table} ({','.join(columns)}) VALUES ({','.join('?' for _ in columns)})"
                connection.execute(statement, list(expanded(row, workspace).values()))
        for row in snapshot["meta"]:
            connection.execute("INSERT INTO st_meta (key, value) VALUES (?, ?)", (row["key"], row["value"]))
        connection.commit()
        connection.execute("PRAGMA wal_checkpoint(TRUNCATE)")
    return database


class Checks:
    def __init__(self) -> None:
        self.items: list[dict[str, Any]] = []

    def equal(self, name: str, actual: Any, expected: Any) -> None:
        item: dict[str, Any] = {"name": name, "passed": actual == expected}
        if not item["passed"]:
            item.update(expected=expected, actual=actual)
        self.items.append(item)

    def require(self, name: str, condition: bool, detail: Any = None) -> None:
        item = {"name": name, "passed": bool(condition)}
        if detail is not None:
            item["detail"] = detail
        self.items.append(item)

    def failure(self, name: str, error: BaseException) -> None:
        self.items.append({"name": name, "passed": False, "error": str(error)})


class Server:
    def __init__(
        self, binary: Path, workspace: Path, timeout: float,
        explicit_serve: bool = True,
        environment_overrides: dict[str, str | None] | None = None,
    ) -> None:
        self.workspace = workspace
        self.timeout = timeout
        self.port_file = workspace / ".code-graph-rag" / "ui.port"
        self.started_at = time.perf_counter()
        self.stdout: queue.Queue[Any] = queue.Queue(maxsize=256)
        self.stderr: deque[str] = deque(maxlen=64)
        self.reader_error: str | None = None
        self.notifications: list[dict[str, Any]] = []
        self.closed = False
        environment = os.environ.copy()
        environment.update(
            PATH=str(workspace / "no-runtime-on-path"),
            PORT_FILE=str(self.port_file),
            TRUST_LSP_PATH=str(workspace / "missing-trust-lsp"),
            MCP_ABSOLUTE_PATHS="",
            MCP_PROGRESS_JSON="",
            RUST_LOG="warn",
        )
        for key, value in (environment_overrides or {}).items():
            if value is None:
                environment.pop(key, None)
            else:
                environment[key] = value
        args = [str(binary)] + (["serve"] if explicit_serve else [])
        self.process = subprocess.Popen(
            args, cwd=workspace, env=environment,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            start_new_session=os.name != "nt",
        )
        OWNED_PROCESSES.append(self.process)
        self.threads = [
            threading.Thread(target=self._read_stdout, daemon=True),
            threading.Thread(target=self._read_stderr, daemon=True),
        ]
        for thread in self.threads:
            thread.start()

    def _read_stdout(self) -> None:
        assert self.process.stdout is not None
        try:
            while True:
                line = self.process.stdout.readline(MAX_LINE + 1)
                if not line:
                    self.stdout.put_nowait(None)
                    return
                if len(line) > MAX_LINE:
                    raise ValueError("MCP stdout line exceeds 16 MiB")
                self.stdout.put_nowait(json.loads(line))
        except Exception as error:
            self.reader_error = str(error)

    def _read_stderr(self) -> None:
        assert self.process.stderr is not None
        while chunk := self.process.stderr.readline(16 * 1024):
            self.stderr.append(chunk.decode("utf-8", errors="replace"))

    def send(self, message: dict[str, Any]) -> None:
        assert self.process.stdin is not None
        self.process.stdin.write((json_text(message) + "\n").encode("utf-8"))
        self.process.stdin.flush()

    def request(self, request: dict[str, Any]) -> dict[str, Any]:
        self.send(request)
        deadline = time.monotonic() + self.timeout
        while time.monotonic() < deadline:
            if self.reader_error:
                raise RuntimeError(f"Invalid stdout: {self.reader_error}")
            try:
                message = self.stdout.get(timeout=max(0.01, deadline - time.monotonic()))
            except queue.Empty as error:
                raise TimeoutError(f"No response for {request['id']}; stderr: {''.join(self.stderr)[-3000:]}") from error
            if message is None:
                raise RuntimeError(f"Unexpected stdout EOF; exit={self.process.poll()}, stderr={''.join(self.stderr)[-3000:]}")
            if "method" in message and "id" not in message:
                self.notifications.append(message)
                continue
            if message.get("id") != request["id"]:
                raise RuntimeError(f"Unexpected response ID: {message!r}")
            return message
        raise TimeoutError(f"Request exceeded deadline: {request['id']}")

    def observe(self, request: dict[str, Any], seconds: float) -> list[Any]:
        self.send(request)
        deadline = time.monotonic() + seconds
        received = []
        while time.monotonic() < deadline:
            try:
                message = self.stdout.get(timeout=max(0.01, deadline - time.monotonic()))
            except queue.Empty:
                break
            if message is None:
                raise RuntimeError("Unexpected stdout EOF during malformed-envelope observation")
            received.append(message)
        if self.reader_error:
            raise RuntimeError(self.reader_error)
        return received

    def wait_port(self) -> dict[str, Any]:
        deadline = time.monotonic() + self.timeout
        while time.monotonic() < deadline:
            try:
                info = json.loads(self.port_file.read_text(encoding="utf-8"))
                if info.get("pid") != self.process.pid:
                    raise ValueError("Port file belongs to a different process")
                return info
            except (FileNotFoundError, json.JSONDecodeError):
                pass
            if self.process.poll() is not None:
                raise RuntimeError(f"Server exited before port publication: {''.join(self.stderr)}")
            time.sleep(0.02)
        raise TimeoutError("Dashboard port file was not published")

    def close(self) -> dict[str, Any]:
        if self.closed:
            return {"exitCode": self.process.returncode}
        self.closed = True
        forced = False
        assert self.process.stdin is not None
        try:
            self.process.stdin.close()
        except BrokenPipeError:
            pass
        try:
            code = self.process.wait(timeout=self.timeout)
        except subprocess.TimeoutExpired:
            forced = True
            if os.name == "nt":
                self.process.kill()
            else:
                os.killpg(self.process.pid, signal.SIGKILL)
            code = self.process.wait(timeout=self.timeout)
        for thread in self.threads:
            thread.join(timeout=self.timeout)
        remaining = []
        while True:
            try:
                message = self.stdout.get_nowait()
            except queue.Empty:
                break
            if message is not None:
                remaining.append(message)
        for stream in (self.process.stdout, self.process.stderr):
            assert stream is not None
            stream.close()
        return {
            "exitCode": code, "forcedKill": forced,
            "readerThreadsStopped": all(not thread.is_alive() for thread in self.threads),
            "readerError": self.reader_error, "unexpectedMessages": remaining,
        }


def verify_close(server: Server, checks: Checks, label: str) -> None:
    checks.equal(label, server.close(), {
        "exitCode": 0, "forcedKill": False, "readerThreadsStopped": True,
        "readerError": None, "unexpectedMessages": [],
    })
    checks.require(f"{label}/port-file-removed", not server.port_file.exists())
    checks.require(f"{label}/url-file-removed", not server.port_file.with_name("ui.url.txt").exists())


def verify_database_release(database: Path, checks: Checks) -> None:
    with closing(sqlite3.connect(database, timeout=0.1)) as connection, connection:
        connection.execute("BEGIN IMMEDIATE")
        connection.execute("INSERT INTO st_meta (key,value) VALUES ('r1-release-probe','rollback')")
        connection.rollback()
        checks.equal("shutdown/database-integrity", connection.execute("PRAGMA integrity_check").fetchall(), [("ok",)])
    renamed = database.with_name("released.db")
    database.rename(renamed)
    renamed.rename(database)
    checks.require("shutdown/database-exclusive-write-and-rename", database.is_file())


def http_read(url: str, method: str = "GET") -> tuple[int, str, bytes]:
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    request = urllib.request.Request(url, method=method)
    try:
        response = opener.open(request, timeout=5)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        body = response.read(MAX_LINE + 1)
        if len(body) > MAX_LINE:
            raise ValueError("HTTP response exceeds 16 MiB")
        return response.status, response.headers.get("Content-Type", ""), body


def verify_http(port: int, checks: Checks) -> dict[str, Any]:
    base = f"http://127.0.0.1:{port}"
    status, mime, body = http_read(base + "/")
    checks.equal("http/root-status", status, 200)
    checks.require("http/root-mime", mime.lower().startswith("text/html"), mime)
    checks.require("http/root-real-ui", b'<div id="root"' in body and b"/assets/" in body)
    local_index = ROOT / "src/ui/dist/index.html"
    if local_index.exists():
        checks.equal("http/root-build-bytes", hashlib.sha256(body).hexdigest(), hashlib.sha256(local_index.read_bytes()).hexdigest())
    for route in ("/index.html", "/workspace/review"):
        route_status, route_mime, route_body = http_read(base + route)
        checks.equal(f"http/{route}/status", route_status, 200)
        checks.equal(f"http/{route}/bytes", route_body, body)
        checks.equal(f"http/{route}/mime", route_mime, mime)
    references = re.findall(r'''(?:src|href)=["']([^"']+)["']''', body.decode("utf-8"))
    assets = list(dict.fromkeys(
        urllib.parse.urlsplit(urllib.parse.urljoin(base + "/", reference)).path
        for reference in references
        if "/assets/" in reference
    ))
    checks.require("http/embedded-assets-present", bool(assets))
    hashes = []
    for route in assets:
        asset_status, asset_mime, asset = http_read(base + route)
        checks.equal(f"http/asset/{route}/status", asset_status, 200)
        checks.require(f"http/asset/{route}/nonempty", bool(asset))
        if route.endswith(".js"):
            checks.require(f"http/asset/{route}/mime", asset_mime.split(";")[0] in {"application/javascript", "text/javascript"}, asset_mime)
        if route.endswith(".css"):
            checks.equal(f"http/asset/{route}/mime", asset_mime.split(";")[0], "text/css")
        digest = hashlib.sha256(asset).hexdigest()
        local = ROOT / "src/ui/dist" / route.lstrip("/")
        if local.exists():
            checks.equal(f"http/asset/{route}/build-bytes", digest, hashlib.sha256(local.read_bytes()).hexdigest())
        hashes.append({"path": route, "bytes": len(asset), "sha256": digest, "contentType": asset_mime})
    for route in ("/api/does-not-exist", "/assets/does-not-exist.js"):
        missing_status, missing_mime, missing = http_read(base + route)
        checks.equal(f"http/{route}/404", missing_status, 404)
        checks.require(f"http/{route}/not-html", not missing_mime.lower().startswith("text/html") and b"<!doctype" not in missing.lower())
    health_status, health_mime, health = http_read(base + "/healthz")
    checks.equal("http/health-status", health_status, 200)
    checks.equal("http/health-body", json.loads(health), {"ok": True, "clients": 0})
    checks.require("http/health-mime", health_mime.startswith("application/json"))
    for action in ("index", "obsidian"):
        action_status, _, action_body = http_read(base + "/api/actions/" + action, "POST")
        checks.equal(f"http/{action}/explicitly-unimplemented", action_status, 501)
        checks.require(f"http/{action}/no-fake-success", "error" in json.loads(action_body))
    return {"indexBytes": len(body), "indexSha256": hashlib.sha256(body).hexdigest(), "assets": hashes}


def resident_memory(pid: int) -> dict[str, Any]:
    if sys.platform.startswith("linux"):
        try:
            status = Path(f"/proc/{pid}/status").read_text()
            rss = re.search(r"^VmRSS:\s+(\d+) kB$", status, re.MULTILINE)
            if rss:
                return {"bytes": int(rss.group(1)) * 1024, "measurement": "Linux /proc VmRSS after initialization"}
        except OSError:
            pass
    return {"bytes": None, "measurement": "Not measured on this platform"}


def verify_cli(binary: Path, checks: Checks, timeout: float) -> None:
    for fixture in load("cli.json"):
        args = fixture["args"]
        if args and args[0] == "export-obsidian":
            continue
        with tempfile.TemporaryDirectory(prefix="st-r1-cli-") as temp:
            workspace = Path(temp)
            environment = os.environ.copy()
            environment.update(PORT_FILE=str(workspace / "ui.port"), TRUST_LSP_PATH=str(workspace / "absent"), PATH=str(workspace / "no-runtime"))
            result = subprocess.run([str(binary), *args], cwd=workspace, env=environment, capture_output=True, timeout=timeout)
            actual = {"exitCode": result.returncode, "stdout": result.stdout.decode("utf-8"), "stderr": result.stderr.decode("utf-8")}
            checks.equal(f"cli/{json_text(args)}", actual, {key: fixture[key] for key in actual})
            checks.equal(f"cli/{json_text(args)}/no-files", list(workspace.iterdir()), [])


def verify_startup_failure(binary: Path, checks: Checks, timeout: float) -> None:
    with tempfile.TemporaryDirectory(prefix="st-r1-failure-") as temp:
        workspace = Path(temp)
        port_directory = workspace / "port-is-directory"
        port_directory.mkdir()
        sentinel = port_directory / "sentinel"
        sentinel.write_bytes(b"preserve")
        environment = os.environ.copy()
        environment["PORT_FILE"] = str(port_directory)
        result = subprocess.run([str(binary), "serve"], cwd=workspace, env=environment, input=b"", capture_output=True, timeout=timeout)
        checks.equal("startup-failure/exit", result.returncode, 1)
        checks.equal("startup-failure/no-stdout", result.stdout, b"")
        checks.require("startup-failure/error-prefix", b"[st-graph-rag-mcp]" in result.stderr)
        checks.equal("startup-failure/foreign-sentinel", sentinel.read_bytes(), b"preserve")


def run(binary: Path, timeout: float, checks: Checks) -> dict[str, Any]:
    started = time.perf_counter()
    timing: dict[str, Any] = {}
    verify_cli(binary, checks, timeout)
    verify_startup_failure(binary, checks, timeout)
    with tempfile.TemporaryDirectory(prefix="st-r1-replay-") as temp:
        workspace = Path(temp).resolve()
        database = restore_database(workspace)
        server = Server(binary, workspace, timeout)
        try:
            info = server.wait_port()
            timing["coldPortPublicationMs"] = (time.perf_counter() - server.started_at) * 1000
            checks.require("http/port-range", isinstance(info["port"], int) and 61131 <= info["port"] <= 61200, info["port"])
            checks.equal("http/url-file", server.port_file.with_name("ui.url.txt").read_text(), f"http://127.0.0.1:{info['port']}\n")
            assets = verify_http(info["port"], checks)
            for exchange in filter(selected, load("protocol.json")):
                request = {"jsonrpc": "2.0", "id": exchange["id"], "method": exchange["method"]}
                if "params" in exchange:
                    request["params"] = expanded(exchange["params"], workspace)
                began = time.perf_counter()
                try:
                    if "observation" in exchange:
                        observation = exchange["observation"]
                        responses = server.observe(request, observation["observedForMs"] / 1000)
                        checks.equal(f"wire/{exchange['id']}", normalized(responses, workspace), observation["receivedResponses"])
                        continue
                    actual = server.request(request)
                    checks.equal(f"wire/{exchange['id']}", normalized(actual, workspace), expected_response(exchange))
                    if exchange["method"] == "initialize":
                        timing["initializeRoundTripMs"] = (time.perf_counter() - began) * 1000
                        timing["residentAfterInitialize"] = resident_memory(server.process.pid)
                        server.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
                except Exception as error:
                    checks.failure(f"wire/{exchange['id']}", error)
                    if server.process.poll() is not None or server.reader_error:
                        break
        finally:
            verify_close(server, checks, "shutdown/replayed-session")
        verify_database_release(database, checks)
    for fixture in load("negotiation.json"):
        with tempfile.TemporaryDirectory(prefix="st-r1-negotiate-") as temp:
            server = Server(binary, Path(temp), timeout, explicit_serve=False)
            try:
                expected = fixture["response"]
                actual = server.request({"jsonrpc": "2.0", "id": expected["id"], "method": "initialize", "params": fixture["request"]})
                checks.equal(f"negotiation/{fixture['requestedProtocolVersion']}", actual, expected)
                server.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
            finally:
                verify_close(server, checks, f"shutdown/negotiation-{fixture['requestedProtocolVersion']}")
    for wait_for_port in (False, True):
        with tempfile.TemporaryDirectory(prefix="st-r1-eof-") as temp:
            server = Server(binary, Path(temp), timeout)
            try:
                if wait_for_port:
                    server.wait_port()
            finally:
                verify_close(server, checks, f"shutdown/eof-before-initialize-port-ready-{wait_for_port}")
    timing["verificationSeconds"] = time.perf_counter() - started
    return {"timings": timing, "embeddedUi": assets}


def serializable(value: Any) -> Any:
    if isinstance(value, bytes):
        return {"bytes": len(value), "sha256": hashlib.sha256(value).hexdigest(), "preview": value[:256].decode("utf-8", errors="replace")}
    if isinstance(value, Path):
        return str(value)
    raise TypeError(type(value).__name__)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--evidence", type=Path)
    parser.add_argument("--timeout", type=float, default=8.0)
    arguments = parser.parse_args()
    binary = arguments.binary.resolve(strict=True)
    checks = Checks()
    details: dict[str, Any] = {}
    try:
        details = run(binary, arguments.timeout, checks)
    except Exception as error:
        checks.failure("verification/fatal", error)
    finally:
        leaked = []
        for process in OWNED_PROCESSES:
            if process.poll() is None:
                leaked.append(process.pid)
                process.kill()
                process.wait(timeout=arguments.timeout)
        checks.equal("processes/all-owned-test-processes-waited", leaked, [])
    report = {
        "scope": "R1 development slice only; this does not accept all R1 or the full migration",
        "artifact": {"path": str(binary), "bytes": binary.stat().st_size, "sha256": hashlib.sha256(binary.read_bytes()).hexdigest()},
        "platform": {"sysPlatform": sys.platform, "python": sys.version.split()[0]},
        "baseline": load("provenance.json"),
        "expectedProjection": {"tools": [tool["name"] for tool in load("tools-list.json")["tools"] if tool["name"] in IMPLEMENTED], "resources": ["st://files/list"], "resourceTemplates": []},
        "excludedCoverage": ["17 unimplemented tools", "other resource reads", "export CLI execution and validation", "LSP/index/batch/cancellation", "WebSocket telemetry", "memory outside Linux"],
        **details,
        "checks": checks.items,
        "passed": sum(item["passed"] for item in checks.items),
        "failed": sum(not item["passed"] for item in checks.items),
    }
    if arguments.evidence:
        arguments.evidence.parent.mkdir(parents=True, exist_ok=True)
        arguments.evidence.write_text(json.dumps(report, ensure_ascii=False, indent=2, default=serializable) + "\n", encoding="utf-8")
    print(json.dumps({"passed": report["passed"], "failed": report["failed"], "artifactBytes": report["artifact"]["bytes"], "failures": [item for item in checks.items if not item["passed"]]}, ensure_ascii=False, default=serializable))
    return int(report["failed"] != 0)


if __name__ == "__main__":
    raise SystemExit(main())
