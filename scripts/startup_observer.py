from __future__ import annotations

from io import BufferedReader
import json
from pathlib import Path
import re
import subprocess
import threading
import time


STARTUP_BANNER = re.compile(
    rb"\nRust backend: 21 tools; dashboard http://127\.0\.0\.1:[0-9]{1,5}\r?\n"
)


class StartupObserver:
    def __init__(self) -> None:
        self.ready = threading.Event()
        self._lock = threading.Lock()
        self._stderr = bytearray()
        self._banner_tail = b"\n"

    @property
    def stderr(self) -> bytes:
        with self._lock:
            return bytes(self._stderr)

    def feed(self, chunk: bytes) -> None:
        with self._lock:
            if not self.ready.is_set():
                observed = self._banner_tail + chunk
                if STARTUP_BANNER.search(observed):
                    self.ready.set()
                self._banner_tail = observed[-128:]
            self._stderr.extend(chunk)
            del self._stderr[:-65536]

    def drain_stderr(self, stream: BufferedReader) -> None:
        while chunk := stream.read1(4096):
            self.feed(chunk)

    def wait_for_discovery(self, child: subprocess.Popen[bytes], port_file: Path, timeout: float) -> dict:
        deadline = time.monotonic() + timeout
        while True:
            if child.poll() is not None:
                raise AssertionError(f"exited during startup: {self.stderr!r}")
            if self.ready.is_set():
                try:
                    port_info = json.loads(port_file.read_bytes())
                    if port_info.get("pid") == child.pid:
                        return port_info
                except (ValueError, FileNotFoundError):
                    pass
            if time.monotonic() >= deadline:
                raise TimeoutError("discovery file was not published")
            time.sleep(0.01)
