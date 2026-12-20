"""Two-ticket transfer probe. Generation and offline grading run separately."""

import argparse
import hashlib
from itertools import product
import json
from pathlib import Path
import random
import tempfile
import textwrap

from grade import AX, CALLS, Rejected, build, command, compare
from lru_task import patch
from run import save
from tasks import AXIOM_CARD
from verify_artifacts import inspect

HERE = Path(__file__).resolve().parent
API = {
    "python": "def calculate(xs: list[int]) -> list[int]:\n",
    "typescript": "export function calculate(xs:number[]):number[] {\n",
    "rust": "pub fn calculate(mut xs:Vec<u64>)->Vec<u64> {\n",
    "axiom": """pub fn calculate(xs: List[U64]) -> List[U64]
    requires (list_len(xs) <= 24)
    ensures (list_len(xs) != 0 or list_len(result) == 0)
{
""",
}
PUBLIC = {
    1: [([5, 8, 1, 4, 3, 6], [1, 8]), ([2, 2, 7, 3, 4, 6], [4, 6])],
    2: [([1, 3, 3, 5], [1, 5]), ([6, 9, 2, 4, 4, 6, 8, 10], [2, 10])],
}


def oracle(xs, stage):
    # A cut at x survives strict merging unless some interval crosses x.
    covered = set()
    crossed = set()
    for a, b in zip(xs[::2], xs[1::2]):
        covered.update(range(a, b))
        crossed.update(range(a + 1, b))
    out = []
    for x in sorted(covered):
        if x - 1 not in covered or (stage == 1 and x not in crossed):
            out.extend([x, x + 1])
        else:
            out[-1] = x + 1
    return out


def cases(stage):
    rng = random.Random(413895)
    inputs = {xs for n in range(4) for xs in product(range(4), repeat=2 * n)}
    for _ in range(512):
        xs = tuple(rng.randrange(64) for _ in range(2 * rng.randint(1, 12)))
        inputs.add(xs)
        inputs.add(tuple(y for x in reversed(list(zip(xs[::2], xs[1::2]))) for y in x))
    inputs.update([(0, 63), (63, 0), (62, 63) * 12, (0, 1, 1, 2, 2, 3, 1, 1, 3, 63)])
    for examples in PUBLIC.values():
        for xs, _ in examples:
            inputs.discard(tuple(xs))
    return [("private", [list(xs)], oracle(xs, stage)) for xs in sorted(inputs)]


def message(lang, stage, old, card=False):
    guide = ""
    if lang == "axiom":
        guide = (
            (AXIOM_CARD if card else "")
            + (HERE / "short-reference.txt").read_text()
            + "\nlist_remove_at(xs,i) returns a list omitting index i, retaining order. Out of range returns xs. The verifier only assumes the declared precondition.\n"
        )
    return f"""Write {lang} code. Use no tools. Output only @@ body on its own line then complete statements inside calculate. The driver supplies the following header and closing brace or Python indentation. Optional @@ helpers replaces top-level private functions after calculate. No imports, I/O, globals, tests or main. No mutation of caller inputs. Rust inputs are owned. TypeScript is strict ES2020.
{API[lang]}
Ticket {stage}. Merge unsorted half-open intervals [start,end), ignoring pairs with start >= end. Both input and output are flat lists [start,end,start,end,...]. At most 12 input pairs of unsigned integers 0 through 63. Return merged pairs in ascending order. Merge all overlapping intervals including chains. {"Keep touching intervals separate." if stage==1 else "Change the rule to also merge intervals that touch. Preserve all other behavior."}
Input and expected output examples {json.dumps(PUBLIC[stage])}
{guide}
Current sections
""" + "\n".join("@@ " + k + "\n" + v for k, v in old.items())


def accepted(prior, model, card):
    record = json.loads((prior / "grade.json").read_text())
    if (
        record["model"] != model
        or record.get("syntax_card", False) is not card
        or type(record.get("public")) is not bool
        or record["ticket"] != 1
    ):
        raise ValueError("Inconsistent history")
    return record["public"]


def generate(folder, model, lang, stage, card=False):
    from tinfoil_worker import complete

    old = {}
    if stage == 2:
        prior = folder.parent / "1"
        if accepted(prior, model, card):
            old = patch({}, (prior / "answer.txt").read_text())
    prompt = message(lang, stage, old, card)
    folder.mkdir(parents=True)
    (folder / "prompt.txt").write_text(prompt)
    body, usage = complete(model, prompt)
    (folder / "answer.txt").write_text(body)
    save(folder / "usage.json", usage)


def grade(folder, lang, stage, card=False):
    prior = folder.parent / "1"
    old = {}
    base = None
    usage = json.loads((folder / "usage.json").read_text())
    if stage == 2 and accepted(prior, usage["model"], card):
        old = patch({}, (prior / "answer.txt").read_text())
        base = prior / "solution.ax"
    if (folder / "prompt.txt").read_text() != message(lang, stage, old, card):
        raise ValueError("Prompt mismatch")
    row = dict(**usage, language=lang, ticket=stage, public=False, previous=bool(old))
    try:
        files = patch(old, (folder / "answer.txt").read_text())
    except ValueError:
        return dict(row, status="format")
    body = files["body"] + "\n"
    src = (
        API[lang]
        + (textwrap.indent(body, "    ") if lang == "python" else body + "}\n")
        + files.get("helpers", "")
        + "\n"
    )
    if lang == "axiom":
        (folder / "solution.ax").write_text(src)
        row["verification"] = inspect(folder, base)
        if row["verification"] not in ("checked", "no_mutants", "survivors"):
            return dict(row, status=row["verification"])
    CALLS["intervals"] = """
        let (xs,)=serde_json::from_str(&line).unwrap();
        serde_json::json!(solution::calculate(xs))
    """
    rows = [("public", [xs], ys) for xs, ys in PUBLIC[stage]] + cases(stage)
    row["cases_sha256"] = hashlib.sha256(json.dumps(rows).encode()).hexdigest()
    try:
        with tempfile.TemporaryDirectory() as tmp:
            cwd = Path(tmp)
            cmd = build(cwd, "intervals", lang, src)
            raw = command(
                cwd, cmd, "".join(json.dumps(args) + "\n" for _, args, _ in rows)
            )
            errors = compare(rows, raw)
    except Rejected as e:
        (folder / "failure.txt").write_text(str(e))
        return dict(row, status="build_or_execution_failure")
    row["public"] = not any(e["group"] == "public" for e in errors)
    return dict(
        row,
        status="pass" if not errors else "behavior",
        private_cases=len(rows) - 2,
        private_failures=sum(e["group"] == "private" for e in errors),
    )


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("action", choices=("generate", "grade"))
    p.add_argument("root", type=Path)
    p.add_argument("stage", type=int, choices=(1, 2))
    p.add_argument("--card", action="store_true")
    p.add_argument("--model", default="gemma4-31b")
    p.add_argument("--languages", nargs="+", choices=API, default=list(API))
    args = p.parse_args()
    for lang in args.languages:
        folder = args.root / lang / str(args.stage)
        if args.action == "generate":
            generate(folder, args.model, lang, args.stage, args.card)
        else:
            row = grade(folder, lang, args.stage, args.card)
            row["syntax_card"] = args.card
            row["compiler_sha256"] = hashlib.sha256(AX.read_bytes()).hexdigest()
            save(folder / "grade.json", row)
            print(row, flush=True)
