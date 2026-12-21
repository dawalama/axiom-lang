import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

import decisions as d


class Decisions(unittest.TestCase):
    def test_report_requires_each_trial_once(self):
        rows = [
            dict(
                model=m,
                task=t,
                arm=a,
                trial=i,
                tokens=100,
                repairs=0,
                calls=2 if a == "separate" else 1,
                passed=True,
            )
            for m, t, a, i in d.ROOTS
        ]
        groups = d.summarize(rows)
        self.assertEqual(sum(g["tokens"] for g in groups), 100 * len(rows))
        for bad in (
            rows[:-1],
            rows + [rows[0]],
            [dict(rows[0], tokens=0), *rows[1:]],
            [dict(rows[0], passed=None), *rows[1:]],
        ):
            with self.assertRaises(ValueError):
                d.summarize(bad)

    @patch("decisions.compiler_digest", return_value="test")
    @patch("decisions.evaluate", side_effect=d.grade.Rejected("invalid rule"))
    def test_rejected_spec_uses_budget_without_implementation(self, evaluate, _):
        key = (d.MODELS[0], "badge", "separate", 0)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for _ in range(2):
                folder, model, message = d.state(root, key, "grade")
                folder.mkdir(parents=True)
                d.save(
                    folder / "submission.json",
                    dict(
                        prompt=message,
                        usage=dict(model=model, input=10, output=2),
                        answer="bad",
                    ),
                )
            row = d.state(root, key, "grade")
            self.assertFalse(row["passed"])
            self.assertEqual((row["calls"], row["tokens"], row["repairs"]), (2, 24, 1))
            self.assertEqual(
                [c.args[2] for c in evaluate.call_args_list], ["rule", "rule"]
            )

    def test_supplied_rule_is_visible_only_in_implementation_only_workflow(self):
        for task, policy in d.POLICY.items():
            self.assertIn(policy, d.prompt(task, "provided"))
            for phase in ("joint", "rule", "body", "python"):
                self.assertNotIn(policy, d.prompt(task, phase, "1"))
        self.assertEqual(d.parse_answer("provided", "1"), (None, "1"))
        with self.assertRaises(d.grade.Rejected):
            d.parse_answer("provided", "ensures (true) { return 1; }")

    @unittest.skipUnless(d.grade.AX.is_file(), "requires compiled Axiom")
    def test_supplied_contract_cannot_be_replaced_by_an_answer(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(d.grade.Rejected, "AX-PROOF-001"):
                d.evaluate(Path(tmp), "shipping", "provided", "1", "1")
            source = (Path(tmp) / "implementation" / "solution.ax").read_text()
            self.assertIn(d.POLICY["shipping"], source)

    def test_expected_values(self):
        shipping = dict((k, v) for _, k, v in d.cases("shipping"))
        self.assertEqual(len(shipping), 10000)
        self.assertEqual(shipping[d.MAX, d.MAX, 1, d.MAX], 2)
        self.assertEqual(shipping[2, 3, 1, 3], 1)
        self.assertEqual(shipping[2, 1, 1, 3], 2)
        badge = dict((k, v) for _, k, v in d.cases("badge"))
        self.assertEqual(len(badge), 10000)
        self.assertEqual(badge[1439, 1439, 0, 1439], 1)
        self.assertEqual(badge[0, 1439, 0, 1439], 0)
        self.assertEqual(badge[1, 1, 1, 1], 0)
        self.assertEqual(badge[1, 0, 2, 1440], 0)

    def test_body_cannot_supply_contract(self):
        for answer in ("0; } ensures (true) { return 0", "a; //", "result", ""):
            with self.assertRaises(d.grade.Rejected):
                d.parse_answer("body", answer)
        self.assertEqual(
            d.parse_answer("joint", "ensures (result == (1))\n{ return 0; }"),
            ("1", "0"),
        )

    @patch("decisions.compiler_digest", return_value="test")
    @patch("decisions.evaluate")
    def test_rule_frozen_on_retry_and_all_calls_charged(self, evaluate, _):
        key = (d.MODELS[0], "badge", "separate", 0)
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            evaluate.side_effect = ["1", d.grade.Rejected("incorrect value"), None]
            for turn in range(3):
                folder, model, message = d.state(root, key, "grade")
                folder.mkdir(parents=True)
                d.save(
                    folder / "submission.json",
                    dict(
                        prompt=message,
                        usage=dict(model=model, input=5, output=2),
                        answer="1",
                    ),
                )
            row = d.state(root, key, "grade")
            self.assertEqual(
                (row["tokens"], row["repairs"], row["calls"], row["passed"]),
                (21, 1, 3, True),
            )
            self.assertEqual(
                [call.args[-1] for call in evaluate.call_args_list], [None, "1", "1"]
            )
            sub = d.read(folder / "submission.json")
            sub["usage"]["input"] = 0
            d.save(folder / "submission.json", sub)
            with self.assertRaises(ValueError):
                d.state(root, key)

    @patch("decisions.inspect", return_value="audit_incomplete")
    def test_incomplete_evidence_cannot_pass(self, _):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / "policy"
            folder.mkdir()
            d.save(
                folder / "check.json", dict(result=dict(verification=dict(proved=1)))
            )
            with self.assertRaises(ValueError):
                d.verify(Path(tmp), "bad", "policy")

    @unittest.skipUnless(d.grade.AX.is_file(), "requires compiled Axiom")
    def test_self_consistent_wrong_policy_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            value = "if (a <= t and c <= t - a) { 1 } else if (b <= t) { 2 } else { 0 }"
            with self.assertRaisesRegex(d.grade.Rejected, "disagrees"):
                d.evaluate(
                    Path(tmp),
                    "shipping",
                    "joint",
                    f"ensures (result == ({value}))\n{{ return {value}; }}",
                    None,
                )
