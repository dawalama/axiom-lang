import json
import subprocess
import tempfile
import unittest
from collections import Counter
from pathlib import Path

from grade import AX, STRICT, strict_success
from index_probe import _ast, _require_copy, index_probe
from reservation_task import cases, oracle, winner_rule


def reference(stock, demand, expiry, now, cancel):
    best = winner = 0
    if stock and len(expiry) in (0, len(demand)):
        for i, amount in enumerate(demand):
            if i + 1 == cancel or (expiry and 0 < expiry[i] <= now):
                continue
            if amount > best:
                winner, best = i + 1, amount
    return {"slot": winner, "qty": min(best, stock)}


class Reservation(unittest.TestCase):
    def test_streaming_reference(self):
        counts = Counter()
        for stage, args, expected in cases():
            counts[stage] += 1
            self.assertEqual(reference(*args), expected, args)
        self.assertEqual(counts, {1: 1766, 2: 22203})

    def test_decisive_examples(self):
        for args, slot, qty in [
            ((3, [4, 8, 8], [], 0, 0), 2, 3),
            ((4, [9, 7, 7], [4, 0, 5], 4, 2), 3, 4),
            ((2, [1, 1], [0, 0], 2, 0), 1, 1),
            ((3, [5, 4], [2, 0], 2, 3), 2, 3),
            ((2, [1, 2], [0], 0, 0), 0, 0),
            ((1, [1], [0], 0, 1), 0, 0),
        ]:
            self.assertEqual(oracle(*args), {"slot": slot, "qty": qty}, args)


# A selector with a deliberately narrow promise. The independent rule
# checks that a legal index also names the correct winner.
SELECT = """pub fn select(demand: List[U64], expiry: List[U64], now: U64, cancel: U64) -> U64
    requires (list_len(expiry) == 0 or list_len(expiry) == list_len(demand))
    ensures (result <= list_len(demand))
{
    let i: U64 = 0;
    let chosen: U64 = 0;
    while (i < list_len(demand))
        invariant (i <= list_len(demand))
        invariant (chosen <= i)
        decreases (list_len(demand) - i)
    {
        if (i + 1 != cancel and (list_len(expiry) == 0 or expiry[i] == 0 or now < expiry[i])) {
            if (demand[i] > 0 and (chosen == 0 or demand[i] > demand[chosen - 1])) {
                chosen = i + 1;
            }
        }
        i = i + 1;
    }
    return chosen;
}
"""


class WinnerContract(unittest.TestCase):
    def report(self, *args, code=0):
        p = subprocess.run(
            [AX, *args, "--format=json"],
            capture_output=True,
            text=True,
            timeout=60,
        )
        self.assertEqual(p.returncode, code, p.stderr + p.stdout)
        return json.loads(p.stdout)

    def test_original_precondition_must_be_preserved(self):
        proof = index_probe(
            SELECT,
            "select",
            ensures=winner_rule("list_len(demand)", "result"),
            invariant=winner_rule("i", "chosen"),
            allow_preconditions=True,
        )
        original, copy = _ast(proof.encode())["items"]
        _require_copy(original, copy)
        copy["requires"].clear()
        with self.assertRaisesRegex(ValueError, "changed the implementation"):
            _require_copy(original, copy)

    def test_filtered_selection(self):
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder) / "selector.ax"
            proof = Path(folder) / "proof.ax"
            base.write_text(SELECT)
            for edit, replacement in [
                ("", ""),
                ("return chosen;", "return 0;"),
                ("now < expiry", "now <= expiry"),
                ("demand[i] > demand", "demand[i] >= demand"),
            ]:
                with self.subTest(edit=edit):
                    src = SELECT.replace(edit, replacement) if edit else SELECT
                    proof.write_text(
                        index_probe(
                            src,
                            "select",
                            ensures=winner_rule("list_len(demand)", "result"),
                            invariant=winner_rule("i", "chosen"),
                            allow_preconditions=True,
                        )
                    )

                    diff = self.report("diff", base, proof)
                    self.assertTrue(diff["comparison_complete"])
                    self.assertFalse(diff["spec_approval_required"])
                    for args in (
                        ("check", proof, STRICT),
                        ("audit", "--contracts", proof),
                    ):
                        j = self.report(*args, code=int(bool(edit)))
                        if edit:
                            self.assertEqual(j["verification"]["unknown"], 0)
                            self.assertTrue(
                                any(
                                    d["id"] in ("AX-PROOF-001", "AX-PROOF-008")
                                    for d in j["diagnostics"]
                                )
                            )
                        else:
                            self.assertTrue(strict_success(j))
                    j = self.report(
                        "audit", "--mutations", proof, STRICT, code=int(bool(edit))
                    )
                    if not edit:
                        self.assertEqual(
                            j["mutants_skipped"] + j["mutants_inconclusive"], 0
                        )
                        # The unmodified selector only promises an in-range
                        # slot. Mutations in the copy must meet the full rule.
                        self.assertTrue(
                            all(
                                m["function"] == "select"
                                for m in j["surviving_mutants"]
                            )
                        )
