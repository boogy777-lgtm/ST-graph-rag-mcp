import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("startup_observer", ROOT / "scripts/startup_observer.py")
assert SPEC is not None and SPEC.loader is not None
STARTUP = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(STARTUP)
BANNER = b"Rust backend: 21 tools; dashboard http://127.0.0.1:61131\n"


class StartupObservation(unittest.TestCase):
    def test_pipe_banner_is_observed_while_child_keeps_stdin_and_stderr_open(self):
        observer = STARTUP.StartupObserver()
        program = (
            "import sys\n"
            f"sys.stderr.buffer.write({BANNER!r})\n"
            "sys.stderr.buffer.flush()\n"
            "sys.stdin.buffer.read(1)\n"
        )
        child = subprocess.Popen(
            [sys.executable, "-u", "-c", program],
            stdin=subprocess.PIPE, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
        )
        reader = threading.Thread(target=observer.drain_stderr, args=(child.stderr,), daemon=True)
        reader.start()
        try:
            self.assertTrue(observer.ready.wait(5), "startup banner was buffered until EOF")
            self.assertIsNone(child.poll())
            self.assertFalse(child.stdin.closed)
            self.assertTrue(reader.is_alive())
            self.assertIn(BANNER, observer.stderr)
        finally:
            child.stdin.close()
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait(timeout=5)
            reader.join(5)
            child.stderr.close()
        self.assertFalse(reader.is_alive())

    def test_chunked_banner_requires_a_complete_line_and_stderr_remains_bounded(self):
        observer = STARTUP.StartupObserver()
        observer.feed(b"x" * 70000 + BANNER)
        self.assertFalse(observer.ready.is_set())
        observer.feed(b"\n")
        for chunk in (BANNER[:7], BANNER[7:31], BANNER[31:-1], b"\r"):
            observer.feed(chunk)
            self.assertFalse(observer.ready.is_set())
        observer.feed(b"\n")
        self.assertTrue(observer.ready.is_set())
        tail = b"bounded stderr\n" * 10000
        observer.feed(tail)
        self.assertEqual(observer.stderr, tail[-65536:])
        self.assertTrue(observer.ready.is_set())

    def test_port_is_never_opened_before_banner_and_reads_replacement_after_ack(self):
        observer = STARTUP.StartupObserver()
        child = SimpleNamespace(pid=71, poll=Mock(return_value=None))
        port_file = Mock(spec=Path)
        port_file.read_bytes.return_value = b"previous owner: port\r\n"
        clock = Mock()
        clock.monotonic.side_effect = [0.0, 0.0]
        published = {"pid": 71, "port": 61131}

        def finish_publication(interval):
            self.assertEqual(interval, 0.01)
            port_file.read_bytes.assert_not_called()
            port_file.read_bytes.return_value = json.dumps(published).encode()
            observer.feed(BANNER)

        clock.sleep.side_effect = finish_publication
        with patch.object(STARTUP, "time", clock):
            self.assertEqual(observer.wait_for_discovery(child, port_file, 8), published)
        clock.sleep.assert_called_once_with(0.01)
        port_file.read_bytes.assert_called_once_with()
        self.assertEqual(child.poll.call_count, 2)

    def test_premature_exit_reports_stderr_without_opening_port(self):
        observer = STARTUP.StartupObserver()
        observer.feed(b"[st-graph-rag-mcp] startup failed\n")
        child = SimpleNamespace(pid=71, poll=Mock(return_value=1))
        port_file = Mock(spec=Path)
        with self.assertRaisesRegex(AssertionError, "exited during startup:.*startup failed"):
            observer.wait_for_discovery(child, port_file, 8)
        port_file.read_bytes.assert_not_called()

    def test_startup_timeout_keeps_original_deadline_without_opening_port(self):
        observer = STARTUP.StartupObserver()
        child = SimpleNamespace(pid=71, poll=Mock(return_value=None))
        port_file = Mock(spec=Path)
        clock = Mock()
        clock.monotonic.side_effect = [0.0, 7.99, 8.0]
        with patch.object(STARTUP, "time", clock):
            with self.assertRaisesRegex(TimeoutError, "discovery file was not published"):
                observer.wait_for_discovery(child, port_file, 8)
        clock.sleep.assert_called_once_with(0.01)
        port_file.read_bytes.assert_not_called()
        self.assertEqual(child.poll.call_count, 2)

    def test_publication_ack_still_requires_valid_json_and_matching_child_pid(self):
        observer = STARTUP.StartupObserver()
        observer.feed(BANNER)
        child = SimpleNamespace(pid=71, poll=Mock(return_value=None))
        published = {"pid": 71, "port": 61131}
        port_file = Mock(spec=Path)
        port_file.read_bytes.side_effect = [
            FileNotFoundError(), b"previous owner: port\r\n",
            b'{"pid": 72, "port": 61131}', json.dumps(published).encode(),
        ]
        clock = Mock()
        clock.monotonic.side_effect = [0.0, 0.0, 0.0, 0.0]
        with patch.object(STARTUP, "time", clock):
            self.assertEqual(observer.wait_for_discovery(child, port_file, 8), published)
        self.assertEqual(port_file.read_bytes.call_count, 4)
        self.assertEqual(child.poll.call_count, 4)
        self.assertEqual(clock.sleep.call_count, 3)

    @unittest.skipUnless(os.name == "nt", "Windows file-sharing semantics")
    def test_ordinary_reader_denies_replace_until_closed(self):
        with tempfile.TemporaryDirectory(prefix="stgraph-discovery-") as temp:
            path = Path(temp) / "ui.port"
            replacement = path.with_suffix(".stage")
            path.write_bytes(b"old")
            replacement.write_bytes(b"new")
            with path.open("rb") as stream:
                with self.assertRaises(OSError) as denied:
                    os.replace(replacement, path)
                self.assertIn(denied.exception.winerror, (5, 32))
                self.assertEqual(stream.read(), b"old")
                self.assertEqual(path.read_bytes(), b"old")
                self.assertEqual(replacement.read_bytes(), b"new")
            os.replace(replacement, path)
            self.assertEqual(path.read_bytes(), b"new")
            self.assertFalse(replacement.exists())


if __name__ == "__main__":
    unittest.main()
