import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("process_observation", ROOT / "scripts/process-observation.py")
assert SPEC is not None and SPEC.loader is not None
OBSERVATION = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(OBSERVATION)
BENCHMARK_SPEC = importlib.util.spec_from_file_location("benchmark", ROOT / "scripts/compare-rust-backend.py")
assert BENCHMARK_SPEC is not None and BENCHMARK_SPEC.loader is not None
BENCHMARK = importlib.util.module_from_spec(BENCHMARK_SPEC)
BENCHMARK_SPEC.loader.exec_module(BENCHMARK)


class BenchmarkFailureEvidence(unittest.TestCase):
    def test_running_parent_has_observable_identity(self):
        value = OBSERVATION.identity(os.getpid())
        self.assertIs(value["alive"], True)
        self.assertTrue(value["image"])
        self.assertIsNotNone(value["creationTime"])
        self.assertEqual(value["errors"], [])

    def test_failed_process_query_is_unknown_and_explicit(self):
        value = OBSERVATION.identity(0)
        self.assertIsNone(value["alive"])
        self.assertIsNone(value["creationTime"])
        self.assertTrue(value["errors"])
        self.assertTrue(value["errors"][0]["operation"])

    def test_full_index_extra_child_retains_the_exact_observation_before_refusal(self):
        server = SimpleNamespace(process=SimpleNamespace(pid=202), stderr=["index completed"])
        observation = {
            "observedChildPids": [303, 404], "childPids": [303, 404],
            "parent": {"pid": 202, "creationTime": {"clock": "fixture", "value": 10}},
            "children": [{"pid": 303, "image": "trust-lsp", "creationTime": {"clock": "fixture", "value": 20}},
                         {"pid": 404, "image": "other-child", "creationTime": {"clock": "fixture", "value": 30}}],
            "rawSnapshot": [{"pid": 303, "parentPid": 202}, {"pid": 404, "parentPid": 202}],
            "excludedOlderProcesses": [], "errors": [],
        }

        def probe(pid, captured):
            self.assertEqual(pid, 202)
            captured.update(observation)
            return [303, 404]

        full = {"success": True, "stats": {"indexedFiles": len(BENCHMARK.SOURCES)}}
        with patch.object(BENCHMARK.transport, "Server", return_value=server), patch.object(BENCHMARK, "initialize", return_value=0), patch.object(BENCHMARK, "call", return_value=(1, full)), patch.object(BENCHMARK, "facts", return_value={"st_files": [{"path": "retained"}]}), patch.object(BENCHMARK, "children", side_effect=probe), patch.object(BENCHMARK, "close", return_value={"exitCode": 0}):
            with self.assertRaises(BENCHMARK.SampleFailure) as caught:
                BENCHMARK.sample(Path("unused"), Path("unused"), 0, "rust")
        output = caught.exception.output
        self.assertIs(output["passed"], False)
        self.assertEqual(output["failure"]["phase"], "full-index")
        self.assertIn("Expected one retained Trust child", output["failure"]["message"])
        self.assertEqual(output["childrenAfterFullIndex"], [303, 404])
        self.assertEqual(output["processesAfterFullIndex"], observation)
        self.assertEqual(caught.exception.snapshots["full"], {"st_files": [{"path": "retained"}]})
        self.assertEqual(output["lastShutdown"], {"exitCode": 0})

    def test_full_index_identity_error_retains_raw_candidates_before_cleanup(self):
        server = SimpleNamespace(process=SimpleNamespace(pid=202), stderr=[])
        observation = {
            "observedChildPids": [303], "childPids": [303],
            "parent": {"pid": 202, "creationTime": {"clock": "fixture", "value": 10}},
            "children": [{"pid": 303, "creationTime": None}],
            "rawSnapshot": [{"pid": 303, "parentPid": 202}],
            "excludedOlderProcesses": [],
            "errors": [{"operation": "GetProcessTimes", "winerror": 5}],
        }

        def probe(pid, captured):
            captured.update(observation)
            raise RuntimeError("GetProcessTimes denied")

        full = {"success": True, "stats": {"indexedFiles": len(BENCHMARK.SOURCES)}}
        with patch.object(BENCHMARK.transport, "Server", return_value=server), patch.object(BENCHMARK, "initialize", return_value=0), patch.object(BENCHMARK, "call", return_value=(1, full)), patch.object(BENCHMARK, "facts", return_value={}), patch.object(BENCHMARK, "children", side_effect=probe), patch.object(BENCHMARK, "close", return_value={"exitCode": 0}):
            with self.assertRaises(BENCHMARK.SampleFailure) as caught:
                BENCHMARK.sample(Path("unused"), Path("unused"), 0, "rust")
        output = caught.exception.output
        self.assertIs(output["passed"], False)
        self.assertEqual(output["failure"]["phase"], "full-index")
        self.assertEqual(output["failure"]["message"], "GetProcessTimes denied")
        self.assertEqual(output["processesAfterFullIndex"], observation)
        self.assertEqual(output["lastShutdown"], {"exitCode": 0})

    def test_workspace_cleanup_does_not_replace_primary_failure(self):
        original_directory = tempfile.TemporaryDirectory

        class CleanupFailure:
            def __init__(self, *args, **kwargs):
                self.delegate = original_directory(*args, **kwargs)

            def __enter__(self):
                return self.delegate.__enter__()

            def __exit__(self, *args):
                self.delegate.__exit__(*args)
                raise OSError("workspace cleanup failed")

        server = SimpleNamespace(process=SimpleNamespace(pid=os.getpid()), stderr=["primary diagnostic"])
        with patch.object(BENCHMARK, "tempfile", SimpleNamespace(TemporaryDirectory=CleanupFailure)), patch.object(BENCHMARK.transport, "Server", return_value=server), patch.object(BENCHMARK, "initialize", return_value=0), patch.object(BENCHMARK, "call", side_effect=RuntimeError("primary index failure")), patch.object(BENCHMARK, "close", return_value={"exitCode": 0}):
            with self.assertRaises(BENCHMARK.SampleFailure) as caught:
                BENCHMARK.sample(Path("unused"), Path("unused"), 4, "rust")
        output = caught.exception.output
        self.assertIs(output["passed"], False)
        self.assertEqual(output["failure"]["message"], "primary index failure")
        self.assertEqual(output["failure"]["phase"], "full-index")
        self.assertEqual(output["workspaceCleanupFailure"]["message"], "workspace cleanup failed")

    def test_failed_sample_keeps_partial_report_and_nonzero_exit(self):
        program = '''
import importlib.util
from pathlib import Path
import sys
spec = importlib.util.spec_from_file_location("benchmark", sys.argv[1])
benchmark = importlib.util.module_from_spec(spec)
spec.loader.exec_module(benchmark)
def sample(binary, trust, number, label):
    if label == "bun":
        return {"sample": number, "runtime": label, "passed": True}, {}
    output = {"sample": number, "runtime": label, "passed": False,
              "phase": "cold-noop-children", "previousParentPid": 101,
              "currentParentPid": 202, "childrenBeforeColdNoop": [303],
              "childrenAfterColdNoop": [303], "stderrTail": "bounded diagnostic",
              "processesAfterColdNoop": {"children": [{"pid": 303, "alive": None,
                  "errors": [{"operation": "OpenProcess", "message": "denied"}]}]}}
    benchmark.sample_failure(output, RuntimeError("Cold no-op started an analyzer child"))
    raise benchmark.SampleFailure(output, {"full": {"st_files": [{"path": "retained"}]}})
benchmark.sample = sample
binary, evidence = sys.argv[2:]
sys.argv = [sys.argv[1], binary, "--baseline-binary", binary, "--trust-lsp", binary,
            "--pairs", "1", "--evidence", evidence]
benchmark.main()
'''
        with tempfile.TemporaryDirectory(prefix="st-benchmark-failure-") as temporary:
            directory = Path(temporary)
            binary = directory / "artifact"
            binary.write_bytes(b"not executed")
            evidence = directory / "partial.json"
            result = subprocess.run([sys.executable, "-c", program, str(ROOT / "scripts/compare-rust-backend.py"), str(binary), str(evidence)], stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=30)
            self.assertNotEqual(result.returncode, 0)
            self.assertIn(b"Cold no-op started an analyzer child", result.stderr)
            report = json.loads(evidence.read_text(encoding="utf-8"))
            self.assertIs(report["passed"], False)
            self.assertIs(report["incomplete"], True)
            self.assertEqual([sample["runtime"] for sample in report["samples"]], ["bun", "rust"])
            self.assertEqual(report["failure"]["phase"], "cold-noop-children")
            self.assertEqual(report["failure"]["runtime"], "rust")
            self.assertEqual(report["failure"]["pair"], 0)
            failed = report["samples"][1]
            self.assertEqual(failed["childrenAfterColdNoop"], [303])
            self.assertIsNone(failed["processesAfterColdNoop"]["children"][0]["alive"])
            self.assertEqual(report["partialSnapshots"]["full"]["st_files"], [{"path": "retained"}])
            self.assertEqual(list(directory.glob("partial.json.*.tmp")), [])


if __name__ == "__main__":
    unittest.main()
