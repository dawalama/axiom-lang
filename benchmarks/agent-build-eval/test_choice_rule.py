"""Check selection guarantees across a function boundary."""

import json
from pathlib import Path
import subprocess
import tempfile
import unittest

from choice_rule import choice_rule
from grade import AX, STRICT, strict_success
from index_probe import _ast, _binding, _require_copy, index_probe

# Zero cost is legal. The caller must preserve both the route and its price.
ROUTES = """fn select(cost: List[U64], capacity: List[U64], amount: U64) -> U64
    requires (list_len(cost) == list_len(capacity))
    ensures (result <= list_len(cost))
{
    let chosen: U64 = 0;
    let i: U64 = 0;
    while (i < list_len(cost))
        invariant (chosen <= i and i <= list_len(cost))
        decreases (list_len(cost) - i)
    {
        if (capacity[i] >= amount and (chosen == 0 or cost[i] < cost[chosen - 1])) {
            chosen = i + 1;
        }
        i = i + 1;
    }
    return chosen;
}

struct Quote { route: U64, price: U64 }

pub fn quote(cost: List[U64], capacity: List[U64], amount: U64) -> Quote
    requires (list_len(cost) == list_len(capacity))
    ensures (result.route <= list_len(cost))
    ensures (result.price == if (result.route == 0) { 0 } else { cost[result.route - 1] })
{
    let slot = select(cost, capacity, amount);
    if (slot == 0) { return Quote { route: 0, price: 0 }; }
    return Quote { route: slot, price: cost[slot - 1] };
}
"""


def cheapest(count, winner):
    def eligible(i):
        return f"amount <= capacity[{i}]"

    def preferred(i, j):
        return f"cost[{i}] < cost[{j}] or (cost[{i}] == cost[{j}] and {i} <= {j})"

    return choice_rule(count, winner, eligible, preferred)


def proof(source):
    return index_probe(
        source,
        "select",
        allow_preconditions=True,
        invariant=cheapest("i", "chosen"),
        ensures=cheapest("list_len(cost)", "result"),
        caller="quote",
        caller_ensures=cheapest("list_len(cost)", "result.route"),
    )


class ChoiceProof(unittest.TestCase):
    def test_selector_and_caller_must_both_preserve_the_policy(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp) / "base.ax"
            file = Path(tmp) / "checked.ax"
            base.write_text(ROUTES)

            def report(*args, code=0):
                p = subprocess.run(
                    [AX, *args, "--format=json"],
                    text=True,
                    capture_output=True,
                    timeout=60,
                )
                self.assertEqual(p.returncode, code, p.stderr + p.stdout)
                return json.loads(p.stdout)

            for name, source, failure in [
                ("baseline", ROUTES, None),
                ("proof", proof(ROUTES), None),
                (
                    "late tie",
                    proof(ROUTES.replace("cost[i] < cost", "cost[i] <= cost")),
                    "AX-PROOF-008",
                ),
                (
                    "capacity boundary",
                    proof(ROUTES.replace("capacity[i] >=", "capacity[i] >")),
                    "AX-PROOF-008",
                ),
                (
                    "drop winner",
                    proof(ROUTES.replace("if (slot == 0)", "if (slot >= 0)")),
                    "AX-PROOF-001",
                ),
                (
                    "unlinked",
                    proof(ROUTES).replace(
                        "probe_select(cost, capacity, amount, probe)",
                        "select(cost, capacity, amount)",
                    ),
                    "AX-PROOF-001",
                ),
            ]:
                with self.subTest(case=name):
                    file.write_text(source)
                    diff = report("diff", base, file)
                    self.assertTrue(diff["comparison_complete"])
                    self.assertFalse(diff["spec_approval_required"])
                    for args in (
                        ("check", file, STRICT),
                        ("audit", "--contracts", file),
                    ):
                        j = report(*args, code=int(bool(failure)))
                        if failure:
                            self.assertEqual(j["verification"]["unknown"], 0)
                            self.assertIn(failure, [d["id"] for d in j["diagnostics"]])
                        else:
                            self.assertTrue(strict_success(j))
                    audit = report(
                        "audit", "--mutations", file, STRICT, code=int(bool(failure))
                    )
                    if not failure:
                        self.assertEqual(
                            audit["mutants_skipped"] + audit["mutants_inconclusive"], 0
                        )
                        for mutant in audit["surviving_mutants"]:
                            self.assertFalse(mutant["function"].startswith("probe_"))

    def test_forwarding_cannot_change_inputs_or_choose_the_challenger(self):
        items = _ast(proof(ROUTES).encode())["items"]
        original, copy = items[2], items[-1]
        _require_copy(original, copy, "select")
        args = _binding(copy, "probe_select")["args"]
        args[0], args[1] = args[1], args[0]
        with self.assertRaisesRegex(ValueError, "changed the implementation"):
            _require_copy(original, copy, "select")
        args[0], args[1] = args[1], args[0]
        args[-1] = args[-2]
        with self.assertRaisesRegex(ValueError, "unchanged probe"):
            _require_copy(original, copy, "select")

    def test_caller_requires_one_direct_binding(self):
        line = "let slot = select(cost, capacity, amount);"
        for replacement in (
            "let slot: U64 = 0;",
            line + " let other = select(cost, capacity, amount);",
        ):
            with self.assertRaisesRegex(ValueError, "one direct selector"):
                proof(ROUTES.replace(line, replacement))
