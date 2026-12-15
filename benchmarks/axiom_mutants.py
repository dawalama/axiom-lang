"""Run the standalone checkout and workflow mutants in isolated directories."""

import json
from pathlib import Path
import subprocess
import tempfile


def check(compiler, path, proofs=True):
    mode = "--profile=verified-release" if proofs else "--no-proofs"
    proc = subprocess.run([compiler, "check", path, mode, "--format=json"],
                          capture_output=True, text=True, timeout=120)
    if proc.returncode not in (0, 1):
        raise RuntimeError(f"{path}: compiler exit {proc.returncode}: {proc.stderr}")
    data = json.loads(proc.stdout)
    errors = [d["id"] for d in data["diagnostics"] if d["severity"] == "error"]
    verification = data["verification"]
    if verification["unknown"] or (proofs and not verification["solver"]):
        raise RuntimeError(f"{path}: incomplete verification: {verification}")
    if proc.returncode == 0 and data["status"] == "ok" and not errors and not verification["failed"]:
        if proofs and not verification["proved"]:
            raise RuntimeError(f"{path}: expected proof obligations")
        return False
    # These curated edits should break postconditions or refinements. Any
    # other diagnostic needs investigation before we credit the verifier.
    if (proofs and proc.returncode == 1 and data["status"] == "error"
            and verification["failed"] and errors and set(errors) <= {"AX-PROOF-001", "AX-PROOF-004"}):
        return True
    raise RuntimeError(f"{path}: unexpected compiler result: {proc.stdout} {proc.stderr}")


def check_mutant(compiler, path, old, new, proofs=True):
    original = path.read_text()
    if old not in original or old == new:
        raise ValueError(f"{path}: missing or ineffective mutation {old!r}")
    with tempfile.TemporaryDirectory() as tmp:
        mutant = Path(tmp) / path.name
        mutant.write_text(original.replace(old, new, 1))
        return check(compiler, mutant, proofs)


def require_clean(compiler, path, proofs=True):
    if check(compiler, path, proofs):
        raise RuntimeError(f"unmodified control failed: {path}")
