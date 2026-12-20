"""Development-only contract replay against the first accepted eviction ticket."""

import csv
import sys
from pathlib import Path
from lru_run import MODELS, check_manifest, read, sha
from verify_artifacts import inspect

GUARD = (
    "op == 1 and not map_contains(values, key) and map_len(values) == capacity "
    "and list_len(order) == capacity and is_some(list_get(order, 0)) "
    "and unwrap_some(list_get(order, 0)) != key"
)
CLAUSE = f"    ensures (not ({GUARD}) or not map_contains(result.values, unwrap_some(list_get(order, 0))))\n"


def replay(root, out):
    check_manifest(root)
    rows = []
    for model in MODELS:
        arm = root / model / "axiom"
        d = next(d for d in sorted(arm.glob("s2t*")) if read(d / "grade.json")["gate"])
        src = d / "solution.ax"
        original = src.read_text()
        for mutant in (False, True):
            body = original
            if mutant:
                for before, after in [
                    ("list_len(order) >= capacity", "list_len(order) > capacity"),
                    ("map_len(values) < capacity", "map_len(values) <= capacity"),
                ]:
                    if body.count(before) == 1:
                        body = body.replace(before, after)
                        break
                else:
                    raise ValueError("Expected a single eviction boundary")
            for stronger in (False, True):
                case = out / model / f"mutant{int(mutant)}-strict{int(stronger)}"
                case.mkdir(parents=True, exist_ok=True)
                code = (
                    body.replace("\n{\n", "\n" + CLAUSE + "{\n", 1)
                    if stronger
                    else body
                )
                if stronger and CLAUSE not in code:
                    raise ValueError("Missing contract")
                (case / "solution.ax").write_text(code)
                status = inspect(case, src)
                c = read(case / "check.json")
                diff = read(case / "diff.json")["result"]
                if diff.get("spec_approval_required") is not False or not diff.get(
                    "comparison_complete"
                ):
                    raise ValueError(diff)
                a = read(case / "audit.json")["result"]
                rows.append(
                    dict(
                        model=model,
                        original=sha(src),
                        mutant=mutant,
                        added_clause=stronger,
                        status=status,
                        check_exit=c["exit_code"],
                        review=diff["spec_approval_required"],
                        survivors=a.get("mutants_survived"),
                        mutations=a.get("mutants_total"),
                    )
                )
                print(
                    model,
                    mutant,
                    stronger,
                    status,
                    str(c["result"]["diagnostics"])[:120],
                    flush=True,
                )
    with (out / "eviction.csv").open("w") as f:
        writer = csv.DictWriter(f, rows[0], lineterminator="\n")
        writer.writeheader()
        writer.writerows(rows)


if __name__ == "__main__":
    replay(Path(sys.argv[1]), Path(sys.argv[2]))
