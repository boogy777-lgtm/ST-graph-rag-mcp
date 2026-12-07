from __future__ import annotations

import hashlib
import importlib.util
import json
from pathlib import Path
import sys
import tempfile
from types import SimpleNamespace


if len(sys.argv) != 4:
    raise SystemExit("Usage: test-rust-archive-cleanup.py VERIFIER ARCHIVE EVIDENCE")

verifier_path = Path(sys.argv[1]).resolve(strict=True)
archive = Path(sys.argv[2]).resolve(strict=True)
evidence = Path(sys.argv[3]).resolve()
injection_evidence = evidence.with_name(evidence.stem + ".injection.json")
product_evidence = evidence.with_name(evidence.stem + ".product.json")
original_temporary_directory = tempfile.TemporaryDirectory
marker = "injected outer extraction cleanup failure after successful product verification"
probe = {"scope": "Only the archive verifier's local TemporaryDirectory binding is replaced", "cleanupRaised": False}


class FailingOuterCleanup:
    def __init__(self, *args, **kwargs):
        assert kwargs.get("prefix") == "stgraph-extracted-product-"
        self.delegate = original_temporary_directory(*args, **kwargs)
        self.directory = Path(self.delegate.name)
        probe["extractionDirectory"] = str(self.directory)

    def __enter__(self):
        return self.delegate.__enter__()

    def __exit__(self, exception_type, exception, traceback):
        result = self.delegate.__exit__(exception_type, exception, traceback)
        probe["realCleanupCompleted"] = not self.directory.exists()
        probe["stdlibTempfileUnchanged"] = tempfile.TemporaryDirectory is original_temporary_directory
        if exception_type is None:
            product = json.loads(product_evidence.read_text(encoding="utf-8"))
            assert product["failed"] == 0
            probe["productPassedBeforeCleanupError"] = product["passed"]
            probe["cleanupRaised"] = True
            raise OSError(marker)
        return result


specification = importlib.util.spec_from_file_location("stgraph_outer_cleanup_probe", verifier_path)
assert specification is not None and specification.loader is not None
verifier = importlib.util.module_from_spec(specification)
sys.modules[specification.name] = verifier
specification.loader.exec_module(verifier)
verifier.tempfile = SimpleNamespace(TemporaryDirectory=FailingOuterCleanup)
sys.argv = [str(verifier_path), str(archive), "--evidence", str(evidence)]
code = verifier.main()
report = json.loads(evidence.read_text(encoding="utf-8"))
probe.update({
    "verifierExitCode": code,
    "reportedPassed": report["passed"],
    "reportedError": report.get("error"),
    "productFailed": report.get("product", {}).get("failed"),
    "siblingTrustPassed": report.get("siblingTrust", {}).get("passed"),
    "closedExecutableHandles": report.get("closedExecutableHandles"),
    "forcedCleanupPids": report.get("forcedCleanupPids"),
    "verifierSha256": hashlib.sha256(verifier_path.read_bytes()).hexdigest(),
})
probe["passed"] = (
    code != 0
    and report["passed"] is False
    and report.get("error") == marker
    and probe.get("cleanupRaised") is True
    and probe.get("realCleanupCompleted") is True
    and probe.get("stdlibTempfileUnchanged") is True
    and probe.get("productFailed") == 0
    and probe.get("siblingTrustPassed") is True
    and probe.get("closedExecutableHandles") is True
    and probe.get("forcedCleanupPids") == []
)
injection_evidence.write_text(json.dumps(probe, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
print(json.dumps({"negativeRegressionPassed": probe["passed"], "verifierExitCode": code, "reportedPassed": report["passed"], "error": report.get("error"), "injectionEvidence": str(injection_evidence)}))
raise SystemExit(0 if probe["passed"] else 1)
