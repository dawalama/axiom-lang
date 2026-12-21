"""Compare self-written and separately verified decision rules with Python."""

import argparse
from concurrent.futures import ThreadPoolExecutor
from itertools import product
import json
from pathlib import Path
import random
import re
import tempfile

import grade
from run import save
from verify_artifacts import compiler_digest, inspect

MODELS = ("gemma4-31b", "gpt-oss-120b")
ARMS = ("joint", "separate", "provided", "python")
TASKS = {
    "badge": """A badge grants access at minute a if the building is open and the badge has not expired. Opening minute b is included, closing minute c excluded. If b > c the open interval wraps past midnight. Equal endpoints mean closed all day. The badge is valid through minute t inclusive. Every minute must be in 0..1439. Return 1 for access or 0 for denial, including if any input is invalid.""",
    "shipping": """Two carriers offer delivery. Carrier 1 charges a plus surcharge c. Carrier 2 charges b. Choose the cheapest affordable carrier, breaking ties in favor of carrier 1. A price is affordable when at most budget t. Return 1 or 2 for that carrier or 0 if neither qualifies. Use mathematical prices even if a + c exceeds the largest input.""",
}
HEADER = "pub fn calculate(a: U64, b: U64, c: U64, t: U64) -> U64"
CARD = """Axiom. All four parameters and the result are U64. Use a, b, c, t, integers, comparisons (==, !=, <, <=, >, >=), arithmetic (+, -), parentheses, and the Boolean words and, or, not. Use if (condition) { value } else if (condition) { value } else { value } to select a value. Only the selected branch evaluates. Every operation must stay in U64 range. Short-circuit guards work, e.g. x <= limit and y <= limit - x. Use a single integer expression for each requested value. No function calls, local variables, statements, declarations, comments or Markdown."""
MAX = 2**64 - 1
TRIALS = 2
ROOTS = list(product(MODELS, TASKS, ARMS, range(TRIALS)))
random.Random(435).shuffle(ROOTS)


def prompt(task, phase, rule=None):
    intro = (
        TASKS[task]
        + "\nAll four inputs independently range from 0 through 18446744073709551615. No imports, I/O or tests. Output only the requested source.\n"
    )
    if phase == "python":
        return (
            intro + "Python 3. Write def calculate(a, b, c, t): returning an integer."
        )
    intro += CARD + "\n" + HEADER + "\n"
    if phase == "provided":
        return (
            intro
            + POLICY[task]
            + "\nThe contract above is fixed. Implement this function. Output only the expression replacing VALUE in return VALUE;"
        )
    if phase == "rule":
        return (
            intro
            + "Specify the exact required result for all inputs. Output only the expression replacing RULE in ensures (result == (RULE))."
        )
    if phase == "body":
        return (
            intro
            + f"Fixed contract: ensures (result == ({rule})). Implement this function. Output only the expression replacing VALUE in return VALUE;"
        )
    return (
        intro
        + """Specify the exact required result and implement it. Output exactly these two lines with RULE and VALUE replaced by integer expressions:
ensures (result == (RULE))
{ return VALUE; }"""
    )


def read(path):
    return json.loads(path.read_text())


def generate(item):
    folder, model, message = item
    from tinfoil_worker import complete

    folder.mkdir(parents=True, exist_ok=True)
    answer, usage = complete(model, message)
    save(folder / "submission.json", dict(prompt=message, answer=answer, usage=usage))
    print(folder, flush=True)


# Independent requirements. Only the provided arm sees the policy. No arm sees the case oracle.
POLICY = {
    "shipping": """ensures ((result == 0) == ((a > t or c > t - a) and b > t))
ensures ((result == 1) == (a <= t and c <= t - a and a <= b and c <= b - a))
ensures ((result == 2) == (b <= t and (a > b or c > b - a)))""",
    "badge": """ensures (result == 0 or result == 1)
ensures ((result == 1) == (a <= t and t < 1440 and b < 1440 and c < 1440 and
    ((b < c and b <= a and a < c) or (c < b and (a >= b or a < c)))))""",
}


def cases(task):
    values = {
        "badge": [0, 1, 2, 60, 720, 1438, 1439, 1440, 1441, MAX],
        "shipping": [0, 1, 2, 3, 7, 8, 2**63, MAX - 2, MAX - 1, MAX],
    }[task]
    for args in product(values, repeat=4):
        a, b, c, t = args
        if task == "badge":
            expected = int(
                max(args) < 1440 and a <= t and (a - b) % 1440 < (c - b) % 1440
            )
        else:
            expected = min(
                ((price, i) for i, price in enumerate((a + c, b), 1) if price <= t),
                default=(0, 0),
            )[1]
        yield "hidden", args, expected


def parse_answer(phase, answer):
    answer = answer.strip()
    block = re.fullmatch(r"```[^\n]*\n(.*?)```", answer, re.S)
    if block:
        answer = block[1].strip()
    if phase == "python":
        return None, answer
    if phase == "joint":
        pair = re.fullmatch(
            r"ensures\s*\(\s*result\s*==\s*\((.*?)\)\s*\)\s*\{\s*return\s+(.+?);\s*\}",
            answer,
            re.S,
        )
        if not pair:
            raise grade.Rejected(
                "Use exactly ensures (result == (RULE)) followed by { return VALUE; }."
            )
        parts = pair.groups()
    else:
        parts = (answer,)
    for expr in parts:
        if not expr.strip() or not re.fullmatch(
            r"(?:\b(?:a|b|c|t|if|else|true|false|and|or|not)\b|[0-9 +(){}<>=!\s-])+",
            expr,
        ):
            raise grade.Rejected(
                "Use only an expression in the specified subset with and, or, not. Check parentheses on every if. No header or statements."
            )
    return (parts[0] if phase in ("joint", "rule") else None), (
        parts[-1] if phase != "rule" else None
    )


def verify(folder, source, purpose):
    path = folder / purpose
    path.mkdir(exist_ok=True)
    (path / "solution.ax").write_text(source)
    status = inspect(path, None)
    check = read(path / "check.json")
    if status == "rejected":
        report = check["result"]
        errors = [
            d for d in report.get("diagnostics", []) if d.get("severity") == "error"
        ]
        if (
            check["exit_code"] != 1
            or not errors
            or any(d["id"].startswith("AX-SMT-") for d in errors)
            or report.get("verification", {}).get("unknown", 0)
        ):
            raise ValueError(f"Incomplete verification at {path}")
        if purpose == "policy" and any(d["id"] == "AX-PROOF-001" for d in errors):
            raise grade.Rejected(
                "The proposed result disagrees with the required policy for some input. Review all cases and tie rules."
            )
        raise grade.Rejected(grade.repair_feedback(json.dumps(report), source))
    if (
        status not in ("checked", "survivors", "no_mutants")
        or check["result"]["verification"]["proved"] < 1
    ):
        raise ValueError(f"Missing verification evidence at {path}")
    return status


def evaluate(folder, task, phase, answer, rule):
    proposed, body = parse_answer(phase, answer)
    if proposed is not None:
        rule = proposed
        policy = f"{HEADER}\n{POLICY[task]}\n{{ return {rule}; }}\n"
        verify(folder, policy, "policy")
    if phase == "rule":
        return rule
    if phase == "python":
        language = "python"
        source = body
    else:
        language = "axiom"
        contract = (
            POLICY[task] if phase == "provided" else f"ensures (result == ({rule}))"
        )
        source = f"{HEADER}\n{contract}\n{{ return {body}; }}\n"
        verify(folder, source, "implementation")
    with tempfile.TemporaryDirectory() as tmp:
        cwd = Path(tmp)
        cmd = grade.build(cwd, "decision", language, source)
        rows = list(cases(task))
        data = "".join(json.dumps(args) + "\n" for _, args, _ in rows)
        failed = grade.compare(rows, grade.command(cwd, cmd, data, timeout=15))
        if failed:
            raise grade.Rejected(
                "Output differs from the required decision on hidden inputs."
            )
    return None


def state(root, key, grading=False):
    model, task, arm, i = key
    trial = root / model / task / arm / str(i)
    phase = "rule" if arm == "separate" else arm
    rule = None
    retry = ""
    repairs = 0
    tokens = 0
    first_error = None
    for n in range(3):
        folder = trial / str(n)
        message = prompt(task, phase, rule) + retry
        if not (folder / "submission.json").is_file():
            return (folder, model, message)
        sub = read(folder / "submission.json")
        u = sub["usage"]
        if (
            sub["prompt"] != message
            or u["model"] != model
            or any(type(u[k]) is not int or u[k] <= 0 for k in ("input", "output"))
        ):
            raise ValueError(f"Prompt or usage mismatch at {folder}")
        tokens += u["input"] + u["output"]
        if grading and (grading == "report" or not (folder / "decision.json").exists()):
            try:
                next_rule = evaluate(folder, task, phase, sub["answer"], rule)
                feedback = ""
            except grade.Rejected as error:
                if "timed out" in str(error) or not str(error):
                    raise
                feedback = str(error)[:900]
                next_rule = None
            result = dict(
                phase=phase,
                feedback=feedback,
                rule=next_rule,
                compiler=compiler_digest(),
                submission=sub,
            )
            save(folder / "decision.json", result)
        if not (folder / "decision.json").is_file():
            return None
        result = read(folder / "decision.json")
        if (
            result["phase"] != phase
            or result["compiler"] != compiler_digest()
            or result["submission"] != sub
        ):
            raise ValueError(f"Stale evidence at {folder}")
        feedback = result["feedback"]
        if not isinstance(feedback, str):
            raise ValueError(f"Missing feedback at {folder}")
        if phase == "python" and feedback.startswith("Traceback"):
            feedback = feedback.strip().splitlines()[-1]
        if feedback and not repairs:
            first_error = phase
            retry = (
                "\nPrior response:\n"
                + sub["answer"]
                + "\nFeedback: "
                + feedback
                + "\nTry again. Follow the original output format."
            )
            repairs += 1
        elif not feedback and phase == "rule":
            rule = result["rule"]
            if not rule:
                raise ValueError("Missing protected rule")
            retry = ""
            phase = "body"
        else:
            if any(
                p.is_dir() and p.name.isdigit() and int(p.name) > n
                for p in trial.iterdir()
            ):
                raise ValueError(f"Unexpected calls at {trial}")
            return dict(
                model=model,
                task=task,
                arm=arm,
                trial=i,
                passed=not feedback,
                repairs=repairs,
                tokens=tokens,
                first_error=first_error,
                calls=n + 1,
            )
    raise ValueError(f"Unfinished trial at {trial}")


def summarize(rows):
    keys = {(r["model"], r["task"], r["arm"], r["trial"]) for r in rows}
    if keys != set(ROOTS) or len(rows) != len(ROOTS):
        raise ValueError("Incomplete or duplicate trial matrix")
    groups = []
    for model, task, arm in product(MODELS, TASKS, ARMS):
        selected = [
            r for r in rows if (r["model"], r["task"], r["arm"]) == (model, task, arm)
        ]
        for row in selected:
            if (
                type(row["passed"]) is not bool
                or type(row["tokens"]) is not int
                or row["tokens"] < 1
                or type(row["repairs"]) is not int
                or row["repairs"] not in (0, 1)
                or type(row["calls"]) is not int
                or row["calls"] not in (1, 2, 3)
                or (not row["passed"] and row["repairs"] != 1)
                or (arm != "separate" and row["calls"] != 1 + row["repairs"])
                or (
                    arm == "separate"
                    and row["calls"] != 2 + row["repairs"]
                    and (row["passed"] or row["calls"] != 2)
                )
            ):
                raise ValueError("Invalid trial counts")
        groups.append(
            dict(
                model=model,
                task=task,
                arm=arm,
                trials=len(selected),
                first=sum(r["passed"] and not r["repairs"] for r in selected),
                passed=sum(r["passed"] for r in selected),
                repairs=sum(r["repairs"] for r in selected),
                calls=sum(r["calls"] for r in selected),
                tokens=sum(r["tokens"] for r in selected),
            )
        )
    return groups


def python_fences(root, rows):
    # An alternate extraction policy never changes the original trial scores.
    found = passed = 0
    for row in rows:
        if row["first_error"] != "python":
            continue
        folder = root / row["model"] / row["task"] / "python" / str(row["trial"]) / "0"
        answer = read(folder / "submission.json")["answer"]
        blocks = re.findall(r"```python\s*\n(.*?)```", answer, re.S | re.I)
        if len(blocks) != 1:
            continue
        found += 1
        try:
            evaluate(folder, row["task"], "python", blocks[0], None)
        except grade.Rejected as error:
            if "timed out" in str(error):
                raise
        else:
            passed += 1
    return dict(found=found, passed=passed)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("action", choices=["generate", "grade", "report"])
    p.add_argument("root", type=Path)
    args = p.parse_args()
    mode = None if args.action == "generate" else args.action
    with ThreadPoolExecutor(2) as pool:
        states = list(pool.map(lambda key: state(args.root, key, mode), ROOTS))
    pending = [x for x in states if isinstance(x, tuple)]
    if args.action == "generate":
        with ThreadPoolExecutor(2) as pool:
            list(pool.map(generate, pending))
    elif args.action == "report":
        if not all(isinstance(x, dict) for x in states):
            raise SystemExit("Incomplete trials")
        print(
            json.dumps(
                dict(
                    compiler=compiler_digest(),
                    groups=summarize(states),
                    python_fences=python_fences(args.root, states),
                ),
                indent=2,
            )
        )
        return
    print(
        len(pending),
        "calls pending before this pass;",
        states.count(None),
        "awaiting grades",
    )


if __name__ == "__main__":
    main()
