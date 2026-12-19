"""Re-evaluate frozen submissions without requesting another model response."""

import argparse
import csv
import hashlib
import json
from pathlib import Path

import grade


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("run", type=Path)
    parser.add_argument("compiler", type=Path)
    parser.add_argument("out", type=Path)
    parser.add_argument("--task", choices=["money", "sessions", "*"], default="*")
    parser.add_argument("--stage", choices=["1", "2", "3", "*"], default="*")
    parser.add_argument(
        "--all-attempts",
        action="store_true",
        help="Include submitted repairs from the original history",
    )
    args = parser.parse_args()
    grade.AX = args.compiler.resolve(strict=True)
    sha = hashlib.sha256(grade.AX.read_bytes()).hexdigest()
    rows = []
    turn = "*" if args.all_attempts else "0"
    for source in sorted(
        args.run.glob(f"*/{args.task}/axiom/*/s{args.stage}t{turn}/solution.ax")
    ):
        model, task, _, trial, step, _ = source.relative_to(args.run).parts
        previous = json.loads(source.with_name("grade.json").read_text())
        stage = int(step[1])
        result = grade.evaluate(source.parent, task, "axiom", stage)
        rows.append(
            dict(
                model=model,
                task=task,
                trial=trial,
                stage=stage,
                turn=int(step.split("t")[1]),
                compiler_sha256=sha,
                source_sha256=hashlib.sha256(source.read_bytes()).hexdigest(),
                before=previous["correct"],
                after=result["correct"],
                status=result["status"],
                passed=result.get("passed"),
                total=result["total"],
            )
        )
        print(
            model,
            task,
            trial,
            stage,
            previous["correct"],
            result["correct"],
            flush=True,
        )
    if not rows:
        raise SystemExit("No submissions")
    with args.out.open("x") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    main()
