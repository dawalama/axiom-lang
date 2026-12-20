"""Separate syntax, proof and behavior on frozen first responses without model calls."""

import argparse
from concurrent.futures import ThreadPoolExecutor
import json
from pathlib import Path
from loop_bounds import attempt
from run import fix_draft
from sequence_probe import MODELS, behavior, digest, prompt, read, render, HEAD
from verify_artifacts import compiler_digest, inspect

STUDIES = {"runs": "sequence", "records": "records", "greater": "greater"}


def stage(folder, source):
    if not source.startswith(HEAD):
        raise ValueError("Changed public declaration")
    (folder / "solution.ax").write_text(source)
    status = inspect(folder, None)
    check = read(folder / "check.json")
    if status == "rejected":
        errors = [
            d["id"] for d in check["result"]["diagnostics"] if d["severity"] == "error"
        ]
        if check["exit_code"] != 1 or not errors:
            raise ValueError("Incomplete compiler evidence")
        for prefix, label in [
            ("AX-PARSE-", "parse"),
            ("AX-TYPE-", "type"),
            ("AX-PROOF-", "proof"),
            ("AX-TERM-", "proof"),
        ]:
            if all(
                e.startswith(("AX-PARSE-", "AX-TYPE-", "AX-PROOF-", "AX-TERM-"))
                for e in errors
            ) and any(e.startswith(prefix) for e in errors):
                return label, set(errors)
        raise ValueError(errors)
    if status not in ("checked", "survivors", "no_mutants"):
        raise ValueError(status)
    return "verified", set()


def replay(job):
    root, out, task, model, arm, original = job
    src = root / (STUDIES.get(task, task) + "-1") / model / arm / "0"
    answer = (src / "answer.txt").read_text()
    if (
        digest(answer) != original["answer_sha256"]
        or digest(prompt(arm, task)) != original["prompt_sha256"]
    ):
        raise ValueError("Frozen source or prompt mismatch")
    raw = render(arm, answer)
    case = out / task / model / arm
    case.mkdir(parents=True)
    row = dict(
        task=task,
        model=model,
        arm=arm,
        answer_sha256=digest(answer),
        live=original["status"],
    )
    row["raw"], errors = stage(case, raw)
    fixed = fix_draft(case, raw)
    row["edited"] = fixed != raw
    row["syntax"] = row["raw"]
    if row["edited"]:
        case = case / "fixed"
        case.mkdir()
        row["syntax"], errors = stage(case, fixed)
    row["status"] = row["syntax"]
    if errors.intersection({"AX-PROOF-006", "AX-PROOF-008"}):
        proposal = attempt(case / "solution.ax", case / "bounds")
        if proposal:
            case, row["fact"], _ = proposal
            row["status"] = "verified"
    if row["status"] == "verified":
        audit = read(case / "audit.json")["result"]
        row.update(
            survivors=audit["mutants_survived"], mutations=audit["mutants_total"]
        )
        row["status"], feedback = behavior(
            "axiom", (case / "solution.ax").read_text(), row, task
        )
        if row["status"] == "public_failure":
            (case / "public-failure.txt").write_text(feedback)
    print(
        model,
        arm,
        task,
        row["raw"],
        row["syntax"],
        row["status"],
        row.get("fact"),
        flush=True,
    )
    return row


def run(root, out, median, results):
    jobs = []
    studies = {"median": "median"} if median else STUDIES
    for task, name in studies.items():
        grades = read(results / (name + ".json"))
        for model in MODELS:
            for arm in ("axiom", "loop"):
                (original,) = [
                    g
                    for g in grades
                    if g["model"] == model and g["arm"] == arm and g["turn"] == 0
                ]
                jobs.append((root, out, task, model, arm, original))
    out.mkdir(parents=True)
    with ThreadPoolExecutor(max_workers=2) as workers:
        rows = list(workers.map(replay, jobs))
    (out / "report.json").write_text(
        json.dumps(dict(compiler=compiler_digest(), rows=rows), indent=2) + "\n"
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("root", type=Path)
    p.add_argument("out", type=Path)
    p.add_argument("--median", action="store_true")
    p.add_argument(
        "--results",
        type=Path,
        default=Path(__file__).parent / "runs" / "learning" / "results",
    )
    args = p.parse_args()
    run(args.root, args.out, args.median, args.results)
