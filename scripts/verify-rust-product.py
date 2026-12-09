#!/usr/bin/env python3
"""Verify the complete Rust product against immutable Bun fixtures and named target contracts."""

from __future__ import annotations

import argparse
import base64
import copy
import hashlib
import importlib.util
import json
import os
import re
import socket
import sqlite3
import struct
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request
from contextlib import ExitStack, closing, contextmanager
from pathlib import Path
from typing import Any


ROOT = Path(__file__).resolve().parent.parent
SPEC = importlib.util.spec_from_file_location("stgraph_r1_verifier", ROOT / "scripts/verify-rust-r1.py")
assert SPEC is not None and SPEC.loader is not None
BASE = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BASE)
PAIR_SPEC = importlib.util.spec_from_file_location("stgraph_paired_contracts", ROOT / "scripts/compare-rust-backend.py")
assert PAIR_SPEC is not None and PAIR_SPEC.loader is not None
PAIR = importlib.util.module_from_spec(PAIR_SPEC)
PAIR_SPEC.loader.exec_module(PAIR)
CATALOG = json.loads((ROOT / "crates/stgraph-app/src/mcp/catalog.json").read_text(encoding="utf-8"))
TARGET = BASE.load("target-contracts.json")
SEED = BASE.load("seed.json")
CORRECTIONS = [
    "D-METADATA", "D-PUBLIC-ID", "D-INPUT", "D-SEARCH-FLAGS", "D-PAGINATION",
    "D-FSM-DTO", "D-FSM-VIEWS", "D-WORKSPACE", "D-CANCEL", "D-RUNTIME", "D-TELEMETRY",
    "D-EXPORT-REPAIR", "D-EXPORT-ATOMIC", "D-EXPORT-NAMES", "D-EXPORT-SNAPSHOT",
    "D-SOURCE-LIMIT", "D-EXPORT-ORDER", "D-EXPORT-COMPLETE", "D-SCOPED-IDENTITY",
]


class RawRequest(dict):
    def __init__(self, value: dict[str, Any], wire: str) -> None:
        super().__init__(value)
        self.wire = wire


class Server(BASE.Server):
    def send(self, message: dict[str, Any]) -> None:
        if isinstance(message, RawRequest):
            assert self.process.stdin is not None
            self.process.stdin.write((message.wire + "\n").encode("utf-8"))
            self.process.stdin.flush()
        else:
            super().send(message)


@contextmanager
def serving(
    binary: Path, workspace: Path, timeout: float, checks: Any, label: str,
    trust: Path | None = None, *,
    environment_overrides: dict[str, str | None] | None = None,
):
    overrides = dict(environment_overrides or {})
    if trust is not None:
        overrides.setdefault("TRUST_LSP_PATH", str(trust))
    server = Server(binary, workspace, timeout, environment_overrides=overrides or None)
    try:
        yield server
    finally:
        BASE.verify_close(server, checks, f"shutdown/{label}")


def initialize(server: Server) -> dict[str, Any]:
    result = server.request({"jsonrpc": "2.0", "id": "initialize", "method": "initialize", "params": {
        "protocolVersion": "2024-11-05", "capabilities": {},
        "clientInfo": {"name": "stgraph-product-acceptance", "version": "1"},
    }})
    if "error" in result:
        raise RuntimeError(result)
    server.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
    return result


def call(server: Server, name: str, arguments: Any, identity: str, progress: bool = False) -> dict[str, Any]:
    params = {"name": name, "arguments": arguments}
    if progress:
        params["_meta"] = {"progressToken": identity}
    return server.request({"jsonrpc": "2.0", "id": identity, "method": "tools/call", "params": params})


def payload(response: dict[str, Any]) -> Any:
    if "error" in response:
        raise ValueError(f"JSON-RPC error: {response['error']}")
    return json.loads(response["result"]["content"][0]["text"])


def comparable(response: Any) -> Any:
    result = copy.deepcopy(response)
    if isinstance(result, dict) and isinstance(result.get("result"), dict):
        for field in ("content", "contents"):
            for block in result["result"].get(field, []):
                if isinstance(block, dict) and isinstance(block.get("text"), str):
                    try:
                        block["text"] = {"parsedJson": json.loads(block["text"])}
                    except json.JSONDecodeError:
                        pass
    return result


def target_response(exchange: dict[str, Any]) -> dict[str, Any]:
    result = copy.deepcopy(exchange["response"])
    identity = exchange["id"]
    method = exchange["method"]
    if method == "initialize":
        result["result"]["instructions"] = CATALOG["instructions"]
    elif method == "tools/list":
        result["result"]["tools"] = CATALOG["tools"]
    elif method == "resources/list":
        for template in result["result"]["resourceTemplates"]:
            if template["uriTemplate"] == "st://statechart/{pouName}":
                template["description"] = "State-machine candidates. full returns source locations; state extraction views return explicit errors."
    elif method == "tools/call" and exchange.get("params", {}).get("name") == "get_version" and "result" in result:
        content = result["result"]["content"][0]
        value = json.loads(content["text"])
        if "features" in value:
            value["contractVersion"] = "rust-v1"
            content["text"] = BASE.json_text(value)
    elif identity in {"get_graph-fixture", "list_file_entities-fixture", "state_machine-fixture"}:
        content = result["result"]["content"][0]
        value = json.loads(content["text"])
        definitions = {row["name"]: row for table in ("st_pous", "st_types") for row in SEED["tables"][table]}
        if identity == "get_graph-fixture":
            value["nodes"] = [{"id": definitions[node["name"]]["id"], **node} for node in value["nodes"]]
        elif identity == "list_file_entities-fixture":
            value["entities"] = [{"id": definitions[node["name"]]["id"], **node} for node in value["entities"]]
        else:
            value["stateMachines"] = [{
                "id": row["id"], "pouName": row["name"], "pouType": row["pou_type"],
                "filePath": row["file_path"].removeprefix("$WORKSPACE/"),
                "startLine": row["start_line"], "endLine": row["end_line"],
            } for row in sorted(SEED["tables"]["st_pous"], key=lambda item: item["name"])
                if row["pou_type"] in {"PROGRAM", "FUNCTION_BLOCK"}]
        content["text"] = BASE.json_text(value)
    elif identity.startswith("statechart-"):
        view = identity.removeprefix("statechart-")
        if view == "full":
            value = TARGET["fsm"]["full"]
        elif view == "unknown":
            value = {"error": "Unknown statechart view: unknown", "uri": "st://statechart/FB_Pump", "view": view}
        else:
            value = next(item["expected"] for item in TARGET["fsm"]["unsupportedViews"] if item["view"] == view)
        result["result"]["contents"][0]["text"] = BASE.json_text(value)
    return result


def restore_native_database(workspace: Path, checks: Any, label: str) -> Path:
    """Prepare filesystem keys for this OS; captured IDs and non-path facts stay exact."""
    database = BASE.restore_database(workspace)
    with closing(sqlite3.connect(database)) as connection, connection:
        retained = {table: [row[1] for row in connection.execute("PRAGMA table_info(" + table + ")")
                            if row[1] not in {"path", "file_path", "target_file"}] for table in FACT_TABLES}
        def non_path_facts() -> dict:
            return {table: connection.execute(f"SELECT {','.join(columns)} FROM {table} ORDER BY rowid").fetchall()
                    for table, columns in retained.items()}
        before = non_path_facts()
        for table in FACT_TABLES:
            columns = {row[1] for row in connection.execute("PRAGMA table_info(" + table + ")")}
            for column in ("path", "file_path", "target_file"):
                if column not in columns:
                    continue
                for rowid, value in connection.execute(f"SELECT rowid,{column} FROM {table} WHERE {column} IS NOT NULL").fetchall():
                    updated = connection.execute(f"UPDATE {table} SET {column}=? WHERE rowid=?", (str(Path(value)), rowid))
                    if updated.rowcount != 1:
                        raise AssertionError(f"Fixture path update did not match exactly one row: {table}.{column}/{rowid}")
        checks.equal(label + "/native-file-keys", sorted(row[0] for row in connection.execute("SELECT path FROM st_files")), sorted(str(workspace / name) for name in SEED["sourceFiles"]))
        checks.equal(label + "/preserved-non-path-facts", non_path_facts(), before)
    return database


def native_expected_file_paths(value: Any) -> Any:
    """Instantiate only known fixture filesystem coordinates; IDs remain opaque."""
    if isinstance(value, dict):
        result = {}
        for key, item in value.items():
            if key in {"path", "file", "filePath"} and isinstance(item, str) and item.startswith("$WORKSPACE/") and item.removeprefix("$WORKSPACE/") in SEED["sourceFiles"]:
                result[key] = "$WORKSPACE" + os.sep + str(Path(item.removeprefix("$WORKSPACE/")))
            else:
                result[key] = native_expected_file_paths(item)
        return result
    if isinstance(value, list):
        return [native_expected_file_paths(item) for item in value]
    return value


def verify_corpus(binary: Path, timeout: float, checks: Any) -> None:
    with tempfile.TemporaryDirectory(prefix="st-product-corpus-") as temporary:
        workspace = Path(temporary).resolve()
        database = restore_native_database(workspace, checks, "corpus-fixture")
        with serving(binary, workspace, timeout, checks, "full-corpus") as server:
            server.wait_port()
            executed = set()
            for exchange in BASE.load("protocol.json"):
                request = {"jsonrpc": "2.0", "id": exchange["id"], "method": exchange["method"]}
                if "params" in exchange:
                    request["params"] = BASE.expanded(exchange["params"], workspace)
                try:
                    if "observation" in exchange:
                        observation = exchange["observation"]
                        actual = server.observe(request, observation["observedForMs"] / 1000)
                        checks.equal(f"corpus/{exchange['id']}", BASE.normalized(actual, workspace), observation["receivedResponses"])
                        continue
                    actual = server.request(request)
                    expected = native_expected_file_paths(comparable(target_response(exchange)))
                    checks.equal(f"corpus/{exchange['id']}", comparable(BASE.normalized(actual, workspace)), expected)
                    if exchange["method"] == "initialize":
                        server.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
                    if exchange["method"] == "tools/call" and isinstance(exchange.get("params"), dict):
                        name = exchange["params"].get("name")
                        if name != "stgraph_unknown":
                            executed.add(name)
                except Exception as error:
                    checks.failure(f"corpus/{exchange['id']}", error)
                    if server.process.poll() is not None or server.reader_error:
                        break
            checks.equal("coverage/legacy-eighteen-tools", sorted(executed), sorted({tool["name"] for tool in CATALOG["tools"]} - {"index", "batch_index", "obsidian_export"}))
        BASE.verify_database_release(database, checks)


def validation_issues(response: dict[str, Any]) -> Any:
    try:
        value = payload(response)
        error = value.get("error")
        if not isinstance(error, str):
            return None
        for candidate in (error, '"' + error + '"'):
            try:
                parsed = json.loads(candidate)
                if isinstance(parsed, str):
                    parsed = json.loads(parsed)
                if isinstance(parsed, list):
                    return parsed
            except json.JSONDecodeError:
                pass
    except (ValueError, KeyError, TypeError):
        pass
    return None


def verify_codecs(server: Server, checks: Any) -> None:
    for tool in BASE.load("accepted-codecs.json"):
        if tool["tool"] == "get_version":
            continue
        for case in tool["cases"]:
            if case["outcome"]["success"] or case["name"] == "arguments-missing":
                continue
            identity = f"codec/{tool['tool']}/{case['name']}"
            response = call(server, tool["tool"], case["input"], identity)
            if case["name"] in {"arguments-null", "arguments-array"}:
                captured = next(item for item in BASE.load("protocol.json") if item["id"] == "references-" + case["name"])
                expected = copy.deepcopy(captured["response"])
                expected["id"] = identity
                checks.equal(identity + "/transport-envelope", response, expected)
            else:
                checks.equal(identity, validation_issues(response), case["outcome"]["issues"])
    numeric = {(item["tool"], item["field"]): item for item in TARGET["numericFields"]}
    for field in BASE.load("policy-baseline.json")["numbers"]:
        target = numeric[(field["tool"], field["field"])]
        for case in field["cases"]:
            identity = f"D-INPUT/{field['tool']}/{field['field']}/{case['literal']}"
            arguments = copy.deepcopy(case["input"])
            request = {"jsonrpc": "2.0", "id": identity, "method": "tools/call", "params": {"name": field["tool"], "arguments": arguments}}
            if case["literal"] != "missing":
                raw = copy.deepcopy(request)
                raw["params"]["arguments"][field["field"]] = "__NUMERIC_LITERAL__"
                wire = BASE.json_text(raw).replace('"__NUMERIC_LITERAL__"', case["literal"])
                request = RawRequest(request, wire)
            response = server.request(request)
            expected = case["outcome"].get("issues")
            value = case["input"].get(field["field"])
            if case["outcome"]["success"] and type(value) in (int, float):
                if value != int(value) or not target["minimum"] <= value <= target["maximum"]:
                    expected = [target["invalidNumericIssue"]]
            checks.equal(identity, validation_issues(response), expected)


def verify_search(server: Server, database: Path, workspace: Path, checks: Any) -> None:
    with closing(sqlite3.connect(database)) as connection, connection:
        for case in TARGET["search"]["cases"]:
            connection.execute("INSERT INTO st_pous(id,name,pou_type,file_path,start_line,created_at,updated_at) VALUES('search-probe',?,'PROGRAM',?,1,1,1)", (case["subject"], str(workspace / "probe.st")))
            connection.commit()
            arguments = {key: case[key] for key in ("query", "useRegex", "caseSensitive")}
            arguments["type"] = "PROGRAM"
            if case["mode"] == "advanced":
                arguments["pouType"] = "PROGRAM"
            elif case["mode"] == "resolveFallback":
                arguments["mode"] = "resolve"
            response = call(server, "search", arguments, "search/" + case["name"])
            value = payload(response)
            rows = value.get("entities", value.get("pous", []))
            matches = any(row.get("name") == case["subject"] for row in rows)
            checks.equal("D-SEARCH-FLAGS/" + case["name"], matches, case["expectedMatch"])
            connection.execute("DELETE FROM st_pous WHERE id='search-probe'")
            connection.commit()
        for pattern in TARGET["search"]["invalidRegex"]:
            response = call(server, "search", {"query": pattern, "useRegex": True}, "regex-error/" + pattern)
            checks.require("D-SEARCH-FLAGS/invalid/" + pattern, response.get("result", {}).get("isError") is True, response)


def verify_pagination(server: Server, checks: Any) -> None:
    cursor = None
    ids = []
    for page in range(8):
        arguments = {"limit": 1}
        if cursor is not None:
            arguments["cursor"] = cursor
        value = payload(call(server, "get_graph", arguments, f"graph-page-{page}"))
        checks.require(f"D-PAGINATION/page-{page}/shared-budget", len(value["nodes"]) <= 1, value)
        checks.equal(f"D-PAGINATION/page-{page}/total", value["total"], 4)
        ids.extend(node["id"] for node in value["nodes"])
        cursor = value.get("nextCursor")
        if cursor is None:
            break
        checks.equal(f"D-PAGINATION/page-{page}/cursor", cursor, f"g1:{len(ids)}")
    checks.equal("D-PAGINATION/complete-unique-enumeration", ids, ["pou-pump", "pou-helper", "pou-main", "type-mode"])
    for cursor in TARGET["pagination"]["cursors"]:
        if "error" not in cursor:
            continue
        response = call(server, "get_graph", {"cursor": cursor["input"]}, "bad-cursor/" + cursor["input"])
        checks.require("D-PAGINATION/reject/" + cursor["input"], response.get("result", {}).get("isError") is True and cursor["error"] in str(payload(response)), response)


def verify_targets(binary: Path, timeout: float, checks: Any) -> None:
    with tempfile.TemporaryDirectory(prefix="st-product-targets-") as temporary:
        workspace = Path(temporary).resolve()
        database = restore_native_database(workspace, checks, "target-fixture")
        with serving(binary, workspace, timeout, checks, "target-contracts") as server:
            initialize(server)
            verify_codecs(server, checks)
            verify_search(server, database, workspace, checks)
            verify_pagination(server, checks)
            missing = workspace / "missing-workspace"
            response = call(server, "search", {"query": "", "directory": str(missing)}, "missing-workspace")
            checks.require("D-WORKSPACE/missing-is-rejected", response.get("result", {}).get("isError") is True, response)
            checks.require("D-WORKSPACE/no-implicit-create", not missing.exists())
        BASE.verify_database_release(database, checks)


def verify_negotiation_and_early_eof(binary: Path, timeout: float, checks: Any) -> None:
    for fixture in BASE.load("negotiation.json"):
        version = fixture["requestedProtocolVersion"]
        with tempfile.TemporaryDirectory(prefix="st-product-negotiate-") as temporary:
            server = Server(binary, Path(temporary).resolve(), timeout, explicit_serve=False)
            try:
                expected = target_response({"response": fixture["response"], "method": "initialize", "id": "initialize"})
                actual = server.request({"jsonrpc": "2.0", "id": expected["id"], "method": "initialize", "params": fixture["request"]})
                checks.equal(f"negotiation/{version}", actual, expected)
                server.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
            finally:
                BASE.verify_close(server, checks, f"shutdown/no-args-{version}")
    for ready in (False, True):
        with tempfile.TemporaryDirectory(prefix="st-product-eof-") as temporary:
            server = Server(binary, Path(temporary).resolve(), timeout)
            try:
                if ready:
                    server.wait_port()
            finally:
                BASE.verify_close(server, checks, f"shutdown/early-eof-port-ready-{ready}")


def http(url: str, method: str = "GET", body: Any = None) -> tuple[int, str, bytes]:
    request = urllib.request.Request(url, method=method)
    if body is not None:
        request.data = BASE.json_text(body).encode("utf-8")
        request.add_header("Content-Type", "application/json")
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    try:
        response = opener.open(request, timeout=10)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        content = response.read(BASE.MAX_LINE + 1)
        if len(content) > BASE.MAX_LINE:
            raise ValueError("HTTP response exceeds 16 MiB")
        return response.status, response.headers.get("Content-Type", ""), content


def verify_assets(base: str, checks: Any) -> dict[str, Any]:
    status, mime, body = http(base + "/")
    checks.equal("http/root-status", status, 200)
    checks.require("http/root-real-ui", mime.startswith("text/html") and b'<canvas id="stgraph_canvas"' in body and b"/assets/stgraph_ui.js" in body)
    local_index = ROOT / "src/ui/dist/index.html"
    if not local_index.is_file():
        raise FileNotFoundError("Build the genuine UI before product acceptance")
    checks.equal("http/root-build-bytes", body, local_index.read_bytes())
    for route in ("/index.html", "/workspace/review"):
        route_status, route_mime, route_body = http(base + route)
        checks.equal("http/route" + route, (route_status, route_mime, route_body), (200, mime, body))
    references = re.findall(r'''(?:src|href)=["']([^"']+)["']''', body.decode("utf-8"))
    assets = list(dict.fromkeys(urllib.parse.urlsplit(urllib.parse.urljoin(base + "/", reference)).path for reference in references if "/assets/" in reference))
    checks.require("http/embedded-assets-present", bool(assets))
    checks.require("http/embedded-wasm-present", "/assets/stgraph_ui_bg.wasm" in assets)
    hashes = []
    for route in assets:
        status, mime, content = http(base + route)
        checks.equal("http/asset-status" + route, status, 200)
        local = ROOT / "src/ui/dist" / route.lstrip("/")
        checks.equal("http/asset-build-bytes" + route, content, local.read_bytes())
        expected_mime = {".js": {"application/javascript", "text/javascript"}, ".css": {"text/css"}, ".wasm": {"application/wasm"}}.get(local.suffix)
        if expected_mime:
            checks.require("http/asset-mime" + route, mime.split(";")[0] in expected_mime, mime)
        if local.suffix == ".wasm":
            checks.require("http/wasm-module-header", content[:8] == b"\x00asm\x01\x00\x00\x00")
        hashes.append({"path": route, "bytes": len(content), "sha256": hashlib.sha256(content).hexdigest()})
    for route in ("/api/does-not-exist", "/assets/does-not-exist.js"):
        status, mime, content = http(base + route)
        checks.equal("http/missing" + route, status, 404)
        checks.require("http/no-spa-for-missing" + route, not mime.startswith("text/html") and b"<!doctype" not in content.lower())
    return {"indexBytes": len(body), "indexSha256": hashlib.sha256(body).hexdigest(), "assets": hashes}


class WebSocket:
    def __init__(self, port: int, timeout: float) -> None:
        self.socket = socket.create_connection(("127.0.0.1", port), timeout=timeout)
        self.buffer = bytearray()
        key = base64.b64encode(os.urandom(16)).decode("ascii")
        self.socket.sendall((f"GET /ws HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n").encode("ascii"))
        try:
            while b"\r\n\r\n" not in self.buffer:
                chunk = self.socket.recv(4096)
                if not chunk:
                    raise EOFError("WebSocket closed during upgrade")
                self.buffer.extend(chunk)
                if len(self.buffer) > 65536:
                    raise ValueError("WebSocket handshake exceeds bound")
            header, remaining = bytes(self.buffer).split(b"\r\n\r\n", 1)
            self.buffer = bytearray(remaining)
            if not header.startswith(b"HTTP/1.1 101 "):
                raise ValueError(f"WebSocket upgrade failed: {header!r}")
            headers = dict(line.split(b":", 1) for line in header.split(b"\r\n")[1:])
            headers = {key.lower(): value.strip() for key, value in headers.items()}
            expected = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode("ascii")).digest())
            if headers.get(b"sec-websocket-accept") != expected:
                raise ValueError("WebSocket accept digest mismatch")
        except BaseException:
            self.socket.close()
            raise

    def _read(self, length: int) -> bytes:
        while len(self.buffer) < length:
            chunk = self.socket.recv(min(65536, length - len(self.buffer)))
            if not chunk:
                raise EOFError("WebSocket closed before expected event")
            self.buffer.extend(chunk)
        value = bytes(self.buffer[:length])
        del self.buffer[:length]
        return value

    def send_frame(self, opcode: int, content: bytes) -> None:
        length = len(content)
        prefix = bytes([0x80 | opcode])
        prefix += bytes([0x80 | length]) if length < 126 else bytes([0x80 | 126]) + struct.pack("!H", length)
        mask = os.urandom(4)
        self.socket.sendall(prefix + mask + bytes(value ^ mask[index % 4] for index, value in enumerate(content)))

    def send(self, value: Any) -> None:
        self.send_frame(1, BASE.json_text(value).encode("utf-8"))

    def receive(self) -> dict[str, Any]:
        content = bytearray()
        started = False
        while True:
            first, second = self._read(2)
            opcode, final = first & 15, bool(first & 128)
            if second & 128 or first & 112:
                raise ValueError("Invalid server WebSocket frame flags")
            length = second & 127
            if length == 126:
                length = struct.unpack("!H", self._read(2))[0]
            elif length == 127:
                length = struct.unpack("!Q", self._read(8))[0]
            if length + len(content) > 1024 * 1024:
                raise ValueError("Telemetry message exceeds 1 MiB")
            chunk = self._read(length)
            if opcode == 9:
                self.send_frame(10, chunk)
                continue
            if opcode == 8:
                raise EOFError(f"WebSocket closed: {chunk!r}")
            if opcode == 10:
                continue
            if opcode not in ({1} if not started else {0}):
                raise ValueError(f"Unexpected WebSocket opcode {opcode}")
            content.extend(chunk)
            started = True
            if final:
                return json.loads(content)

    def close(self) -> None:
        try:
            self.send_frame(8, struct.pack("!H", 1000))
        except OSError:
            pass
        finally:
            self.socket.close()


def telemetry_until(ws: WebSocket, predicate: Any, timeout: float) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    deadline = time.monotonic() + timeout
    envelopes, events = [], []
    while time.monotonic() < deadline:
        ws.socket.settimeout(max(0.01, deadline - time.monotonic()))
        message = ws.receive()
        envelopes.append(message)
        events.extend(message.get("events", []))
        if predicate(envelopes, events):
            return envelopes, events
    raise TimeoutError("Expected telemetry event did not arrive")


SOURCES = {
    "_common.st": "FUNCTION_BLOCK Child\nVAR_INPUT\n Value : INT;\nEND_VAR\nEND_FUNCTION_BLOCK\n",
    "main.st": "(* Русский 😀 *) PROGRAM Main\r\nVAR\r\n instance : Child;\r\nEND_VAR\r\ninstance(Value := 3);\r\nEND_PROGRAM\r\n",
    "types.st": "TYPE T_Mode : (Idle, Running);\nEND_TYPE\n",
}
FACT_TABLES = ("st_files", "st_pous", "st_types", "st_variables", "st_variable_lists", "st_fields", "st_relationships", "st_symbolic_references", "st_diagnostics")


def source_files(workspace: Path) -> None:
    for name, content in SOURCES.items():
        (workspace / name).write_bytes(content.encode("utf-8"))


def facts(workspace: Path, omit_clocks: bool = True) -> dict[str, Any]:
    with closing(sqlite3.connect(workspace / ".code-graph-rag/st-graph.db")) as connection, connection:
        connection.row_factory = sqlite3.Row
        output = {}
        for table in FACT_TABLES:
            rows = []
            for row in connection.execute("SELECT * FROM " + table):
                value = {key: BASE.normalized_fact_field(key, row[key], workspace) for key in row.keys() if not omit_clocks or key not in {"created_at", "updated_at", "last_indexed"}}
                if isinstance(value.get("metadata"), str):
                    value["metadata"] = json.loads(value["metadata"])
                rows.append(value)
            output[table] = sorted(rows, key=lambda row: json.dumps(row, ensure_ascii=False, sort_keys=True))
    return output


def paired_comparable_facts(snapshot: dict[str, Any], runtime: str, stage: str) -> dict[str, Any]:
    versions = {"bun": PAIR.BASELINE_INDEX_VERSION, "rust": PAIR.CANDIDATE_INDEX_VERSION}
    if runtime not in versions or stage not in {"full", "edit", "delete"}:
        raise ValueError(f"Unknown paired corpus runtime/stage: {runtime}/{stage}")
    result = PAIR.comparable_facts(snapshot, versions[runtime])
    prefix = f"paired/{runtime}/{stage}/D-SCOPED-IDENTITY"

    def require_equal(label: str, actual: Any, expected: Any) -> None:
        if actual != expected:
            raise RuntimeError(f"{prefix}/{label}: expected {expected!r}, got {actual!r}")

    paths = {name: "$WORKSPACE" + os.sep + name for name in SOURCES}
    require_equal(
        "source-files", sorted(row["path"] for row in result["st_files"]),
        sorted(path for name, path in paths.items() if stage != "delete" or name != "types.st"),
    )
    enum_file = paths["types.st"]
    if stage == "delete":
        for table in FACT_TABLES:
            field = "path" if table == "st_files" else "file_path"
            require_equal("deleted-owner/" + table, [row for row in result[table] if row.get(field) == enum_file], [])
        return result

    owner = "T_Mode"
    owner_id = f"st:type:{enum_file}:{owner}"
    members = ("Idle", "Running")
    legacy_ids = {name: f"st:{enum_file}:{name}" for name in members}
    expected_ids = {
        name: f"st:{enum_file}:{owner}.{name}" if runtime == "rust" else legacy_ids[name]
        for name in members
    }
    definitions = [row for row in result["st_pous"] if row["file_path"] == enum_file]
    require_equal(
        "member-identities",
        sorted((row["name"], row["pou_type"], row["id"], row["namespace"]) for row in definitions),
        [(name, "ENUM_MEMBER", expected_ids[name], owner) for name in members],
    )
    require_equal(
        "owner-identity",
        [(row["name"], row["id"]) for row in result["st_types"] if row["file_path"] == enum_file],
        [(owner, owner_id)],
    )
    contains = [row for row in result["st_relationships"] if row["file_path"] == enum_file and row["type"] == "CONTAINS"]
    require_equal(
        "contains-identities",
        sorted((row["id"], row["from_id"], row["to_id"]) for row in contains),
        [(f"st:rel:{enum_file}:{owner}->{enum_file}:{owner}.{name}", owner_id, expected_ids[name]) for name in members],
    )
    if runtime == "rust":
        for row in definitions:
            row["id"] = legacy_ids[row["name"]]
        remap = {expected_ids[name]: legacy_ids[name] for name in members}
        for row in contains:
            row["to_id"] = remap[row["to_id"]]
        for table in ("st_pous", "st_relationships"):
            result[table].sort(key=lambda row: json.dumps(row, ensure_ascii=False, sort_keys=True))
    return result


def persisted_lsp_path(workspace: Path) -> list[tuple[str]]:
    with closing(sqlite3.connect(workspace / ".code-graph-rag/st-graph.db")) as connection:
        return connection.execute("SELECT value FROM st_meta WHERE key='lspPath'").fetchall()


def require_success(response: dict[str, Any]) -> dict[str, Any]:
    value = payload(response)
    if response["result"].get("isError") or value.get("error") or value.get("success") is False:
        raise AssertionError(f"Operation failed: {value}")
    return value


def wait_batch(server: Server, identity: str, directory: Path, timeout: float) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        value = require_success(call(server, "batch_index", {"sessionId": identity, "statusOnly": True, "directory": str(directory)}, "poll/" + identity))
        if value["status"] not in {"running", "idle"}:
            return value
        time.sleep(0.02)
    raise TimeoutError(f"Batch {identity} did not reach a terminal outcome")


def verify_export_cli(binary: Path, workspace: Path, timeout: float, checks: Any) -> None:
    environment = os.environ.copy()
    environment.update(PATH=str(workspace / "no-runtime-on-path"), TRUST_LSP_PATH=str(workspace / "missing-trust-lsp"))
    vault = workspace / "cli-vault"
    result = subprocess.run([str(binary), "export-obsidian", str(workspace), str(vault), "--full", "--no-mermaid"], cwd=workspace, env=environment, capture_output=True, timeout=timeout)
    checks.equal("cli/export-real/exit", result.returncode, 0)
    checks.require("cli/export-real/summary", bool(result.stdout) and b"error" not in result.stderr.lower(), result.stdout.decode("utf-8", errors="replace"))
    pages = list(vault.rglob("*.md"))
    checks.require("cli/export-real/pages", len(pages) >= 4, [str(page.relative_to(vault)) for page in pages])
    checks.require("cli/export-real/no-mermaid", all(b"```mermaid" not in page.read_bytes() for page in pages))
    for case in BASE.load("cli.json"):
        if not case["args"] or case["args"][0] != "export-obsidian":
            continue
        result = subprocess.run([str(binary), *case["args"]], cwd=workspace, env=environment, capture_output=True, timeout=timeout)
        checks.equal("cli/export-codec/" + BASE.json_text(case["args"]), {"exitCode": result.returncode, "stdout": result.stdout.decode(), "stderr": result.stderr.decode()}, {key: case[key] for key in ("exitCode", "stdout", "stderr")})


def verify_real_product(binary: Path, trust: Path, timeout: float, checks: Any) -> dict[str, Any]:
    with tempfile.TemporaryDirectory(prefix="st-product-real-") as temporary, ExitStack() as process_handles:
        workspace = Path(temporary).resolve()
        source_files(workspace)
        observed_processes = {}
        with serving(binary, workspace, timeout, checks, "real-product", trust) as server:
            initialize(server)
            info = server.wait_port()
            base = f"http://127.0.0.1:{info['port']}"
            assets = verify_assets(base, checks)
            status, _, body = http(base + "/healthz")
            checks.equal("http/health-cold", (status, json.loads(body)), (200, {"ok": True, "clients": 0}))
            checks.equal("D-RUNTIME/no-child-on-health", BASE.child_process_ids(server.process.pid), [])
            ws = WebSocket(info["port"], timeout)
            try:
                envelopes, events = telemetry_until(ws, lambda _, events: any(event["kind"] == "server_started" for event in events), timeout)
                reset = next(item for item in envelopes if item["type"] == "telemetry_reset")
                stream_id = reset["streamId"]
                checks.require("D-TELEMETRY/reset-schema", reset["schemaVersion"] == 2 and re.fullmatch(r"[0-9a-f]{32}", stream_id) is not None, reset)
                started = next(item for item in events if item["kind"] == "server_started")
                checks.require("D-RUNTIME/native-identity", started["runtime"]["kind"] == "rust" and "bunVersion" not in started and started["schemaVersion"] == 2, started)
                first = require_success(call(server, "index", {"lspPath": str(trust), "directory": str(workspace)}, "real-index", progress=True))
                checks.equal("real-index/parsed-files", first["stats"]["indexedFiles"], len(SOURCES))
                checks.equal("real-index/errors", first["stats"]["errors"], 0)
                checks.equal("real-index/exact-persisted-lsp-path", persisted_lsp_path(workspace), [(str(trust),)])
                snapshot = facts(workspace)
                checks.equal("real-index/actual-pou-symbols", sorted((row["name"], row["pou_type"]) for row in snapshot["st_pous"]), [("Child", "FUNCTION_BLOCK"), ("Idle", "ENUM_MEMBER"), ("Main", "PROGRAM"), ("Running", "ENUM_MEMBER")])
                checks.equal("real-index/actual-type-symbols", [row["name"] for row in snapshot["st_types"]], ["T_Mode"])
                checks.require("real-index/semantic-calls", any(row["type"] == "CALLS" for row in snapshot["st_relationships"]), snapshot["st_relationships"])
                checks.require("real-index/progress-notifications", any(item["method"] == "notifications/progress" for item in server.notifications))
                children = BASE.child_process_ids(server.process.pid)
                checks.equal("D-RUNTIME/exactly-owned-trust-child", len(children), 1)
                for pid in children:
                    observed_processes[pid] = process_handles.enter_context(BASE.watch_process(pid))
                envelopes, events = telemetry_until(ws, lambda _, events: any(event["kind"] == "index_done" for event in events), timeout)
                checks.require("D-TELEMETRY/events-schema", all(item.get("schemaVersion") == 2 and item.get("streamId") == stream_id for item in envelopes))
                storage = next(event for event in events if event["kind"] == "sqlite_stats")
                checks.equal("D-TELEMETRY/storage-counts", {key: storage[key] for key in ("pous", "variables", "types", "relationships", "files")}, {key: len(snapshot[table]) for key, table in (("pous", "st_pous"), ("variables", "st_variables"), ("types", "st_types"), ("relationships", "st_relationships"), ("files", "st_files"))})
                checks.require("D-TELEMETRY/storage-real-bytes", storage["dbBytes"] > 0)
                checks.equal("D-TELEMETRY/file-completion-count", len([item for item in events if item["kind"] == "index_file_done"]), len(SOURCES))
                ws.send({"type": "replay", "streamId": "foreign-stream", "sinceId": 2**53 - 1})
                replay, replay_events = telemetry_until(ws, lambda envelopes, events: any(item["type"] == "telemetry_reset" for item in envelopes) and any(event["kind"] == "server_started" for event in events), timeout)
                checks.require("D-TELEMETRY/foreign-stream-replays-origin", any(item.get("streamId") == stream_id and item["type"] == "telemetry_reset" for item in replay))
                ids = [event["id"] for event in replay_events]
                checks.require("D-TELEMETRY/replay-ordered-unique", ids == sorted(set(ids)), ids)
            finally:
                ws.close()
            unchanged = require_success(call(server, "index", {}, "real-noop"))
            checks.equal("real-index/unchanged-skip", (unchanged["stats"]["indexedFiles"], unchanged["stats"]["skippedFiles"]), (0, len(SOURCES)))
            checks.equal("real-index/unchanged-facts", facts(workspace), snapshot)
            checks.equal("real-index/unchanged-lsp-path", persisted_lsp_path(workspace), [(str(trust),)])
            started = require_success(call(server, "batch_index", {"sessionId": "acceptance-full", "fullScan": True, "maxFilesPerBatch": 1}, "batch-full"))
            completed = wait_batch(server, started["sessionId"], workspace, timeout)
            checks.equal("batch/completed-status", completed["status"], "completed")
            checks.equal("batch/completed-count", completed["result"]["indexedFiles"], len(SOURCES))
            checks.equal("batch/no-semantic-drift", facts(workspace), snapshot)
            for number in range(8):
                (workspace / f"extra-{number}.st").write_text(f"PROGRAM Extra{number}\nEND_PROGRAM\n", encoding="utf-8")
            started = require_success(call(server, "batch_index", {"sessionId": "acceptance-abort", "fullScan": True}, "batch-abort-start"))
            foreign = workspace / "other-workspace"
            foreign.mkdir()
            wrong = payload(call(server, "batch_index", {"sessionId": started["sessionId"], "abort": True, "directory": str(foreign)}, "batch-abort-foreign"))
            checks.equal("D-WORKSPACE/batch-abort-owner", wrong.get("error"), "Session 'acceptance-abort' not found")
            missing = workspace / "missing-workspace"
            wrong = call(server, "batch_index", {"sessionId": started["sessionId"], "statusOnly": True, "directory": str(missing)}, "batch-poll-missing")
            checks.require("D-WORKSPACE/batch-poll-validates-directory", wrong.get("result", {}).get("isError") is True and not missing.exists(), wrong)
            abort_reply = call(server, "batch_index", {"sessionId": started["sessionId"], "abort": True, "directory": str(workspace)}, "batch-abort")
            aborted = payload(abort_reply)
            checks.equal("D-CANCEL/abort-stable-outcome", aborted["status"], "aborted")
            checks.require("D-CANCEL/abort-error-envelope", abort_reply.get("result", {}).get("isError") is True and aborted.get("error") == "Indexing aborted by user", abort_reply)
            stable = facts(workspace, omit_clocks=False)
            time.sleep(0.1)
            checks.equal("D-CANCEL/no-file-commit-after-abort-return", facts(workspace, omit_clocks=False), stable)
            for path in workspace.glob("extra-*.st"):
                path.unlink()
            require_success(call(server, "index", {"directory": str(workspace)}, "post-abort-cleanup"))
            vault = workspace / "vault"
            export_args = {"vaultPath": str(vault), "mode": "full", "includeMermaid": True}
            exported = require_success(call(server, "obsidian_export", export_args, "real-export"))
            checks.require("real-export/pages-published", exported["filesWritten"] >= 6 and exported["pousExported"] == 4 and exported["typesExported"] == 1, exported)
            pages = {path.relative_to(vault).as_posix(): path.read_bytes() for path in vault.rglob("*.md")}
            checks.require("real-export/source-and-links", any(b"instance(Value := 3)" in content for content in pages.values()) and any(b"[[" in content for content in pages.values()))
            incremental = require_success(call(server, "obsidian_export", {**export_args, "mode": "incremental"}, "export-unchanged"))
            checks.equal("real-export/unchanged-index-rewritten", (incremental["filesWritten"], incremental["indexWritten"]), (1, True))
            checks.equal("real-export/unchanged-entities-skipped", (incremental["filesSkipped"], incremental["pousExported"], incremental["typesExported"]), (5, 0, 0))
            checks.equal("real-export/unchanged-page-bytes", {path.relative_to(vault).as_posix(): path.read_bytes() for path in vault.rglob("*.md")}, pages)
            owned_name = next(name for name, content in pages.items() if b"instance(Value := 3)" in content)
            owned = vault / owned_name
            edited = owned.read_bytes() + b"\nUser edit\n"
            owned.write_bytes(edited)
            conflict = call(server, "obsidian_export", {**export_args, "mode": "incremental"}, "export-conflict")
            checks.require("D-EXPORT-REPAIR/edited-page-conflict", conflict.get("result", {}).get("isError") is True, conflict)
            checks.equal("D-EXPORT-REPAIR/edit-preserved", owned.read_bytes(), edited)
            require_success(call(server, "obsidian_export", export_args, "export-full-repair"))
            checks.equal("D-EXPORT-REPAIR/full-repairs-owned", owned.read_bytes(), pages[owned_name])
            (workspace / "main.st").write_bytes(SOURCES["main.st"].replace("3)", "7)").encode("utf-8"))
            conflict = call(server, "obsidian_export", export_args, "export-source-conflict")
            checks.require("D-EXPORT-SNAPSHOT/reject-stale-source", conflict.get("result", {}).get("isError") is True and "Source no longer matches" in str(payload(conflict)), conflict)
            checks.equal("D-EXPORT-SNAPSHOT/no-mixed-revision-publication", {path.relative_to(vault).as_posix(): path.read_bytes() for path in vault.rglob("*.md")}, pages)
            (workspace / "main.st").write_bytes(SOURCES["main.st"].encode("utf-8"))
            for route in ("/api/analytics/hotspots", "/api/analytics/health", "/api/graph/snapshot"):
                status, _, body = http(base + route)
                value = json.loads(body)
                checks.equal("http/read-status" + route, status, 200)
                if route.endswith("snapshot"):
                    checks.require("http/real-graph", len(value["nodes"]) == 4 and len(value["edges"]) >= 2, value)
                elif route.endswith("health"):
                    checks.equal("http/real-analytics-health", value["totalNodes"], 4)
                else:
                    checks.require("http/real-hotspots", bool(value), value)
            status, _, body = http(base + "/api/actions/index", "POST", {"mode": "incremental"})
            checks.equal("http/index-action", (status, json.loads(body)), (200, {"ok": True}))
            sessions = payload(call(server, "batch_index", {"statusOnly": True}, "http-index-sessions"))
            for session in sessions["sessions"]:
                if session["status"] in {"running", "idle"}:
                    value = wait_batch(server, session["sessionId"], workspace, timeout)
                    checks.equal("http/index-action-completion", value["status"], "completed")
            status, _, body = http(base + "/api/actions/obsidian?" + urllib.parse.urlencode({"vaultPath": str(workspace / "http-vault")}), "POST")
            value = json.loads(body)
            checks.require("http/export-action", status == 200 and value.get("ok") is True and value.get("filesWritten", 0) >= 6, value)
            status, _, body = http(base + "/api/actions/index?" + urllib.parse.urlencode({"directory": str(missing)}), "POST", {"mode": "full"})
            checks.require("D-WORKSPACE/http-invalid-no-create", status >= 400 and not missing.exists() and "error" in json.loads(body), body)
            graph = payload(call(server, "get_graph", {}, "active-after-invalid-http"))
            checks.equal("D-WORKSPACE/failed-action-preserves-active", graph["total"], 5)
            checks.equal("coverage/complete-tool-count", len({tool["name"] for tool in CATALOG["tools"]}), 21)
            for pid in BASE.child_process_ids(server.process.pid):
                if pid not in observed_processes:
                    observed_processes[pid] = process_handles.enter_context(BASE.watch_process(pid))
        checks.equal("D-RUNTIME/trust-child-reaped-on-EOF", [pid for pid, running in observed_processes.items() if running()], [])
        checks.equal("D-RUNTIME/no-orphan-after-EOF", BASE.child_process_ids(server.process.pid), [])
        before_restart = facts(workspace, omit_clocks=False)
        with serving(binary, workspace, timeout, checks, "real-product-restart", environment_overrides={"TRUST_LSP_PATH": ""}) as server:
            initialize(server)
            unchanged = require_success(call(server, "index", {}, "cold-noop-stored-lsp"))
            checks.equal("real-index/cold-noop-stored-lsp-skip", (unchanged["stats"]["indexedFiles"], unchanged["stats"]["skippedFiles"]), (0, len(SOURCES)))
            checks.equal("real-index/cold-noop-stored-lsp-facts-and-timestamps", facts(workspace, omit_clocks=False), before_restart)
            checks.equal("real-index/cold-noop-exact-persisted-lsp-path", persisted_lsp_path(workspace), [(str(trust),)])
            unchanged = require_success(call(server, "index", {"lspPath": str(trust)}, "cold-noop-explicit-lsp"))
            checks.equal("real-index/cold-noop-explicit-lsp-skip", (unchanged["stats"]["indexedFiles"], unchanged["stats"]["skippedFiles"]), (0, len(SOURCES)))
            checks.equal("real-index/cold-noop-explicit-lsp-facts-and-timestamps", facts(workspace, omit_clocks=False), before_restart)
            checks.equal("D-RUNTIME/cold-noop-keeps-analyzer-lazy", BASE.child_process_ids(server.process.pid), [])
            before_reset = facts(workspace)
            reset = require_success(call(server, "reset_graph", {"force": True}, "reset-before-unchanged-reindex"))
            checks.require("real-reset/deleted-populated-graph", reset["deletedEntities"] > 0 and reset["deletedRelationships"] > 0, reset)
            checks.equal("real-reset/all-fact-tables-empty", facts(workspace), {table: [] for table in FACT_TABLES})
            reindexed = require_success(call(server, "index", {"lspPath": str(trust)}, "unchanged-after-reset"))
            checks.equal("real-reset/unchanged-sources-reindexed", (reindexed["stats"]["indexedFiles"], reindexed["stats"]["skippedFiles"], reindexed["stats"]["errors"]), (len(SOURCES), 0, 0))
            checks.equal("real-reset/restored-all-semantic-rows", facts(workspace), before_reset)
            children = BASE.child_process_ids(server.process.pid)
            checks.equal("real-reset/exactly-owned-trust-child", len(children), 1)
            reindex_processes = {pid: process_handles.enter_context(BASE.watch_process(pid)) for pid in children}
        checks.equal("real-reset/trust-child-reaped-on-EOF", [pid for pid, running in reindex_processes.items() if running()], [])
        verify_export_cli(binary, workspace, timeout, checks)
        BASE.verify_database_release(workspace / ".code-graph-rag/st-graph.db", checks)
        return {"embeddedUi": assets, "realTrustTools": ["index", "batch_index", "reset_graph", "obsidian_export"], "realTrustSourceFiles": list(SOURCES)}


def verify_paired(binary: Path, baseline: Path, trust: Path, timeout: float, checks: Any) -> dict[str, Any]:
    snapshots = {}
    for name, executable in (("bun", baseline), ("rust", binary)):
        with tempfile.TemporaryDirectory(prefix="st-product-paired-" + name + "-") as temporary:
            workspace = Path(temporary).resolve()
            source_files(workspace)
            with serving(executable, workspace, timeout, checks, "paired-" + name, trust) as server:
                initialize(server)
                first = require_success(call(server, "index", {"lspPath": str(trust)}, "paired-index"))
                checks.equal("paired/" + name + "/indexed-files", first["stats"]["indexedFiles"], len(SOURCES))
                snapshots[name] = {"full": facts(workspace)}
                (workspace / "main.st").write_bytes(SOURCES["main.st"].replace("3)", "4)").encode("utf-8"))
                edited = require_success(call(server, "index", {}, "paired-edit"))
                checks.equal("paired/" + name + "/edited-files", edited["stats"]["indexedFiles"], 1)
                snapshots[name]["edit"] = facts(workspace)
                (workspace / "types.st").unlink()
                deleted = require_success(call(server, "index", {"lspPath": str(trust)}, "paired-delete"))
                checks.equal("paired/" + name + "/removed-file/captured-absolute-path", deleted["stats"]["removedFiles"], [str(workspace / "types.st")])
                snapshots[name]["delete"] = facts(workspace)
    for stage in ("full", "edit", "delete"):
        expected = paired_comparable_facts(snapshots["bun"][stage], "bun", stage)
        actual = paired_comparable_facts(snapshots["rust"][stage], "rust", stage)
        checks.require("paired/" + stage + "/D-SCOPED-IDENTITY-contract", True)
        for table in FACT_TABLES:
            checks.equal("paired/" + stage + "/" + table, actual[table], expected[table])
    return {
        "baselineArtifact": artifact(baseline), "comparedTables": list(FACT_TABLES),
        "stages": ["full", "edit", "delete"],
        "extractionVersions": {"bun": PAIR.BASELINE_INDEX_VERSION, "rust": PAIR.CANDIDATE_INDEX_VERSION},
        "intentionalDeltas": {"D-SCOPED-IDENTITY": {"file": "types.st", "owner": "T_Mode", "members": ["Idle", "Running"], "validatedFields": ["member id/name/kind/namespace", "owner id/name", "CONTAINS id/from_id/to_id"], "comparisonRemap": ["two member IDs", "their two CONTAINS.to_id endpoints"]}},
        "normalization": "Temporary workspace prefix and database clocks; metadata JSON decoded. Each runtime must persist its exact extraction version before the shared version marker is applied. The known enum IDs and containment endpoints are validated against each runtime's exact D-SCOPED-IDENTITY contract before comparison; only those two candidate IDs and their two endpoints map to legacy values. All remaining IDs, facts, hashes, nulls and arrays are preserved.",
    }


def verify_source_limits(binary: Path, trust: Path, timeout: float, checks: Any) -> None:
    maximum = 4 * 1024 * 1024
    with tempfile.TemporaryDirectory(prefix="st-product-source-budget-") as temporary:
        workspace = Path(temporary).resolve()
        database = restore_native_database(workspace, checks, "D-SOURCE-LIMIT/seed")
        with closing(sqlite3.connect(database)) as connection, connection:
            connection.execute("INSERT OR REPLACE INTO st_meta (key,value) VALUES ('lspPath',?)", (str(trust),))
            for name, source in SEED["sourceFiles"].items():
                updated = connection.execute("UPDATE st_files SET hash=? WHERE path=?", (
                    hashlib.sha256(source.encode("utf-8")).hexdigest(), str(workspace / name)))
                checks.equal("D-SOURCE-LIMIT/seed-hash-update/" + name, updated.rowcount, 1)
        path = workspace / "FB_Pump.st"
        original = path.read_bytes()
        path.write_bytes(original + b" " * (maximum - len(original)))

        def persisted() -> dict:
            with closing(sqlite3.connect(database)) as connection, connection:
                connection.row_factory = sqlite3.Row
                return {table: sorted([dict(row) for row in connection.execute(f"SELECT * FROM {table}")],
                                      key=lambda row: json.dumps(row, sort_keys=True)) for table in FACT_TABLES}

        with serving(binary, workspace, timeout, checks, "source-limits") as server:
            initialize(server)
            exact = call(server, "get_entity_source", {"entityName": "FB_Pump", "contextLines": 0}, "source-exact-limit")
            checks.require("D-SOURCE-LIMIT/exact-boundary-current-source", not exact.get("result", {}).get("isError") and "FUNCTION_BLOCK FB_Pump" in str(payload(exact)), exact)
            with path.open("ab") as output:
                output.write(b" ")
            before = persisted()
            exceeded = call(server, "get_entity_source", {"entityName": "FB_Pump"}, "source-over-limit")
            checks.require("D-SOURCE-LIMIT/get-source-explicit-error", exceeded.get("result", {}).get("isError") is True and "4194304-byte input limit" in str(payload(exceeded)), exceeded)
            vault = workspace / "oversized-vault"
            exported = call(server, "obsidian_export", {"vaultPath": str(vault)}, "export-over-limit")
            checks.require("D-SOURCE-LIMIT/export-explicit-error", exported.get("result", {}).get("isError") is True and "4194304-byte input limit" in str(payload(exported)), exported)
            checks.equal("D-SOURCE-LIMIT/export-no-partial-pages", list(vault.rglob("*.md")), [])
            checks.equal("D-SOURCE-LIMIT/failed-export-keeps-all-persisted-facts-and-timestamps", persisted(), before)
            indexed = call(server, "index", {"filePaths": [str(path)], "forceReindex": True, "lspPath": str(trust)}, "index-over-limit")
            value = payload(indexed)
            checks.require("D-SOURCE-LIMIT/index-explicit-file-failure", indexed.get("result", {}).get("isError") is True and value.get("success") is False and value.get("stats", {}).get("errors") == 1 and "4194304-byte input limit" in str(value.get("stats", {}).get("failedFiles")), value)
            expected = copy.deepcopy(before)
            for row in expected["st_files"]:
                if row["path"] == str(path):
                    row["index_version"] = 0
            checks.equal("D-SOURCE-LIMIT/failed-index-keeps-facts-and-timestamps-marks-only-failed-file-dirty", persisted(), expected)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--trust-lsp", required=True, type=Path)
    parser.add_argument("--baseline-binary", type=Path)
    parser.add_argument("--evidence", type=Path)
    parser.add_argument("--timeout", type=float, default=30.0)
    arguments = parser.parse_args()
    binary = arguments.binary.resolve(strict=True)
    trust = arguments.trust_lsp.resolve(strict=True)
    checks = BASE.Checks()
    started = time.monotonic()
    details: dict[str, Any] = {}
    try:
        verify_corpus(binary, arguments.timeout, checks)
        verify_targets(binary, arguments.timeout, checks)
        verify_negotiation_and_early_eof(binary, arguments.timeout, checks)
        verify_source_limits(binary, trust, arguments.timeout, checks)
        details.update(verify_real_product(binary, trust, arguments.timeout, checks))
        BASE.verify_cli(binary, checks, arguments.timeout)
        BASE.verify_startup_failure(binary, checks, arguments.timeout)
        if arguments.baseline_binary:
            details["paired"] = verify_paired(binary, arguments.baseline_binary.resolve(strict=True), trust, arguments.timeout, checks)
    except Exception as error:
        checks.failure("verification/fatal", error)
    finally:
        leaked = []
        for process in BASE.OWNED_PROCESSES:
            if process.poll() is None:
                leaked.append(process.pid)
                process.kill()
                process.wait(timeout=arguments.timeout)
        checks.equal("processes/all-owned-test-processes-waited", leaked, [])
    report = {
        "scope": "Complete external Rust MCP/HTTP/CLI product acceptance with pinned Trust LSP; OS evidence is limited to this host",
        "comparison": "Outer JSON and separately decoded inner JSON; arrays, IDs, field presence and nulls are preserved; object-key order is insignificant",
        "fixtureInstantiation": "Known seed filesystem coordinates use native separators in DB path/file_path/target_file columns and expected path/file/filePath fields; captured IDs and all non-path facts remain exact",
        "artifact": artifact(binary), "trustLsp": artifact(trust),
        "platform": {"sysPlatform": sys.platform, "python": sys.version.split()[0]},
        "baseline": BASE.load("provenance.json"), "namedCorrections": CORRECTIONS,
        "verificationSeconds": time.monotonic() - started, **details,
        "checks": checks.items, "passed": sum(item["passed"] for item in checks.items),
        "failed": sum(not item["passed"] for item in checks.items),
    }
    if arguments.evidence:
        arguments.evidence.parent.mkdir(parents=True, exist_ok=True)
        arguments.evidence.write_text(json.dumps(report, ensure_ascii=False, indent=2, default=BASE.serializable) + "\n", encoding="utf-8")
    print(json.dumps({"passed": report["passed"], "failed": report["failed"], "artifactBytes": report["artifact"]["bytes"], "failures": [item for item in checks.items if not item["passed"]]}, ensure_ascii=False, default=BASE.serializable))
    return int(report["failed"] != 0)


def artifact(path: Path) -> dict[str, Any]:
    return {"path": str(path), "bytes": path.stat().st_size, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}


if __name__ == "__main__":
    raise SystemExit(main())
