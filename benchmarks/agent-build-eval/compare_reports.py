"""Measure full and compact reports for identical source without model calls."""

import csv
import json
import subprocess
import sys
from collections import Counter
from pathlib import Path

from grade import AX, STRICT, strict_success


def check(src, fmt):
    result = subprocess.run(
        [AX, "check", src.name, STRICT, "--format=" + fmt],
        cwd=src.parent,
        capture_output=True,
        timeout=90,
    )
    data = json.loads(result.stdout)
    if result.returncode not in (0, 1) or (result.returncode == 0) != strict_success(
        data
    ):
        raise ValueError(f"Invalid compiler response at {src}")
    return result.returncode, len(result.stdout), data


def measure(src):
    code, original, full = check(src, "json")
    compact_code, brief, small = check(src, "agent")
    ids = Counter(d["id"] for d in full["diagnostics"])
    if (
        code != compact_code
        or ids != small["diagnostic_counts"]
        or len(full["diagnostics"])
        != small["omitted_diagnostics"] + len(small["diagnostics"])
        or any(
            full.get(key) != small.get(key)
            for key in (
                "status",
                "verification",
                "verification_manifest",
                "public_without_ensures",
            )
        )
    ):
        raise ValueError(f"Mismatched reports at {src}")
    return dict(
        source=str(src),
        exit_code=code,
        full_bytes=original,
        agent_bytes=brief,
        missing_ensures=",".join(full.get("public_without_ensures", []))
        if "public_without_ensures" in full
        else "unknown",
    )


if __name__ == "__main__":
    rows = [
        measure(src)
        for src in sorted(Path(sys.argv[1]).glob("*/*/axiom/*/s*t*/solution.ax"))
    ]
    if not rows:
        raise SystemExit("No Axiom submissions")
    writer = csv.DictWriter(sys.stdout, fieldnames=list(rows[0]), lineterminator="\n")
    writer.writeheader()
    writer.writerows(rows)
