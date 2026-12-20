"""Fresh one-pass sequence probe. Separate inference from offline grading."""

import argparse
from itertools import groupby, product
import hashlib
import json
from pathlib import Path
import random
import re
import tempfile
import textwrap

from grade import CALLS, Rejected, build, command, compare, repair_feedback
from run import fix_draft, save
from verify_artifacts import inspect, compiler_digest

MODELS = ("gemma4-31b", "gpt-oss-120b")
PUBLIC = [([4, 4, 9, 9, 9, 2], [2, 3, 1]), ([7, 7, 7], [3])]
SPEC = """Given a list of at most 16 unsigned integers, return the lengths of its maximal runs of equal consecutive values, in order. Return an empty list for empty input.
Examples
[4,4,9,9,9,2] -> [2,3,1]
[7,7,7] -> [3]
Values range from 0 through 65535. No input mutation, I/O, imports or external dependencies."""
RECORDS_SPEC = """Given at most 16 unsigned integers, return a list with one number per input item. Each output is the number of strict record highs seen so far including the current item. The first item is always a record, even when zero. A tie never counts. Return an empty list for empty input.
Examples
[4,4,9,8,10,2] -> [1,1,2,2,3,3]
[0,0,1] -> [1,1,2]
Values range from 0 through 65535. No input mutation, I/O, imports or external dependencies."""
RECORDS_PUBLIC = [([4, 4, 9, 8, 10, 2], [1, 1, 2, 2, 3, 3]), ([0, 0, 1], [1, 1, 2])]
GREATER_SPEC = """Given at most 16 unsigned integers, return a list of the same length. For each position, output the first value strictly greater than the current one anywhere to its right. Output 0 at that position if no such value exists. Return an empty list for empty input.
Examples
[2,1,2,4,3] -> [4,2,4,0,0]
[5,5,6,9] -> [6,6,9,0]
Values range from 0 through 65535. No input mutation, I/O, imports or external dependencies."""
GREATER_PUBLIC = [([2, 1, 2, 4, 3], [4, 2, 4, 0, 0]), ([5, 5, 6, 9], [6, 6, 9, 0])]
MEDIAN_SPEC = """Apply a three-point median filter to a list of at most 16 unsigned integers. Return a list of the same length. Keep the first and last values unchanged. Each interior value becomes the middle value after sorting its original left neighbor, itself and its original right neighbor, counting duplicates. Lists shorter than three are unchanged.
Examples
[1,9,2,8,3] -> [1,2,8,3,3]
[7,7,0,7] -> [7,7,7,7]
Values range from 0 through 65535. No input mutation, I/O, imports or external dependencies."""
MEDIAN_PUBLIC = [([1, 9, 2, 8, 3], [1, 2, 8, 3, 3]), ([7, 7, 0, 7], [7, 7, 7, 7])]
SPECS = {
    "median": MEDIAN_SPEC,
    "runs": SPEC,
    "records": RECORDS_SPEC,
    "greater": GREATER_SPEC,
}
EXAMPLES = {
    "median": MEDIAN_PUBLIC,
    "runs": PUBLIC,
    "records": RECORDS_PUBLIC,
    "greater": GREATER_PUBLIC,
}
SEEDS = {"median": 63749, "runs": 29013, "records": 37917, "greater": 51823}
HEAD = """pub fn calculate(xs: List[U64]) -> List[U64]
    requires (list_len(xs) <= 16)
    ensures (list_len(xs) != 0 or list_len(result) == 0)
{
"""
API = {
    "python": "def calculate(xs: list[int]) -> list[int]:\n",
    "typescript": "export function calculate(xs:number[]):number[] {\n",
    "rust": "pub fn calculate(mut xs: Vec<u64>) -> Vec<u64> {\n",
    "axiom": HEAD,
    "loop": HEAD,
}
GUIDE = """Axiom verified-release. Variables can be reassigned. No mut keyword. Annotate bare integers and empty collections, e.g. let k: U64 = 0; let ys: List[U64] = list_new();
Types can be inferred from typed initializers. let n = list_len(xs);
if (k < n) { k = k + 1; } else { k = 0; }
Boolean operators and, or, not. Use == or !=. No methods, indexing by brackets or shadowing.
ys = list_push(ys, k); appends to a value list. list_get(xs, k) returns Option[U64]. Use unwrap_some(list_get(xs,k)) when k < list_len(xs).
while (i < n) invariant (i <= n) decreases (n - i) { i = i + 1; }
Repeat invariant (...) for each property. Prove all arithmetic fits U64. Use explicit return ys;"""
TEMPLATE = """let n = list_len(xs);
let out: List[U64] = list_new();
if (n == 0) { return out; }
let i: U64 = 0;
@setup
while (i < n)
    invariant (i <= n)
    @facts
    decreases (n - i)
{
    let item = unwrap_some(list_get(xs, i));
    @step
    i = i + 1;
}
@finish
return out;
"""
KEYS = ("setup", "facts", "step", "finish")


def expected(xs, task="runs"):
    if task == "median":
        return [
            x if i == 0 or i + 1 == len(xs) else sorted(xs[i - 1 : i + 2])[1]
            for i, x in enumerate(xs)
        ]
    if task == "greater":
        return [next((y for y in xs[i + 1 :] if y > x), 0) for i, x in enumerate(xs)]
    if task == "records":
        return [
            len({max(xs[: i + 1]) for i in range(end)}) for end in range(1, len(xs) + 1)
        ]
    return [len(list(g)) for _, g in groupby(xs)]


def cases(task="runs"):
    inputs = {xs for n in range(8) for xs in product((0, 1, 65535), repeat=n)}
    rng = random.Random(SEEDS[task])
    for _ in range(768):
        vals = []
        for i in range(rng.randint(8, 16)):
            vals.append(vals[-1] if i and rng.randrange(2) else rng.randrange(65536))
        inputs.add(tuple(vals))
    inputs.update([(0,) * 16, (65535,) * 16, (1, 2) * 8])
    return [
        ("private", [list(xs)], expected(xs, task))
        for xs in sorted(inputs)
        if list(xs) not in [x for x, _ in EXAMPLES[task]]
    ]


def prompt(arm, task="runs"):
    lang = "axiom" if arm == "loop" else arm
    direction = "Return only the body statements. The header and closing brace or Python indentation are supplied."
    if arm == "loop":
        direction = """Fill only the marked slots. Return four sections, each starting on a new line with a literal marker @setup, @facts, @step, @finish in order. No other text. Empty sections are allowed. @setup declares extra state, @facts holds extra invariant (...) clauses, @step processes item at index i and @finish may append to out. The driver owns i, n and the return."""
    return "\n\n".join(
        [
            "Use no tools. Write " + lang + ". No prose or fences.",
            SPECS[task],
            direction,
            API[arm] + (TEMPLATE + "}" if arm == "loop" else ""),
            GUIDE if lang == "axiom" else "",
        ]
    )


def render(arm, answer):
    body = answer.strip("\n")
    if arm == "loop":
        parts = re.split(r"(?m)^@(setup|facts|step|finish)[ \t]*\r?$", body)
        if parts[0].strip() or tuple(parts[1::2]) != KEYS or not parts[6].strip():
            raise ValueError(
                "Supply all four markers on separate lines and a nonempty @step."
            )
        slots = dict(zip(KEYS, parts[2::2]))
        body = re.sub(
            r"@(setup|facts|step|finish)", lambda m: slots[m[1]].strip(), TEMPLATE
        )
    if arm == "python":
        return API[arm] + textwrap.indent(textwrap.dedent(body), "    ") + "\n"
    return API[arm] + body + "\n}\n"


def read(path):
    return json.loads(path.read_text())


def digest(data):
    return hashlib.sha256(data.encode()).hexdigest()


def request(root, turn, task="runs"):
    arm = root.name
    msg = prompt(arm, task)
    if turn:
        first = root / "0"
        feedback = read(first / "public.json")
        if feedback["accepted"] is True:
            return None
        if feedback["accepted"] is not False or not feedback["feedback"]:
            raise ValueError("Incomplete public feedback")
        msg += (
            "\nPrevious response\n"
            + (first / "answer.txt").read_text()
            + "\nRepair the response using only these public diagnostics. Keep the required output format.\n"
            + feedback["feedback"]
        )
    return msg


def generate(folder, model, msg):
    from tinfoil_worker import complete

    folder.mkdir(parents=True)
    (folder / "prompt.txt").write_text(msg)
    answer, usage = complete(model, msg)
    (folder / "answer.txt").write_text(answer)
    save(folder / "usage.json", usage)


def evaluate(folder, arm, answer, row, task="runs", bounds=False):
    try:
        source = render(arm, answer)
    except ValueError as e:
        return "format", str(e)
    lang = "axiom" if arm == "loop" else arm
    if lang == "axiom":
        if arm == "loop":
            fixed = fix_draft(folder, source)
            row["edited"] = fixed != source
            source = fixed
        (folder / "solution.ax").write_text(source)
        verification = inspect(folder, None)
        row["verification"] = verification
        check = read(folder / "check.json")
        diff = read(folder / "diff.json")
        if diff["result"].get("spec_approval_required"):
            raise ValueError(diff)
        evidence = folder
        if verification == "rejected":
            errors = [
                d for d in check["result"]["diagnostics"] if d["severity"] == "error"
            ]
            if check["exit_code"] != 1 or not errors:
                raise ValueError("Missing rejection evidence")
            row["errors"] = sorted(set(d["id"] for d in errors))
            candidate = None
            if bounds and {"AX-PROOF-006", "AX-PROOF-008"}.intersection(row["errors"]):
                from loop_bounds import attempt

                candidate = attempt(folder / "solution.ax", folder / "bounds")
            if candidate is None:
                return "rejected", repair_feedback(json.dumps(check["result"]), source)
            evidence, row["fact"], verification = candidate
            row["verification"] = verification
            source = (evidence / "solution.ax").read_text()
        if verification not in ("survivors", "checked", "no_mutants"):
            raise ValueError(verification)
        audit = read(evidence / "audit.json")["result"]
        row.update(
            survivors=audit["mutants_survived"], mutations=audit["mutants_total"]
        )
    return behavior(lang, source, row, task)


def behavior(lang, source, row, task="runs"):
    CALLS["sequence"] = """
        let (xs,)=serde_json::from_str(&line).unwrap();
        serde_json::json!(solution::calculate(xs))
    """

    def run(batch):
        raw = command(
            cwd, cmd, "".join(json.dumps(args) + "\n" for _, args, _ in batch)
        )
        return compare(batch, raw)

    with tempfile.TemporaryDirectory() as temp:
        cwd = Path(temp)
        try:
            cmd = build(cwd, "sequence", lang, source)
            public = run([("public", [xs], ys) for xs, ys in EXAMPLES[task]])
        except Rejected as e:
            return "public_failure", str(e)[:1200]
        if public:
            return "public_failure", json.dumps(public[0])
        private = cases(task)
        errors = run(private)
        row.update(
            cases=len(private),
            failures=len(errors),
            cases_sha256=digest(json.dumps(private)),
        )
        return ("escape" if errors else "pass"), ""


def grade(folder, model, arm, msg, turn, task="runs", bounds=False):
    answer = (folder / "answer.txt").read_text()
    usage = read(folder / "usage.json")
    if usage["model"] != model or (folder / "prompt.txt").read_text() != msg:
        raise ValueError("History mismatch")
    row = dict(
        **usage,
        arm=arm,
        turn=turn,
        answer_sha256=digest(answer),
        prompt_sha256=digest(msg),
        compiler_sha256=compiler_digest(),
    )
    if turn:
        first = read(folder.parent / "0" / "grade.json")
        if (
            first["compiler_sha256"] != compiler_digest()
            or first.get("bounds", False) is not bounds
        ):
            raise ValueError("Changed grading settings during repair")
    row["bounds"] = bounds
    status, feedback = evaluate(folder, arm, answer, row, task, bounds)
    row["status"] = status
    save(folder / "grade.json", row)
    save(
        folder / "public.json",
        dict(accepted=status in ("pass", "escape"), feedback=feedback),
    )
    print(model, arm, turn, status, row.get("errors"), flush=True)


def validate(folder, row, model, arm, turn, bounds, task):
    if (row["model"], row["arm"], row["turn"], row.get("bounds", False)) != (
        model,
        arm,
        turn,
        bounds,
    ):
        raise ValueError("Mixed benchmark settings")
    status = row["status"]
    public = read(folder / "public.json")
    accepted = status in ("pass", "escape")
    if (
        status not in ("pass", "escape", "format", "rejected", "public_failure")
        or public["accepted"] is not accepted
    ):
        raise ValueError("Inconsistent public acceptance")
    if accepted:
        private = cases(task)
        failures = row.get("failures")
        if (
            row.get("cases") != len(private)
            or row.get("cases_sha256") != digest(json.dumps(private))
            or type(failures) is not int
            or not 0 <= failures <= len(private)
            or (status == "pass") != (failures == 0)
        ):
            raise ValueError("Invalid behavior evidence")
        if arm in ("axiom", "loop"):
            src = (folder / "solution.ax").resolve()
            source = render(arm, (folder / "answer.txt").read_text())
            if arm == "loop":
                source = fix_draft(folder, source)
            if source != src.read_text():
                raise ValueError("Submission source mismatch")
            if "fact" in row:
                if not bounds:
                    raise ValueError("Unexpected invariant search")
                from loop_bounds import proposals
                from grade import AX

                ast = json.loads(command(folder, [AX, "ast", src]))
                for i, (fact, body) in enumerate(proposals(ast, src.read_bytes())):
                    case = folder / "bounds" / str(i)
                    if (
                        fact == row["fact"]
                        and (case / "solution.ax").read_bytes() == body
                    ):
                        break
                else:
                    raise ValueError("Candidate mismatch")
                verified = inspect(case, src)
            else:
                verified = inspect(folder, None)
            if verified not in (
                "checked",
                "survivors",
                "no_mutants",
            ) or verified != row.get("verification"):
                raise ValueError("Incomplete verification evidence")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["generate", "grade", "report"])
    parser.add_argument("root", type=Path)
    parser.add_argument("--turn", type=int, choices=[0, 1], default=0)
    parser.add_argument("--arms", choices=API, nargs="+", default=list(API))
    parser.add_argument("--models", choices=MODELS, nargs="+", default=list(MODELS))
    tasks = parser.add_mutually_exclusive_group()
    tasks.add_argument("--task", choices=SPECS, default="runs")
    tasks.add_argument("--records", dest="task", action="store_const", const="records")
    parser.add_argument("--bounds", action="store_true")
    parser.add_argument(
        "--first-only",
        action="store_true",
        help="Report only turn zero, without claiming a completed repair history",
    )
    args = parser.parse_args()
    if args.first_only and args.action != "report":
        parser.error("--first-only applies to report")
    turns = (
        ([0] if args.first_only else [0, 1]) if args.action == "report" else [args.turn]
    )
    rows = []
    for model in args.models:
        for arm in args.arms:
            root = args.root / model / arm
            for turn in turns:
                msg = request(root, turn, args.task)
                if msg is None:
                    continue
                folder = root / str(turn)
                if args.action == "generate":
                    generate(folder, model, msg)
                elif args.action == "grade":
                    grade(folder, model, arm, msg, turn, args.task, args.bounds)
                else:
                    row = read(folder / "grade.json")
                    if (
                        row["prompt_sha256"] != digest(msg)
                        or row["answer_sha256"]
                        != digest((folder / "answer.txt").read_text())
                        or row["compiler_sha256"] != compiler_digest()
                    ):
                        raise ValueError("Stale evidence")
                    validate(folder, row, model, arm, turn, args.bounds, args.task)
                    rows.append(row)
    if args.action == "report":
        (args.root / ("first.json" if args.first_only else "report.json")).write_text(
            json.dumps(rows, indent=2) + "\n"
        )
