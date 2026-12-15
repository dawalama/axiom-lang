"""A broken test runner must not earn credit for detecting a regression."""

import subprocess
import unittest
from unittest.mock import patch

from baseline_mutants import unit_failure


class BaselineTests(unittest.TestCase):
    def classify(self, tool, code, stdout="", stderr=""):
        result = subprocess.CompletedProcess([tool], code, stdout, stderr)
        with patch("subprocess.run", return_value=result):
            return unit_failure([tool], ".")

    def test_requires_a_completed_suite(self):
        for tool in ("cargo", "node"):
            with self.assertRaises(RuntimeError):
                self.classify(tool, 0)
        self.assertFalse(self.classify("cargo", 0, "test result: ok. 8 passed"))
        self.assertFalse(self.classify("node", 0, "All 13 unit tests passed."))

    def test_distinguishes_assertions_from_runner_failures(self):
        with self.assertRaises(RuntimeError):
            self.classify("cargo", 101, stderr="error: could not compile")
        with self.assertRaises(RuntimeError):
            self.classify("node", 1, stderr="Error: Cannot find module")
        self.assertTrue(self.classify("cargo", 101, "assertion failed\ntest result: FAILED"))
        self.assertTrue(self.classify("node", 1, stderr="AssertionError [ERR_ASSERTION]"))
