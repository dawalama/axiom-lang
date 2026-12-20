"""Recheck saved Axiom sources with another binary, preserving original feedback."""

import argparse
import json
from pathlib import Path
from loop_bounds import attempt
from sequence_probe import behavior, digest, read, render, request
from verify_artifacts import compiler_digest, inspect


def recheck(root, out, task):
    rows = []
    out.mkdir(parents=True)
    for old in read(root / "report.json"):
        if old["arm"] not in ("axiom", "loop") or old["status"] == "format":
            continue
        path = Path(old["model"]) / old["arm"] / str(old["turn"])
        src = root / path
        answer = (src / "answer.txt").read_text()
        if (
            digest(request(src.parent, old["turn"], task)) != old["prompt_sha256"]
            or digest(answer) != old["answer_sha256"]
        ):
            raise ValueError("Source history mismatch")
        source = render(old["arm"], answer)
        if old.get("edited"):
            source = read(src / "fix.json")["fixed_source"]
        original = src / "solution.ax"
        if source != original.read_text():
            raise ValueError("Source mismatch")
        case = out / path
        case.mkdir(parents=True)
        (case / "solution.ax").write_text(source)
        status = inspect(case, original)
        row = dict(
            model=old["model"],
            arm=old["arm"],
            turn=old["turn"],
            source=digest(source),
            raw=status,
        )
        if status == "rejected":
            check = read(case / "check.json")
            errors = [
                d["id"]
                for d in check["result"]["diagnostics"]
                if d["severity"] == "error"
            ]
            if check["exit_code"] != 1 or not errors:
                raise ValueError("Incomplete evidence")
            row["errors"] = sorted(set(errors))
            if {"AX-PROOF-006", "AX-PROOF-008"}.intersection(errors):
                candidate = attempt(case / "solution.ax", case / "bounds")
                if candidate:
                    case, row["fact"], status = candidate
        if status in ("checked", "survivors", "no_mutants"):
            audit = read(case / "audit.json")["result"]
            row.update(
                verification=status,
                survivors=audit["mutants_survived"],
                mutations=audit["mutants_total"],
            )
            row["status"], _ = behavior(
                "axiom", (case / "solution.ax").read_text(), row, task
            )
        elif status == "rejected":
            row["status"] = "rejected"
        else:
            raise ValueError("Incomplete verification")
        print(path, row["status"], row.get("fact"), flush=True)
        rows.append(row)
    (out / "report.json").write_text(
        json.dumps(dict(compiler=compiler_digest(), rows=rows), indent=2) + "\n"
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("root", type=Path)
    p.add_argument("out", type=Path)
    tasks = p.add_mutually_exclusive_group()
    tasks.add_argument(
        "--task", choices=("runs", "records", "greater", "median"), default="runs"
    )
    tasks.add_argument("--records", dest="task", action="store_const", const="records")
    args = p.parse_args()
    recheck(args.root, args.out, args.task)
