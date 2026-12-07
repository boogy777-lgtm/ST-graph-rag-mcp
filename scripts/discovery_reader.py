from __future__ import annotations

from contextlib import contextmanager
import os
from typing import BinaryIO, Iterator


@contextmanager
def open_discovery(path: str | os.PathLike[str]) -> Iterator[BinaryIO]:
    if os.name != "nt":
        with open(path, "rb") as stream:
            yield stream
        return

    import ctypes
    from ctypes import wintypes
    import msvcrt

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateFileW.argtypes = [
        wintypes.LPCWSTR, wintypes.DWORD, wintypes.DWORD, wintypes.LPVOID,
        wintypes.DWORD, wintypes.DWORD, wintypes.HANDLE,
    ]
    kernel.CreateFileW.restype = wintypes.HANDLE
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.CloseHandle.restype = wintypes.BOOL
    generic_read = 0x80000000
    file_share_read = 0x00000001
    file_share_write = 0x00000002
    file_share_delete = 0x00000004
    open_existing = 3
    file_attribute_normal = 0x00000080
    handle = kernel.CreateFileW(
        os.fsdecode(path), generic_read,
        file_share_read | file_share_write | file_share_delete,
        None, open_existing, file_attribute_normal, None,
    )
    if handle == ctypes.c_void_p(-1).value:
        error = ctypes.WinError(ctypes.get_last_error())
        error.filename = os.fspath(path)
        raise error
    descriptor = -1
    try:
        descriptor = msvcrt.open_osfhandle(handle, os.O_RDONLY | os.O_BINARY)
        handle = None
        stream = os.fdopen(descriptor, "rb")
        descriptor = -1
        with stream:
            yield stream
    finally:
        if descriptor != -1:
            os.close(descriptor)
        if handle is not None:
            kernel.CloseHandle(handle)
