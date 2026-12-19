"""Recheck saved Axiom solutions with the current compiler. No model calls."""

import csv
import json
import subprocess
import sys
from pathlib import Path

from grade import AX, STRICT, strict_success

FIELDS = ["model", "task", "trial", "stage", "status", "first_id"]


def recheck(root):
    rows = []
    for src in sorted(root.glob("*/*/axiom/*/*/solution.ax")):
        rel = src.relative_to(root)
        model, task, _, trial, stage = rel.parts[:5]
        proc = subprocess.run(
            [str(AX), "check", str(src), STRICT, "--format=json"],
            capture_output=True,
            text=True,
            timeout=60,
        )
        try:
            data = json.loads(proc.stdout)
        except ValueError:
            data = {}
        if not isinstance(data, dict):
            data = {}
        errors = [
            d
            for d in data.get("diagnostics") or []
            if isinstance(d, dict) and d.get("severity") != "warning"
        ]
        rows.append(
            {
                "model": model,
                "task": task,
                "trial": trial,
                "stage": stage,
                "status": "ok"
                if proc.returncode == 0 and strict_success(data)
                else "rejected",
                "first_id": errors[0].get("id", "invalid_output") if errors else "",
            }
        )
    return rows


def main():
    root = Path(sys.argv[1])
    out = Path(sys.argv[2]) if len(sys.argv) > 2 else root / "recheck.csv"
    rows = recheck(root)
    with out.open("w", newline="") as handle:
        writer = csv.DictWriter(handle, fieldnames=FIELDS)
        writer.writeheader()
        writer.writerows(rows)
    print(f"wrote {len(rows)} rows to {out}")
    if not rows or any(row["status"] != "ok" for row in rows):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
