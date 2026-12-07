#!/usr/bin/env python3

from __future__ import annotations

import argparse
import ctypes
import hashlib
import importlib.util
import json
import os
import platform
import re
import signal
import statistics
import subprocess
import sys
import tempfile
import time
from datetime import datetime, timezone
from pathlib import Path
from typing import Any


ROOT = Path(__file__).resolve().parent.parent


def load_replay() -> Any:
    specification = importlib.util.spec_from_file_location(
        "stgraph_r1_replay", ROOT / "scripts" / "verify-rust-r1.py"
    )
    if specification is None or specification.loader is None:
        raise RuntimeError("Cannot load the existing R1 contract verifier")
    module = importlib.util.module_from_spec(specification)
    specification.loader.exec_module(module)
    return module


def bounded_samples(value: str) -> int:
    count = int(value)
    if not 1 <= count <= 20:
        raise argparse.ArgumentTypeError("samples must be between 1 and 20")
    return count


def bounded_timeout(value: str) -> float:
    timeout = float(value)
    if not 0.1 <= timeout <= 30:
        raise argparse.ArgumentTypeError("timeout must be between 0.1 and 30 seconds")
    return timeout


def git(*arguments: str) -> str:
    return subprocess.check_output(
        ["git", *arguments], cwd=ROOT, text=True, encoding="utf-8",
        errors="replace", timeout=30,
    ).strip()


def digest(path: Path) -> str:
    with path.open("rb") as handle:
        return hashlib.file_digest(handle, "sha256").hexdigest()


def resident_memory(pid: int) -> dict[str, Any]:
    if sys.platform.startswith("linux"):
        status = Path(f"/proc/{pid}/status").read_text(encoding="utf-8")
        resident = re.search(r"^VmRSS:\s+(\d+) kB$", status, re.MULTILINE)
        peak = re.search(r"^VmHWM:\s+(\d+) kB$", status, re.MULTILINE)
        if resident is None:
            raise RuntimeError(f"VmRSS is absent for the running process {pid}")
        return {
            "residentBytes": int(resident.group(1)) * 1024,
            "peakResidentBytes": int(peak.group(1)) * 1024 if peak else None,
            "source": "Linux /proc/PID/status VmRSS and VmHWM after the first query",
        }
    if os.name == "nt":
        from ctypes import wintypes

        class ProcessMemoryCounters(ctypes.Structure):
            _fields_ = [
                ("cb", wintypes.DWORD),
                ("PageFaultCount", wintypes.DWORD),
                ("PeakWorkingSetSize", ctypes.c_size_t),
                ("WorkingSetSize", ctypes.c_size_t),
                ("QuotaPeakPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t),
                ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                ("PagefileUsage", ctypes.c_size_t),
                ("PeakPagefileUsage", ctypes.c_size_t),
                ("PrivateUsage", ctypes.c_size_t),
            ]

        kernel = ctypes.WinDLL("kernel32", use_last_error=True)
        psapi = ctypes.WinDLL("psapi", use_last_error=True)
        kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
        kernel.OpenProcess.restype = wintypes.HANDLE
        kernel.CloseHandle.argtypes = [wintypes.HANDLE]
        kernel.CloseHandle.restype = wintypes.BOOL
        psapi.GetProcessMemoryInfo.argtypes = [
            wintypes.HANDLE, ctypes.POINTER(ProcessMemoryCounters), wintypes.DWORD,
        ]
        psapi.GetProcessMemoryInfo.restype = wintypes.BOOL
        handle = kernel.OpenProcess(0x0400 | 0x0010, False, pid)
        if not handle:
            raise ctypes.WinError(ctypes.get_last_error())
        try:
            counters = ProcessMemoryCounters()
            counters.cb = ctypes.sizeof(counters)
            if not psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb):
                raise ctypes.WinError(ctypes.get_last_error())
            return {
                "residentBytes": counters.WorkingSetSize,
                "peakResidentBytes": counters.PeakWorkingSetSize,
                "privateCommitBytes": counters.PrivateUsage,
                "source": "Windows GetProcessMemoryInfo WorkingSetSize and PeakWorkingSetSize after the first query",
            }
        finally:
            kernel.CloseHandle(handle)
    raise RuntimeError(f"Memory evidence is unsupported on {sys.platform}")


def force_reap(process: subprocess.Popen[bytes], timeout: float) -> None:
    if process.poll() is None:
        try:
            if os.name == "nt":
                process.kill()
            else:
                os.killpg(process.pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
    process.wait(timeout=timeout)
    for stream in (process.stdin, process.stdout, process.stderr):
        if stream is not None and not stream.closed:
            stream.close()


def request_for(exchange: dict[str, Any], replay: Any, workspace: Path) -> dict[str, Any]:
    return {
        "jsonrpc": "2.0", "id": exchange["id"], "method": exchange["method"],
        "params": replay.expanded(exchange["params"], workspace),
    }


def measure_sample(
    binary: Path, number: int, timeout: float, replay: Any,
    initialize: dict[str, Any], query: dict[str, Any],
) -> dict[str, Any]:
    sample: dict[str, Any] = {"sample": number, "passed": False}
    with tempfile.TemporaryDirectory(prefix="stgraph-r1-measure-") as temporary:
        workspace = Path(temporary).resolve()
        replay.restore_database(workspace)
        processes_before = len(replay.OWNED_PROCESSES)
        server = None
        try:
            server = replay.Server(binary, workspace, timeout)
            sample["pid"] = server.process.pid
            sample["initializeResponse"] = server.request(request_for(initialize, replay, workspace))
            initialized_at = time.perf_counter()
            sample["launchToInitializeMs"] = (initialized_at - server.started_at) * 1000
            if sample["initializeResponse"] != replay.expected_response(initialize):
                raise RuntimeError("Initialize response does not match the captured R1 contract")
            server.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
            query_started_at = time.perf_counter()
            sample["queryResponse"] = server.request(request_for(query, replay, workspace))
            ready_at = time.perf_counter()
            sample["launchToQueryReadyMs"] = (ready_at - server.started_at) * 1000
            sample["firstQueryRoundTripMs"] = (ready_at - query_started_at) * 1000
            if replay.normalized(sample["queryResponse"], workspace) != replay.expected_response(query):
                raise RuntimeError("Seeded references result does not match the captured database query")
            sample["memoryAfterQuery"] = resident_memory(server.process.pid)
            if sample["memoryAfterQuery"]["residentBytes"] <= 0:
                raise RuntimeError("Resident-memory measurement is not positive")
            sample["passed"] = True
        except Exception as error:
            sample["error"] = f"{type(error).__name__}: {error}"
        finally:
            if server is not None:
                shutdown_started_at = time.perf_counter()
                try:
                    sample["shutdown"] = server.close()
                    sample["shutdownMs"] = (time.perf_counter() - shutdown_started_at) * 1000
                    clean = sample["shutdown"] == {
                        "exitCode": 0, "forcedKill": False, "readerThreadsStopped": True,
                        "readerError": None, "unexpectedMessages": [],
                    }
                    sample["discoveryFilesRemoved"] = (
                        not server.port_file.exists()
                        and not server.port_file.with_name("ui.url.txt").exists()
                    )
                    sample["passed"] &= clean and sample["discoveryFilesRemoved"]
                except Exception as error:
                    sample["shutdownError"] = f"{type(error).__name__}: {error}"
                    sample["passed"] = False
                sample["stderrTail"] = "".join(server.stderr)[-3000:]
            for process in replay.OWNED_PROCESSES[processes_before:]:
                if process.poll() is None:
                    sample["emergencyReap"] = True
                    sample["passed"] = False
                    force_reap(process, timeout)
                sample["processReaped"] = process.poll() is not None
    return sample


def distribution(values: list[float | int]) -> dict[str, float | int]:
    return {
        "count": len(values), "minimum": min(values),
        "median": statistics.median(values), "maximum": max(values),
    }


def main() -> int:
    parser = argparse.ArgumentParser(description="Record repeatable R1 process startup and resident-memory samples.")
    parser.add_argument("binary", type=Path)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--samples", type=bounded_samples, default=5)
    parser.add_argument("--timeout", type=bounded_timeout, default=8.0)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    replay = load_replay()
    corpus = replay.load("protocol.json")
    initialize = next(exchange for exchange in corpus if exchange["id"] == "initialize-old")
    query = next(exchange for exchange in corpus if exchange["id"] == "references-valid")
    report: dict[str, Any] = {
        "formatVersion": 1,
        "scope": "R1 four-tool development artifact: fresh-process startup and resident-memory evidence; not a full-product benchmark or comparison with Bun/Trust",
        "recordedAtUtc": datetime.now(timezone.utc).isoformat(),
        "checkoutRevision": git("rev-parse", "HEAD"),
        "checkoutWorkingTree": git("status", "--porcelain"),
        "artifactProvenance": "Artifact identity is the SHA256; checkout metadata is not an embedded-revision attestation. CI binds build and measurement in one job.",
        "platform": {"system": platform.system(), "release": platform.release(), "machine": platform.machine()},
        "python": platform.python_version(),
        "artifact": {"name": binary.name, "bytes": binary.stat().st_size, "sha256": digest(binary)},
        "fixtureSha256": {name: digest(replay.FIXTURES / name) for name in (
            "database-v5.json", "seed.json", "protocol.json",
        )},
        "configuration": {"samples": args.samples, "perRequestAndShutdownTimeoutSeconds": args.timeout},
        "method": {
            "process": "A fresh process and newly restored seeded SQLite workspace for every sample; sequential samples, no warm-up discarded",
            "runtime": "Server harness excludes Bun/Node from child PATH and points Trust to an absent executable",
            "clock": "time.perf_counter; launch starts before subprocess creation and includes Python harness/stdio/reader overhead",
            "initialize": "Elapsed from launch to receipt of the initialize response",
            "queryReady": "Elapsed from launch to receipt of the first real seeded references response, validated against the captured contract",
            "memory": "Read only after query timing stops; resident/working-set counters include shared pages and differ by OS. Peak is the OS-reported process high-water mark",
            "cache": "OS executable/data caches are not flushed. Fresh process does not mean cold filesystem cache",
            "summary": "Minimum, median and maximum of successful samples; no p95 or speedup inference from this small series",
        },
        "samples": [],
    }
    try:
        for number in range(1, args.samples + 1):
            report["samples"].append(measure_sample(binary, number, args.timeout, replay, initialize, query))
    except Exception as error:
        report["fatalError"] = f"{type(error).__name__}: {error}"
    finally:
        attempts = []
        emergency = []
        cleanup_errors = []
        for process in replay.OWNED_PROCESSES:
            if process.poll() is None:
                attempts.append(process.pid)
                try:
                    force_reap(process, args.timeout)
                    emergency.append(process.pid)
                except Exception as error:
                    cleanup_errors.append({"pid": process.pid, "error": f"{type(error).__name__}: {error}"})
        report["emergencyReapAttemptPids"] = attempts
        report["emergencyReapedPids"] = emergency
        report["cleanupErrors"] = cleanup_errors
        try:
            report["artifactUnchangedDuringMeasurement"] = digest(binary) == report["artifact"]["sha256"]
        except OSError as error:
            report["artifactUnchangedDuringMeasurement"] = False
            report["artifactReadError"] = str(error)
    successful = [sample for sample in report["samples"] if sample["passed"]]
    report["successfulSamples"] = len(successful)
    if successful:
        report["summary"] = {
            key: distribution([sample[key] for sample in successful])
            for key in ("launchToInitializeMs", "launchToQueryReadyMs", "firstQueryRoundTripMs", "shutdownMs")
        }
        report["summary"]["residentAfterQueryBytes"] = distribution([
            sample["memoryAfterQuery"]["residentBytes"] for sample in successful
        ])
    report["passed"] = (
        len(successful) == args.samples and "fatalError" not in report
        and not report["emergencyReapAttemptPids"] and not report["cleanupErrors"]
        and report["artifactUnchangedDuringMeasurement"]
    )
    args.evidence.parent.mkdir(parents=True, exist_ok=True)
    args.evidence.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({
        "passed": report["passed"], "successfulSamples": len(successful),
        "artifact": report["artifact"], "summary": report.get("summary"),
    }))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
