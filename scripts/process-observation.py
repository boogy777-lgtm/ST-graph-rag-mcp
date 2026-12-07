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


class ProcessSnapshotError(RuntimeError):
    def __init__(self, entries, errors):
        self.entries = entries
        self.errors = errors
        super().__init__("Windows process snapshot failed: " + "; ".join(
            f"{item['operation']}: {item['message']}" for item in errors
        ))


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
        raise ProcessSnapshotError([], [failure("CreateToolhelp32Snapshot", ctypes.WinError(ctypes.get_last_error()))])
    entries = []
    errors = []
    operation = "Process32FirstW"
    try:
        entry = ProcessEntry()
        entry.size = ctypes.sizeof(entry)
        more = kernel.Process32FirstW(snapshot, ctypes.byref(entry))
        while more:
            entries.append({"pid": entry.pid, "parentPid": entry.parent,
                            "executable": entry.executable, "threads": entry.threads})
            operation = "Process32NextW"
            more = kernel.Process32NextW(snapshot, ctypes.byref(entry))
        if ctypes.get_last_error() != 18:
            errors.append(failure(operation, ctypes.WinError(ctypes.get_last_error())))
    except Exception as error:
        errors.append(failure(operation, error))
    finally:
        try:
            if not kernel.CloseHandle(snapshot):
                errors.append(failure("CloseHandle(snapshot)", ctypes.WinError(ctypes.get_last_error())))
        except Exception as error:
            errors.append(failure("CloseHandle(snapshot)", error))
    if errors:
        raise ProcessSnapshotError(entries, errors)
    return entries


def _empty_identity(pid):
    return {"pid": pid, "image": None, "creationTime": None, "exitTime": None,
            "alive": None, "exitCode": None, "errors": []}


def _windows_kernel():
    from ctypes import wintypes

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
    return kernel


class WindowsProcess:
    def __init__(self, pid):
        self.pid = pid
        self.kernel = _windows_kernel()
        self.handle = self.kernel.OpenProcess(0x00101000, False, pid)
        if not self.handle:
            raise ctypes.WinError(ctypes.get_last_error())

    def identity(self):
        from ctypes import wintypes

        kernel, handle = self.kernel, self.handle
        result = _empty_identity(self.pid)
        wait = kernel.WaitForSingleObject(handle, 0)
        result["waitResult"] = wait
        if wait in (0, 258):
            result["alive"] = wait == 258
        elif wait == 0xffffffff:
            result["errors"].append(failure("WaitForSingleObject", ctypes.WinError(ctypes.get_last_error())))
        else:
            result["errors"].append(failure("WaitForSingleObject", RuntimeError(f"Unexpected wait result: {wait}")))
        image = ctypes.create_unicode_buffer(32768)
        size = wintypes.DWORD(len(image))
        if kernel.QueryFullProcessImageNameW(handle, 0, image, ctypes.byref(size)):
            result["image"] = image.value
        else:
            result["errors"].append(failure("QueryFullProcessImageNameW", ctypes.WinError(ctypes.get_last_error())))
        creation, exited, kernel_time, user_time = (wintypes.FILETIME() for _ in range(4))
        if kernel.GetProcessTimes(handle, ctypes.byref(creation), ctypes.byref(exited), ctypes.byref(kernel_time), ctypes.byref(user_time)):
            result["creationTime"] = {"clock": "windows-filetime-100ns", "value": (creation.dwHighDateTime << 32) | creation.dwLowDateTime}
            if result["alive"] is False:
                result["exitTime"] = {"clock": "windows-filetime-100ns", "value": (exited.dwHighDateTime << 32) | exited.dwLowDateTime}
        else:
            result["errors"].append(failure("GetProcessTimes", ctypes.WinError(ctypes.get_last_error())))
        code = wintypes.DWORD()
        if kernel.GetExitCodeProcess(handle, ctypes.byref(code)):
            result["exitCode"] = code.value
        else:
            result["errors"].append(failure("GetExitCodeProcess", ctypes.WinError(ctypes.get_last_error())))
        return result

    def close(self):
        if self.handle is not None:
            handle, self.handle = self.handle, None
            if not self.kernel.CloseHandle(handle):
                raise ctypes.WinError(ctypes.get_last_error())


def windows_identity(pid):
    result = _empty_identity(pid)
    try:
        process = WindowsProcess(pid)
    except Exception as error:
        result["errors"].append(failure("OpenProcess", error))
        return result
    try:
        result.update(process.identity())
    except Exception as error:
        result["errors"].append(failure("process identity", error))
    finally:
        try:
            process.close()
        except Exception as error:
            result["errors"].append(failure("CloseHandle", error))
    return result


class ProcessProbeError(RuntimeError):
    def __init__(self, observation):
        self.observation = observation
        errors = [item for item in observation["errors"] if item.get("mandatory")]
        super().__init__("Windows process-generation probe failed: " + "; ".join(
            f"{item['operation']} pid={item.get('pid')}: {item['message']}" for item in errors
        ))


def _creation_value(identity):
    if any(error.get("operation") in {"OpenProcess", "GetProcessTimes", "process identity"} for error in identity.get("errors", [])):
        return None
    value = identity.get("creationTime")
    if not isinstance(value, dict) or value.get("clock") != "windows-filetime-100ns":
        return None
    ticks = value.get("value")
    return ticks if type(ticks) is int and 0 < ticks < 1 << 64 else None


def windows_child_process_ids(parent_pid, observation=None):
    report = observation if observation is not None else {}
    report.update(observedAtUnixNs=time.time_ns(), observedChildPids=[], childPids=[],
                  excludedOlderProcesses=[], parent=_empty_identity(parent_pid),
                  children=[], rawSnapshot=[], snapshotComplete=False, errors=[])
    handles = []

    def capture(pid, result):
        process = None
        try:
            process = WindowsProcess(pid)
            handles.append((process, result))
        except Exception as error:
            result["errors"].append(failure("OpenProcess", error))
        if process is not None:
            try:
                result.update(process.identity())
            except Exception as error:
                result["errors"].append(failure("process identity", error))
        mandatory_operations = {"OpenProcess", "GetProcessTimes", "process identity"}
        if _creation_value(result) is None and not any(item["operation"] in mandatory_operations for item in result["errors"]):
            result["errors"].append(failure("GetProcessTimes", ValueError("Creation time is unavailable or invalid")))
        for error in result["errors"]:
            report["errors"].append({**error, "pid": pid, "mandatory": error["operation"] in mandatory_operations})
        return process

    try:
        parent = capture(parent_pid, report["parent"])
        if parent is not None:
            try:
                snapshot = windows_snapshot()
                report["snapshotComplete"] = True
            except ProcessSnapshotError as error:
                snapshot = error.entries
                report["errors"].extend({**detail, "pid": parent_pid, "mandatory": True} for detail in error.errors)
            except Exception as error:
                snapshot = []
                report["errors"].append({**failure("CreateToolhelp32Snapshot/Process32", error), "pid": parent_pid, "mandatory": True})
            report["rawSnapshot"] = [dict(entry) for entry in snapshot if entry["pid"] == parent_pid or entry["parentPid"] == parent_pid]
            report["observedChildPids"] = sorted({entry["pid"] for entry in snapshot if entry["parentPid"] == parent_pid})
            report["childPids"] = list(report["observedChildPids"])
            for pid in report["observedChildPids"]:
                result = _empty_identity(pid)
                report["children"].append(result)
                capture(pid, result)
            parent_created = _creation_value(report["parent"])
            excluded = set()
            for result in report["children"]:
                child_created = _creation_value(result)
                if parent_created is not None and child_created is not None and child_created < parent_created:
                    excluded.add(result["pid"])
                    report["excludedOlderProcesses"].append({
                        "pid": result["pid"], "parentPid": parent_pid,
                        "reason": "creation_time_before_parent",
                        "childCreationTime": dict(result["creationTime"]),
                        "parentCreationTime": dict(report["parent"]["creationTime"]),
                    })
            report["childPids"] = [pid for pid in report["observedChildPids"] if pid not in excluded]
    finally:
        for process, result in reversed(handles):
            try:
                process.close()
            except Exception as error:
                detail = failure("CloseHandle", error)
                result["errors"].append(detail)
                report["errors"].append({**detail, "pid": result["pid"], "mandatory": True})
    if any(error.get("mandatory") for error in report["errors"]):
        raise ProcessProbeError(report)
    return list(report["childPids"])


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
              "childPids": list(child_pids), "excludedOlderProcesses": [],
              "parent": identity(parent_pid), "children": [identity(pid) for pid in child_pids],
              "rawSnapshot": [], "errors": []}
    if os.name == "nt":
        wanted = {parent_pid, *child_pids}
        try:
            result["rawSnapshot"] = [entry for entry in windows_snapshot() if entry["pid"] in wanted or entry["parentPid"] == parent_pid]
        except ProcessSnapshotError as error:
            result["rawSnapshot"] = [entry for entry in error.entries if entry["pid"] in wanted or entry["parentPid"] == parent_pid]
            result["errors"].extend(error.errors)
        except Exception as error:
            result["errors"].append(failure("CreateToolhelp32Snapshot/Process32", error))
    else:
        result["rawSnapshot"] = [{key: entry[key] for key in ("pid", "parentPid", "executable", "state") if key in entry} for entry in [result["parent"], *result["children"]]]
    return result
