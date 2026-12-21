"""Sorted lookup evolution with an independent standard-library oracle."""

from bisect import bisect_left, bisect_right
from itertools import combinations_with_replacement
from pathlib import Path

API = {
    "python": "def calculate(op: int, xs: list[int], lo: int, hi: int) -> int",
    "typescript": "export function calculate(op:number, xs:number[], lo:number, hi:number): number",
    "rust": "pub fn calculate(op:u64, xs:Vec<u64>, lo:u64, hi:u64) -> u64",
    "axiom": "pub fn calculate(op: U64, xs: List[U64], lo: U64, hi: U64) -> U64",
}
STAGES = [
    """Implement pure sorted lookup without library search routines. xs contains 0 to 64
nondecreasing integers, possibly duplicates. Values, lo and hi are integers in
0..1000000 inclusive. Only specified ops occur. Ignore hi unless specified.
Op 1 returns the first zero-based index whose value is >= lo, or the length
if none exists. calculate(1,[2,2,5],2,0) = 0.""",
    """Op 2 returns the first index whose value is strictly greater than lo, or
the length if none exists. Op 3 returns the number of occurrences of lo.
For [2,2,5] with lo=2 and hi=0, both return 2.""",
    """Op 4 counts elements in the inclusive interval [lo,hi], returning 0 if
hi < lo. Op 5 returns the earliest index minimizing absolute distance to lo,
or 0 for empty xs. For [2,2,6] with lo=4 and hi=6, op 4 returns 1 and op 5 returns 0.""",
]
PUBLIC = [
    [(1, [2, 2, 5], 2, 0)],
    [(2, [2, 2, 5], 2, 0), (3, [2, 2, 5], 2, 0)],
    [(4, [2, 2, 6], 4, 6), (5, [2, 2, 6], 4, 6)],
]


def oracle(op, xs, lo, hi):
    if op == 1:
        return bisect_left(xs, lo)
    if op == 2:
        return bisect_right(xs, lo)
    if op == 3:
        return bisect_right(xs, lo) - bisect_left(xs, lo)
    if op == 4:
        return max(0, bisect_right(xs, hi) - bisect_left(xs, lo))
    if op == 5:
        return min(range(len(xs)), key=lambda i: abs(xs[i] - lo), default=0)
    raise ValueError(op)


def cases(stage):
    rows = []
    for i, ops in enumerate(((1,), (2, 3), (4, 5))[:stage], 1):
        public = PUBLIC[i - 1]
        rows.extend(("public", row, oracle(*row)) for row in public)
        arrays = [
            list(a)
            for n in range(5)
            for a in combinations_with_replacement((0, 2, 5, 6), n)
        ]
        arrays.extend([[0] * 32 + [1000000] * 32, [1, 1, 999999], list(range(64))])
        for op in ops:
            for xs in arrays:
                for lo in (0, 1, 2, 4, 6, 7, 500000, 1000000):
                    for hi in (0, 2, 5, 1000000) if op == 4 else (17,):
                        row = (op, xs, lo, hi)
                        if row not in public:
                            rows.append((str(i), row, oracle(*row)))
    return rows


def check_requirements(source):
    """Require the supplied declaration unchanged before the implementation."""

    text = Path(__file__).with_name("search-requirements.txt").read_text()
    start = text.index(API["axiom"])
    declaration = text[start:].strip()
    return source.startswith(declaration) and source[
        len(declaration) :
    ].lstrip().startswith("{")


if __name__ == "__main__":
    import argparse
    import json

    from grade import strict_success, STRICT
    from verify_artifacts import invoke

    parser = argparse.ArgumentParser(
        description="Check supplied lookup requirements on each first-stage submission."
    )
    parser.add_argument("root", type=Path)
    args = parser.parse_args()
    attempts = sorted(args.root.glob("*/search/axiom/*/s1t*/grade.json"))
    if not attempts:
        raise SystemExit("Missing first-stage grades")
    failures = []
    for grade in attempts:
        folder = grade.parent
        source = (folder / "solution.ax").read_text()
        if not check_requirements(source):
            failures.append(f"Missing or modified requirements at {folder}")
            continue
        if json.loads(grade.read_text())["correct"]:
            check = invoke(folder, "check", "check", folder / "solution.ax", STRICT)
            if check["exit_code"] != 0 or not strict_success(check["result"]):
                failures.append(f"Missing strict verification at {folder}")
    if failures:
        raise SystemExit("\n".join(failures))
    print(f"Unchanged requirements in {len(attempts)} graded attempts")
