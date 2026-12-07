#!/usr/bin/env python3

from __future__ import annotations

import argparse
import hashlib
import json
import os
import platform
import re
import shutil
import subprocess
import tempfile
import tomllib
from pathlib import Path


ROOT = Path(__file__).resolve().parent.parent
WINDOWS_SYSTEM_DLLS = {
    "advapi32.dll", "bcrypt.dll", "bcryptprimitives.dll", "cfgmgr32.dll",
    "crypt32.dll", "dbghelp.dll", "dnsapi.dll", "gdi32.dll", "iphlpapi.dll",
    "kernel32.dll", "mswsock.dll", "ncrypt.dll", "ntdll.dll", "ole32.dll",
    "oleaut32.dll", "powrprof.dll", "psapi.dll", "rpcrt4.dll", "secur32.dll",
    "shell32.dll", "shlwapi.dll", "user32.dll", "userenv.dll", "version.dll",
    "winmm.dll", "ws2_32.dll",
}
LINUX_SYSTEM_LIBRARIES = {
    "libc.so.6", "libm.so.6", "libgcc_s.so.1", "libpthread.so.0", "libdl.so.2",
    "librt.so.1", "ld-linux-x86-64.so.2",
}


def command(*args: str) -> str:
    return subprocess.check_output(
        args, cwd=ROOT, env=clean_environment(), text=True, encoding="utf-8", errors="replace", timeout=60,
    ).strip()


def clean_environment() -> dict[str, str]:
    environment = os.environ.copy()
    for key in ("LD_PRELOAD", "LD_LIBRARY_PATH", "LD_AUDIT", "DYLD_LIBRARY_PATH", "DYLD_INSERT_LIBRARIES"):
        environment.pop(key, None)
    return environment


def native_dependencies(binary: Path) -> dict:
    if os.name == "nt":
        dumpbin = shutil.which("dumpbin")
        if dumpbin is None:
            installer = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
            vswhere = installer / "Microsoft Visual Studio" / "Installer" / "vswhere.exe"
            candidates = command(
                str(vswhere), "-latest", "-products", "*", "-find",
                "VC/Tools/MSVC/**/bin/Hostx64/x64/dumpbin.exe",
            ).splitlines()
            if not candidates:
                raise RuntimeError("The Windows package gate requires MSVC dumpbin")
            dumpbin = candidates[0]
        raw = command(dumpbin, "/DEPENDENTS", str(binary))
        imports = sorted({name.lower() for name in re.findall(
            r"^\s+([A-Za-z0-9_.-]+\.dll)\s*$", raw, re.MULTILINE | re.IGNORECASE,
        )})
        if not imports:
            raise RuntimeError("dumpbin did not report any PE dependencies")
        unexpected = [name for name in imports if name not in WINDOWS_SYSTEM_DLLS
                      and not name.startswith(("api-ms-win-core-", "ext-ms-win-"))]
        return {"format": "PE", "tool": "dumpbin /DEPENDENTS", "imports": imports,
                "unexpected": unexpected, "raw": raw,
                "contract": "Windows system DLLs only; static MSVC CRT and bundled SQLite"}
    if platform.system() == "Linux":
        raw = command("readelf", "--dynamic", str(binary))
        imports = sorted(set(re.findall(r"\(NEEDED\).*\[([^]]+)\]", raw)))
        if not imports:
            raise RuntimeError("readelf did not report the expected GNU dynamic dependencies")
        resolution = command("ldd", str(binary))
        search_paths = re.findall(r"\((?:RPATH|RUNPATH)\).*\[([^]]*)\]", raw)
        resolved_paths = re.findall(r"(?:=>\s+|^\s*)(/\S+)\s+\(", resolution, re.MULTILINE)
        system_roots = [Path(path).resolve() for path in ("/lib", "/lib64", "/usr/lib", "/usr/lib64")]
        outside_system = [path for path in resolved_paths
                          if not any(Path(path).resolve().is_relative_to(root) for root in system_roots)]
        versions = command("readelf", "--version-info", str(binary))
        glibc = sorted(set(re.findall(r"\bGLIBC_([0-9]+(?:\.[0-9]+)+)\b", versions)),
                       key=lambda version: tuple(int(part) for part in version.split(".")))
        return {"format": "ELF", "tool": "readelf --dynamic; ldd; readelf --version-info",
                "imports": imports, "unexpected": sorted(set(imports) - LINUX_SYSTEM_LIBRARIES),
                "unresolved": "not found" in resolution, "raw": raw,
                "searchPaths": search_paths, "outsideSystem": outside_system,
                "resolution": resolution, "requiredGlibc": glibc[-1] if glibc else None,
                "contract": "GNU system libraries only; SQLite is linked into the executable"}
    raise RuntimeError(f"Unsupported package evidence platform: {platform.system()}")


def main() -> None:
    parser = argparse.ArgumentParser(description="Verify native imports and isolated R1 binary packaging.")
    parser.add_argument("binary", type=Path)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    expected_version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    report = {
        "scope": "R1 native dependency/package gate; not the complete product release or security audit",
        "checkoutRevision": command("git", "rev-parse", "HEAD"),
        "provenance": "checkout revision is contextual; CI must build this artifact first and retain its SHA-256",
        "workingTree": command("git", "status", "--porcelain"),
        "platform": platform.platform(),
        "artifact": {"name": binary.name, "bytes": binary.stat().st_size,
                     "sha256": hashlib.sha256(binary.read_bytes()).hexdigest()},
        "native": native_dependencies(binary),
    }
    with tempfile.TemporaryDirectory(prefix="stgraph-package-") as temporary:
        directory = Path(temporary)
        executable = directory / binary.name
        shutil.copy2(binary, executable)
        environment = clean_environment()
        environment.update(PATH=str(directory / "no-runtime"), TRUST_LSP_PATH=str(directory / "missing-trust"))
        result = subprocess.run(
            [str(executable), "--version"], cwd=directory, env=environment,
            capture_output=True, text=True, encoding="utf-8", timeout=15,
        )
        report["isolatedLaunch"] = {
            "exitCode": result.returncode, "stdout": result.stdout, "stderr": result.stderr,
            "files": sorted(path.name for path in directory.iterdir()),
            "bunNodeOnPath": False, "siblingLibraries": False,
        }
    report["passed"] = (
        not report["native"]["unexpected"] and not report["native"].get("unresolved", False)
        and not report["native"].get("searchPaths") and not report["native"].get("outsideSystem")
        and report["isolatedLaunch"]["exitCode"] == 0
        and report["isolatedLaunch"]["stdout"].strip() == expected_version
        and report["isolatedLaunch"]["stderr"] == ""
        and report["isolatedLaunch"]["files"] == [binary.name]
    )
    args.evidence.parent.mkdir(parents=True, exist_ok=True)
    args.evidence.write_text(json.dumps(report, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(json.dumps({"passed": report["passed"], "imports": report["native"]["imports"],
                      "requiredGlibc": report["native"].get("requiredGlibc"), "artifact": report["artifact"]}))
    if not report["passed"]:
        raise SystemExit(1)


if __name__ == "__main__":
    main()
