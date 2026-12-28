"""End-to-end controls for duplicate delivery and helper contract adequacy."""

import unittest
from unittest.mock import patch

from order_replay import ROOT, compare, proof, run

COMPILER = ROOT / "target/debug/axiomc"


class OrderReplay(unittest.TestCase):
    def test_current_revision_pays_twice(self):
        result = run("wrong", COMPILER)
        self.assertIsNotNone(result["check_failure"])
        self.assertEqual(result["replay_source"], "contracts")
        self.assertEqual(
            result["inputs"]["amount"], result["contract_failure"]["amount"]
        )
        self.assertEqual(result["trace"][-1]["expected_revision"], 4)
        diff = result["first_difference"]
        self.assertEqual(diff["index"], 5)
        self.assertEqual(diff["actual"]["refunded"], 2 * result["inputs"]["amount"])
        self.assertEqual(diff["actual"]["revision"], 5)

    def test_correct_body_with_incomplete_rule(self):
        result = run("partial", COMPILER)
        self.assertIsNone(result["check_failure"])
        self.assertIsNotNone(result["contract_failure"])
        self.assertEqual(result["trace"][-1]["expected_revision"], 3)
        self.assertIsNone(result["first_difference"])

    def test_exact_rule(self):
        result = run("exact", COMPILER)
        self.assertIsNone(result["check_failure"])
        self.assertIsNone(result["contract_failure"])
        self.assertEqual(result["replay_source"], "fixed")
        self.assertIsNone(result["first_difference"])

    def test_missing_or_extra_steps_and_malformed_state(self):
        row = "0 Reserved 10 0 1\n"
        for data in (row * 4, row * 6, row * 4 + "3 Shipped 10 -1 4"):
            with self.assertRaises(ValueError):
                compare(10, 1, data)

    def test_incomplete_evidence(self):
        with patch("order_replay.subprocess.run") as proc:
            proc.return_value.returncode = 0
            proc.return_value.stdout = '{"status":"ok","diagnostics":[],"verification":{"unknown":1,"proved":1,"failed":0}}'
            with self.assertRaises(ValueError):
                proof(COMPILER, "caller.ax", False)
            proc.return_value.stdout = proc.return_value.stdout.replace(
                '"unknown":1', '"unknown":0'
            )
            with self.assertRaises(KeyError):
                proof(COMPILER, "caller.ax", True)
