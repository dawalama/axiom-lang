"""Run the frame generator through axiomc and exercise the compiled code."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path

from fold import fold
from grade import AX, STRICT, strict_success

# Ordered substitutions are noncommutative. Changing the current symbol
# affects which of the later rules match.
SUBSTITUTE = """pub fn substitute(symbol: U64, find: U64, replacement: U64) -> U64
    ensures (result == if (symbol == find) { replacement } else { symbol })
{
    if (symbol == find) { return replacement; }
    return symbol;
}
"""
APPLY = "pub fn apply(symbol: U64, events: List[U64]) -> U64\n"
TESTS = """
@test
fn ordered() -> Unit {
    let rules: List[U64] = list_new();
    assert(apply(1, rules) == 1);
    rules = list_push(rules, 1);
    assert(apply(1, rules) == 1);
    rules = list_push(rules, 2);
    assert(apply(1, rules) == 2);
    rules = list_push(rules, 2);
    assert(apply(1, rules) == 2);
    rules = list_push(rules, 9);
    assert(apply(1, rules) == 9);
    assert(apply(8, rules) == 8);
    return ();
}
"""


class FoldTests(unittest.TestCase):
    def test_invalid_configuration(self):
        for width in (False, 0, -1, 33, 1.5):
            with self.assertRaises(ValueError):
                fold("step", width, "U64", ["symbol"])
        for fields in ([], "x", ["x", "x"], ["n"], ["arg;"]):
            with self.assertRaises(ValueError):
                fold("step", 2, "U64", fields)
        with self.assertRaises(ValueError):
            fold("step()", 2, "U64", ["symbol"])

        with self.assertRaises(ValueError):
            fold("step", 1, "U64", ["symbol"], "acc >= symbol")

    def command(self, *args, code=0):
        p = subprocess.run(
            [AX, *args], cwd=self.folder, capture_output=True, text=True, timeout=90
        )
        self.assertEqual(p.returncode, code, p.stdout + p.stderr)
        if "--format=json" in args:
            return json.loads(p.stdout)

    def verify(self, step, program):
        (self.folder / "step.ax").write_text(step)
        (self.folder / "apply.ax").write_text(program)
        for file, base in (("step.ax", "step.ax"), ("apply.ax", "step.ax")):
            proof = self.command("check", file, STRICT, "--format=json")
            self.assertTrue(strict_success(proof))
            diff = self.command("diff", base, file, "--format=json")
            self.assertTrue(diff["comparison_complete"])
            self.assertFalse(diff["spec_approval_required"])
            audit = self.command("audit", "--mutations", file, STRICT, "--format=json")
            self.assertEqual(audit["mutants_inconclusive"], 0)
            self.assertEqual(audit["mutants_skipped"], 0)
            self.assertGreater(audit["mutants_total"], 0)
            self.command("audit", "--contracts", file)
            # Equivalent boundary edits remain at the exit assertion and
            # the equal extrema. Test concrete faulty implementations below.
            self.assertEqual(
                audit["mutants_killed"] + audit["mutants_survived"],
                audit["mutants_total"],
            )
        self.command("test", "apply.ax", STRICT)

    def test_record_accumulator(self):
        step = """struct Bounds { low: U64, high: U64 }
pub fn extend(low: U64, high: U64, x: U64) -> Bounds
    ensures (result.low == if (x < low) { x } else { low })
    ensures (result.high == if (x > high) { x } else { high })
{
    return Bounds { low: if (x < low) { x } else { low }, high: if (x > high) { x } else { high } };
}
"""
        signature = """pub fn bounds(low: U64, high: U64, events: List[U64]) -> Bounds
    ensures (result.low <= low and result.high >= high)
"""
        body = fold(
            "extend",
            1,
            "Bounds",
            ["low", "high"],
            ["acc.low <= low and acc.high >= high"],
        )
        tests = """
@test
fn retain_extremes() -> Unit {
    let xs: List[U64] = list_new();
    xs = list_push(xs, 9);
    xs = list_push(xs, 1);
    xs = list_push(xs, 4);
    let span = bounds(3, 6, xs);
    assert(span.low == 1 and span.high == 9);
    return ();
}
"""
        with tempfile.TemporaryDirectory() as tmp:
            self.folder = Path(tmp)
            self.verify(step, step + signature + body + tests)

    def test_ordered_frames(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.folder = Path(tmp)
            program = (
                SUBSTITUTE + APPLY + fold("substitute", 2, "U64", ["symbol"]) + "\n"
            )
            self.verify(SUBSTITUTE, program + TESTS)
            for old, new in (
                ("n - i >= 2", "n - i > 2"),
                ("acc = substitute(acc,", "acc = substitute(symbol,"),
            ):
                with self.subTest(edit=new):
                    self.assertEqual(program.count(old), 1)
                    (self.folder / "broken.ax").write_text(
                        program.replace(old, new) + TESTS
                    )
                    failed = self.command(
                        "check", "broken.ax", STRICT, "--format=json", code=1
                    )
                    self.assertGreater(failed["verification"]["failed"], 0)
                    self.assertEqual(failed["verification"]["unknown"], 0)
                    diff = self.command(
                        "diff", "apply.ax", "broken.ax", "--format=json"
                    )
                    self.assertTrue(diff["comparison_complete"])
                    self.assertFalse(diff["spec_approval_required"])
                    self.command(
                        "audit",
                        "--mutations",
                        "broken.ax",
                        STRICT,
                        "--format=json",
                        code=1,
                    )
                    self.command("test", "broken.ax", STRICT, code=1)

            # An edit can bypass the exit assertion and still satisfy the
            # single-frame postcondition. The multi-frame test must catch it.
            early = program.replace(
                "i = i + 2;", "i = i + 2; if (i == 2) { return acc; }"
            )
            self.assertNotEqual(early, program)
            (self.folder / "early.ax").write_text(early + TESTS)
            diff = self.command("diff", "apply.ax", "early.ax", "--format=json")
            self.assertTrue(diff["comparison_complete"])
            self.assertFalse(diff["spec_approval_required"])
            self.command("check", "early.ax", STRICT)
            audit = self.command(
                "audit", "--mutations", "early.ax", STRICT, "--format=json"
            )
            self.assertEqual(audit["mutants_inconclusive"], 0)
            self.assertEqual(audit["mutants_skipped"], 0)
            self.command("test", "early.ax", STRICT, code=1)
