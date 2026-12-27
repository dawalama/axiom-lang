"""Fixed, isolated release experiments. No editor source is accepted over HTTP."""

from contextlib import closing
import json
from pathlib import Path
import subprocess
import tempfile

from engine import BUILD, HERE, Engine, TEMPLATES, TERMINAL, require
import replay

COMPILER = BUILD.parent / "debug/axiomc"
RULE = "granted and event == Step::Retry"
LEAK = "granted and (event == Step::Retry or event == Step::Done)"
MODES = ("original", "bug", "weakened", "restored")


def compiler(*args, expected=0):
    try:
        proc = subprocess.run(
            [COMPILER, *args, "--format=json"], capture_output=True, timeout=20
        )
        require(
            proc.returncode == expected,
            "Unexpected compiler exit. Check the Flow build.",
        )
        result = json.loads(proc.stdout)
        require(isinstance(result, dict), "Invalid compiler response")
        return result
    except (subprocess.TimeoutExpired, OSError, json.JSONDecodeError) as exc:
        raise ValueError(
            "Compiler unavailable or incomplete. Rebuild with run.sh."
        ) from exc


def verify(mode):
    source = HERE / "flow.ax"
    text = source.read_text()
    require(
        text.count("approved: " + RULE + ",") == 1 and text.count(RULE) == 2,
        "Scheduler fixture differs",
    )
    with tempfile.TemporaryDirectory() as directory:
        candidate = Path(directory) / "flow.ax"
        changed = text.replace("approved: " + RULE + ",", "approved: " + LEAK + ",")
        if mode == "weakened":
            changed = changed.replace(RULE, LEAK)
        if mode in ("original", "restored"):
            changed = text
        candidate.write_text(changed)
        report = compiler(
            "check",
            candidate,
            "--profile=verified-release",
            expected=int(mode == "bug"),
        )
        proof = report.get("verification", {})
        require(
            proof.get("unknown") == 0 and proof.get("proved", 0) > 0, "Incomplete proof"
        )
        witness = None
        if mode == "bug":
            errors = report.get("diagnostics", [])
            require(
                report.get("status") == "error"
                and proof.get("failed") == 1
                and len(errors) == 1
                and errors[0].get("id") == "AX-PROOF-001"
                and errors[0].get("expected_predicate")
                == f"result.approved == ({RULE})",
                "Expected approval counterexample was not found",
            )
            witness = errors[0].get("solver_counterexample")
            require(
                isinstance(witness, dict)
                and witness.get("granted") is True
                and witness.get("event") == "Step::Done"
                and witness.get("Cursor.approved") is True,
                "Unexpected counterexample",
            )
        else:
            require(
                report.get("status") == "ok"
                and proof.get("failed") == 0
                and report.get("diagnostics") == [],
                "Proof failed",
            )
        diff = compiler("diff", source, candidate, expected=int(mode == "weakened"))
        broken = diff.get("contracts_broken")
        require(
            diff.get("comparison_complete") is True
            and diff.get("spec_approval_required") is (mode == "weakened")
            and diff.get("contracts_checked", 0) > 0
            and isinstance(broken, list)
            and len(broken) == int(mode == "weakened")
            and diff.get("contracts_preserved")
            == diff["contracts_checked"] - len(broken),
            "Incomplete contract comparison",
        )
        if broken:
            require(
                broken[0].get("id") == "AX-COMPAT-005"
                and "schedule" in broken[0].get("message", ""),
                "Unexpected contract change",
            )
        downstream = None
        if mode != "bug":
            caller = candidate.with_name("release.ax")
            caller.write_bytes((HERE / "release.ax").read_bytes())
            check = compiler(
                "check",
                caller,
                "--profile=verified-release",
                expected=int(bool(broken)),
            )
            downstream = check.get("verification", {})
            require(
                downstream.get("unknown") == 0 and downstream.get("proved", 0) > 0,
                "Incomplete release proof",
            )
            if broken:
                diagnostics = check.get("diagnostics", [])
                require(
                    check.get("status") == "error"
                    and downstream.get("failed") == len(diagnostics)
                    and all(
                        d.get("id") == "AX-PROOF-001"
                        and d.get("location", {}).get("file") == str(caller)
                        for d in diagnostics
                    )
                    and any(
                        d.get("expected_predicate") == "not result.completed.approved"
                        for d in diagnostics
                    ),
                    "Expected the release guarantee to fail",
                )
            else:
                require(
                    check.get("status") == "ok"
                    and downstream.get("failed") == 0
                    and check.get("diagnostics") == [],
                    "Release check failed",
                )
        return dict(
            downstream=downstream,
            proved=proof["proved"],
            failed=proof["failed"],
            witness=witness,
            comparison=diff,
            rule=LEAK if broken else RULE,
            body=LEAK if mode in ("bug", "weakened") else RULE,
        )


class ReleasePreview(Engine):
    def __init__(self, witness):
        super().__init__(":memory:")
        self.witness = witness

    def schedule(self, state, event, last):
        cursor = super().schedule(state, event, last)
        # Simulate only the changed output of the failing expression. Never
        # install or execute an unverified binary in the active studio.
        witness = self.witness
        if (
            witness
            and state["approved"] == witness["granted"]
            and "Step::" + event == witness["event"]
        ):
            cursor["approved"] = witness["Cursor.approved"]
        return cursor


def path(engine, choice):
    template = TEMPLATES["release"]
    data = dict(template["input"], amount=40, failures=1)
    s = engine.start("release", data, template["nodes"])
    events = []
    for _ in range(32):
        node = s["nodes"][s["index"]]["id"]
        command = "advance"
        if s["status"] == "Waiting":
            if node == "ship" and choice == "pause":
                break
            command = "reject" if choice == "reject-" + node else "approve"
        elif choice == "cancel" and s["status"] == "Retry" and node == "stage":
            command = "cancel"
        before = s["approved"]
        s = engine.advance(s["id"], s["revision"], command)
        if node in ("stage", "ship"):
            events.append(dict(s["events"][-1], before=before, after=s["approved"]))
        if s["status"] in TERMINAL:
            break
    else:
        raise ValueError("Release did not terminate or pause")
    return s, dict(
        status=s["status"],
        balance=s["remaining"],
        events=events,
        receipts=[item["action"] for item in s["outbox"]],
    )


def run(mode):
    require(mode in MODES, "Unknown verification experiment")
    proof = verify(mode)
    leak = mode in ("bug", "weakened")
    if mode == "weakened":
        # Use the same implementation witness, checked against the original rule.
        proof["witness"] = verify("bug")["witness"]
    with closing(ReleasePreview(proof["witness"])) as preview:
        require(
            preview.version == proof["comparison"]["old_sha256"],
            "Flow changed during verification",
        )
        record, trace = path(preview, "pause")
        comparison = replay.check(record)
        require(
            (
                comparison["status"] == "mismatch"
                and comparison.get("field") == "event"
                and comparison["recorded"]["node"] == "ship"
                and comparison["replayed"]["status"] == "Waiting"
                and trace["receipts"] == ["stage", "ship"]
            )
            if leak
            else (
                comparison["status"] == "matched"
                and trace["status"] == "Waiting"
                and trace["receipts"] == ["stage"]
            ),
            "Unexpected replay result",
        )
        paths = {}
        choices = ["reject-stage", "cancel", "approve"]
        if not leak:
            choices.append("reject-ship")
        for name in choices:
            alternative, outcome = path(preview, name)
            evidence = replay.check(alternative)
            require(
                evidence["status"] == "mismatch"
                and evidence.get("field") == "event"
                and evidence["recorded"]["node"] == "ship"
                and evidence["replayed"]["status"] == "Waiting"
                if leak and name == "approve"
                else evidence["status"] == "matched",
                "Unexpected replay for " + name,
            )
            paths[name] = dict(outcome, replay=evidence)
    return dict(mode=mode, proof=proof, trace=trace, paths=paths, replay=comparison)
