import copy
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock


PATH = Path(__file__).resolve().parents[1] / "measure-ui-dashboard.py"
SPEC = importlib.util.spec_from_file_location("ui_dashboard_benchmark", PATH)
BENCH = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BENCH)


def observation(case="graph_steady", size=8, mode="timing", count=20):
    phases = 4 if case.endswith("filters") else 1
    graph = case.startswith("graph_")
    outputs = {}
    checks = []
    for phase in range(phases):
        selected = [phase == 0 or phase == 1 and index % 7 == 0 or phase == 3 and index < 1000 for index in range(size)]
        nodes = sum(selected) if graph else 0
        edges = sum(selected[source] and selected[source + distance] for source in range(size) for distance in (1, 17) if source + distance < size) if graph else 0
        outputs[str(phase)] = {"meshes": 2, "vertices": 4, "indices": 6, "visibleNodes": nodes, "visibleEdges": edges, "visibleTriangles": 2, "visibleOutputSha256": str(phase + 1) * 64, "outputSha256": str(phase + 1) * 64}
        checks.append({"phase": phase, "visibleNodes": nodes, "visibleEdges": edges} if graph else {"phase": phase, "matchingEvents": [size, (size + 6) // 7, 0, (size + 2) // 3][phase], "retainedEvents": size})
    frames = []
    for index in range(count):
        phase = index % phases
        frames.append({
            "phase": phase, "query": (["", "Valve", "NoSuchNode", "POU000"] if graph else ["", "Valve", "NoSuchEvent", "tool_completed"])[phase],
            "layoutNs": 50 if mode == "timing" else None,
            "tessellationNs": 30 if mode == "timing" else None,
            "frameNs": 90 if mode == "timing" else None,
            "rustAllocationCalls": 4 if mode == "allocations" else None,
            "rustAllocatedBytes": 64 if mode == "allocations" else None,
            "output": copy.deepcopy(outputs[str(phase)]),
        })
    return {
        "formatVersion": 1, "passed": True, "case": case, "size": size, "mode": mode, "warmupFrames": 8,
        "inputSha256": "a" * 64, "finalModelSha256": "a" * 64,
        "screen": {"width": 1440, "height": 900, "pixelsPerPoint": 1.0},
        "fixture": {"nodes": size if graph else 0, "edges": max(0, size - 1) + max(0, size - 17) if graph else 0, "events": 0 if graph else size},
        "semanticChecks": checks, "phaseOutputs": outputs, "samples": frames,
    }


class DashboardBenchmarkTests(unittest.TestCase):
    def test_valid_real_frame_metrics_are_accepted(self):
        current = observation("graph_filters")
        self.assertIs(BENCH.validate_observation(current, "graph_filters", 8, "timing", 20, 8), current)

    def test_model_mutation_and_geometry_changes_are_rejected(self):
        current = observation()
        current["finalModelSha256"] = "b" * 64
        with self.assertRaisesRegex(ValueError, "input model"):
            BENCH.validate_observation(current, "graph_steady", 8, "timing", 20, 8)
        current = observation()
        current["samples"][-1]["output"]["vertices"] += 1
        with self.assertRaisesRegex(ValueError, "divergent geometry"):
            BENCH.validate_observation(current, "graph_steady", 8, "timing", 20, 8)

    def test_false_semantic_counts_and_different_viewport_are_rejected(self):
        current = observation("activity_filters")
        current["semanticChecks"][1]["matchingEvents"] += 1
        with self.assertRaisesRegex(ValueError, "semantic counts"):
            BENCH.validate_observation(current, "activity_filters", 8, "timing", 20, 8)
        current = observation()
        current["screen"]["width"] = 320
        with self.assertRaisesRegex(ValueError, "different screen"):
            BENCH.validate_observation(current, "graph_steady", 8, "timing", 20, 8)

    def test_profiler_timing_and_invalid_durations_are_rejected(self):
        for value in (float("nan"), float("inf"), -1, True):
            current = observation()
            current["samples"][0]["frameNs"] = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                BENCH.validate_observation(current, "graph_steady", 8, "timing", 20, 8)
        current = observation(mode="allocations")
        current["samples"][0]["frameNs"] = 100
        with self.assertRaisesRegex(ValueError, "separate executables"):
            BENCH.validate_observation(current, "graph_steady", 8, "allocations", 20, 8)

    def test_percentile_requires_twenty_observations(self):
        self.assertIsNone(BENCH.summary(list(range(19)))["p95"])
        self.assertEqual(BENCH.summary(list(range(1, 21)))["p95"], 19)
        with self.assertRaises(ValueError):
            BENCH.summary([float("nan")])

    def test_instrumented_and_normal_output_must_agree(self):
        first, second = observation(), observation(mode="allocations")
        BENCH.equivalence([first, second])
        second["phaseOutputs"]["0"]["outputSha256"] = "b" * 64
        with self.assertRaisesRegex(ValueError, "outputs differ"):
            BENCH.equivalence([first, second])

    def test_comparison_allows_only_offscreen_geometry_changes(self):
        first, second = observation(), observation()
        second["phaseOutputs"]["0"]["outputSha256"] = "b" * 64
        BENCH.visible_equivalence([first, second])
        second["phaseOutputs"]["0"]["visibleOutputSha256"] = "c" * 64
        with self.assertRaisesRegex(ValueError, "visible dashboard geometry"):
            BENCH.visible_equivalence([first, second])

    def execute(self, completed, extra=()):
        with tempfile.TemporaryDirectory() as temporary:
            evidence = Path(temporary) / "ui.json"
            with mock.patch.object(BENCH.subprocess, "run", side_effect=completed):
                code = BENCH.main(["--binary", str(PATH), "--graph-sizes", "8", "--activity-size", "8", "--repeats", "1", "--samples", "20", "--warmup", "8", "--evidence", str(evidence), *extra])
            return code, json.loads(evidence.read_text(encoding="utf-8"))

    def test_completed_runner_reverses_order_and_reports_phase_sample_counts(self):
        cases = ["graph_steady", "graph_filters", "activity_steady", "activity_filters"]
        completed = [subprocess.CompletedProcess([], 0, json.dumps(observation(case)), "") for case in [*cases, *reversed(cases)]]
        code, report = self.execute(completed, ["--repeats", "2"])
        self.assertEqual(code, 0)
        self.assertTrue(report["complete"] and report["passed"])
        self.assertEqual([run["case"] for run in report["runs"]], [*cases, *reversed(cases)])
        filtered = report["results"][1]["modes"]["timing"]
        self.assertEqual(filtered["metrics"]["frameNs"]["sampleCount"], 40)
        self.assertEqual(filtered["phases"]["0"]["frameNs"]["sampleCount"], 10)
        self.assertIsNone(filtered["phases"]["0"]["frameNs"]["p95"])

    def test_paired_runner_keeps_ab_ba_order_and_separate_implementation_metrics(self):
        cases = ["graph_steady", "graph_filters", "activity_steady", "activity_filters"]
        completed = []
        for repeat in range(2):
            for case in cases if repeat == 0 else reversed(cases):
                for runtime in ("baseline", "candidate") if repeat == 0 else ("candidate", "baseline"):
                    current = observation(case)
                    for frame in current["samples"]:
                        frame["frameNs"] = 100 if runtime == "baseline" else 90
                    completed.append(subprocess.CompletedProcess([], 0, json.dumps(current), ""))
        code, report = self.execute(completed, ["--repeats", "2", "--baseline", str(PATH), "--baseline-ref", "old", "--candidate-ref", "new"])
        self.assertEqual(code, 0)
        self.assertEqual(len(report["runs"]), 16)
        result = report["results"][0]
        self.assertEqual([pair["order"] for pair in result["timingPairs"]], [["baseline", "candidate"], ["candidate", "baseline"]])
        self.assertAlmostEqual(result["comparison"]["timing"]["metrics"]["frameNs"]["changePercent"], -10)

    def test_failure_retains_completed_frames_and_raw_stderr(self):
        good = subprocess.CompletedProcess([], 0, json.dumps(observation()), "")
        failure = subprocess.CompletedProcess([], 1, "partial", "paint check failed")
        code, report = self.execute([good, failure])
        self.assertEqual(code, 1)
        self.assertFalse(report["complete"])
        self.assertEqual(len(report["runs"][0]["observation"]["samples"]), 20)
        self.assertEqual(report["runs"][1]["stderr"], "paint check failed")

    def test_timeout_keeps_partial_process_output(self):
        code, report = self.execute([subprocess.TimeoutExpired(["bench"], 1, output=b"partial", stderr=b"blocked")])
        self.assertEqual(code, 1)
        self.assertEqual(report["runs"][0]["error"], "timeout")
        self.assertEqual(report["runs"][0]["stdout"], "partial")
        self.assertFalse(report["passed"])


if __name__ == "__main__":
    unittest.main()
