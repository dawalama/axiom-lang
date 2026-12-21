"""Offline ledger adapters. Execute submissions only in a disposable, offline sandbox.

The caller supplies trusted command histories with expected snapshots. Keep private
fixtures and scores outside the submission process. A returned result counts as
correct only when every history passes.
"""

import json
import os
from pathlib import Path
import subprocess
import sys

from grade import AX, strict_success

HERE = Path(__file__).resolve().parent / "ledger_drivers"


def encode(value):
    return json.dumps(value, sort_keys=True, allow_nan=False, separators=(",", ":"))


def grade(expected, actual):
    if type(expected) is not list or not expected or len(expected) != len(actual):
        return "incomplete"
    for index, (want, got) in enumerate(zip(expected, actual), 1):
        if encode(want) != encode(got):
            return f"step {index}"
    return "pass"


CODES = [
    "",
    "EXISTS",
    "EXISTS_WITH_DIFFERENT_AMOUNT",
    "EXCEEDS_CREDITS",
    "ID_ALREADY_FAILED",
    "PENDING_TRANSFER_ALREADY_POSTED",
    "PENDING_TRANSFER_ALREADY_VOIDED",
]
EXT = {"python": "py", "typescript": "ts", "rust": "rs", "axiom": "ax"}


def wire(commands):
    zero = [0] * 7
    return [
        [cmd[0], zero, zero]
        if type(cmd[0]) is int
        else [0, cmd[0], cmd[1] if len(cmd) == 2 else zero]
        for cmd in commands
    ]


def decode(history):
    if type(history) is not list:
        raise ValueError("missing history")
    result = []
    for row in history:
        if type(row) is not list or len(row) != 3:
            raise ValueError("invalid snapshot")
        code, state, transfers = row
        if type(code) is not int or not 0 <= code <= 7:
            raise ValueError("invalid code")
        errors = (
            [[0, "LINKED_EVENT_FAILED"], [1, "EXCEEDS_CREDITS"]]
            if code == 7
            else [[0, CODES[code]]]
            if code
            else []
        )
        result.append(dict(errors=errors, state=state, transfers=transfers))
    return result


def execute(cwd, cmd, data=""):
    env = {
        k: os.environ[k]
        for k in ("PATH", "HOME", "TMPDIR", "CARGO_HOME", "RUSTUP_HOME")
        if k in os.environ
    }
    env["CARGO_NET_OFFLINE"] = "true"
    p = subprocess.run(
        cmd, input=data, text=True, cwd=cwd, env=env, capture_output=True, timeout=90
    )
    if p.returncode:
        raise RuntimeError(p.stderr[:1500] + p.stdout[:1000])
    return p.stdout


def build(cwd, lang, source, baseline=None, compiler=AX):
    name = "solution." + EXT[lang]
    (cwd / name).write_bytes(source)
    if lang == "python":
        (cwd / "driver.py").write_bytes((HERE / "driver.py").read_bytes())
        return [sys.executable, "-B", "driver.py"]
    if lang == "typescript":
        (cwd / "driver.js").write_bytes((HERE / "driver.js").read_bytes())
        execute(
            cwd, ["tsc", "--strict", "--target", "ES2022", "--module", "commonjs", name]
        )
        return ["node", "driver.js"]
    extra = '[lib]\nname="solution"\npath="solution.rs"'
    if lang == "axiom":
        check = json.loads(
            execute(
                cwd,
                [
                    compiler,
                    "check",
                    name,
                    "--profile=verified-release",
                    "--format=json",
                ],
            )
        )
        if not strict_success(check):
            raise ValueError("incomplete verification")
        if baseline is not None:
            (cwd / "previous.ax").write_bytes(baseline)
            diff = json.loads(
                execute(cwd, [compiler, "diff", "previous.ax", name, "--format=json"])
            )
            if (
                diff.get("comparison_complete") is not True
                or diff.get("spec_approval_required") is not False
            ):
                raise ValueError("compatibility review required")
        execute(
            cwd,
            [
                compiler,
                "build",
                name,
                "--profile=verified-release",
                "--target=rust-lib",
                "--out-dir",
                "lib",
            ],
        )
        extra = '[dependencies.solution]\npath="lib"'
    (cwd / "Cargo.toml").write_text(
        '[package]\nname="driver"\nversion="0.1.0"\nedition="2021"\n[workspace]\nexclude=["lib"]\n[dependencies]\nserde_json="1"\n'
        + extra
        + "\n"
    )
    (cwd / "src").mkdir()
    (cwd / "src/main.rs").write_bytes((HERE / "driver.rs").read_bytes())
    execute(cwd, ["cargo", "build", "--offline", "--quiet"])
    return ["./target/debug/driver"]


def score_batch(cwd, cmd, records):
    if not records:
        raise ValueError("no histories")
    for record in records.values():
        if not record["commands"] or len(record["commands"]) != len(record["expected"]):
            raise ValueError("incomplete fixture")
    inputs = "".join(encode(wire(r["commands"])) + "\n" for r in records.values())
    lines = execute(cwd, cmd, inputs).splitlines()
    results = {}
    for (name, r), line in zip(records.items(), lines, strict=True):
        actual = decode(json.loads(line))
        results[name] = grade(r["expected"], actual)
    return results
