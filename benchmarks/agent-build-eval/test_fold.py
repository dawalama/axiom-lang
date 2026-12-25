"""Run the frame generator through axiomc and exercise the compiled code."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path

from fold import check_fold, fold, fold_from_ast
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
        if "--format=json" in args or args[0] == "ast":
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

    def test_prefixes_detect_early_exit(self):
        def step(state, pair):
            return pair[1] if state == pair[0] else state

        def first_only(state, data):
            return step(state, data[:2]) if len(data) >= 2 else state

        # The last substitution hides the wrong intermediate state.
        data = (1, 2, 2, 9, 9, 2)
        self.assertEqual(first_only(1, data), 2)
        self.assertEqual(
            check_fold(
                step, first_only, 1, data, width=2, valid=lambda x: type(x) is int
            ),
            4,
        )

    def test_shared_step_error_needs_independent_outcome(self):
        # Both functions ignore replacement by zero. A later substitution
        # can hide the error if we only check the final symbol.
        def step(symbol, frame):
            find, replacement = frame
            return replacement if symbol == find and replacement else symbol

        def restore(symbol, data):
            for i in range(0, len(data) - 1, 2):
                symbol = step(symbol, data[i : i + 2])
            return symbol

        def matches(before, frame, after):
            find, replacement = frame
            return after == (replacement if before == find else before)

        def check(data, **kwargs):
            return check_fold(
                step,
                restore,
                1,
                data,
                width=2,
                valid=lambda x: type(x) is int,
                **kwargs,
            )

        data = (1, 2, 2, 0, 0, 2)
        self.assertEqual(restore(1, data), 2)
        self.assertIsNone(check(data))
        self.assertEqual(check(data, outcome=matches), 4)
        self.assertIsNone(check((1, 2, 2, 9, 9), outcome=matches))
        for missing in (None, 1, "unknown"):
            with self.subTest(missing=missing):
                self.assertEqual(check(data, outcome=lambda *_: missing), 2)

    def test_history_rule_covers_worker_and_public_return(self):
        step = """pub fn write(old: U64, revision: U64, value: U64) -> U64
    ensures (result == value)
{
    return value;
}

fn latest(old: U64, events: List[U64], used: U64, state: U64) -> Bool =
    used <= list_len(events) and
    state == if (used == 0) { old } else { unwrap_some(list_get(events, used - 1)) };
"""
        tests = """
@test
fn partial_tail() -> Unit {
    let events: List[U64] = list_new();
    events = list_push(events, 1);
    events = list_push(events, 8);
    events = list_push(events, 2);
    events = list_push(events, 9);
    events = list_push(events, 3);
    assert(restore(0, events) == 9);
    return ();
}
"""
        with tempfile.TemporaryDirectory() as tmp:
            self.folder = Path(tmp)
            (self.folder / "step.ax").write_text(step)
            ast = self.command("ast", "step.ax")
            source = (
                step + fold_from_ast(ast, "write", "restore", history="latest") + tests
            )
            self.verify(step, source)
            for bad in ("missing", "write", "", "latest()"):
                with self.assertRaises(ValueError):
                    fold_from_ast(ast, "write", "restore", history=bad)
            predicate = ast["items"][1]
            for override in (
                {"ensures": []},
                {"requires": [1]},
                {"params": predicate["params"][::-1]},
            ):
                invalid = {"items": [ast["items"][0], dict(predicate, **override)]}
                with self.assertRaises(ValueError):
                    fold_from_ast(invalid, "write", "restore", history="latest")

            # Both edits count every slot correctly and pass the short example.
            for marker, stale in (
                (
                    "state: acc, consumed: i",
                    "state: if (i >= 100) { prior } else { acc }, consumed: i",
                ),
                (
                    "return acc.state;",
                    "if (list_len(events) >= 100) { return old; } return acc.state;",
                ),
            ):
                with self.subTest(edit=marker):
                    self.assertEqual(source.count(marker), 1)
                    (self.folder / "broken.ax").write_text(
                        source.replace(marker, stale)
                    )
                    for args in (
                        ("check", "broken.ax", STRICT),
                        ("audit", "--contracts", "broken.ax"),
                    ):
                        proof = self.command(*args, "--format=json", code=1)
                        self.assertEqual(proof["verification"]["unknown"], 0)
                        self.assertTrue(
                            any(
                                d["id"] == "AX-PROOF-001"
                                and "latest" in d["expected_predicate"]
                                for d in proof["diagnostics"]
                            )
                        )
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

    def test_derived_fold(self):
        with tempfile.TemporaryDirectory() as tmp:
            self.folder = Path(tmp)
            (self.folder / "step.ax").write_text(SUBSTITUTE)
            ast = self.command("ast", "step.ax")
            generated = fold_from_ast(ast, "substitute", "apply")
            program = SUBSTITUTE + generated + TESTS
            self.verify(SUBSTITUTE, program)
            for step_name, name in (("unknown", "apply"), ("substitute", "substitute")):
                with self.assertRaises(ValueError):
                    fold_from_ast(ast, step_name, name)
            fn = ast["items"][0]
            for override in (
                {"ensures": []},
                {"requires": [1]},
                {"params": fn["params"][:1]},
                {"is_test": True},
                {"params": [{"kind": "cap"}]},
            ):
                with self.assertRaises(ValueError):
                    fold_from_ast(
                        {"items": [dict(fn, **override)]}, "substitute", "apply"
                    )

            # Returning a partial cursor violates the private worker contract.
            marker = "i = i + 2;"
            self.assertEqual(program.count(marker), 1)
            early = program.replace(
                marker,
                marker
                + " if (i == 2) { return FoldApply { state: acc, consumed: i }; }",
            )
            (self.folder / "incomplete.ax").write_text(early)
            proof = self.command(
                "check", "incomplete.ax", STRICT, "--format=json", code=1
            )
            self.assertEqual(proof["verification"]["unknown"], 0)
            self.assertTrue(
                any(
                    d["id"] == "AX-PROOF-001" and "consumed" in d["expected_predicate"]
                    for d in proof["diagnostics"]
                )
            )
            diff = self.command("diff", "apply.ax", "incomplete.ax", "--format=json")
            self.assertTrue(diff["comparison_complete"])
            self.assertFalse(diff["spec_approval_required"])
            self.command(
                "audit", "--mutations", "incomplete.ax", STRICT, "--format=json", code=1
            )
            self.command("test", "incomplete.ax", STRICT, code=1)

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
            ast = self.command("ast", "step.ax")
            self.verify(step, step + fold_from_ast(ast, "extend", "bounds") + tests)
            ast["items"][0]["fields"].reverse()
            with self.assertRaises(ValueError):
                fold_from_ast(ast, "extend", "bounds")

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
