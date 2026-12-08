import copy
import importlib.util
import json
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest import mock


PATH = Path(__file__).resolve().parents[1] / "measure-rust-hotpaths.py"
SPEC = importlib.util.spec_from_file_location("rust_hotpaths", PATH)
BENCH = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BENCH)


def observation():
    return {
        "formatVersion": 1, "passed": True, "case": "mask_ascii", "size": 8,
        "mode": "timing", "iterations": 1, "inputBytes": 8,
        "inputSha256": "a" * 64, "outputSha256": "b" * 64,
        "samples": [{"elapsedNs": 100, "rustAllocationCalls": None, "rustAllocatedBytes": None}],
    }


class BenchmarkEvidenceTests(unittest.TestCase):
    def test_digest_mismatch_rejects_equivalence(self):
        first, second = observation(), observation()
        second["outputSha256"] = "c" * 64
        with self.assertRaisesRegex(ValueError, "digests differ"):
            BENCH.equivalence([first, second])

    def test_changed_input_size_rejects_equivalence(self):
        first, second = observation(), observation()
        second["inputBytes"] += 1
        with self.assertRaises(ValueError):
            BENCH.equivalence([first, second])

    def test_nonfinite_and_negative_timing_are_rejected(self):
        for value in [float("nan"), float("inf"), -1, True]:
            current = observation()
            current["samples"][0]["elapsedNs"] = value
            with self.subTest(value=value), self.assertRaises(ValueError):
                BENCH.validate_observation(current, "mask_ascii", 8, "timing", 1, 1)

    def test_missing_samples_are_rejected(self):
        with self.assertRaisesRegex(ValueError, "Incomplete sample"):
            BENCH.validate_observation(observation(), "mask_ascii", 8, "timing", 2, 1)

    def test_profiler_timing_is_rejected(self):
        current = observation()
        current["mode"] = "allocations"
        current["samples"][0].update(rustAllocationCalls=4, rustAllocatedBytes=512)
        with self.assertRaisesRegex(ValueError, "Profiler time"):
            BENCH.validate_observation(current, "mask_ascii", 8, "allocations", 1, 1)

    def test_p95_requires_twenty_batched_observations(self):
        self.assertIsNone(BENCH.summarize(list(range(19)))["p95"])
        self.assertEqual(BENCH.summarize(list(range(1, 21)))["p95"], 19)
        with self.assertRaises(ValueError):
            BENCH.summarize([])

    def execute(self, completed, extra=None):
        with tempfile.TemporaryDirectory() as temporary:
            evidence = Path(temporary) / "report.json"
            args = ["--baseline", str(PATH), "--candidate", str(PATH),
                    "--baseline-ref", "old", "--candidate-ref", "new",
                    "--cases", "mask_ascii", "--text-sizes", "8", "--pairs", "2",
                    "--samples", "1", "--iterations", "1", "--evidence", str(evidence), *(extra or [])]
            with mock.patch.object(BENCH.platform, "platform", return_value="test-host"), mock.patch.object(BENCH.subprocess, "run", side_effect=completed):
                status = BENCH.main(args)
            return status, json.loads(evidence.read_text(encoding="utf-8"))

    def test_failed_cleanup_retains_failure_evidence(self):
        status, report = self.execute([subprocess.CompletedProcess([], 1, "{}", "database owner cleanup failed")])
        self.assertEqual(status, 1)
        self.assertFalse(report["complete"])
        self.assertFalse(report["passed"])
        self.assertEqual(report["runs"][0]["exitCode"], 1)
        self.assertIn("cleanup failed", report["runs"][0]["stderr"])

    def test_timeout_preserves_partial_report(self):
        status, report = self.execute([subprocess.TimeoutExpired(["bench"], 10, output=b"partial", stderr=b"blocked")])
        self.assertEqual(status, 1)
        self.assertEqual(report["runs"][0]["error"], "timeout")
        self.assertFalse(report["complete"])
        self.assertIn("partial", report["runs"][0]["stdout"])

    def test_malformed_stdout_is_retained(self):
        status, report = self.execute([subprocess.CompletedProcess([], 0, "truncated-json", "")])
        self.assertEqual(status, 1)
        self.assertFalse(report["complete"])
        self.assertEqual(report["runs"][0]["stdout"], "truncated-json")

    def test_alternates_order_and_rejects_final_divergence(self):
        good = subprocess.CompletedProcess([], 0, json.dumps(observation()), "")
        different = copy.deepcopy(observation())
        different["outputSha256"] = "c" * 64
        bad = subprocess.CompletedProcess([], 0, json.dumps(different), "")
        status, report = self.execute([good, good, good, bad])
        self.assertEqual([run["runtime"] for run in report["runs"]], ["baseline", "candidate", "candidate", "baseline"])
        self.assertEqual(status, 1)
        self.assertFalse(report["passed"])
        self.assertIn("digests differ", report["error"])

    def test_allocation_gate_checks_count_bytes_and_zero_baseline(self):
        result = {"case": "mask_ascii", "size": 8, "metrics": {
            "rustAllocationCalls": {"baseline": {"median": 0}, "candidate": {"median": 1}},
            "rustAllocatedBytes": {"baseline": {"median": 100}, "candidate": {"median": 101}},
        }}
        self.assertEqual(len(BENCH.allocation_regressions([result], 0)), 2)
        self.assertEqual(len(BENCH.allocation_regressions([result], 1)), 1)
        result["metrics"]["rustAllocationCalls"]["candidate"]["median"] = 0
        self.assertEqual(BENCH.allocation_regressions([result], 1), [])

    def test_allocation_gate_failure_keeps_completed_raw_samples(self):
        timing = subprocess.CompletedProcess([], 0, json.dumps(observation()), "")
        baseline = observation()
        baseline["mode"] = "allocations"
        baseline["samples"][0].update(elapsedNs=None, rustAllocationCalls=3, rustAllocatedBytes=50)
        candidate = copy.deepcopy(baseline)
        candidate["samples"][0]["rustAllocatedBytes"] = 51
        runs = [timing] * 4 + [subprocess.CompletedProcess([], 0, json.dumps(value), "") for value in [baseline, candidate]]
        status, report = self.execute(runs, ["--baseline-allocations", str(PATH), "--candidate-allocations", str(PATH), "--allocation-samples", "1", "--max-allocation-regression-percent", "0"])
        self.assertEqual(status, 1)
        self.assertTrue(report["complete"])
        self.assertFalse(report["passed"])
        self.assertEqual(len(report["runs"]), 6)
        self.assertEqual(report["allocationRegressions"][0]["metric"], "rustAllocatedBytes")

    def test_allocation_gate_requires_instrumented_binaries(self):
        with self.assertRaises(SystemExit) as failure:
            self.execute([], ["--max-allocation-regression-percent", "0"])
        self.assertEqual(failure.exception.code, 2)


if __name__ == "__main__":
    unittest.main()
