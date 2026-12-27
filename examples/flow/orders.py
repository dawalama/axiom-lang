"""Run fixed verification experiments and replay a proposed order in isolation."""

import hashlib
import json
from pathlib import Path
import subprocess
import tempfile

from engine import BUILD, HERE, natural, require
from verification import compiler

ROOT = HERE.parent / "orders"
OUT = BUILD / "order"
ACTIONS = ("Reserve", "Capture", "Ship", "Refund", "Cancel")


def evidence(sources, variant):
    with tempfile.TemporaryDirectory() as directory:
        source = Path(directory) / "order.ax"
        source.write_bytes(sources["order.ax"])
        ledger = sources["ledger.ax"].decode()
        guard = "if (amount > captured - used)"
        require(ledger.count(guard) == 1, "Refund guard changed")
        broken = variant == "strict"
        if broken:
            ledger = ledger.replace(guard, guard.replace(">", ">="))
        source.with_name("ledger.ax").write_text(ledger)
        check = compiler(
            "check", source, "--profile=verified-release", expected=int(broken)
        )
        proof = check.get("verification", {})
        errors = check.get("diagnostics")
        require(
            proof.get("unknown") == 0
            and proof.get("proved", 0) > 0
            and proof.get("failed") == int(broken),
            "Missing order proof",
        )
        if not broken:
            require(check.get("status") == "ok" and errors == [], "Order check failed")
            return dict(status="verified", proved=proof["proved"])
        require(
            check.get("status") == "error"
            and isinstance(errors, list)
            and len(errors) == 1
            and errors[0].get("id") == "AX-PROOF-001"
            and errors[0]
            .get("expected_predicate", "")
            .startswith("(result > used) =="),
            "Unexpected order failure",
        )
        model = errors[0].get("solver_counterexample")
        fields = ("amount", "captured", "used", "revision", "expected")
        require(
            isinstance(model, dict)
            and all(
                type(model.get(k)) in (int, str) and str(model[k]).isdigit()
                for k in fields
            ),
            "Missing refund witness",
        )
        amount, captured, used, revision, expected = (int(model[k]) for k in fields)
        require(
            0 < amount == captured - used and revision == expected,
            "Unexpected refund witness",
        )
        return dict(
            status="rejected",
            diagnostic=errors[0]["id"],
            witness={k: str(model[k]) for k in fields},
        )


def run(request):
    total, events, variant = (request.get(k) for k in ("total", "events", "variant"))
    require(
        natural(total)
        and total > 0
        and isinstance(events, list)
        and len(events) <= 64
        and variant in ("original", "strict"),
        "Invalid order experiment",
    )
    args = [OUT / "target/debug/order", str(total)]
    for item in events:
        require(
            isinstance(item, dict)
            and set(item) == {"event", "amount", "expected"}
            and item["event"] in ACTIONS
            and natural(item["amount"])
            and natural(item["expected"])
            and (item["event"] == "Refund" or item["amount"] == 0),
            "Invalid order event",
        )
        args.extend([item["event"], str(item["amount"]), str(item["expected"])])
    sources = {n: (ROOT / n).read_bytes() for n in ("order.ax", "ledger.ax")}
    manifest = json.loads((OUT / "axiom.manifest.json").read_text())
    proof = manifest["verification"]
    require(
        manifest["profile"] == "verified-release"
        and proof["proved"] > 0
        and proof["failed"] == proof["unknown"] == 0
        and len(manifest["sources"]) == 2
        and {Path(s["path"]).name: s["sha256"] for s in manifest["sources"]}
        == {k: hashlib.sha256(v).hexdigest() for k, v in sources.items()},
        "Rebuild orders with run.sh",
    )
    report = evidence(sources, variant)
    try:
        result = subprocess.run(args, capture_output=True, text=True, timeout=5)
    except subprocess.TimeoutExpired as exc:
        raise ValueError("Order simulation timed out") from exc
    rows = result.stdout.splitlines()
    require(
        result.returncode == 0 and len(rows) == len(events) + 1,
        "Incomplete order history",
    )
    states = []
    for row in rows:
        phase, refunded, revision = row.split()
        states.append(dict(phase=phase, refunded=int(refunded), revision=int(revision)))
    return dict(states=states, proof=report)
