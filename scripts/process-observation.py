from __future__ import annotations

import ctypes
import os
from pathlib import Path
import sys
import time


def failure(operation, error):
    result = {"operation": operation, "type": type(error).__name__, "message": str(error)}
    for name in ("errno", "winerror"):
        value = getattr(error, name, None)
        if value is not None:
            result[name] = value
    return result


def windows_snapshot():
    from ctypes import wintypes

    class ProcessEntry(ctypes.Structure):
        _fields_ = [("size", wintypes.DWORD), ("usage", wintypes.DWORD),
                    ("pid", wintypes.DWORD), ("heap", ctypes.c_size_t),
                    ("module", wintypes.DWORD), ("threads", wintypes.DWORD),
                    ("parent", wintypes.DWORD), ("priority", wintypes.LONG),
                    ("flags", wintypes.DWORD), ("executable", wintypes.WCHAR * 260)]

    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
    kernel.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    kernel.Process32FirstW.argtypes = [wintypes.HANDLE, ctypes.POINTER(ProcessEntry)]
    kernel.Process32FirstW.restype = wintypes.BOOL
    kernel.Process32NextW.argtypes = [wintypes.HANDLE, ctypes.POINTER(ProcessEntry)]
    kernel.Process32NextW.restype = wintypes.BOOL
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.CloseHandle.restype = wintypes.BOOL
    snapshot = kernel.CreateToolhelp32Snapshot(2, 0)
    if snapshot == ctypes.c_void_p(-1).value:
        raise ctypes.WinError(ctypes.get_last_error())
    entries = []
    try:
        entry = ProcessEntry()
        entry.size = ctypes.sizeof(entry)
        more = kernel.Process32FirstW(snapshot, ctypes.byref(entry))
        while more:
            entries.append({"pid": entry.pid, "parentPid": entry.parent,
                            "executable": entry.executable, "threads": entry.threads})
            more = kernel.Process32NextW(snapshot, ctypes.byref(entry))
        if ctypes.get_last_error() != 18:
            raise ctypes.WinError(ctypes.get_last_error())
    finally:
        if not kernel.CloseHandle(snapshot):
            raise ctypes.WinError(ctypes.get_last_error())
    return entries


def windows_identity(pid):
    from ctypes import wintypes

    result = {"pid": pid, "image": None, "creationTime": None, "exitTime": None,
              "alive": None, "exitCode": None, "errors": []}
    kernel = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
    kernel.OpenProcess.restype = wintypes.HANDLE
    kernel.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD, wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
    kernel.QueryFullProcessImageNameW.restype = wintypes.BOOL
    kernel.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.POINTER(wintypes.FILETIME)] * 4
    kernel.GetProcessTimes.restype = wintypes.BOOL
    kernel.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]
    kernel.GetExitCodeProcess.restype = wintypes.BOOL
    kernel.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel.WaitForSingleObject.restype = wintypes.DWORD
    kernel.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel.CloseHandle.restype = wintypes.BOOL
    handle = kernel.OpenProcess(0x00101000, False, pid)
    if not handle:
        result["errors"].append(failure("OpenProcess", ctypes.WinError(ctypes.get_last_error())))
        return result
    try:
        image = ctypes.create_unicode_buffer(32768)
        size = wintypes.DWORD(len(image))
        if kernel.QueryFullProcessImageNameW(handle, 0, image, ctypes.byref(size)):
            result["image"] = image.value
        else:
            result["errors"].append(failure("QueryFullProcessImageNameW", ctypes.WinError(ctypes.get_last_error())))
        creation, exited, kernel_time, user_time = (wintypes.FILETIME() for _ in range(4))
        if kernel.GetProcessTimes(handle, ctypes.byref(creation), ctypes.byref(exited), ctypes.byref(kernel_time), ctypes.byref(user_time)):
            result["creationTime"] = {"clock": "windows-filetime-100ns", "value": (creation.dwHighDateTime << 32) | creation.dwLowDateTime}
            result["exitTime"] = {"clock": "windows-filetime-100ns", "value": (exited.dwHighDateTime << 32) | exited.dwLowDateTime}
        else:
            result["errors"].append(failure("GetProcessTimes", ctypes.WinError(ctypes.get_last_error())))
        code = wintypes.DWORD()
        if kernel.GetExitCodeProcess(handle, ctypes.byref(code)):
            result["exitCode"] = code.value
        else:
            result["errors"].append(failure("GetExitCodeProcess", ctypes.WinError(ctypes.get_last_error())))
        wait = kernel.WaitForSingleObject(handle, 0)
        result["waitResult"] = wait
        if wait in (0, 258):
            result["alive"] = wait == 258
        elif wait == 0xffffffff:
            result["errors"].append(failure("WaitForSingleObject", ctypes.WinError(ctypes.get_last_error())))
        else:
            result["errors"].append(failure("WaitForSingleObject", RuntimeError(f"Unexpected wait result: {wait}")))
    finally:
        if not kernel.CloseHandle(handle):
            result["errors"].append(failure("CloseHandle", ctypes.WinError(ctypes.get_last_error())))
    return result


def linux_identity(pid):
    result = {"pid": pid, "image": None, "creationTime": None, "exitTime": None,
              "alive": None, "exitCode": None, "errors": []}
    try:
        stat = Path(f"/proc/{pid}/stat").read_text()
        end = stat.rindex(")")
        fields = stat[end + 2:].split()
        result.update(executable=stat[stat.index("(") + 1:end], parentPid=int(fields[1]),
                      state=fields[0], alive=fields[0] not in {"Z", "X", "x"},
                      creationTime={"clock": "linux-proc-starttime-ticks", "value": int(fields[19])})
        if len(fields) > 49:
            result["exitCode"] = int(fields[49])
    except Exception as error:
        result["errors"].append(failure("read /proc/pid/stat", error))
    try:
        result["image"] = os.readlink(f"/proc/{pid}/exe")
    except OSError as error:
        result["errors"].append(failure("readlink /proc/pid/exe", error))
    return result


def identity(pid):
    try:
        if os.name == "nt":
            return windows_identity(pid)
        if sys.platform.startswith("linux"):
            return linux_identity(pid)
        raise RuntimeError(f"Unsupported platform: {sys.platform}")
    except Exception as error:
        return {"pid": pid, "image": None, "creationTime": None, "exitTime": None,
                "alive": None, "exitCode": None, "errors": [failure("process identity", error)]}


def observe(parent_pid, child_pids):
    result = {"observedAtUnixNs": time.time_ns(), "observedChildPids": list(child_pids),
              "parent": identity(parent_pid), "children": [identity(pid) for pid in child_pids],
              "rawSnapshot": [], "errors": []}
    if os.name == "nt":
        try:
            wanted = {parent_pid, *child_pids}
            result["rawSnapshot"] = [entry for entry in windows_snapshot() if entry["pid"] in wanted or entry["parentPid"] == parent_pid]
        except Exception as error:
            result["errors"].append(failure("CreateToolhelp32Snapshot/Process32", error))
    else:
        result["rawSnapshot"] = [{key: entry[key] for key in ("pid", "parentPid", "executable", "state") if key in entry} for entry in [result["parent"], *result["children"]]]
    return result
