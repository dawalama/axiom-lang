"""Fresh ticket-two generation with shared accepted histories, and equivalent proof checks."""

import csv
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
import sys
import time

from lru_run import MODELS, OPUS, read, save, check_manifest, evaluate, agy, codex, sha
from lru_task import render, patch, prompt, prefix
from lru_report import validate_provider
from lru_eviction import CLAUSE


def attach(text, strong):
    old = prefix("axiom", 2)
    if text.count(old) != 1:
        raise ValueError("Unexpected declaration")
    return text.replace(old, old[:-2] + CLAUSE + "{\n") if strong else text


def trial(root, out, action, m, model, strong):
    first = next(
        d
        for d in sorted((root / model / "axiom").glob("s1t*"))
        if read(d / "grade.json")["gate"]
    )
    old = read(first / "sections.json")
    msg = attach(
        prompt(
            "axiom",
            2,
            m["public"][:2],
            old,
            "",
            (Path(__file__).parent / "short-reference.txt").read_text(),
        ),
        strong,
    )
    d = out / model / ("strong" if strong else "original")
    if action == "generate":
        d.mkdir(exist_ok=True, parents=True)
        if (d / "usage.json").exists():
            if (d / "prompt.txt").read_text() != msg:
                raise ValueError("Stale follow-up")
            return
        (d / "prompt.txt").write_text(msg)
        start = time.monotonic()
        ans, u = agy(d, msg) if model == OPUS else codex(d, model, msg)
        (d / "answer.txt").write_text(ans)
        save(d / "usage.json", dict(**u, model=model, seconds=time.monotonic() - start))
        return
    if (d / "prompt.txt").read_text() != msg:
        raise ValueError("Prompt mismatch")
    ans = (d / "answer.txt").read_text()
    usage = validate_provider(d, model, ans)
    suite = read(root / "oracle.json")
    rows = []
    for proof in (strong, not strong):
        case = d / ("strong" if proof else "original")
        case.mkdir(exist_ok=True)
        src = case / "solution.ax"
        try:
            code = attach(render("axiom", 2, patch(old, ans)), proof)
        except ValueError as error:
            grade = dict(gate=False, feedback=str(error), audit="patch")
        else:
            src.write_text(code)
            grade = evaluate(case, "axiom", first / "solution.ax", 2, suite)
            if read(case / "diff.json")["result"].get("spec_approval_required") is True:
                raise ValueError(case)
        save(case / "grade.json", grade)
        rows.append(
            dict(
                model=model,
                extra_rule_in_prompt=strong,
                extra_rule_in_check=proof,
                first_source=sha(first / "solution.ax"),
                response=sha(d / "answer.txt"),
                audit=grade["audit"],
                public=grade["gate"],
                correct=grade["gate"]
                and not any(grade["development"] + grade["blind"]),
                output_tokens=usage["output"],
            )
        )
    return rows


if __name__ == "__main__":
    action, src, dest = sys.argv[1:]
    if action not in ("generate", "grade"):
        raise ValueError(action)
    root = Path(src)
    out = Path(dest)
    manifest = check_manifest(root)
    with ThreadPoolExecutor(4) as pool:
        jobs = [
            pool.submit(trial, root, out, action, manifest, model, strong)
            for model in MODELS
            for strong in (True, False)
        ]
        entries = [job.result() for job in jobs]
    if action == "grade":
        with (out / "followup.csv").open("w") as f:
            w = csv.DictWriter(f, entries[0][0], lineterminator="\n")
            w.writeheader()
            for pair in entries:
                w.writerows(pair)
