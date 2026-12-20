"""Author-written feasibility check, kept separate from model results."""

import json
from pathlib import Path
import sys
from intervals import grade, message
from run import save

# Visit every possible start in order. Among equal starts only the largest
# valid end matters. This does not use the coverage oracle's cut algorithm.
BODY = """@@ body
let result_pairs: List[U64] = list_new();
let n: U64 = list_len(xs);
if (n == 0) { return result_pairs; }
let start: U64 = 0;
let end: U64 = 0;
let x: U64 = 0;
while (x < 63) invariant (x <= 63) decreases (63 - x) {
    let best: U64 = x;
    let i: U64 = 0;
    while (i + 1 < n) invariant (i <= n) decreases (n - i) {
        let a: U64 = unwrap_some(list_get(xs, i));
        let b: U64 = unwrap_some(list_get(xs, i + 1));
        if (a == x and b > best) { best = b; }
        i = i + 2;
    }
    if (best > x) {
        if (start == end) {
            start = x;
            end = best;
        } else if (x < end) {
            if (best > end) { end = best; }
        } else {
            result_pairs = list_push(result_pairs, start);
            result_pairs = list_push(result_pairs, end);
            start = x;
            end = best;
        }
    }
    x = x + 1;
}
if (start < end) {
    result_pairs = list_push(result_pairs, start);
    result_pairs = list_push(result_pairs, end);
}
return result_pairs;
"""


def control(root):
    old = {}
    results = []
    for stage in (1, 2):
        folder = root / "axiom" / str(stage)
        folder.mkdir(parents=True)
        code = BODY if stage == 1 else BODY.replace("x < end", "x <= end")
        (folder / "answer.txt").write_text(code)
        (folder / "prompt.txt").write_text(message("axiom", stage, old))
        save(folder / "usage.json", dict(model="author-control"))
        row = grade(folder, "axiom", stage)
        save(folder / "grade.json", row)
        print(row, flush=True)
        if row["status"] != "pass":
            raise ValueError("Control failed")
        audit = json.loads((folder / "audit.json").read_text())["result"]
        row.update(
            mutations=audit["mutants_total"], survivors=audit["mutants_survived"]
        )
        results.append(row)
        old = {"body": code.split("\n", 1)[1].strip()}
    (root / "report.json").write_text(json.dumps(results, indent=2) + "\n")


if __name__ == "__main__":
    control(Path(sys.argv[1]))
