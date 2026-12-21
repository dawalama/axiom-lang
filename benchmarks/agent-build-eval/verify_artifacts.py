"""Record strict Axiom evidence independently of hidden behavioral results."""

import argparse
import json
import hashlib
from functools import cache
import subprocess
import sys
from pathlib import Path

from grade import AX, STRICT, strict_success
from run import save


@cache
def compiler_digest():
    return hashlib.sha256(AX.read_bytes()).hexdigest()


def invoke(folder, name, *args, retry_timeouts=False):
    out = folder / (name + ".json")
    digest = hashlib.sha256(compiler_digest().encode())
    for arg in args:
        digest.update(arg.read_bytes() if isinstance(arg, Path) else arg.encode())
        digest.update(b"\0")
    if out.exists():
        saved = json.loads(out.read_text())
        if saved.get("digest") == digest.hexdigest() and (
            saved.get("exit_code") is not None or not retry_timeouts
        ):
            return saved
    try:
        proc = subprocess.run(
            [AX, *args, "--format=json"], capture_output=True, text=True, timeout=120
        )
        try:
            result = json.loads(proc.stdout)
        except ValueError:
            result = {"status": "invalid_output", "text": proc.stdout}
        record = dict(exit_code=proc.returncode, result=result, stderr=proc.stderr)
    except subprocess.TimeoutExpired:
        record = dict(exit_code=None, result={"status": "timeout"})
    record["digest"] = digest.hexdigest()
    save(out, record)
    return record


def tests_pass(record):
    data = record["result"]
    tests = data.get("tests")
    return (
        record["exit_code"] == 0
        and data.get("status") == "ok"
        and type(data.get("failed")) is int
        and data["failed"] == 0
        and type(data.get("passed")) is int
        and isinstance(tests, list)
        and len(tests) == data["passed"] > 0
        and all(isinstance(t, dict) and t.get("status") == "ok" for t in tests)
    )


def inspect(folder, base, retry_timeouts=False):
    from functools import partial

    run = partial(invoke, folder, retry_timeouts=retry_timeouts)
    src = folder / "solution.ax"
    usage = folder / "usage.json"
    if (
        usage.exists() and json.loads(usage.read_text()).get("truncated")
    ) or not src.read_text().strip():
        return "missing_source"
    check = run("check", "check", src, STRICT)
    diff = run("diff", "diff", base or src, src)
    audit = run("audit", "audit", "--mutations", src, STRICT)
    test = run("test", "test", src, STRICT) if "@test" in src.read_text() else None
    verified = check["exit_code"] == 0 and strict_success(check["result"])
    if not verified:
        return "rejected"
    if (
        diff["exit_code"] != 0
        or diff["result"].get("comparison_complete") is not True
        or diff["result"].get("spec_approval_required") is not False
    ):
        return "review_diff"
    if (
        audit["exit_code"] != 0
        or audit["result"].get("status") not in ("ok", "warning")
        or audit["result"].get("mutants_inconclusive") != 0
    ):
        return "audit_incomplete"
    if test and not tests_pass(test):
        return "test_incomplete"
    result = audit["result"]
    if (
        any(
            type(result.get(k)) is not int or result[k] < 0
            for k in ("mutants_total", "mutants_killed", "mutants_survived")
        )
        or result["mutants_total"]
        != result["mutants_killed"] + result["mutants_survived"]
    ):
        return "audit_incomplete"
    if result["mutants_survived"]:
        return "survivors"
    if not result["mutants_total"]:
        return "no_mutants"
    return "checked"


if __name__ == "__main__":
    import collections

    parser = argparse.ArgumentParser()
    parser.add_argument("root", type=Path)
    parser.add_argument("--retry-timeouts", action="store_true")
    args = parser.parse_args()
    counts = collections.Counter()
    approvals = []
    for trial in sorted(args.root.glob("*/*/axiom/*")):
        previous = None
        for folder in sorted(trial.glob("s*t*")):
            if not (folder / "grade.json").exists():
                continue
            status = inspect(folder, previous, args.retry_timeouts)
            counts[status] += 1
            if status == "missing_source":
                continue
            diff = json.loads((folder / "diff.json").read_text())["result"]
            if diff.get("spec_approval_required") is True:
                approvals.append(diff)
            if status != "rejected":
                previous = folder / "solution.ax"
    save(args.root / "review.json", approvals)
    print(counts)
    if not counts or set(counts) != {"checked"}:
        sys.exit(1)
