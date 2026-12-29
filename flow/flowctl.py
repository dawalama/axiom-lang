"""Local CLI and deterministic failure rehearsal for Axiom Flow."""

import argparse
from contextlib import closing
import json
from pathlib import Path
import subprocess
import sys
import tempfile

from activities import LOCAL, checked_csv, table
from tableops import transform
from delivery import deliver
from runtime import BUILD, HERE, Runtime, encode, require


def receipt(db, job):
    """A separate destination transaction can commit before the worker replies."""
    payload = encode(
        {k: job[k] for k in ("data", "inputs", "destination", "payload") if k in job}
    )
    with db:
        db.execute(
            "CREATE TABLE IF NOT EXISTS deliveries(id TEXT PRIMARY KEY, payload TEXT)"
        )
        db.execute(
            "INSERT OR IGNORE INTO deliveries VALUES (?,?)", (job["key"], payload)
        )
        (stored,) = db.execute(
            "SELECT payload FROM deliveries WHERE id=?", (job["key"],)
        ).fetchone()
        require(stored == payload, "Request key reused for a different payload")
    return {"receipt": job["key"]}


def work(runtime, key):
    """Drain the built-in local activities. Unknown activities stay available."""
    handlers = {
        **LOCAL,
        "csv": lambda job: checked_csv(runtime, job),
        **{
            kind: lambda j: transform(runtime, j["activity"], j["payload"], table(j))
            for kind in ("filter", "summary")
        },
        "publish": lambda j: deliver(runtime.db, j),
        "contains_c": lambda j: "C" in j["data"]["classType"],
        "compose": lambda j: "Solar activity • " + j["data"]["classType"],
        "notify": lambda j: receipt(runtime.db, j),
        "plan": lambda j: j["data"]["proposal"],
        "simulate_tool": lambda j: {"simulation": j["inputs"]["proposal"]},
        "record_denial": lambda j: "Review declined",
        "archive": lambda j: j["inputs"],
    }
    while job := runtime.command(key, "claim", activity=handlers.keys()):
        try:
            output = handlers[job["activity"]](job)
        except (KeyError, TypeError, ValueError) as exc:
            runtime.command(key, "fail", job["node"], job["ticket"], str(exc))
            raise
        decision = runtime.command(key, "complete", job["node"], job["ticket"], output)
        require(decision == "Commit", "Activity lost its lease")
    return runtime.replay(key)[0]


def demo(db, decision="approve", flare="X2.1"):
    now = 0
    with closing(Runtime(db, lambda: now)) as r:
        key = r.start(
            json.loads((HERE / "bulletin.json").read_text()), {"classType": flare}
        )
        edit = r.preview(
            key,
            "publish",
            {"destination": "bulletins", "payload": {"priority": "high"}},
        )
        r.command(key, "edit", "publish", value=edit)
        job = r.command(key, "claim")
        draft = r.command(key, "claim")
        r.command(
            key, "complete", draft["node"], draft["ticket"], f"Solar activity • {flare}"
        )
        r.command(
            key, "complete", job["node"], job["ticket"], "C" in job["data"]["classType"]
        )
        if "C" not in flare:
            now = 4
            r.command(key, "signal", "review", value=decision)
        now = 9
        first = r.command(key, "claim")
        if first["node"] == "publish":
            # The receiver committed. The worker disappeared before acknowledging it.
            previous = receipt(r.db, first)
        else:
            result = (
                receipt(r.db, first)
                if first["node"] == "routine"
                else "Review declined"
            )
            r.command(key, "complete", first["node"], first["ticket"], result)

    now = 20
    with closing(Runtime(db, lambda: now)) as r:
        if first["node"] == "publish":
            denied = r.preview(key, "publish", {"destination": "other"})
            require(denied["decision"] == "Frozen", "Changed a claimed destination")
            new = r.command(key, "claim")
            require(new["key"] == first["key"], "Changed request key")
            require(
                r.command(key, "complete", "publish", first["ticket"], previous)
                == "Wait",
                "Late result accepted",
            )
            result = receipt(r.db, new)
            r.command(key, "complete", "publish", new["ticket"], result)
        archive = r.command(key, "claim")
        require(archive["node"] == "archive", "Missing join")
        r.command(key, "complete", "archive", archive["ticket"], archive["inputs"])
        require(r.replay(key)[0]["status"] == "done", "Incomplete demonstration")
    return key


def fault_example():
    """Check a fixed incorrect edit without installing or executing it."""
    source = (HERE / "leases.ax").read_text()
    original = "ticket != s.attempt"
    changed = "ticket > s.attempt or (ticket != s.attempt and s.attempt == limit)"
    guard = f"or {original} or"
    require(source.count(guard) == 1, "Lease guard changed")
    with tempfile.TemporaryDirectory() as tmp:
        bad = Path(tmp) / "fault.ax"
        bad.write_text(source.replace(guard, f"or {changed} or"))
        proc = subprocess.run(
            [
                BUILD.parents[1] / "debug/axiomc",
                "check",
                bad,
                "--profile=verified-release",
                "--format=json",
            ],
            capture_output=True,
            timeout=30,
        )
    report = json.loads(proc.stdout)
    proof = report["verification"]
    require(
        proc.returncode == 1
        and report["status"] == "error"
        and proof["failed"] > 0
        and proof["unknown"] == 0,
        "Expected a rejected guard",
    )
    errors = report["diagnostics"]
    require(all(d["id"] == "AX-PROOF-001" for d in errors), "Unexpected diagnostic")
    (diag,) = (d for d in errors if "Decision::Commit" in d["expected_predicate"])
    model = diag["counterexample_inputs"]
    lease = model["s"]
    require(
        model["success"] is True
        and lease["active"] is True
        and lease["closed"] is False
        and model["now"] < lease["deadline"]
        and 0 < model["ticket"] < lease["attempt"] < model["limit"],
        "Invalid stale ticket witness",
    )
    return dict(original=original, changed=changed, inputs=model, diagnostic=diag["id"])


def redirect_history(runtime, key):
    def probe(run, position):
        if run["status"] != "open":
            return "Closed"
        return runtime.preview_at(run, position, "publish", {"destination": "other"})[
            "decision"
        ]

    return runtime.replay(key, probe=probe)


def render(run, events, standalone=True, sample=None):
    data = encode(
        dict(
            id=run["id"],
            nodes=run["graph"],
            events=events,
            data=run["data"],
            sample=sample,
        )
    )
    template = (HERE / "inspect.html").read_text()
    if standalone:
        template = template.replace(
            '<script src="/durable.js"></script>',
            "<script>" + (HERE / "inspect.js").read_text() + "</script>",
        )
    return template.replace("__HISTORY__", data.replace("<", "\\u003c"))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--db", default=BUILD.parent / "durable.db")
    commands = parser.add_subparsers(dest="op", required=True)
    commands.add_parser("demo")
    commands.add_parser("sample").add_argument("--offline", action="store_true")
    plan = commands.add_parser("preview")
    plan.add_argument("run")
    plan.add_argument("node")
    plan.add_argument("patch", type=json.loads)
    edit = commands.add_parser("apply")
    edit.add_argument("run")
    edit.add_argument("preview", type=Path)
    start = commands.add_parser("start")
    start.add_argument("graph", type=Path)
    start.add_argument("data", type=json.loads)
    for name in [
        "work",
        "claim",
        "complete",
        "fail",
        "signal",
        "cancel",
        "show",
        "view",
    ]:
        cmd = commands.add_parser(name)
        cmd.add_argument("run")
        if name == "claim":
            cmd.add_argument("--activity")
        if name in ("complete", "fail", "signal"):
            cmd.add_argument("node")
            if name != "signal":
                cmd.add_argument("ticket", type=int)
            cmd.add_argument("value", type=json.loads)
    args = parser.parse_args()
    if args.op == "sample":
        with tempfile.TemporaryDirectory() as folder:
            db = Path(folder) / "sample.db"
            key = demo(db)
            with closing(Runtime(db)) as r:
                (count,) = r.db.execute("SELECT count(*) FROM deliveries").fetchone()
                require(count == 1, "Expected one delivery")
                print(
                    render(
                        *redirect_history(r, key),
                        standalone=args.offline,
                        sample=fault_example(),
                    )
                )
        return
    if args.op == "demo":
        print(demo(args.db))
        return
    with closing(Runtime(args.db)) as runtime:
        if args.op == "start":
            print(runtime.start(json.loads(args.graph.read_text()), args.data))
        elif args.op == "preview":
            result = runtime.preview(args.run, args.node, args.patch)
            print(json.dumps(result, indent=2))
            if result["decision"] != "Allow":
                sys.exit(1)
        elif args.op == "apply":
            preview = json.loads(args.preview.read_text())
            print(
                runtime.command(
                    args.run, "edit", preview["proposal"]["node"], value=preview
                )
            )
        elif args.op == "work":
            run = work(runtime, args.run)
            print(encode(run))
            if run["status"] in ("failed", "cancelled"):
                sys.exit(1)
        elif args.op in ("show", "view"):
            run, events = runtime.replay(args.run)
            print(
                render(run, events)
                if args.op == "view"
                else encode(dict(run=run, events=events))
            )
        else:
            result = runtime.command(
                args.run,
                args.op,
                **{k: v for k, v in vars(args).items() if k not in ("db", "run", "op")},
            )
            print(encode(result))
            if result == "Wait":
                sys.exit(1)


if __name__ == "__main__":
    try:
        main()
    except (ValueError, KeyError, TypeError, OSError) as exc:
        sys.exit(f"Flow: {exc}")
