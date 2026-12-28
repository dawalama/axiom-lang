"""Replay the first failed refund caller against its reviewed step implementation."""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile

from refund_history import REDIRECT_CHECK, first_difference, with_checks

FIELDS = ("phase", "target", "balance", "hold", "revision")
MAX = 2**64 - 1


def caller_inputs(source, combined, report):
    stage = next((n for n in (1, 2) if combined == with_checks(source, n)), None)
    if stage is None:
        raise ValueError("Expected the same source with the reviewed callers appended")
    proof = report["verification"]
    if (
        report["status"] != "error"
        or proof["unknown"] != 0
        or proof["failed"] < 1
        or not report["diagnostics"]
    ):
        raise ValueError("Expected a definite proof failure")
    first_line = source.count("\n") + 2
    release_line = first_line + REDIRECT_CHECK.count("\n")
    for diag in report["diagnostics"]:
        line = diag["location"]["line"]
        if diag["id"] not in (
            "AX-PROOF-001",
            "AX-PROOF-011",
        ) or not first_line <= line <= len(combined.splitlines()):
            raise ValueError("Failure outside a supported caller")
    diag = report["diagnostics"][0]
    redirect = diag["location"]["line"] < release_line
    args = diag["counterexample_inputs"]
    keys = {"s", "cost", "replacement"} if redirect else {"s", "cost"}
    if set(args) != keys or set(args["s"]) != set(FIELDS):
        raise ValueError("Expected complete caller inputs")
    state = tuple(args["s"][k] for k in FIELDS)
    cost = args["cost"]
    replacement = args.get("replacement", 0)
    phase, target, balance, hold, rev = state
    if not all(type(x) is int and 0 <= x <= MAX for x in (*state, cost, replacement)):
        raise ValueError("Expected U64 arguments")
    valid = phase == 2 and target > 0 and 0 < cost <= balance - hold
    if redirect:
        valid &= rev < 999999 and replacement > 0 and replacement != target
    else:
        valid &= rev <= 999997 and hold == 0
    if not valid:
        raise ValueError("Model violates caller preconditions")
    return state, cost, replacement


# Follow the caller's data dependencies even when a faulty step skips a revision.
DRIVER = """
fn main() {
    let mut s = State { INITIAL };
    let mut revisions = vec![s.revision];
    for (op, value, from) in [COMMANDS] {
        s = step_checked(s, COST, op, value, revisions[from]).unwrap();
        revisions.push(s.revision);
        println!("{} {} {} {} {}", s.phase, s.target, s.balance, s.hold, s.revision);
    }
}
"""


def replay(state, cost, replacement, execute):
    _, target, balance, _, _ = state
    # The third field selects the revision from the initial state (0) or a prior call.
    if replacement:
        commands = [(3, replacement, 0), (2, replacement, 1)]
    else:
        commands = [
            (4, balance, 0),
            (2, target, 1),
            (4, 0, 2),
            (2, target, 0),
            (2, target, 3),
        ]
    initial = ", ".join(f"{k}: {v}" for k, v in zip(FIELDS, state, strict=True))
    driver = (
        DRIVER.replace("INITIAL", initial)
        .replace("COST", str(cost))
        .replace("COMMANDS", ", ".join(map(str, commands)))
    )
    events, observed = [], []
    revisions = [state[-1]]
    for (op, value, origin), row in zip(
        commands, execute(driver).splitlines(), strict=True
    ):
        values = tuple(map(int, row.split()))
        if len(values) != len(FIELDS) or not all(0 <= x <= MAX for x in values):
            raise ValueError("Invalid runtime trace")
        events.append((op, value, revisions[origin]))
        observed.append(values)
        revisions.append(values[-1])
    difference = first_difference(state, cost, events, observed)
    return dict(
        status="diverged" if difference else "no_divergence",
        initial=state,
        cost=cost,
        events=events,
        observed=observed,
        first_difference=difference,
    )


def run(compiler, candidate, combined, contracts=False):
    source, module = candidate.read_text(), combined.read_text()
    command = (
        ["audit", "--contracts", combined]
        if contracts
        else ["check", combined, "--profile=verified-release"]
    )
    check = subprocess.run(
        [compiler, *command, "--format=json"],
        stdout=subprocess.PIPE,
        text=True,
        timeout=90,
    )
    if check.returncode != 1:
        raise ValueError(
            f"Expected a rejected caller, got exit code {check.returncode}"
        )
    report = json.loads(check.stdout)
    inputs = caller_inputs(source, module, report)
    result = run_native(compiler, candidate, source, inputs)
    if module != combined.read_text():
        raise ValueError("Caller changed during replay")
    diag = report["diagnostics"][0]
    result["proof"] = {
        "mode": "contracts" if contracts else "check",
        "id": diag["id"],
        "line": diag["location"]["line"],
        "predicate": diag["expected_predicate"],
    }
    return result


def run_native(compiler, candidate, source, inputs):
    with tempfile.TemporaryDirectory() as folder:
        lib = Path(folder) / "lib"
        subprocess.run(
            [
                compiler,
                "build",
                candidate,
                "--profile=verified-release",
                "--target=rust-lib",
                "--out-dir",
                lib,
            ],
            check=True,
            stdout=subprocess.PIPE,
            timeout=120,
        )
        if source != candidate.read_text():
            raise ValueError("Source changed during replay")
        manifest = lib / "Cargo.toml"
        metadata = subprocess.check_output(
            [
                "cargo",
                "metadata",
                "--offline",
                "--no-deps",
                "--format-version=1",
                "--manifest-path",
                manifest,
            ],
            timeout=30,
        )
        (package,) = (
            p
            for p in json.loads(metadata)["packages"]
            if manifest.samefile(p["manifest_path"])
        )
        (name,) = (t["name"] for t in package["targets"] if "lib" in t["kind"])

        def execute(driver):
            (lib / "src/main.rs").write_text(
                f"use {name}::{{State, step_checked}};\n" + driver
            )
            return subprocess.check_output(
                ["cargo", "run", "--offline", "--quiet", "--manifest-path", manifest],
                text=True,
                timeout=120,
            )

        return replay(*inputs, execute)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("candidate", type=Path)
    parser.add_argument("combined", type=Path)
    parser.add_argument("--compiler", default="axiomc")
    parser.add_argument(
        "--contracts", action="store_true", help="Replay a contract audit failure"
    )
    args = parser.parse_args()
    try:
        print(
            json.dumps(
                run(args.compiler, args.candidate, args.combined, args.contracts),
                indent=2,
            )
        )
    except (
        OSError,
        subprocess.SubprocessError,
        ValueError,
        KeyError,
        TypeError,
        IndexError,
    ) as exc:
        parser.exit(2, f"Cannot replay caller: {exc}\n")
    # Neither replay outcome discharges the failed proof.
    raise SystemExit(1)
