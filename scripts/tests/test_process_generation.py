import copy
import importlib.util
import json
import os
from pathlib import Path
import queue
import subprocess
import sys
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch


ROOT = Path(__file__).resolve().parents[2]


def load_module(name, filename):
    specification = importlib.util.spec_from_file_location(name, ROOT / "scripts" / filename)
    assert specification is not None and specification.loader is not None
    module = importlib.util.module_from_spec(specification)
    specification.loader.exec_module(module)
    return module


OBSERVATION = load_module("generation_observation", "process-observation.py")
TRANSPORT = load_module("generation_transport", "verify-rust-r1.py")


def identity(pid, created, alive=True, errors=()):
    return {"pid": pid, "image": f"process-{pid}.exe", "creationTime": None if created is None else {
        "clock": "windows-filetime-100ns", "value": created,
    }, "exitTime": None, "alive": alive, "exitCode": None, "errors": list(errors)}


def entry(pid, parent, executable="process.exe"):
    return {"pid": pid, "parentPid": parent, "executable": executable, "threads": 1}


class Processes:
    def __init__(self, identities, open_errors=(), close_errors=()):
        self.identities = identities
        self.open_errors = set(open_errors)
        self.close_errors = set(close_errors)
        self.events = []
        self.open_handles = set()

    def __call__(self, pid):
        self.events.append(("open", pid))
        if pid in self.open_errors:
            raise PermissionError(f"cannot open {pid}")
        self.open_handles.add(pid)

        def capture():
            self.events.append(("identity", pid))
            return copy.deepcopy(self.identities[pid])

        def close():
            self.events.append(("close", pid))
            self.open_handles.remove(pid)
            if pid in self.close_errors:
                raise OSError(f"cannot close {pid}")

        return SimpleNamespace(identity=capture, close=close)


class ProcessGeneration(unittest.TestCase):
    def test_only_strictly_older_candidates_are_excluded_with_proof(self):
        processes = Processes({1: identity(1, 1000), 2: identity(2, 999),
                               3: identity(3, 1000, False), 4: identity(4, 1001)})
        snapshot = [entry(1, 9), entry(2, 1, "trust-lsp.exe"),
                    entry(3, 1, "vctip.exe"), entry(4, 1, "vctip.exe"), entry(5, 9)]

        def capture_snapshot():
            self.assertEqual(processes.open_handles, {1})
            return snapshot

        report = {}
        with patch.object(OBSERVATION, "WindowsProcess", processes), patch.object(OBSERVATION, "windows_snapshot", side_effect=capture_snapshot) as capture:
            self.assertEqual(OBSERVATION.windows_child_process_ids(1, report), [3, 4])
        capture.assert_called_once_with()
        self.assertEqual(report["observedChildPids"], [2, 3, 4])
        self.assertEqual(report["childPids"], [3, 4])
        self.assertEqual(report["rawSnapshot"], snapshot[:4])
        self.assertIs(report["snapshotComplete"], True)
        self.assertEqual(report["excludedOlderProcesses"], [{"pid": 2, "parentPid": 1,
            "reason": "creation_time_before_parent", "childCreationTime": {"clock": "windows-filetime-100ns", "value": 999},
            "parentCreationTime": {"clock": "windows-filetime-100ns", "value": 1000}}])
        self.assertEqual(report["errors"], [])
        self.assertEqual([pid for event, pid in processes.events if event == "close"], [4, 3, 2, 1])
        self.assertEqual(processes.open_handles, set())

    def test_exited_parent_does_not_hide_a_surviving_child(self):
        processes = Processes({1: identity(1, 1000, False), 2: identity(2, 1001)})
        with patch.object(OBSERVATION, "WindowsProcess", processes), patch.object(OBSERVATION, "windows_snapshot", return_value=[entry(2, 1)]):
            report = {}
            self.assertEqual(OBSERVATION.windows_child_process_ids(1, report), [2])
        self.assertIs(report["parent"]["alive"], False)
        self.assertEqual(processes.open_handles, set())

    def test_unknown_birth_never_disappears_or_returns_success(self):
        for failing_pid in (1, 2):
            with self.subTest(failing_pid=failing_pid):
                identities = {1: identity(1, 1000), 2: identity(2, 999)}
                identities[failing_pid] = identity(failing_pid, None, errors=[
                    OBSERVATION.failure("GetProcessTimes", PermissionError("denied"))])
                processes = Processes(identities)
                report = {}
                with patch.object(OBSERVATION, "WindowsProcess", processes), patch.object(OBSERVATION, "windows_snapshot", return_value=[entry(2, 1)]):
                    with self.assertRaises(OBSERVATION.ProcessProbeError) as caught:
                        OBSERVATION.windows_child_process_ids(1, report)
                self.assertIs(caught.exception.observation, report)
                self.assertEqual(report["observedChildPids"], [2])
                self.assertEqual(report["childPids"], [2])
                self.assertEqual(report["excludedOlderProcesses"], [])
                self.assertTrue(any(error["mandatory"] and error["operation"] == "GetProcessTimes" for error in report["errors"]))
                self.assertEqual(processes.open_handles, set())

    def test_failed_birth_query_cannot_support_exclusion_even_with_stale_ticks(self):
        diagnostic = OBSERVATION.failure("GetProcessTimes", PermissionError("denied"))
        processes = Processes({1: identity(1, 1000), 2: identity(2, 999, errors=[diagnostic])})
        report = {}
        with patch.object(OBSERVATION, "WindowsProcess", processes), patch.object(OBSERVATION, "windows_snapshot", return_value=[entry(2, 1)]):
            with self.assertRaises(OBSERVATION.ProcessProbeError):
                OBSERVATION.windows_child_process_ids(1, report)
        self.assertEqual(report["observedChildPids"], [2])
        self.assertEqual(report["childPids"], [2])
        self.assertEqual(report["excludedOlderProcesses"], [])
        self.assertEqual(processes.open_handles, set())

    def test_missing_invalid_or_noninteger_birth_is_unknown(self):
        for created in (None, 0, -1, True, 999.0, "999", 1 << 64):
            with self.subTest(created=created):
                processes = Processes({1: identity(1, 1000), 2: identity(2, created)})
                report = {}
                with patch.object(OBSERVATION, "WindowsProcess", processes), patch.object(OBSERVATION, "windows_snapshot", return_value=[entry(2, 1)]):
                    with self.assertRaises(OBSERVATION.ProcessProbeError):
                        OBSERVATION.windows_child_process_ids(1, report)
                self.assertEqual(report["childPids"], [2])
                self.assertEqual(processes.open_handles, set())

    def test_open_failures_preserve_candidates_and_close_every_opened_handle(self):
        for failing_pid in (1, 2):
            with self.subTest(failing_pid=failing_pid):
                processes = Processes({1: identity(1, 1000), 2: identity(2, 1001)}, open_errors=[failing_pid])
                report = {}
                with patch.object(OBSERVATION, "WindowsProcess", processes), patch.object(OBSERVATION, "windows_snapshot", return_value=[entry(2, 1)]) as snapshot:
                    with self.assertRaises(OBSERVATION.ProcessProbeError) as caught:
                        OBSERVATION.windows_child_process_ids(1, report)
                self.assertIs(caught.exception.observation, report)
                self.assertEqual(processes.open_handles, set())
                if failing_pid == 1:
                    snapshot.assert_not_called()
                else:
                    self.assertEqual(report["childPids"], [2])
                    self.assertIsNone(report["children"][0]["creationTime"])
                self.assertTrue(any(error["operation"] == "OpenProcess" and error["mandatory"] for error in report["errors"]))

    def test_snapshot_and_handle_cleanup_failures_remain_failed(self):
        for operation in ("snapshot", "close"):
            with self.subTest(operation=operation):
                processes = Processes({1: identity(1, 1000), 2: identity(2, 1001)}, close_errors=[2] if operation == "close" else [])
                snapshot = Mock(side_effect=OSError("snapshot denied")) if operation == "snapshot" else Mock(return_value=[entry(2, 1)])
                report = {}
                with patch.object(OBSERVATION, "WindowsProcess", processes), patch.object(OBSERVATION, "windows_snapshot", snapshot):
                    with self.assertRaises(OBSERVATION.ProcessProbeError) as caught:
                        OBSERVATION.windows_child_process_ids(1, report)
                self.assertIs(caught.exception.observation, report)
                self.assertEqual(processes.open_handles, set())
                self.assertEqual(processes.events[-1], ("close", 1))
                self.assertTrue(any(error["mandatory"] for error in report["errors"]))

    def test_snapshot_preserves_partial_rows_and_primary_and_cleanup_errors(self):
        last_error = [0]
        seen = []

        def first(snapshot, pointer):
            pointer._obj.pid = 1
            pointer._obj.parent = 9
            pointer._obj.executable = "parent.exe"
            pointer._obj.threads = 1
            return True

        def following(snapshot, pointer):
            seen.append(snapshot)
            if len(seen) == 1:
                pointer._obj.pid = 2
                pointer._obj.parent = 1
                pointer._obj.executable = "child.exe"
                return True
            last_error[0] = 5
            return False

        def close(snapshot):
            last_error[0] = 6
            return False

        kernel = SimpleNamespace(CreateToolhelp32Snapshot=Mock(return_value=42),
            Process32FirstW=Mock(side_effect=first), Process32NextW=Mock(side_effect=following), CloseHandle=Mock(side_effect=close))
        with patch.object(OBSERVATION.ctypes, "WinDLL", return_value=kernel, create=True), patch.object(OBSERVATION.ctypes, "get_last_error", side_effect=lambda: last_error[0], create=True), patch.object(OBSERVATION.ctypes, "WinError", side_effect=lambda code: OSError(code, "injected Windows error"), create=True):
            with self.assertRaises(OBSERVATION.ProcessSnapshotError) as caught:
                OBSERVATION.windows_snapshot()
        snapshot_error = caught.exception
        self.assertEqual(snapshot_error.entries, [entry(1, 9, "parent.exe"), entry(2, 1, "child.exe")])
        self.assertEqual([item["operation"] for item in snapshot_error.errors], ["Process32NextW", "CloseHandle(snapshot)"])
        self.assertEqual([item["errno"] for item in snapshot_error.errors], [5, 6])
        kernel.CreateToolhelp32Snapshot.assert_called_once_with(2, 0)
        kernel.CloseHandle.assert_called_once_with(42)
        processes = Processes({1: identity(1, 1000), 2: identity(2, 1001)})
        report = {}
        with patch.object(OBSERVATION, "WindowsProcess", processes), patch.object(OBSERVATION, "windows_snapshot", side_effect=snapshot_error) as capture:
            with self.assertRaises(OBSERVATION.ProcessProbeError) as probe:
                OBSERVATION.windows_child_process_ids(1, report)
        capture.assert_called_once_with()
        self.assertIs(probe.exception.observation, report)
        self.assertEqual(report["rawSnapshot"], snapshot_error.entries)
        self.assertEqual(report["observedChildPids"], [2])
        self.assertEqual(report["childPids"], [2])
        self.assertEqual([item["operation"] for item in report["errors"]], ["Process32NextW", "CloseHandle(snapshot)"])
        self.assertIs(report["snapshotComplete"], False)
        self.assertTrue(all(item["mandatory"] for item in report["errors"]))
        self.assertEqual(processes.open_handles, set())

    def test_snapshot_creation_failure_does_not_close_an_invalid_handle(self):
        kernel = SimpleNamespace(CreateToolhelp32Snapshot=Mock(return_value=OBSERVATION.ctypes.c_void_p(-1).value),
            Process32FirstW=Mock(), Process32NextW=Mock(), CloseHandle=Mock())
        with patch.object(OBSERVATION.ctypes, "WinDLL", return_value=kernel, create=True), patch.object(OBSERVATION.ctypes, "get_last_error", return_value=5, create=True), patch.object(OBSERVATION.ctypes, "WinError", side_effect=lambda code: OSError(code, "snapshot denied"), create=True):
            with self.assertRaises(OBSERVATION.ProcessSnapshotError) as caught:
                OBSERVATION.windows_snapshot()
        self.assertEqual(caught.exception.entries, [])
        self.assertEqual([item["operation"] for item in caught.exception.errors], ["CreateToolhelp32Snapshot"])
        kernel.Process32FirstW.assert_not_called()
        kernel.CloseHandle.assert_not_called()

    def test_optional_identity_errors_are_retained_without_alive_or_name_filters(self):
        diagnostic = OBSERVATION.failure("QueryFullProcessImageNameW", PermissionError("image denied"))
        processes = Processes({1: identity(1, 1000), 2: identity(2, 1001, None, [diagnostic])})
        report = {}
        with patch.object(OBSERVATION, "WindowsProcess", processes), patch.object(OBSERVATION, "windows_snapshot", return_value=[entry(2, 1, "vctip.exe")]):
            self.assertEqual(OBSERVATION.windows_child_process_ids(1, report), [2])
        self.assertEqual(report["children"][0]["errors"], [diagnostic])
        self.assertEqual(report["errors"], [{**diagnostic, "pid": 2, "mandatory": False}])

    def test_live_process_exit_time_is_never_read_as_defined(self):
        def times(handle, created, exited, kernel, user):
            created._obj.dwLowDateTime = 1000
            exited._obj.dwLowDateTime = 123456
            return True

        def image(handle, flags, buffer, length):
            buffer.value = "process.exe"
            return True

        for wait, expected_exit in ((258, None), (0, {"clock": "windows-filetime-100ns", "value": 123456})):
            with self.subTest(wait=wait):
                kernel = SimpleNamespace(OpenProcess=Mock(return_value=42), WaitForSingleObject=Mock(return_value=wait),
                    QueryFullProcessImageNameW=Mock(side_effect=image), GetProcessTimes=Mock(side_effect=times),
                    GetExitCodeProcess=Mock(return_value=True), CloseHandle=Mock(return_value=True))
                with patch.object(OBSERVATION, "_windows_kernel", return_value=kernel):
                    result = OBSERVATION.windows_identity(71)
                self.assertEqual(result["exitTime"], expected_exit)
                kernel.OpenProcess.assert_called_once_with(0x00101000, False, 71)
                kernel.CloseHandle.assert_called_once_with(42)

    def test_transport_keeps_optional_observation_and_failure_identity(self):
        report = {}
        failure_report = {"errors": [{"operation": "GetProcessTimes", "pid": 1, "message": "denied", "mandatory": True}]}
        error = OBSERVATION.ProcessProbeError(failure_report)
        helper = Mock(side_effect=error)
        with patch.object(TRANSPORT, "sys", SimpleNamespace(platform="win32")), patch.object(TRANSPORT, "os", SimpleNamespace(name="nt")), patch.object(TRANSPORT.PROCESS_OBSERVATION, "windows_child_process_ids", helper):
            with self.assertRaises(OBSERVATION.ProcessProbeError) as caught:
                TRANSPORT.child_process_ids(1, observation=report)
        self.assertIs(caught.exception, error)
        helper.assert_called_once_with(1, report)

    def test_linux_keeps_its_existing_pid_set_with_optional_observation(self):
        task = SimpleNamespace(glob=lambda pattern: [SimpleNamespace(read_text=lambda: "4 3"), SimpleNamespace(read_text=lambda: "4")])
        report = {"caller": "full-index"}
        recorded = {"observedChildPids": [3, 4], "childPids": [3, 4], "errors": []}
        with patch.object(TRANSPORT, "sys", SimpleNamespace(platform="linux")), patch.object(TRANSPORT, "Path", return_value=task), patch.object(TRANSPORT.PROCESS_OBSERVATION, "observe", return_value=recorded) as observe:
            self.assertEqual(TRANSPORT.child_process_ids(1, report), [3, 4])
        observe.assert_called_once_with(1, [3, 4])
        self.assertEqual(report, {"caller": "full-index", **recorded})


@unittest.skipUnless(os.name == "nt", "Windows process handles and Toolhelp snapshot")
class WindowsProcessGeneration(unittest.TestCase):
    def launch(self, program, *arguments):
        process = subprocess.Popen([sys.executable, "-u", "-c", program, *arguments],
                                   stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.addCleanup(self.close_process, process)
        return process

    def close_process(self, process):
        if not process.stdin.closed:
            process.stdin.close()
        try:
            process.wait(timeout=10)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait(timeout=10)
            self.fail("fixture process required forced termination")
        finally:
            process.stdout.close()
            process.stderr.close()

    def read_ready(self, process):
        output = queue.Queue(maxsize=1)
        reader = threading.Thread(target=lambda: output.put(process.stdout.readline(4096)), daemon=True)
        reader.start()
        try:
            value = output.get(timeout=10)
        except queue.Empty:
            process.kill()
            process.wait(timeout=10)
            raise
        finally:
            reader.join(10)
        self.assertFalse(reader.is_alive())
        return json.loads(value)

    def parent(self, count):
        program = '''
import json, os, subprocess, sys
children = []
try:
    for _ in range(int(sys.argv[1])):
        children.append(subprocess.Popen([sys.executable, "-c", "import sys; sys.stdin.buffer.read(1)"], stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL))
    print(json.dumps({"pid": os.getpid(), "children": [child.pid for child in children]}), flush=True)
    sys.stdin.buffer.read(1)
finally:
    for child in children:
        child.stdin.close()
        child.wait(timeout=10)
'''
        process = self.launch(program, str(count))
        return process, self.read_ready(process)["children"]

    def test_real_child_is_preserved_and_only_injected_older_parent_record_is_excluded(self):
        older = self.launch('import json, os, sys; print(json.dumps({"pid": os.getpid()}), flush=True); sys.stdin.buffer.read(1)')
        self.assertEqual(self.read_ready(older)["pid"], older.pid)
        parent, children = self.parent(1)
        real_snapshot = OBSERVATION.windows_snapshot

        def injected_snapshot():
            rows = real_snapshot()
            self.assertIn(older.pid, [row["pid"] for row in rows])
            return [{**row, "parentPid": parent.pid} if row["pid"] == older.pid else row for row in rows]

        report = {}
        with patch.object(OBSERVATION, "windows_snapshot", side_effect=injected_snapshot):
            result = OBSERVATION.windows_child_process_ids(parent.pid, report)
        self.assertEqual(result, children)
        self.assertIn(older.pid, report["observedChildPids"])
        excluded = next(item for item in report["excludedOlderProcesses"] if item["pid"] == older.pid)
        self.assertLess(excluded["childCreationTime"]["value"], excluded["parentCreationTime"]["value"])
        self.assertEqual(report["errors"], [])

    def test_two_real_children_remain_two_candidates(self):
        parent, children = self.parent(2)
        report = {}
        self.assertEqual(OBSERVATION.windows_child_process_ids(parent.pid, report), sorted(children))
        self.assertEqual(len(report["childPids"]), 2)
        self.assertEqual(report["errors"], [])

    def test_exited_parent_keeps_queryable_generation_until_handle_release(self):
        parent, children = self.parent(0)
        self.assertEqual(children, [])
        parent.stdin.close()
        self.assertEqual(parent.wait(timeout=10), 0)
        report = {}
        self.assertEqual(OBSERVATION.windows_child_process_ids(parent.pid, report), [])
        self.assertIs(report["parent"]["alive"], False)
        self.assertIsNotNone(report["parent"]["creationTime"])
        self.assertIsNotNone(report["parent"]["exitTime"])


if __name__ == "__main__":
    unittest.main()
