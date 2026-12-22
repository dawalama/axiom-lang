"""Score a single source artifact. Run only inside a disposable sandbox."""

import json
import os
import re
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from cases import activity_examples, cases
from tasks import LANGUAGES, ROOT, interface

AX = Path(os.environ.get("AXIOMC", ROOT / "target/debug/axiomc")).resolve()
STRICT = "--profile=verified-release"

PY = """
import json, sys
from solution import FUNCTION
for line in sys.stdin:
    args = json.loads(line)
    try:
        value = FUNCTION(*args)
        print(json.dumps(value if json.dumps(args,sort_keys=True)==json.dumps(json.loads(line),sort_keys=True) else None, allow_nan=False))
    except Exception:
        print("null")
"""
JS = r"""
const {FUNCTION} = require('./solution.js');
for(const line of require('fs').readFileSync(0,'utf8').trimEnd().split('\n')) {
    const args = JSON.parse(line);
    try {
        const before = JSON.stringify(args);
        const result = FUNCTION(...args);
        console.log(JSON.stringify(before === JSON.stringify(args) ? result : null) ?? "null");
    } catch { console.log("null"); }
}
"""
RS = """
use std::io::BufRead;
fn main() {
    for row in std::io::stdin().lock().lines() {
        let line = row.unwrap();
        let out = std::panic::catch_unwind(|| {
            CALL
        });
        println!("{}", out.unwrap_or(serde_json::Value::Null));
    }
}
"""
CALLS = {
    "calendar": """
        let (op,year,month,day) = serde_json::from_str(&line).unwrap();
        serde_json::json!(solution::calculate(op,year,month,day))
    """,
    "resolver": """
        let (size,roots,edges,preferred) = serde_json::from_str(&line).unwrap();
        serde_json::json!(solution::calculate(size,roots,edges,preferred))
    """,
    "search": """
        let (op,xs,lo,hi) = serde_json::from_str(&line).unwrap();
        serde_json::json!(solution::calculate(op,xs,lo,hi))
    """,
    "decision": """
        let (a,b,c,t) = serde_json::from_str(&line).unwrap();
        serde_json::json!(solution::calculate(a,b,c,t))
    """,
    "lru": """
        let (a,b,c,d,e,f) = serde_json::from_str(&line).unwrap();
        let s = solution::step(a,b,c,d,e,f);
        serde_json::json!({"values":s.values,"order":s.order,"reply":s.reply})
    """,
    "inventory": """
        let (a,b,c,d,e,f) = serde_json::from_str(&line).unwrap();
        let s = solution::step(a,b,c,d,e,f);
        serde_json::json!({"stock":s.stock,"left":s.left,"right":s.right,"accepted":s.accepted})
    """,
    "cache": """
        let (a,b,c,d,e,f) = serde_json::from_str(&line).unwrap();
        serde_json::json!(solution::step(a,b,c,d,e,f))
    """,
    "money": """
        let (a,b,c,d,e,f) = serde_json::from_str(&line).unwrap();
        serde_json::json!(solution::calculate(a,b,c,d,e,f))
    """,
    "sessions": """
        let (a,b,c,d) = serde_json::from_str(&line).unwrap();
        let s = solution::step(a,b,c,d);
        serde_json::json!({"server":s.server,"sessions":s.sessions,"accepted":s.accepted})
    """,
}


class Rejected(Exception):
    pass


def command(cwd, cmd, stdin="", timeout=60, axiom_check=False, input_names=()):
    try:
        result = subprocess.run(
            cmd,
            input=stdin,
            capture_output=True,
            text=True,
            cwd=cwd,
            timeout=timeout,
            env={
                k: os.environ[k]
                for k in ("PATH", "HOME", "TMPDIR", "CARGO_HOME", "RUSTUP_HOME")
                if k in os.environ
            },
        )
    except subprocess.TimeoutExpired:
        raise Rejected(f"{cmd[0]} timed out")
    if result.returncode:
        if axiom_check and result.stdout:
            raise Rejected(
                f"Verifier exited {result.returncode}. "
                + repair_feedback(
                    result.stdout, (cwd / cmd[2]).read_text(), input_names
                )
            )
        raise Rejected(
            (result.stderr + result.stdout)[:3000] or f"Exit {result.returncode}"
        )
    return result.stdout


def strict_success(data):
    if not isinstance(data, dict) or data.get("status") != "ok":
        return False
    proof = data.get("verification")
    manifest = data.get("verification_manifest")
    diagnostics = data.get("diagnostics")
    return (
        isinstance(proof, dict)
        and all(type(proof.get(k)) is int for k in ("failed", "unknown", "proved"))
        and proof["failed"] == proof["unknown"] == 0
        and proof["proved"] >= 0
        and isinstance(proof.get("solver"), str)
        and bool(proof["solver"].strip())
        and isinstance(diagnostics, list)
        and all(
            isinstance(d, dict) and d.get("severity") == "warning" for d in diagnostics
        )
        and isinstance(manifest, dict)
        and isinstance(manifest.get("not_checked"), list)
        and "smt_proofs_skipped" not in manifest["not_checked"]
        and isinstance(manifest.get("proved_statically"), list)
        and {"integer_overflow", "requires_ensures_contracts"}.issubset(
            manifest["proved_statically"]
        )
    )


def parameter_names(task):
    """Read only the benchmark's public declaration, never a hidden test."""
    params = interface(task).partition("pub fn ")[2].partition("(")[2].partition(")")[0]
    return re.findall(r"\b(\w+)\s*:", params)


def repair_feedback(stdout, source="", input_names=()):
    """Two complete error diagnostics. Drop warnings and the rest of the log."""
    try:
        data = json.loads(stdout)
    except ValueError:
        return stdout[:2000] or "Missing verifier output"
    if not isinstance(data, dict) or not isinstance(data.get("diagnostics"), list):
        return "Missing verifier diagnostics"
    lines = source.splitlines()
    kept = []
    for diag in data.get("diagnostics") or []:
        if not isinstance(diag, dict):
            return "Malformed verifier diagnostics"
        if diag.get("severity") == "warning":
            continue
        location = diag.get("location") or {}
        if not isinstance(location, dict):
            return "Malformed verifier location"
        item = {
            "id": diag.get("id"),
            "message": diag.get("message"),
            "line": location.get("line"),
            "expected_predicate": diag.get("expected_predicate"),
            "suggested_fix_kind": diag.get("suggested_fix_kind"),
        }
        line = item["line"]
        if type(line) is int and 1 <= line <= len(lines):
            item["source"] = lines[line - 1].strip()[:240]
        if diag.get("solver_counterexample") is not None:
            model = diag["solver_counterexample"]
            if isinstance(model, dict):
                # Stable sorting preserves the default ordering for all other keys.
                bindings = sorted(
                    model.items(), key=lambda pair: pair[0] not in input_names
                )
                item["solver_counterexample"] = {
                    k: str(v)[:120] if isinstance(v, str) else v
                    for k, v in bindings[:8]
                }
                if len(model) > 8:
                    item["omitted_bindings"] = len(model) - 8
        kept.append(item)
        if len(kept) == 2:
            break
    return json.dumps({"status": data.get("status"), "diagnostics": kept})


def build(cwd, task, lang, source, input_feedback=False):
    filename = "solution." + LANGUAGES[lang]
    (cwd / filename).write_text(source)
    fn = "step" if task in ("sessions", "cache", "inventory", "lru") else "calculate"
    if lang == "python":
        (cwd / "driver.py").write_text(PY.replace("FUNCTION", fn))
        return [sys.executable, "-B", "-S", "driver.py"]
    if lang == "typescript":
        command(
            cwd,
            ["tsc", "--strict", "--target", "ES2020", "--module", "commonjs", filename],
        )
        (cwd / "driver.cjs").write_text(JS.replace("FUNCTION", fn))
        return ["node", "driver.cjs"]
    if lang == "axiom":
        names = parameter_names(task) if input_feedback else ()
        raw = command(
            cwd,
            [AX, "check", filename, STRICT, "--format=json"],
            axiom_check=True,
            input_names=names,
        )
        feedback = repair_feedback(raw, source, names)
        try:
            check = json.loads(raw)
        except ValueError:
            raise Rejected(feedback) from None
        if not strict_success(check):
            raise Rejected("Strict verification incomplete. " + feedback)
        command(
            cwd,
            [AX, "build", filename, STRICT, "--target=rust-lib", "--out-dir", "lib"],
        )
        dep = 'solution = { path = "lib" }'
    else:
        dep = '[lib]\nname="solution"\npath="solution.rs"'
    (cwd / "Cargo.toml").write_text(
        '[package]\nname="driver"\nversion="0.1.0"\nedition="2021"\n'
        '[workspace]\nexclude=["lib"]\n[dependencies]\nserde_json="1"\n' + dep + "\n"
    )
    (cwd / "src").mkdir()
    (cwd / "src/main.rs").write_text(RS.replace("CALL", CALLS[task]))
    command(cwd, ["cargo", "build", "--offline", "--quiet"])
    return ["./target/debug/driver"]


def compare(rows, output):
    lines = output.splitlines()
    if len(lines) != len(rows):
        raise Rejected("Incorrect number of outputs")
    errors = []
    for (group, row, expected), line in zip(rows, lines):
        try:
            actual = json.loads(line)
        except ValueError:
            actual = None
        if json.dumps(expected, sort_keys=True) != json.dumps(actual, sort_keys=True):
            errors.append(dict(group=group, args=row, expected=expected, actual=actual))
    return errors


def evaluate(folder, task, lang, stage, activity_check=False, input_feedback=False):
    source = (folder / ("solution." + LANGUAGES[lang])).read_text()
    rows = cases(task, stage)
    public = [r for r in rows if r[0] == "public"]
    hidden = [r for r in rows if r[0] != "public"]
    start = time.monotonic()
    report = dict(
        correct=False,
        public_feedback="",
        lines=len(source.splitlines()),
        bytes=len(source.encode()),
        total=len(hidden),
    )
    with tempfile.TemporaryDirectory() as tmp:
        cwd = Path(tmp)
        try:
            cmd = build(cwd, task, lang, source, input_feedback=input_feedback)

            def run(batch):
                data = "".join(json.dumps(row) + "\n" for _, row, _ in batch)
                return compare(batch, command(cwd, cmd, data, timeout=15))

            failed = run(public)
            if activity_check and task == "sessions" and stage == 3 and not failed:
                failed = run(list(activity_examples()))
                report["activity_failures"] = len(failed)
            if failed and failed[0]["group"] == "activity":
                report["public_feedback"] = (
                    "Opening or closing one activity must preserve the other. "
                    "From status 2 add 1 if terminal is open and 2 if preview is open. "
                    "Repeated opens or closes are rejected with unchanged state. "
                    "Update the implementation and make sure its contract agrees. Public counterexamples: "
                    + json.dumps(failed[:2])[:2000]
                )
            elif failed:
                report["public_feedback"] = json.dumps(failed[:2])[:2000]
        except Rejected as exc:
            report.update(public_feedback=str(exc), status="build_or_public_error")
        else:
            report["public_seconds"] = time.monotonic() - start
            try:
                errors = run(hidden)
                report.update(
                    status="scored",
                    correct=not failed and not errors,
                    passed=len(hidden) - len(errors),
                    first_failure=next(iter(errors), None),
                    failures_by_stage={
                        str(i): sum(e["group"] == str(i) for e in errors)
                        for i in range(1, stage + 1)
                    },
                )
            except Rejected as exc:
                report.update(status="hidden_runtime_error", error=str(exc))
    report.setdefault("public_seconds", time.monotonic() - start)
    return report
