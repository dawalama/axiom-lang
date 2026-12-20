"""Strengthen the first-match decision on one saved implementation, offline."""

import json
from pathlib import Path
import sys

from sequence_probe import behavior, digest, read
from verify_artifacts import compiler_digest, inspect

DECISION = """if (next_greater == 0  and  candidate > current)
        {
            next_greater = candidate;
        }"""
HELPER = """
fn choose(prior: U64, value: U64, threshold: U64) -> U64
    ensures (prior == 0 or result == prior)
    ensures (prior != 0 or value > threshold or result == 0)
    ensures (prior != 0 or value <= threshold or result == value)
{
    if (prior == 0 and value > threshold) { return value; }
    return prior;
}
"""


def strengthen(source):
    for marker in [DECISION, "while (i < n)", "    requires (list_len(xs) <= 16)"]:
        if source.count(marker) != 1:
            raise ValueError(
                "Unexpected source. Replay requires the saved Gemma draft."
            )
    return (
        source.replace(
            DECISION, "next_greater = choose(next_greater, candidate, current);"
        )
        .replace("while (i < n)", "while (i < n) invariant (list_len(result) == i)")
        .replace(
            "    ensures (list_len(xs) != 0",
            "    ensures (list_len(result) == list_len(xs))\n    ensures (list_len(xs) != 0",
        )
        + HELPER
    )


def probe(src, out):
    original = src.read_text()
    fixed = strengthen(original)
    report = dict(compiler=compiler_digest(), source=digest(original), checks={})
    for name, program in [
        ("valid", fixed),
        (
            "accept_tie",
            fixed.replace("and value > threshold", "and value >= threshold"),
        ),
        (
            "replace_prior",
            fixed.replace("prior == 0 and value", "prior != 0 and value"),
        ),
        ("omit_append", fixed.replace("result = list_push(result, next_greater);", "")),
    ]:
        if name != "valid" and program == fixed:
            raise ValueError("Mutation was not applied")
        folder = out / name
        folder.mkdir(parents=True)
        (folder / "solution.ax").write_text(program)
        status = inspect(folder, src)
        diff = read(folder / "diff.json")
        if (
            diff["exit_code"] != 0
            or diff["result"].get("comparison_complete") is not True
            or diff["result"].get("spec_approval_required") is not False
        ):
            raise ValueError(diff)
        check = read(folder / "check.json")
        errors = [
            d["id"] for d in check["result"]["diagnostics"] if d["severity"] == "error"
        ]
        row = dict(verification=status, errors=errors)
        if name == "valid":
            if status not in ("checked", "survivors"):
                raise ValueError(check)
            audit = read(folder / "audit.json")["result"]
            row.update(
                survivors=audit["mutants_survived"], mutations=audit["mutants_total"]
            )
            row["status"], _ = behavior("axiom", program, row, "greater")
            if row["status"] != "pass":
                raise ValueError(row)
        elif (
            status != "rejected"
            or check["exit_code"] != 1
            or not errors
            or not set(errors) <= {"AX-PROOF-001", "AX-PROOF-008"}
        ):
            raise ValueError(check)
        report["checks"][name] = row
        print(name, row, flush=True)
    (out / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    probe(Path(sys.argv[1]), Path(sys.argv[2]))
