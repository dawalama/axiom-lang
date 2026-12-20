"""Compare a complete task and model against a pinned five-trial reference."""

import argparse
import csv
import hashlib
import json
import math
import re
from collections import Counter
from pathlib import Path

from cases import cases
from grade import strict_success
from report import summarize
from tasks import API, LANGUAGES, STAGES

RESULTS = Path(__file__).parent / "runs" / "learning" / "results"
PILOTS = {
    RESULTS
    / "stages.csv": "36a2fbc80a2301e9069eea563a7b58b6d8c044d058486feee48539880d51d26f",
    RESULTS
    / "grok-stages.csv": "4d0fea4e3bff2bbac474ac330044569565f2e6c12cb0bd35813da242b8d0a857",
}
SUITES = {
    "money": "9b25a7d79d4d586a754f01cbc89e323aad8e70250be586a956b9818d19c27a94",
    "sessions": "0b9907fdaf221bd0796645b3339a21f3e1c0c6d5c287344f45df26a627dd8b27",
}
KEYS = {(trial, stage) for trial in range(1, 6) for stage in range(1, 4)}


def suite(task):
    groups = [cases(task, stage) for stage in range(1, 4)]
    data = json.dumps([STAGES[task], API, groups], sort_keys=True).encode()
    if hashlib.sha256(data).hexdigest() != SUITES[task]:
        raise ValueError(
            "Requirements, interfaces or test vectors differ from the pilot"
        )
    return {
        i: sum(row[0] != "public" for row in group) for i, group in enumerate(groups, 1)
    }


def original(model, task, language, references=PILOTS):
    rows = {}
    for path, digest in references.items():
        if hashlib.sha256(path.read_bytes()).hexdigest() != digest:
            raise ValueError(f"Baseline changed: {path}")
        with path.open() as f:
            for row in csv.DictReader(f):
                if (row["model"], row["task"], row["language"]) != (
                    model,
                    task,
                    language,
                ):
                    continue
                key = int(row["trial"]), int(row["stage"])
                if key in rows:
                    raise ValueError("Duplicate pilot stage")
                for field in ("correct", "first_pass", "regression", "lost_build"):
                    row[field] = {"True": True, "False": False}[row[field]]
                rows[key] = row
    if set(rows) != KEYS:
        raise ValueError("No complete baseline for this model, task and language")
    return rows


def symptom(grade):
    if grade["correct"]:
        return "pass"
    feedback = grade["public_feedback"]
    if not feedback:
        return "hidden"
    if grade.get("activity_failures"):
        return "activity"
    if "timed out" in feedback:
        return "timeout"
    match = re.search(r"AX-([A-Z]+)-[0-9]+", feedback)
    return match[1].lower() if match else "build_or_public"


def candidate(root, model, task, language):
    totals = suite(task)
    rows = {}
    counts = Counter()
    folder = root / model / task / language
    if {p.name for p in folder.iterdir() if p.is_dir()} != set("12345"):
        raise ValueError("Expected exactly five trials")
    for trial in range(1, 6):
        base = folder / str(trial)
        used = set()
        for row in summarize(base, language, 3, 2):
            stage = row["stage"]
            for turn in range(row["attempts"]):
                attempt = base / f"s{stage}t{turn}"
                used.add(attempt)
                grade = json.loads((attempt / "grade.json").read_text())
                usage = json.loads((attempt / "usage.json").read_text())
                if (
                    usage["model"] != model
                    or grade["total"] != totals[stage]
                    or any(
                        type(usage[k]) is not int or usage[k] < 1
                        for k in ("input", "output")
                    )
                    or any(
                        not math.isfinite(t) or t < 0
                        for t in (usage["seconds"], grade["public_seconds"])
                    )
                    or type(grade["correct"]) is not bool
                ):
                    raise ValueError(f"Inconsistent evidence at {attempt}")
                if language == "axiom" and grade["correct"]:
                    check = json.loads((attempt / "check.json").read_text())
                    if check.get("exit_code") != 0 or not strict_success(
                        check.get("result")
                    ):
                        raise ValueError(f"Missing strict verification at {attempt}")
                counts[symptom(grade)] += 1
            rows[trial, stage] = row
        if used != set(base.glob("s*t*")):
            raise ValueError(f"Unexpected or unfinished attempts in {base}")
    if set(rows) != KEYS:
        raise ValueError("Missing stages or repairs")
    return rows, counts


def metrics(rows):
    def total(field):
        return sum(int(r[field]) for r in rows.values())

    wins = sum(all(rows[t, s]["correct"] for s in range(1, 4)) for t in range(1, 6))
    tokens = total("input_tokens") + total("output_tokens")
    seconds = round(sum(float(r["seconds"]) for r in rows.values()), 3)
    return dict(
        trials=wins,
        stages=total("correct"),
        first_pass=total("first_pass"),
        changes_after_pass=sum(
            r["correct"] for (_, stage), r in rows.items() if stage < 3
        ),
        regressions=total("regression"),
        lost_builds=total("lost_build"),
        repairs=total("attempts") - 15,
        input=total("input_tokens"),
        output=total("output_tokens"),
        tokens_per_success=round(tokens / wins) if wins else None,
        seconds=seconds,
        seconds_per_success=round(seconds / wins, 3) if wins else None,
    )


def parity(model, task, language, score, references=PILOTS):
    """Choose one real peer by correctness, total tokens, then time, in that order."""
    peers = {
        lang: metrics(original(model, task, lang, references))
        for lang in LANGUAGES
        if lang != language
    }

    def tokens(row):
        return row["input"] + row["output"]

    name = min(
        peers,
        key=lambda k: (-peers[k]["trials"], tokens(peers[k]), peers[k]["seconds"]),
    )
    peer = peers[name]
    wins, target = score["trials"], peer["trials"]
    comparable = wins > 0 and target > 0
    # Cross multiply the totals. Rounding per-success costs can conceal a loss.
    correct = wins > 0 and wins >= target
    efficient = comparable and tokens(score) * target <= tokens(peer) * wins
    fast = (
        comparable
        and round(score["seconds"] * 1000) * target
        <= round(peer["seconds"] * 1000) * wins
    )
    return dict(
        peer=name,
        peer_trials=target,
        peer_tokens_per_success=peer["tokens_per_success"],
        peer_seconds_per_success=peer["seconds_per_success"],
        tokens=efficient if comparable else None,
        time=fast if comparable else None,
        met=correct,
    )


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path)
    parser.add_argument("model")
    parser.add_argument("task", choices=STAGES)
    parser.add_argument("language", choices=LANGUAGES, default="axiom", nargs="?")
    parser.add_argument(
        "--require-parity",
        action="store_true",
        help="Require at least the leading peer’s complete-trial count",
    )
    parser.add_argument("--reference", nargs=2, metavar=("CSV", "SHA256"))
    args = parser.parse_args()
    references = PILOTS
    if args.reference:
        path, digest = args.reference
        references = {Path(path): digest}
    if not all(path.is_file() for path in references):
        parser.error(
            "Missing baseline. Supply --reference CSV SHA256 for a complete run."
        )
    key = args.model, args.task, args.language
    before = metrics(original(*key, references))
    rows, counts = candidate(args.root, *key)
    after = metrics(rows)
    comparison = parity(*key, after, references)
    print(
        json.dumps(
            dict(
                model=args.model,
                task=args.task,
                language=args.language,
                baseline=before,
                candidate=after,
                attempts=counts,
                parity=comparison,
            ),
            indent=2,
        )
    )
    if args.require_parity and not comparison["met"]:
        raise SystemExit(
            "Below the complete-trial target or no successful trials to compare."
        )
    if (
        after["trials"] < before["trials"]
        or after["stages"] < before["stages"]
        or any(after[k] > before[k] for k in ("regressions", "lost_builds"))
    ):
        raise SystemExit(
            "Fewer successes or more losses. Review counts and opportunities before adoption."
        )


if __name__ == "__main__":
    main()
