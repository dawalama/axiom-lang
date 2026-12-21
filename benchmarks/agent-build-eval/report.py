"""Summarize complete trials. Missing grades never count as successful stages."""

import collections
import csv
import json
import hashlib

from tasks import LANGUAGES


def summarize(root, lang, stages, turns, *, preserve_search=False):
    previous_pass = False
    for stage in range(1, stages + 1):
        tokens = output = cached = seconds = 0
        first_pass = False
        for turn in range(turns):
            path = root / f"s{stage}t{turn}"
            if not (path / "grade.json").exists():
                return
            usage = json.loads((path / "usage.json").read_text())
            grade = json.loads((path / "grade.json").read_text())
            if usage.get("truncated", False) != (grade.get("status") == "truncated"):
                raise ValueError(f"Truncation and grade disagree at {path}")
            if grade.get("preserve_search", False) is not preserve_search:
                raise ValueError(f"Search contract settings differ at {path}")
            if preserve_search and grade["correct"]:
                from search_task import check_requirements

                if not check_requirements((path / "solution.ax").read_text()):
                    raise ValueError(f"Changed search declaration at {path}")
            if type(grade["correct"]) is not bool or (
                grade["correct"]
                and (
                    grade["status"] != "scored"
                    or grade["passed"] != grade["total"]
                    or grade["total"] <= 0
                    or grade["public_feedback"]
                )
            ):
                raise ValueError(f"Inconsistent grade at {path}")
            tokens += usage["input"]
            cached = (
                None
                if usage["cached"] is None or cached is None
                else cached + usage["cached"]
            )
            output += usage["output"]
            seconds += usage["seconds"] + grade["public_seconds"]
            if turn == 0:
                first_pass = grade["correct"]
                initial = path / ("solution." + LANGUAGES[lang])
                first_hash = hashlib.sha256(initial.read_bytes()).hexdigest()
                first_feedback = grade["public_feedback"]
            if not grade["public_feedback"]:
                break
        source = (path / ("solution." + LANGUAGES[lang])).read_text()
        old_failures = sum(
            grade.get("failures_by_stage", {}).get(str(i), 0) for i in range(1, stage)
        )
        yield dict(
            stage=stage,
            attempts=turn + 1,
            first_pass=first_pass,
            first_feedback=bool(first_feedback),
            first_sha256=first_hash,
            final_sha256=hashlib.sha256(source.encode()).hexdigest(),
            correct=grade["correct"],
            status=grade["status"],
            public_pass=not grade["public_feedback"],
            hidden_passed=grade.get("passed"),
            hidden_total=grade["total"],
            regression=previous_pass and old_failures > 0,
            lost_build=previous_pass and grade["status"] != "scored",
            input_tokens=tokens,
            cached_input=cached,
            output_tokens=output,
            seconds=round(seconds, 3),
            lines=grade["lines"],
            source_bytes=grade["bytes"],
            ensures_count=source.count("ensures") if lang == "axiom" else None,
        )
        previous_pass = grade["correct"]


def report(args, jobs):
    rows = []
    groups = collections.defaultdict(list)
    for model, task, lang, trial in jobs:
        root = args.out / model / task / lang / str(trial)
        entries = list(
            summarize(
                root,
                lang,
                args.stages,
                args.turns,
                preserve_search=getattr(args, "preserve_search", False),
            )
        )
        rows.extend(
            dict(model=model, task=task, language=lang, trial=trial, **e)
            for e in entries
        )
        if len(entries) == args.stages:
            groups[model, task, lang].append(entries)
    if not rows:
        raise SystemExit("No completed stages")
    with (args.out / "stages.csv").open("w") as f:
        writer = csv.DictWriter(f, fieldnames=list(rows[0]), lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)
    print(
        "model project language | completed | stages passed | all stages | tokens per all-pass trial"
    )
    for key, trials in sorted(groups.items()):
        total = sum(e["input_tokens"] + e["output_tokens"] for t in trials for e in t)
        correct = sum(all(e["correct"] for e in t) for t in trials)
        print(
            *key,
            "|",
            len(trials),
            "|",
            *[sum(t[i]["correct"] for t in trials) for i in range(args.stages)],
            "|",
            correct,
            "|",
            round(total / correct) if correct else "n/a",
        )
    if len(rows) != len(jobs) * args.stages:
        raise SystemExit(
            f"Incomplete run: {len(rows)} of {len(jobs)*args.stages} stages"
        )
