"""Compare proof and execution for a duplicate refund in Axiom Flow."""

import argparse
import json
from pathlib import Path
import subprocess
import tempfile

from native_replay import execute_native

ROOT = Path(__file__).resolve().parents[2]
RULES = {
    "wrong": ("current", "current"),
    "partial": ("original or result == current", "original"),
    "exact": ("original", "original"),
}

CALLER = """
pub fn retry_once(total: U64, amount: U64) -> Order
    requires (amount > 0 and amount <= total and amount <= total - amount)
    ensures (result.refunded == amount and result.revision == 4)
{
    let held = update(open_order(total), Event::Reserve, 0, 0);
    let paid = update(held, Event::Capture, 0, 1);
    let sent = update(paid, Event::Ship, 0, 2);
    let first = update(sent, Event::Refund, amount, sent.revision);
    let expected = retry_revision(sent.revision, first.revision);
    return update(first, Event::Refund, amount, expected);
}
"""

# Run the verified components, never the rejected caller.
DRIVER = """
fn main() {
    let total: u64 = TOTAL;
    let amount: u64 = AMOUNT;
    let mut order = open_order_checked(total).unwrap();
    let mut original = 0;
    for (i, event) in [Event::Reserve, Event::Capture, Event::Ship, Event::Refund, Event::Refund]
        .into_iter().enumerate() {
        if i == 3 { original = order.revision; }
        let expected = if i == 4 { retry_revision(original, order.revision) } else { order.revision };
        order = update_checked(order, event, if i >= 3 { amount } else { 0 }, expected).unwrap();
        println!("{} {:?} {} {} {}", expected, order.phase, order.total, order.refunded, order.revision);
    }
}
"""


def proof(compiler, path, contracts):
    args = (
        ["audit", "--contracts", path]
        if contracts
        else ["check", path, "--profile=verified-release"]
    )
    proc = subprocess.run(
        [compiler, *args, "--format=json"], stdout=subprocess.PIPE, timeout=60
    )
    report = json.loads(proc.stdout)
    stats = report["verification"]
    if contracts and report["audit"]["mode"] != "contracts":
        raise ValueError("Missing contract audit")
    if (
        any(type(stats[k]) is not int for k in ("proved", "failed", "unknown"))
        or stats["unknown"] != 0
        or stats["proved"] <= 0
    ):
        raise ValueError("Incomplete order proof")
    if (
        proc.returncode == 0
        and report["status"] == "ok"
        and stats["failed"] == 0
        and report["diagnostics"] == []
    ):
        return None
    if proc.returncode != 1 or report["status"] != "error" or stats["failed"] != 1:
        raise ValueError("Unexpected verification result")
    (diag,) = report["diagnostics"]
    predicate = diag["expected_predicate"]
    line = diag["location"]["line"]
    if (
        diag["id"] != "AX-PROOF-001"
        or predicate not in ("result.refunded == amount", "result.revision == 4")
        or Path(diag["location"]["file"]) != path
        or line
        != path.read_text().split("    ensures (result.refunded")[0].count("\n") + 1
    ):
        raise ValueError("Failure outside the retry guarantee")
    model = diag["counterexample_inputs"]
    total, amount = model["total"], model["amount"]
    if (
        type(total) is not int
        or type(amount) is not int
        or not 0 < 2 * amount <= total < 2**64
    ):
        raise ValueError("Invalid retry witness")
    return dict(total=total, amount=amount, predicate=predicate)


def compare(total, amount, output):
    trace = []
    difference = None
    for index, (phase, row) in enumerate(
        zip(
            ("Reserved", "Paid", "Shipped", "Shipped", "Shipped"),
            output.splitlines(),
            strict=True,
        ),
        1,
    ):
        expected, actual_phase, actual_total, refunded, revision = row.split()
        actual = dict(
            phase=actual_phase,
            total=int(actual_total),
            refunded=int(refunded),
            revision=int(revision),
        )
        if actual_phase not in (
            "Open",
            "Reserved",
            "Paid",
            "Shipped",
            "Cancelled",
        ) or not all(
            0 <= v < 2**64
            for v in (int(expected), int(actual_total), int(refunded), int(revision))
        ):
            raise ValueError("Invalid order trace")
        wanted = dict(
            phase=phase,
            total=total,
            refunded=amount if index >= 4 else 0,
            revision=min(index, 4),
        )
        trace.append(dict(expected_revision=int(expected), state=actual))
        if actual != wanted and difference is None:
            difference = dict(index=index, expected=wanted, actual=actual)
    return dict(trace=trace, first_difference=difference)


def run(variant, compiler):
    rule, body = RULES[variant]
    source = f"""import "order.ax";

pub fn retry_revision(original: U64, current: U64) -> U64
    ensures (result == {rule})
{{
    return {body};
}}
"""
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        for name in ("order.ax", "ledger.ax"):
            (root / name).write_bytes((ROOT / "examples/orders" / name).read_bytes())
        candidate, caller = root / "policy.ax", root / "caller.ax"
        candidate.write_text(source)
        caller.write_text(source + CALLER)
        regular = proof(compiler, caller, False)
        contracts = proof(compiler, caller, True)
        witness = contracts or regular
        # A verified control has no solver witness. Exercise the smallest duplicate.
        total, amount = (witness["total"], witness["amount"]) if witness else (2, 1)
        driver = DRIVER.replace("TOTAL", str(total)).replace("AMOUNT", str(amount))
        output = execute_native(
            compiler,
            candidate,
            source,
            "open_order_checked, update_checked, Event, retry_revision",
            driver,
        )
        result = compare(total, amount, output)
        return dict(
            variant=variant,
            replay_source="contracts" if contracts else "check" if regular else "fixed",
            check_failure=regular,
            contract_failure=contracts,
            inputs=dict(total=total, amount=amount),
            **result,
        )


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("variant", choices=RULES)
    parser.add_argument("--compiler", default=ROOT / "target/debug/axiomc")
    args = parser.parse_args()
    try:
        report = run(args.variant, args.compiler)
    except (
        OSError,
        subprocess.SubprocessError,
        ValueError,
        KeyError,
        TypeError,
    ) as exc:
        parser.exit(2, f"Cannot replay order: {exc}\n")
    print(json.dumps(report, indent=2))
    if (
        report["check_failure"]
        or report["contract_failure"]
        or report["first_difference"]
    ):
        raise SystemExit(1)
