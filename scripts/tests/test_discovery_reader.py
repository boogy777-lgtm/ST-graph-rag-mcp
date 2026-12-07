import errno
import importlib.util
import os
from pathlib import Path
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[2]
SPEC = importlib.util.spec_from_file_location("discovery_reader", ROOT / "scripts/discovery_reader.py")
assert SPEC is not None and SPEC.loader is not None
DISCOVERY = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(DISCOVERY)


class DiscoveryReader(unittest.TestCase):
    def test_reads_binary_bytes_and_closes(self):
        with tempfile.TemporaryDirectory(prefix="stgraph-discovery-") as temp:
            path = Path(temp) / "ui-Ω.port"
            content = b"\x00previous owner\r\n\xff"
            path.write_bytes(content)
            with DISCOVERY.open_discovery(path) as stream:
                self.assertEqual(stream.read(), content)
                self.assertFalse(stream.closed)
            self.assertTrue(stream.closed)

    def test_missing_file_remains_file_not_found(self):
        with tempfile.TemporaryDirectory(prefix="stgraph-discovery-") as temp:
            with self.assertRaises(FileNotFoundError):
                with DISCOVERY.open_discovery(Path(temp) / "missing.port"):
                    self.fail("missing discovery file was opened")

    def test_exception_closes_descriptor_and_allows_replace_and_delete(self):
        with tempfile.TemporaryDirectory(prefix="stgraph-discovery-") as temp:
            path = Path(temp) / "ui.port"
            path.write_bytes(b"old")
            with self.assertRaisesRegex(RuntimeError, "reader failed"):
                with DISCOVERY.open_discovery(path) as stream:
                    descriptor = stream.fileno()
                    raise RuntimeError("reader failed")
            self.assertTrue(stream.closed)
            with self.assertRaises(OSError) as closed:
                os.fstat(descriptor)
            self.assertEqual(closed.exception.errno, errno.EBADF)
            replacement = path.with_suffix(".stage")
            replacement.write_bytes(b"new")
            os.replace(replacement, path)
            self.assertEqual(path.read_bytes(), b"new")
            path.unlink()
            self.assertFalse(path.exists())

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

    @unittest.skipUnless(os.name == "nt", "Windows file-sharing semantics")
    def test_shared_reader_keeps_old_bytes_while_replacement_is_visible(self):
        with tempfile.TemporaryDirectory(prefix="stgraph-discovery-") as temp:
            path = Path(temp) / "ui.port"
            replacement = path.with_suffix(".stage")
            path.write_bytes(b"old")
            replacement.write_bytes(b"new")
            with DISCOVERY.open_discovery(path) as previous:
                os.replace(replacement, path)
                self.assertEqual(previous.read(), b"old")
                with DISCOVERY.open_discovery(path) as current:
                    self.assertEqual(current.read(), b"new")
                self.assertTrue(current.closed)
                self.assertFalse(previous.closed)
            self.assertTrue(previous.closed)
            self.assertEqual(path.read_bytes(), b"new")
            self.assertFalse(replacement.exists())


if __name__ == "__main__":
    unittest.main()
