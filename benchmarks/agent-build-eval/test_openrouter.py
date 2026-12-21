import json
import sys
import tempfile
import unittest
from decimal import Decimal
from pathlib import Path
from unittest.mock import Mock, patch

from openrouter_worker import complete, reserve
from quota import Limited
from tinfoil_worker import Truncated


class Spending(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.path = Path(directory.name) / "ledger.usd"
        self.http = Mock()
        self.response = self.http.post.return_value
        self.response.status_code = 200
        self.payload = dict(
            model="vendor/test",
            choices=[
                dict(
                    message=dict(role="assistant", content="code"), finish_reason="stop"
                )
            ],
            usage=dict(
                prompt_tokens=30, completion_tokens=40, total_tokens=70, cost=0.001
            ),
        )
        self.response.json.return_value = self.payload

    def request(self, budget="1"):
        with (
            patch.dict(sys.modules, {"httpx": self.http, "dotenv": Mock()}),
            patch.dict("os.environ", {"OPENROUTER_API_KEY": "test-only"}),
        ):
            return complete("vendor/test", "prompt", self.path, Decimal(budget))

    def test_spending_is_cumulative(self):
        for i in (1, 2):
            source, usage = self.request()
            self.assertEqual(source, "code")
            self.assertEqual(usage["cost_usd"], "0.001")
            self.assertEqual(Decimal(self.path.read_text()), Decimal("0.001") * i)
        with self.assertRaises(ValueError):
            self.request("0.01")
        self.assertEqual(self.http.post.call_count, 2)
        self.assertNotIn(
            "test-only", json.dumps(self.http.post.call_args.kwargs["json"])
        )

    def test_unknown_cost_retains_reservation(self):
        del self.payload["usage"]["cost"]
        with self.assertRaises(KeyError):
            self.request()
        self.assertGreater(Decimal(self.path.read_text()), Decimal("0.32"))

    def test_cutoff_billed(self):
        self.payload["choices"][0]["finish_reason"] = "length"
        with self.assertRaises(Truncated) as exc:
            self.request()
        self.assertEqual(exc.exception.usage["cost_usd"], "0.001")
        self.assertEqual(self.path.read_text(), "0.001")

    def test_rate_limit_is_not_billed(self):
        self.response.status_code = 429
        self.response.headers = {"retry-after": "60"}
        with self.assertRaises(Limited):
            self.request()
        self.assertEqual(self.path.read_text(), "0")

    def test_budget_must_be_finite(self):
        for budget in ("NaN", "Infinity", "-5"):
            with self.assertRaises(ValueError):
                reserve(self.path, Decimal("0"), Decimal(budget), "")
        self.assertFalse(self.path.exists())
