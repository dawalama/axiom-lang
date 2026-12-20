"""Replay the author control with a contract on the merge decision."""

from itertools import product
from pathlib import Path
import json
import sys

from interval_control import BODY
from intervals import API
from verify_artifacts import inspect

HELPER = """
fn merge_here(x: U64, end: U64, touching: Bool) -> Bool
    ensures (result == (x < end or (touching and x == end)))
{
    if (touching) { return x <= end; }
    return x < end;
}
"""


def replay(base, out):
    rows = []
    for stage in (1, 2):
        previous = base / "axiom" / str(stage) / "solution.ax"
        source = previous.read_text()
        if (
            source.strip()
            != (
                API["axiom"]
                + (BODY if stage == 1 else BODY.replace("x < end", "x <= end")).split(
                    "\n", 1
                )[1]
                + "}"
            ).strip()
        ):
            raise ValueError("Control source changed")
        before = "x < end" if stage == 1 else "x <= end"
        after = "x <= end" if stage == 1 else "x < end"
        for fixed, mutant in product((False, True), repeat=2):
            folder = (
                out
                / str(stage)
                / ("fixed" if fixed else "parameter")
                / str(int(mutant))
            )
            folder.mkdir(parents=True)
            call = f"merge_here(x, end, {str(stage==2).lower()})"
            helper = (
                HELPER.replace("return " + before + ";", "return " + after + ";")
                if mutant
                else HELPER
            )
            if fixed:
                call = "merge_here(x, end)"
                policy = "not (x >= end)" if stage == 1 else "not (x > end)"
                helper = f"""
fn merge_here(x: U64, end: U64) -> Bool
    ensures (result == ({policy}))
{{
    return {after if mutant else before};
}}
"""
            (folder / "solution.ax").write_text(source.replace(before, call) + helper)
            status = inspect(folder, previous)
            diff = json.loads((folder / "diff.json").read_text())["result"]
            if (
                diff.get("spec_approval_required") is not False
                or diff.get("comparison_complete") is not True
            ):
                raise ValueError(diff)
            check = json.loads((folder / "check.json").read_text())["result"]
            audit = json.loads((folder / "audit.json").read_text())["result"]
            errors = [d["id"] for d in check["diagnostics"]]
            if mutant:
                if status != "rejected" or errors != ["AX-PROOF-001"]:
                    raise ValueError(check)
            elif status not in ("checked", "survivors") or any(
                m["function"] == "merge_here" for m in audit["surviving_mutants"]
            ):
                raise ValueError(check)
            rows.append(
                dict(
                    ticket=stage,
                    fixed_policy=fixed,
                    mutant=mutant,
                    status=status,
                    errors=errors,
                    survivors=audit.get("mutants_survived"),
                    mutations=audit.get("mutants_total"),
                )
            )
            print(rows[-1], flush=True)
    (out / "report.json").write_text(json.dumps(rows, indent=2) + "\n")


if __name__ == "__main__":
    replay(Path(sys.argv[1]), Path(sys.argv[2]))
