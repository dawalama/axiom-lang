"""Run the published walkthroughs in a scratch directory after building axiom-cli."""

from html import unescape
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
from textwrap import dedent

ROOT = Path(__file__).resolve().parents[1]


def blocks(page):
    html = (ROOT / f"docs/{page}.html").read_text()
    for key, body in re.findall(r'<pre><code(?: id="([^"]+)")?>(.*?)</code></pre>', html, re.S):
        yield key, unescape(re.sub(r'</?mark>', '', body))


def run(command, expected=0):
    print(command.splitlines()[0], flush=True)
    result = subprocess.run(["bash", "-euo", "pipefail", "-c", command],
                            text=True, capture_output=True)
    if result.returncode != expected:
        raise RuntimeError(f"{command} exited {result.returncode}\n{result.stdout}\n{result.stderr}")
    return result.stdout


def require(condition, context):
    if not condition:
        raise ValueError(context)


def lab():
    index = (ROOT / "docs/index.html").read_text()
    sources = re.findall(r'<div class="pane-head">(\w+.ax)</div>\s*<pre><code>(.*?)</code>', index, re.S)
    require(len(sources) == 4, "missing lab example")
    for name, body in sources:
        Path(name).write_text(unescape(re.sub(r'</?mark>', '', body)))
    count = 0
    for _, code in blocks("index"):
        if not code.startswith("axiomc "):
            continue
        command, excerpt = code.split("\n\n")
        sample = json.loads(excerpt)
        fails = sample.get("status") == "error" or sample.get("spec_approval_required")
        actual = json.loads(run(command, 1 if fails else 0))
        for field in ["status", "comparison_complete", "spec_approval_required",
                      "contracts_checked", "contracts_preserved"]:
            if field in sample:
                require(actual[field] == sample[field], command)
        for field in ["diagnostics", "contracts_broken"]:
            for diag in sample.get(field, []):
                require(diag["id"] in [d["id"] for d in actual[field]], command)
        count += 1
    require(count == 6, "missing lab commands")


def ticket_review(agents):
    setup, test, check, diff = agents["legacy-code"].splitlines()
    run(setup)
    tests = json.loads(run(test))
    require(tests["status"] == "ok" and tests["passed"] == 2, tests)
    proof = json.loads(run(check))
    require(proof["status"] == "ok" and proof["verification"]["proved"] == 47, proof)
    comparison = json.loads(run(diff, 1))
    require(comparison["comparison_complete"] and comparison["spec_approval_required"]
            and any(d["id"] == "AX-COMPAT-005" for d in comparison["contracts_broken"]),
            comparison)
    approved, edited = map(json.loads, run(agents["ticket-test"], 1).splitlines())
    require(approved["status"] == "ok" and approved["passed"] == 3, approved)
    require(edited["failed"] == 1 and
            {"name": "missing_ticket", "status": "FAILED"} in edited["tests"], edited)


def checkout():
    app = dict(blocks("adopt"))
    result = run(app["checkout-code"])
    for expected in [app["checkout-output"], "Gift Card $25.00 | Card Charge $52.39",
                     "rejected at @boundary(json)", "rejected at rust-lib boundary"]:
        require(expected in result, result)


def walkthroughs():
    guide = dict(blocks("guide"))
    require(any(code.startswith("pub fn discount(") and
                Path("examples/discount.ax").read_text().startswith(code)
                for _, code in blocks("guide")), "discount source drift")
    home = dict(blocks("index"))
    agents = dict(blocks("agents"))
    ticket_review(agents)
    checkout()
    for code in [home["terminal-code"], guide["cli-code"]]:
        # Start from the local checkout and the compiler built by CI.
        output = run(code.split("cargo build --locked -p axiom-cli &&\n")[1])
        require("examples/discount.ax: ok" in output, output)
    for key, code in blocks("guide"):
        if '"window": "1h"' in code:
            Path("snapshot.json").write_text(code)
        if key == "bad-edit-code" or code.startswith("axiomc check target/overcharge"):
            report = json.loads(run(code, 1))
            require("AX-PROOF-001" in [d["id"] for d in report["diagnostics"]], report)
            require(report["replay_test"]["status"] == "generated", report)
        elif (key in {"gov-code", "runner-code", "rust-call", "compare-code", "test-code"}
              or code.startswith("./target/debug/axiomc ")):
            out = run(code)
            if key == "runner-code":
                require(json.loads(out.splitlines()[-1])["results"] == [4, 7], out)
            if key == "rust-call":
                require(out.strip() == "20% → 8000 cents\n21% → rejected", out)
    require("discount_checked" in Path("target/guide-wasm/index.d.ts").read_text(), "missing wrapper")
    require(json.loads(run(agents["edit-code"]))["status"] == "preview", "edit failed")
    setup, diff = agents["retry-code"].rsplit("\n", 1)
    run(setup)
    report = json.loads(run(diff, 1))
    ids = {d["id"] for d in report["contracts_broken"]}
    require(report["comparison_complete"] and report["spec_approval_required"]
            and {"AX-COMPAT-005", "AX-COMPAT-006"} <= ids, report)

    tests = json.loads(run(agents["retry-test"], 1))
    require({"name": "late_reply", "status": "FAILED"} in tests["tests"], tests)

    # Exercise git show against a local baseline, including a rejected PR.
    run("git init -q && git add examples/discount.ax && "
        "git -c user.name=Docs -c user.email=docs@example.org commit -qm baseline")
    gate = dedent(agents["gate-code"].split("  run: |\n")[1])
    os.environ["BASE_SHA"] = "HEAD"
    run(gate)
    # Missing proof data must not pass even if the command exits successfully.
    predicate = gate[gate.index("jq -se"):gate.index("axiomc test")]
    complete = json.loads(Path("target/review.json").read_text())
    for key in ["verification", "compatibility", "contracts", "mutations"]:
        Path("target/review.json").write_text(json.dumps({**complete, key: None}))
        run(predicate, 1)
    complete["compatibility"]["comparison_complete"] = False
    Path("target/review.json").write_text(json.dumps(complete))
    run(predicate, 1)
    Path("examples/discount.ax").write_text(Path("target/overcharge.ax").read_text())
    run(gate, 1)
    require(json.loads(Path("target/review.json").read_text())["status"] == "error", "bad review")


if __name__ == "__main__":
    with tempfile.TemporaryDirectory() as tmp:
        os.chdir(tmp)
        for name in ["benchmarks", "flow", "lib"]:
            Path(name).symlink_to(ROOT / name)
        Path("examples").mkdir()
        for path in (ROOT / "examples").iterdir():
            if path.name == "discount.ax":
                shutil.copyfile(path, "examples/discount.ax")
            else:
                (Path("examples") / path.name).symlink_to(path)
        Path("target").mkdir()
        Path("target/debug").symlink_to(ROOT / "target/debug")
        os.environ["PATH"] = f"{ROOT}/target/debug:{os.environ['PATH']}"
        lab()
        walkthroughs()
