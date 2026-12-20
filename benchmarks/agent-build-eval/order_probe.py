"""Compare the frozen Opus helper with an annotated loop and stable removal."""

from itertools import product
import json
from pathlib import Path
import sys

from grade import AX, CALLS, build, command
from verify_artifacts import inspect, compiler_digest

HEADER = """pub fn drop_first(order: List[Str], j: U64) -> List[Str]
    ensures (list_len(order) != 0 or list_len(result) == 0)
    ensures (list_len(order) == 0 or list_len(result) == list_len(order) - 1)
    ensures (j >= list_len(result) or list_get(result, j) == list_get(order, j + 1))
"""
LOOP = """{
    let out: List[Str] = list_new();
    let n: U64 = list_len(order);
    let i: U64 = 1;
    if (n == 0) {
        return out;
    }
    while (i < n) invariant (i <= n) decreases (n - i) {
        let item: Option[Str] = list_get(order, i);
        if (is_some(item)) {
            let k: Str = unwrap_some(item);
            out = list_push(out, k);
        }
        i = i + 1;
    }
    return out;
}
"""
ANNOTATED = LOOP.replace(
    "decreases",
    """
        invariant (i >= 1)
        invariant (list_len(out) == i - 1)
        invariant (j >= list_len(out) or list_get(out, j) == list_get(order, j + 1))
        decreases""",
)
INDEXED = """pub fn remove(xs: List[Str], i: U64, j: U64) -> List[Str]
    ensures (i < list_len(xs) or result == xs)
    ensures (i >= list_len(xs) or list_len(result) == list_len(xs) - 1)
    ensures (j >= i or list_get(result, j) == list_get(xs, j))
    ensures (j < i or j >= list_len(result) or list_get(result, j) == list_get(xs, j + 1))
{ return list_remove_at(xs, i); }
"""


def probe(root):
    root.mkdir(parents=True)
    report = dict(
        compiler=command(root, [AX, "--version"]).strip(),
        sha256=compiler_digest(),
        cases={},
    )
    for name, source in [
        ("original", HEADER + LOOP),
        ("annotated", HEADER + ANNOTATED),
        ("builtin", HEADER + "{ return list_remove_at(order, 0); }"),
        ("wrong_index", HEADER + "{ return list_remove_at(order, 1); }"),
        ("indexed", INDEXED),
    ]:
        folder = root / name
        folder.mkdir()
        base = root / "original/solution.ax" if name != "indexed" else None
        (folder / "solution.ax").write_text(source)
        status = inspect(folder, base)

        def result(key):
            return json.loads((folder / (key + ".json")).read_text())["result"]

        diff = result("diff")
        if (
            diff.get("spec_approval_required") is not False
            or diff.get("comparison_complete") is not True
        ):
            raise ValueError(diff)
        audit = result("audit")
        row = dict(
            status=status,
            diagnostics=[d["id"] for d in result("check")["diagnostics"]],
            mutants=audit.get("mutants_total"),
            survivors=audit.get("mutants_survived"),
        )
        print(name, row, flush=True)
        report["cases"][name] = row
        if name in ("original", "wrong_index"):
            if status != "rejected" or "AX-PROOF-001" not in row["diagnostics"]:
                raise ValueError(row)
        elif status not in ("checked", "no_mutants", "survivors"):
            raise ValueError(row)
    folder = root / "indexed"
    CALLS["order"] = """
        let (xs,i) = serde_json::from_str(&line).unwrap();
        serde_json::json!(solution::remove(xs,i,0))
    """
    cmd = build(folder, "order", "axiom", INDEXED)
    cases = [
        (list(xs), i)
        for n in range(7)
        for xs in product(["a", "b", "c"], repeat=n)
        for i in [*range(n + 1), 2**32, 2**64 - 1]
    ]
    raw = command(folder, cmd, "".join(json.dumps(c) + "\n" for c in cases))
    if [json.loads(s) for s in raw.splitlines()] != [
        xs[:i] + xs[i + 1 :] for xs, i in cases
    ]:
        raise ValueError("Runtime order mismatch")
    report["runtime_cases"] = len(cases)
    (root / "report.json").write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    probe(Path(sys.argv[1]))
