"""Validate saved histories before reporting. Every scored ticket needs its full evidence."""

import csv
import difflib
import json
import sys
from pathlib import Path
from grade import strict_success
from tasks import LANGUAGES
from lru_run import ROOT, MODELS, OPUS, API, read, sha, check_manifest, agy_response
from lru_task import patch, prompt, render


def require(ok, path):
    if not ok:
        raise ValueError(f"Inconsistent evidence: {path}")


def validate_provider(d, model, answer):
    events = [
        json.loads(line) for line in (d / "events.jsonl").read_text().splitlines()
    ]
    usage = read(d / "usage.json")
    if model == OPUS:
        raw, counts = agy_response(events)
    else:
        items = [e["item"] for e in events if e["type"] == "item.completed"]
        require(
            events[-1]["type"] == "turn.completed"
            and all(i["type"] in ("reasoning", "agent_message") for i in items),
            d,
        )
        raw = [i["text"] for i in items if i["type"] == "agent_message"][-1]
        u = events[-1]["usage"]
        counts = dict(
            input=u["input_tokens"],
            output=u["output_tokens"],
            cached=u["cached_input_tokens"],
        )
    require(
        raw == answer
        and usage["model"] == model
        and all(usage[k] == v for k, v in counts.items()),
        d,
    )
    return usage


def validate_grade(g, stage):
    if (
        type(g.get("gate")) is not bool
        or not isinstance(g.get("feedback"), str)
        or g["gate"] == bool(g["feedback"])
    ):
        raise ValueError("Missing or contradictory gate")
    if not g["gate"]:
        return False
    for split in ("development", "blind"):
        counts = g.get(split)
        if (
            not isinstance(counts, list)
            or len(counts) != stage
            or any(type(n) is not int or not 0 <= n <= 48 for n in counts)
        ):
            raise ValueError("Incomplete private results")
    return not any(g["development"] + g["blind"])


def history(out, model, lang, m):
    old = {}
    prior_passed = False
    ref = (ROOT / "short-reference.txt").read_text()
    for stage in range(1, 5):
        current = old
        feedback = ""
        for turn in range(2):
            d = out / model / lang / f"s{stage}t{turn}"
            require(
                (d / "prompt.txt").read_text()
                == prompt(lang, stage, m["public"][:stage], current, feedback, ref),
                d,
            )
            answer = (d / "answer.txt").read_text()
            usage = validate_provider(d, model, answer)
            g = read(d / "grade.json")
            passed = validate_grade(g, stage)
            src = d / ("solution." + LANGUAGES[lang])
            digest = None
            category = "public"
            audit = {}
            try:
                current = patch(current, answer)
            except ValueError as err:
                require(not g["gate"] and g["feedback"] == str(err), d)
                category = "patch"
            else:
                require(src.read_text() == render(lang, stage, current), d)
                digest = sha(src)
                if lang == "axiom":
                    c = read(d / "check.json")
                    diff = read(d / "diff.json")
                    audit = read(d / "audit.json")["result"]
                    if g["gate"]:
                        require(
                            c["exit_code"] == 0
                            and strict_success(c["result"])
                            and c["result"]["verification"]["proved"] > 0
                            and c["result"]["public_without_ensures"] == [],
                            d,
                        )
                        require(
                            diff["exit_code"] == 0
                            and diff["result"].get("comparison_complete") is True
                            and diff["result"].get("spec_approval_required") is False,
                            d,
                        )
                        require(
                            g["audit"] in ("checked", "survivors", "no_mutants")
                            and audit.get("mutants_inconclusive") == 0
                            and audit["mutants_total"]
                            == audit["mutants_survived"] + audit["mutants_killed"],
                            d,
                        )
                    elif c["exit_code"]:
                        category = next(
                            (
                                x["id"]
                                for x in c["result"].get("diagnostics", [])
                                if x.get("severity") == "error"
                            ),
                            "rejected",
                        )
            require(current == read(d / "sections.json"), d)
            feedback = g["feedback"]
            if g["gate"]:
                category = "pass" if passed else "escaped"
            elif category == "public" and not feedback.startswith("Public mismatch"):
                category = "build"

            def lines(files):
                return [
                    line for key in sorted(files) for line in files[key].splitlines()
                ]

            edits = sum(
                line[0] in "+-" for line in difflib.ndiff(lines(old), lines(current))
            )
            regression = (
                prior_passed
                and g["gate"]
                and any(g["development"][:-1] + g["blind"][:-1])
            )
            yield dict(
                model=model,
                language=lang,
                ticket=stage,
                turn=turn,
                final=g["gate"] or turn == 1,
                correct=passed,
                category=category,
                regression=regression,
                prior_pass_blocked=prior_passed and not g["gate"],
                development_failures=sum(g["development"]) if g["gate"] else None,
                blind_failures=sum(g["blind"]) if g["gate"] else None,
                traces_per_split=48 * stage if g["gate"] else None,
                lines=len(lines(current)),
                changed_lines=edits,
                sha256=digest,
                audit=g["audit"],
                mutants=audit.get("mutants_total"),
                survivors=audit.get("mutants_survived"),
                input_tokens=usage["input"],
                output_tokens=usage["output"],
                cached_tokens=usage["cached"],
                inference_seconds=round(usage["seconds"], 3),
            )
            if g["gate"]:
                old = current
                prior_passed = passed
                break


def report(out, dest):
    m = check_manifest(out)
    rows = []
    for model in MODELS:
        for lang in API:
            cell = list(history(out, model, lang, m))
            final = [x for x in cell if x["final"]]
            require(len(final) == 4, out)
            print(
                model,
                lang,
                "first",
                sum(x["correct"] for x in cell if not x["turn"]),
                "final",
                sum(x["correct"] for x in final),
                "escaped",
                sum(x["category"] == "escaped" for x in final),
            )
            rows.extend(cell)
    with dest.open("w") as f:
        writer = csv.DictWriter(f, rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    report(Path(sys.argv[1]), Path(sys.argv[2]))
