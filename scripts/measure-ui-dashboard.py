#!/usr/bin/env python3

from __future__ import annotations

import argparse
import hashlib
import json
import math
from pathlib import Path
import platform
import re
import statistics
import subprocess
import sys


ROOT = Path(__file__).resolve().parent.parent
TIMING_METRICS = ("layoutNs", "tessellationNs", "frameNs")
ALLOCATION_METRICS = ("rustAllocationCalls", "rustAllocatedBytes")


def sha256(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def artifact(path):
    return {"path": str(path), "bytes": path.stat().st_size, "sha256": sha256(path)}


def source_manifest(directory):
    paths = [directory / name for name in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml", "crates/stgraph-ui/Cargo.toml", "crates/stgraph-ui/examples/perf_dashboard.rs")]
    paths.extend(path for path in (directory / "crates/stgraph-ui/src").rglob("*.rs") if path.name not in ("main.rs", "web.rs"))
    return {path.relative_to(directory).as_posix(): sha256(path) for path in sorted(paths)}


def summary(values):
    if not values or any(isinstance(value, bool) or not isinstance(value, (int, float)) or not math.isfinite(value) or value < 0 for value in values):
        raise ValueError("Samples must be finite nonnegative numbers")
    ordered = sorted(values)
    return {
        "sampleCount": len(values), "median": statistics.median(values),
        "mean": statistics.mean(values), "min": ordered[0], "max": ordered[-1],
        "p95": ordered[math.ceil(0.95 * len(values)) - 1] if len(values) >= 20 else None,
    }


def validate_observation(observation, case, size, mode, samples, warmup):
    if observation.get("passed") is not True:
        raise ValueError("Dashboard benchmark did not pass its semantic checks")
    if any(observation.get(key) != value for key, value in {
        "formatVersion": 1, "passed": True, "case": case, "size": size, "mode": mode, "warmupFrames": warmup,
    }.items()):
        raise ValueError("Dashboard observation does not match the requested workload")
    for key in ("inputSha256", "finalModelSha256"):
        if not isinstance(observation.get(key), str) or re.fullmatch(r"[0-9a-f]{64}", observation[key]) is None:
            raise ValueError(f"Invalid dashboard digest: {key}")
    if observation["inputSha256"] != observation["finalModelSha256"]:
        raise ValueError("Rendering changed the input model")
    phases = 4 if case.endswith("filters") else 1
    checks = observation.get("semanticChecks", [])
    if len(checks) != phases or [check.get("phase") for check in checks] != list(range(phases)):
        raise ValueError("Dashboard semantic phase checks are incomplete")
    outputs = observation.get("phaseOutputs", {})
    if set(outputs) != {str(index) for index in range(phases)}:
        raise ValueError("Dashboard output phase coverage is incomplete")
    values = observation.get("samples", [])
    if len(values) != samples:
        raise ValueError("Dashboard frame sample count is incomplete")
    fixture = observation.get("fixture", {})
    if case.startswith("graph_"):
        if fixture != {"nodes": size, "edges": max(0, size - 1) + max(0, size - 17), "events": 0}:
            raise ValueError("Graph fixture size differs from the requested workload")
    elif fixture != {"nodes": 0, "edges": 0, "events": size}:
        raise ValueError("Activity fixture size differs from the requested workload")
    if observation.get("screen") != {"width": 1440, "height": 900, "pixelsPerPoint": 1.0}:
        raise ValueError("Dashboard benchmark used a different screen or pixel density")
    for phase in range(phases):
        if case.startswith("graph_"):
            selected = [phase == 0 or phase == 1 and index % 7 == 0 or phase == 3 and index < 1000 for index in range(size)]
            nodes = sum(selected)
            edges = sum(selected[source] and selected[source + distance] for source in range(size) for distance in (1, 17) if source + distance < size)
            expected = {"phase": phase, "visibleNodes": nodes, "visibleEdges": edges}
            if outputs[str(phase)].get("visibleNodes") != nodes or outputs[str(phase)].get("visibleEdges") != edges:
                raise ValueError("Dashboard graph geometry does not match the filtered fixture")
        else:
            matching = [size, math.ceil(size / 7), 0, math.ceil(size / 3)][phase]
            expected = {"phase": phase, "matchingEvents": matching, "retainedEvents": size}
        if checks[phase] != expected:
            raise ValueError("Dashboard semantic counts do not match the deterministic fixture")
    for index, sample in enumerate(values):
        phase = index % phases
        if sample.get("phase") != phase or sample.get("output") != outputs[str(phase)]:
            raise ValueError("Repeated dashboard phase produced divergent geometry")
        expected_query = ["", "Valve", "NoSuchNode", "POU000"][phase] if case.startswith("graph_") else ["", "Valve", "NoSuchEvent", "tool_completed"][phase]
        if sample.get("query") != expected_query:
            raise ValueError("Dashboard benchmark applied a different query")
        output = sample["output"]
        for key in ("outputSha256", "visibleOutputSha256"):
            if not isinstance(output.get(key), str) or re.fullmatch(r"[0-9a-f]{64}", output[key]) is None:
                raise ValueError("Invalid dashboard geometry digest")
        for key in ("meshes", "vertices", "indices", "visibleTriangles"):
            if not isinstance(output.get(key), int) or isinstance(output[key], bool) or output[key] <= 0:
                raise ValueError("Dashboard benchmark did not paint real geometry")
        if output["visibleTriangles"] > output["indices"] // 3:
            raise ValueError("Visible dashboard triangles exceed the complete mesh")
        active = TIMING_METRICS if mode == "timing" else ALLOCATION_METRICS
        excluded = ALLOCATION_METRICS if mode == "timing" else TIMING_METRICS
        for key in active:
            value = sample.get(key)
            if isinstance(value, bool) or not isinstance(value, int) or value < 0:
                raise ValueError(f"Invalid dashboard measurement: {key}")
        if any(sample.get(key) is not None for key in excluded):
            raise ValueError("Timing and allocation profiling must use separate executables")
        if mode == "timing" and (sample["frameNs"] == 0 or sample["frameNs"] < sample["layoutNs"] + sample["tessellationNs"]):
            raise ValueError("Dashboard frame timing does not cover its layout and tessellation")
    return observation


def equivalence(observations):
    keys = ("case", "size", "inputSha256", "finalModelSha256", "screen", "fixture", "semanticChecks", "phaseOutputs")
    reference = {key: observations[0][key] for key in keys}
    for observation in observations[1:]:
        if any(observation[key] != reference[key] for key in keys):
            raise ValueError("Repeated or separately instrumented dashboard outputs differ")


def visible_equivalence(observations):
    keys = ("case", "size", "inputSha256", "finalModelSha256", "screen", "fixture", "semanticChecks")
    def fingerprint(observation):
        return {
            **{key: observation[key] for key in keys},
            "visibleOutputs": {phase: {key: output[key] for key in ("visibleNodes", "visibleEdges", "visibleTriangles", "visibleOutputSha256")} for phase, output in observation["phaseOutputs"].items()},
        }
    reference = fingerprint(observations[0])
    if any(fingerprint(observation) != reference for observation in observations[1:]):
        raise ValueError("Baseline/candidate visible dashboard geometry or fixture semantics differ")


def mode_summaries(observations):
    modes = {}
    for mode, metrics in (("timing", TIMING_METRICS), ("allocations", ALLOCATION_METRICS)):
        frames = [sample for observation in observations if observation["mode"] == mode for sample in observation["samples"]]
        if frames:
            modes[mode] = {
                "metrics": {key: summary([frame[key] for frame in frames]) for key in metrics},
                "phases": {str(phase): {key: summary([frame[key] for frame in frames if frame["phase"] == phase]) for key in metrics} for phase in sorted({frame["phase"] for frame in frames})},
            }
    return modes


def median_change(baseline, candidate):
    return {"baselineMedian": baseline, "candidateMedian": candidate, "changePercent": (candidate / baseline - 1) * 100 if baseline else None, "absoluteChange": candidate - baseline}


def summarize_runs(runs, configurations):
    results = []
    for case, size in configurations:
        matching = [run for run in runs if run["case"] == case and run["size"] == size]
        runtimes = {}
        representatives = []
        for runtime in sorted({run.get("runtime", "candidate") for run in matching}):
            observations = [run["observation"] for run in matching if run.get("runtime", "candidate") == runtime]
            equivalence(observations)
            representatives.append(observations[0])
            runtimes[runtime] = mode_summaries(observations)
        visible_equivalence(representatives)
        first = representatives[0]
        item = {"case": case, "size": size, "inputSha256": first["inputSha256"], "outputsVerifiedEqual": True, "visibleOutputsVerifiedEqual": True, "outputEqualityScope": "Full geometry within each implementation; visible-triangle geometry across implementations", "semanticChecks": first["semanticChecks"], "modes": runtimes["candidate"], "runtimes": runtimes}
        if "baseline" in runtimes:
            item["comparison"] = {}
            for mode in runtimes["candidate"]:
                baseline, candidate = runtimes["baseline"][mode], runtimes["candidate"][mode]
                item["comparison"][mode] = {
                    "metrics": {key: median_change(baseline["metrics"][key]["median"], candidate["metrics"][key]["median"]) for key in candidate["metrics"]},
                    "phases": {phase: {key: median_change(baseline["phases"][phase][key]["median"], values[key]["median"]) for key in values} for phase, values in candidate["phases"].items()},
                }
            item["timingPairs"] = []
            for repeat in sorted({run["repeat"] for run in matching}):
                paired = [run for run in matching if run["repeat"] == repeat and run["mode"] == "timing"]
                medians = {run["runtime"]: statistics.median(sample["frameNs"] for sample in run["observation"]["samples"]) for run in paired}
                item["timingPairs"].append({"repeat": repeat, "order": [run["runtime"] for run in paired], **median_change(medians["baseline"], medians["candidate"])})
        results.append(item)
    return results


def decoded(value):
    return value.decode("utf-8", errors="replace") if isinstance(value, bytes) else value or ""


def write_report(path, report):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")


def main(argv=None):
    parser = argparse.ArgumentParser(description="Measure forced frames of the shared Rust dashboard without a GPU, network, startup, or a React comparison.")
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--allocation-binary", type=Path)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--baseline-allocation-binary", type=Path)
    parser.add_argument("--baseline-ref")
    parser.add_argument("--candidate-ref")
    parser.add_argument("--candidate-dir", type=Path, default=ROOT)
    parser.add_argument("--baseline-dir", type=Path)
    parser.add_argument("--graph-sizes", default="1000,10000")
    parser.add_argument("--activity-size", type=int, default=1000)
    parser.add_argument("--repeats", type=int, default=2)
    parser.add_argument("--samples", type=int, default=40)
    parser.add_argument("--allocation-samples", type=int, default=8)
    parser.add_argument("--warmup", type=int, default=32)
    parser.add_argument("--timeout", type=float, default=120)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args(argv)
    try:
        sizes = sorted({int(size) for size in args.graph_sizes.split(",")})
    except ValueError:
        parser.error("--graph-sizes must be comma-separated positive integers")
    if not sizes or any(size <= 0 or size > 100000 for size in sizes) or not 1 <= args.activity_size <= 1000:
        parser.error("Graph sizes must be 1..100000 and the retained activity buffer 1..1000")
    if args.repeats < 1 or args.samples < 20 or args.samples % 4 or args.allocation_samples < 4 or args.allocation_samples % 4 or args.warmup < 8 or args.warmup % 4 or not math.isfinite(args.timeout) or args.timeout <= 0:
        parser.error("Use positive repeats/timeout, at least 20 timing frames, and sample/warmup counts divisible by four; warmup >= 8 and allocation frames >= 4")
    binaries = {"timing": args.binary.resolve(strict=True)}
    if args.allocation_binary:
        binaries["allocations"] = args.allocation_binary.resolve(strict=True)
    runtimes = {"candidate": binaries}
    if args.baseline:
        if not args.baseline_ref or not args.candidate_ref or bool(args.baseline_allocation_binary) != bool(args.allocation_binary):
            parser.error("Paired comparisons require explicit source labels and matching timing/allocation modes for both implementations")
        runtimes["baseline"] = {"timing": args.baseline.resolve(strict=True)}
        if args.baseline_allocation_binary:
            runtimes["baseline"]["allocations"] = args.baseline_allocation_binary.resolve(strict=True)
    elif args.baseline_allocation_binary or args.baseline_ref or args.baseline_dir:
        parser.error("Baseline allocation/source options require --baseline")
    configurations = [(case, size) for size in sizes for case in ("graph_steady", "graph_filters")]
    configurations.extend((case, args.activity_size) for case in ("activity_steady", "activity_filters"))
    report = {
        "formatVersion": 1, "passed": False, "complete": False,
        "scope": "Native CPU microbenchmark of the real shared Rust dashboard UI and tessellation at 1440x900. Forced warm frames, no GPU/browser compositor/network/startup. No React comparison or end-to-end FPS claim.",
        "method": "Independent processes repeat each deterministic fixture. Full model/geometry and painted semantic counts must agree within each implementation. Optional baseline/candidate runs alternate AB/BA by repetition and require matching model/fixture/semantic counts and conservative visible-triangle digests; offscreen full-mesh differences are retained. Timing and allocation builds are distinct. Allocation figures are Rust allocation/reallocation requests and cumulative requested bytes; they are not RSS or live/peak memory. Setup, output hashing/destruction and semantic inspection are excluded. p95 requires at least 20 observed frames in its aggregation.",
        "platform": {"system": platform.system(), "release": platform.release(), "machine": platform.machine(), "python": platform.python_version()},
        "artifacts": {mode: artifact(path) for mode, path in binaries.items()},
        "baselineArtifacts": {mode: artifact(path) for mode, path in runtimes.get("baseline", {}).items()},
        "sourceLabels": {"baseline": args.baseline_ref, "candidate": args.candidate_ref},
        "sourceInputs": source_manifest(args.candidate_dir.resolve()),
        "baselineSourceInputs": source_manifest(args.baseline_dir.resolve()) if args.baseline_dir else None,
        "sourceScope": "Native benchmark example, native library source modules and Cargo/toolchain inputs. Uncompiled desktop main and Wasm entry point are excluded; executable provenance must link these snapshots to its build.",
        "runner": artifact(Path(__file__).resolve()),
        "settings": {"repeats": args.repeats, "samples": args.samples, "allocationSamples": args.allocation_samples, "warmup": args.warmup},
        "runs": [],
    }
    write_report(args.evidence, report)
    try:
        for repeat in range(args.repeats):
            runtime_order = ["baseline", "candidate"] if "baseline" in runtimes else ["candidate"]
            if repeat % 2:
                runtime_order.reverse()
            for case, size in configurations if repeat % 2 == 0 else reversed(configurations):
                for mode in binaries:
                    for runtime in runtime_order:
                        binary = runtimes[runtime][mode]
                        count = args.samples if mode == "timing" else args.allocation_samples
                        command = [str(binary), "--case", case, "--size", str(size), "--samples", str(count), "--warmup", str(args.warmup)]
                        run = {"repeat": repeat + 1, "case": case, "size": size, "mode": mode, "runtime": runtime, "command": command}
                        report["runs"].append(run)
                        print(f"{runtime} {mode} {case} size={size} repeat={repeat + 1}/{args.repeats}", file=sys.stderr, flush=True)
                        try:
                            completed = subprocess.run(command, cwd=ROOT, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=args.timeout)
                        except subprocess.TimeoutExpired as error:
                            run.update(exitCode=None, stdout=decoded(error.stdout), stderr=decoded(error.stderr), error="timeout")
                            raise
                        run.update(exitCode=completed.returncode, stdout=completed.stdout, stderr=completed.stderr)
                        if completed.returncode != 0:
                            raise RuntimeError(f"Dashboard benchmark exited {completed.returncode}: {completed.stderr}")
                        run["observation"] = validate_observation(json.loads(completed.stdout), case, size, mode, count, args.warmup)
                        write_report(args.evidence, report)
        report["complete"] = True
        report["results"] = summarize_runs(report["runs"], configurations)
        report["passed"] = True
    except (OSError, ValueError, RuntimeError, KeyError, TypeError, subprocess.TimeoutExpired) as error:
        report["error"] = {"type": type(error).__name__, "message": str(error)}
    finally:
        write_report(args.evidence, report)
    print(json.dumps({"passed": report["passed"], "complete": report["complete"], "runs": len(report["runs"]), "evidence": str(args.evidence), "error": report.get("error")}, ensure_ascii=False))
    return 0 if report["passed"] else 1


if __name__ == "__main__":
    raise SystemExit(main())
