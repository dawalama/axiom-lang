"""Development replay for submitted programs with unresolved proof obligations."""

import json
from pathlib import Path
import argparse
from loop_bounds import attempt
from sequence_probe import MODELS, read, behavior, digest, request, render
from verify_artifacts import compiler_digest


def replay(root, out, task="runs"):
    rows = []
    out.mkdir(parents=True)
    for model in MODELS:
        for arm in ("axiom", "loop"):
            for turn in (0, 1):
                d = root / model / arm / str(turn)
                msg = request(d.parent, turn, task)
                if msg is None:
                    continue
                grade = read(d / "grade.json")
                src = d / "solution.ax"
                answer = (d / "answer.txt").read_text()
                if grade["prompt_sha256"] != digest(msg) or grade[
                    "answer_sha256"
                ] != digest(answer):
                    raise ValueError("History mismatch")
                if grade["compiler_sha256"] != compiler_digest():
                    raise ValueError("Compiler mismatch")
                row = dict(model=model, arm=arm, turn=turn)
                if grade["status"] != "format":
                    source = render(arm, answer)
                    if grade.get("edited"):
                        source = read(d / "fix.json")["fixed_source"]
                    if src.read_text() != source:
                        raise ValueError("Source mismatch")
                    row["source"] = digest(source)
                if not set(grade.get("errors", [])).intersection(
                    {"AX-PROOF-006", "AX-PROOF-008"}
                ):
                    row["status"] = "ineligible"
                elif result := attempt(src, out / model / arm / str(turn)):
                    folder, fact, status = result
                    audit = read(folder / "audit.json")["result"]
                    row.update(
                        fact=fact,
                        verification=status,
                        survivors=audit["mutants_survived"],
                        mutations=audit["mutants_total"],
                    )
                    row["status"], _ = behavior(
                        "axiom", (folder / "solution.ax").read_text(), row, task
                    )
                else:
                    row["status"] = "unproved"
                rows.append(row)
                print(model, arm, turn, row["status"], row.get("fact"), flush=True)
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
    replay(args.root, args.out, args.task)
