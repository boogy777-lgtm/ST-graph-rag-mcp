#!/usr/bin/env python3

from __future__ import annotations

import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import time


CASES = {
    "mask_ascii", "mask_unicode", "transform_ascii", "transform_unicode",
    "calls_ascii", "calls_unicode", "calls_dense", "variables_ascii",
    "line_index_ascii", "line_index_unicode", "lsp_encode", "lsp_fragmented_header",
    "search_literal_miss", "search_literal_sparse", "search_regex_miss",
    "search_wildcard", "search_advanced", "health_dag", "health_cycle",
}


def artifact(path):
    return {"path": str(path), "bytes": path.stat().st_size, "sha256": hashlib.sha256(path.read_bytes()).hexdigest()}


def summarize(values):
    if not values:
        raise ValueError("An empty measurement series is not evidence")
    ordered = sorted(values)
    return {
        "n": len(values), "median": statistics.median(values),
        "p95": ordered[math.ceil(0.95 * len(values)) - 1] if len(values) >= 20 else None,
        "min": ordered[0], "max": ordered[-1],
    }


def validate_observation(value, case, size, mode, samples, iterations):
    expected = {"formatVersion": 1, "passed": True, "case": case, "size": size, "mode": mode, "iterations": iterations}
    for key, wanted in expected.items():
        if value.get(key) != wanted:
            raise ValueError(f"Observation {key} mismatch: {value.get(key)!r} != {wanted!r}")
    for key in ["inputSha256", "outputSha256"]:
        if len(value.get(key, "")) != 64 or any(character not in "0123456789abcdef" for character in value[key]):
            raise ValueError(f"Missing or invalid {key}")
    if len(value.get("samples", [])) != samples:
        raise ValueError("Incomplete sample series")
    for sample in value["samples"]:
        if mode == "timing":
            if type(sample.get("elapsedNs")) is not int or sample["elapsedNs"] < 0:
                raise ValueError("Invalid timing")
            if sample.get("rustAllocationCalls") is not None or sample.get("rustAllocatedBytes") is not None:
                raise ValueError("Timing series unexpectedly uses the allocation profiler")
        else:
            if sample.get("elapsedNs") is not None:
                raise ValueError("Profiler time must not be reported as production timing")
            for key in ["rustAllocationCalls", "rustAllocatedBytes"]:
                if type(sample.get(key)) is not int or sample[key] < 0:
                    raise ValueError(f"Invalid {key}")


def equivalence(observations):
    identities = {(value["inputSha256"], value["inputBytes"], value["outputSha256"]) for value in observations}
    if len(identities) != 1:
        raise ValueError("Baseline/candidate or repeated fixture/output digests differ")
    return {"inputSha256": observations[0]["inputSha256"], "outputSha256": observations[0]["outputSha256"], "allOutputsEqual": True}


def comparisons(runs):
    groups = {}
    for run in runs:
        if run.get("passed"):
            groups.setdefault((run["case"], run["size"]), []).append(run)
    result = []
    for (case, size), group in groups.items():
        check = equivalence([run["observation"] for run in group])
        item = {"case": case, "size": size, "correctness": check, "metrics": {}}
        for field, mode, divisor in [("elapsedNs", "timing", 1_000_000), ("rustAllocationCalls", "allocations", 1), ("rustAllocatedBytes", "allocations", 1)]:
            summaries = {}
            for label in ["baseline", "candidate"]:
                values = [sample[field] / run["observation"]["iterations"] / divisor for run in group if run["runtime"] == label and run["mode"] == mode for sample in run["observation"]["samples"]]
                if values:
                    summaries[label] = summarize(values)
            if len(summaries) != 2:
                continue
            old, new = summaries["baseline"]["median"], summaries["candidate"]["median"]
            metric = "elapsedMs" if field == "elapsedNs" else field
            item["metrics"][metric] = {
                **summaries,
                "medianChangePercent": (new / old - 1) * 100 if old else None,
                "units": "per operation",
            }
        result.append(item)
    return result


def allocation_regressions(results, maximum_percent):
    failures = []
    for result in results:
        for field in ["rustAllocationCalls", "rustAllocatedBytes"]:
            metric = result["metrics"].get(field)
            if metric is None:
                raise ValueError(f"Missing allocation evidence for {result['case']}")
            before, after = metric["baseline"]["median"], metric["candidate"]["median"]
            if after > before * (1 + maximum_percent / 100):
                failures.append({"case": result["case"], "size": result["size"], "metric": field, "baseline": before, "candidate": after, "maximumRegressionPercent": maximum_percent})
    return failures


def main(argv=None):
    parser = argparse.ArgumentParser(description="Independent release hotpath examples with alternating AB/BA timing and separate Rust allocation instrumentation")
    parser.add_argument("--baseline", type=Path, required=True)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--baseline-allocations", type=Path)
    parser.add_argument("--candidate-allocations", type=Path)
    parser.add_argument("--baseline-ref", required=True)
    parser.add_argument("--candidate-ref", required=True)
    parser.add_argument("--cases", default=",".join(sorted(CASES)))
    parser.add_argument("--text-sizes", default="102400,1048576")
    parser.add_argument("--graph-sizes", default="1000,5000")
    parser.add_argument("--frame-sizes", default="65536")
    parser.add_argument("--header-sizes", default="4096")
    parser.add_argument("--pairs", type=int, default=4)
    parser.add_argument("--samples", type=int, default=10)
    parser.add_argument("--iterations", type=int, default=4)
    parser.add_argument("--allocation-samples", type=int, default=3)
    parser.add_argument("--max-allocation-regression-percent", type=float)
    parser.add_argument("--warmup", type=int, default=3)
    parser.add_argument("--timeout", type=float, default=180)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args(argv)
    cases = args.cases.split(",")
    if not cases or len(cases) != len(set(cases)) or set(cases) - CASES:
        parser.error("Require known, unique cases")
    if min(args.pairs, args.samples, args.iterations, args.allocation_samples) < 1 or args.warmup < 0 or not math.isfinite(args.timeout) or args.timeout <= 0:
        parser.error("Require positive counts/timeouts and nonnegative warmup")
    if bool(args.baseline_allocations) != bool(args.candidate_allocations):
        parser.error("Provide both allocation binaries or neither")
    if args.max_allocation_regression_percent is not None:
        if not math.isfinite(args.max_allocation_regression_percent) or args.max_allocation_regression_percent < 0:
            parser.error("Allocation regression tolerance must be finite and nonnegative")
        if not args.baseline_allocations:
            parser.error("Allocation regression gates require both allocation binaries")
    sizes = {}
    for kind in ["text", "graph", "frame", "header"]:
        try:
            sizes[kind] = [int(value) for value in getattr(args, f"{kind}_sizes").split(",")]
        except ValueError:
            parser.error("Sizes must be comma-separated integers")
        if not sizes[kind] or min(sizes[kind]) < 8 or len(set(sizes[kind])) != len(sizes[kind]):
            parser.error("Require unique sizes >= 8")
    jobs = [(case, size) for case in cases for size in sizes["graph" if case.startswith(("health_", "search_")) else "frame" if case == "lsp_encode" else "header" if case == "lsp_fragmented_header" else "text"]]
    report = {
        "formatVersion": 1, "passed": False, "complete": False,
        "method": "Identical example source against independent native release revisions. Fixture setup, warmup and output hashing excluded. Each sample includes operation and returned-value drop. LSP encode includes identical input Message clone and reuses codec/destination buffers. Alternating AB/BA process order; no concurrent timing. Allocation profiling is a separate executable/pass; its time is deliberately omitted.",
        "allocationScope": "DHAT 0.3.3 counts successful Rust global allocator allocation/reallocation requests and requested bytes across all threads only within operation windows. SQLite C malloc, allocator metadata, profiler allocations, RSS and cached/setup allocations are excluded. Bytes are cumulative allocation traffic, not peak memory. Reallocations count the requested new size.",
        "percentile": "Nearest-rank p95 of per-operation sample averages, only at n>=20. Samples are batches; this is not request tail latency or an SLA.",
        "thresholds": "Exact input/output digest equivalence is required. Timing is descriptive and has no hard pass/fail threshold on shared runners. An optional allocation gate applies to both median Rust allocation requests and cumulative requested bytes in every case/size; growth from zero fails.",
        "arguments": {key: str(value) if isinstance(value, Path) else value for key, value in vars(args).items()},
        "host": {"platform": platform.platform(), "machine": platform.machine(), "python": platform.python_version(), "cpuCount": os.cpu_count()},
        "harness": artifact(Path(__file__).resolve()),
        "example": artifact(Path(__file__).resolve().parent.parent / "crates/stgraph-app/examples/perf_hotpaths.rs"),
        "artifacts": {}, "runs": [], "comparisons": [],
    }
    args.evidence.parent.mkdir(parents=True, exist_ok=True)

    def save():
        args.evidence.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    save()
    try:
        for key in ["baseline", "candidate", "baseline_allocations", "candidate_allocations"]:
            path = getattr(args, key)
            if path:
                report["artifacts"][key] = artifact(path.resolve())
        for mode in ["timing", "allocations"]:
            if mode == "allocations" and not args.baseline_allocations:
                continue
            for case, size in jobs:
                for pair in range(args.pairs if mode == "timing" else 1):
                    for label in (["baseline", "candidate"] if pair % 2 == 0 else ["candidate", "baseline"]):
                        binary = getattr(args, label if mode == "timing" else label + "_allocations").resolve()
                        samples = args.samples if mode == "timing" else args.allocation_samples
                        iterations = args.iterations if mode == "timing" else 1
                        command = [str(binary), "--case", case, "--size", str(size), "--samples", str(samples), "--iterations", str(iterations), "--warmup", str(args.warmup)]
                        run = {"runtime": label, "mode": mode, "case": case, "size": size, "pair": pair, "passed": False, "command": command}
                        report["runs"].append(run)
                        save()
                        print(f"{mode} {case} size={size} pair={pair + 1} {label}", flush=True)
                        started = time.monotonic()
                        try:
                            process = subprocess.run(command, capture_output=True, text=True, timeout=args.timeout, check=False)
                        except subprocess.TimeoutExpired as error:
                            run.update(error="timeout", stdout=str(error.stdout or ""), stderr=str(error.stderr or ""))
                            raise
                        finally:
                            run["processElapsedSeconds"] = time.monotonic() - started
                        run.update(exitCode=process.returncode, stderr=process.stderr)
                        if process.returncode:
                            run["stdout"] = process.stdout
                            raise RuntimeError(f"Benchmark exited {process.returncode}: {process.stderr[-4000:]}")
                        try:
                            run["observation"] = json.loads(process.stdout)
                        except json.JSONDecodeError:
                            run["stdout"] = process.stdout
                            raise
                        validate_observation(run["observation"], case, size, mode, samples, iterations)
                        run["passed"] = True
                        save()
                report["comparisons"] = comparisons(report["runs"])
                save()
        expected = len(jobs) * (args.pairs * 2 + (2 if args.baseline_allocations else 0))
        if len(report["runs"]) != expected or not all(run["passed"] for run in report["runs"]):
            raise RuntimeError("Incomplete benchmark matrix")
        report["complete"] = True
        if args.max_allocation_regression_percent is not None:
            report["allocationRegressions"] = allocation_regressions(report["comparisons"], args.max_allocation_regression_percent)
            if report["allocationRegressions"]:
                raise RuntimeError(f"Allocation regression gate failed for {len(report['allocationRegressions'])} metrics")
        report["passed"] = True
    except Exception as error:
        report["error"] = f"{type(error).__name__}: {error}"
        save()
        print(report["error"], file=sys.stderr)
        return 1
    save()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
