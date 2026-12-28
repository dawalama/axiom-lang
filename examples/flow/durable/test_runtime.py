import json
from pathlib import Path
import tempfile
import unittest

from flowctl import demo, fault_example, render, work
from runtime import HERE, Runtime


class Durable(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.db = Path(temp.name) / "runs.db"
        self.now = 0
        self.r = self.open()

    def open(self):
        r = Runtime(self.db, lambda: self.now)
        self.addCleanup(r.close)
        return r

    def test_restart_after_receipt_before_ack(self):
        key = demo(self.db)
        run, events = self.r.replay(key)
        self.assertEqual(run["status"], "done")
        self.assertEqual(
            self.r.db.execute("SELECT count(*) FROM deliveries").fetchone(), (1,)
        )
        publish = [e for e in events if e.get("node") == "publish"]
        self.assertEqual(
            [e["decision"] for e in publish], ["Claim", "Claim", "Wait", "Commit"]
        )
        self.assertEqual(publish[2]["changes"], {})
        self.assertNotIn("value", publish[2])
        self.assertEqual(
            run["nodes"]["archive"]["output"],
            {"publish": {"receipt": key + "/publish"}},
        )

    def test_parallel_claims_and_delay(self):
        key = self.r.start(
            [
                {"id": "a", "activity": "build"},
                {"id": "b", "activity": "test"},
                {"id": "c", "activity": "deploy", "after": ["a", "b"], "delay": 5},
            ],
            {},
        )
        other = self.open()
        self.assertEqual(self.r.command(key, "claim", activity="test")["node"], "b")
        self.assertEqual(other.command(key, "claim")["node"], "a")
        self.assertIsNone(other.command(key, "claim"))
        self.r.command(key, "complete", "b", 1, True)
        self.assertIsNone(other.command(key, "claim"))
        other.command(key, "complete", "a", 1, "hash")
        self.now = 4
        self.assertIsNone(other.command(key, "claim"))
        self.now = 5
        self.assertEqual(
            self.r.command(key, "claim")["inputs"], {"a": "hash", "b": True}
        )

    def test_backoff_expiry_and_exhaustion(self):
        key = self.r.start(
            [{"id": "a", "activity": "send", "attempts": 2, "lease": 5, "backoff": 4}],
            {},
        )
        first = self.r.command(key, "claim")
        self.assertEqual(self.r.command(key, "fail", "a", 1, "timeout"), "Retry")
        self.assertIsNone(self.r.command(key, "claim"))
        self.now = 4
        last = self.r.command(key, "claim")
        self.assertEqual(first["key"], last["key"])
        self.now = 9
        self.assertEqual(self.r.command(key, "complete", "a", 2, "late"), "Wait")
        self.assertIsNone(self.r.command(key, "claim"))
        self.assertEqual(self.r.replay(key)[0]["status"], "failed")

    def test_signal_routes_and_rejects_unexpected_values(self):
        for choice, expected in [("approve", "execute"), ("deny", "declined")]:
            key = self.r.start(json.loads((HERE / "approval.json").read_text()), {})
            self.r.command(key, "claim")
            self.r.command(key, "complete", "proposal", 1, "suggested action")
            other = self.open()
            self.assertIsNone(other.command(key, "claim"))
            with self.assertRaises(ValueError):
                other.command(key, "signal", "review", value=True)
            other.command(key, "signal", "review", value=choice)
            with self.assertRaises(ValueError):
                other.command(key, "signal", "review", value="approve")
            self.assertEqual(other.command(key, "claim")["node"], expected)
            other.command(key, "complete", expected, 1, "ok")
            self.assertEqual(self.r.replay(key)[0]["status"], "done")

    def test_solar_routes(self):
        for flare, branch in [
            ("C7.3", "class_c"),
            ("M1.0", "other"),
            ("c1.2", "other"),
        ]:
            key = self.r.start(
                json.loads((HERE / "solar.json").read_text()), {"classType": flare}
            )
            job = self.r.command(key, "claim")
            self.r.command(
                key, "complete", job["node"], 1, "C" in job["data"]["classType"]
            )
            self.assertEqual(self.r.command(key, "claim")["node"], branch)
            self.r.command(key, "complete", branch, 1, "delivered")
            self.assertEqual(self.r.replay(key)[0]["status"], "done")

    def test_local_workers_resume_after_approval_and_timer(self):
        key = self.r.start(
            json.loads((HERE / "bulletin.json").read_text()), {"classType": "X3"}
        )
        self.assertEqual(work(self.r, key)["nodes"]["review"]["status"], "waiting")
        self.r.command(key, "signal", "review", value="approve")
        self.assertEqual(work(self.r, key)["nodes"]["publish"]["attempt"], 0)
        self.now = 5
        self.assertEqual(work(self.open(), key)["status"], "done")
        self.assertEqual(work(self.r, key)["status"], "done")
        self.assertEqual(
            self.r.db.execute("SELECT count(*) FROM deliveries").fetchone(), (1,)
        )

    def test_local_worker_leaves_custom_tasks_for_external_workers(self):
        key = self.r.start([{"id": "job", "activity": "custom"}], {})
        self.assertEqual(work(self.r, key)["nodes"]["job"]["attempt"], 0)
        self.assertEqual(self.r.command(key, "claim", activity="custom")["ticket"], 1)

    def test_cancel_escape_and_corrupt_event(self):
        key = self.r.start([{"id": "a", "activity": "send"}], "</script><b>oops")
        self.r.command(key, "claim")
        self.r.command(key, "cancel")
        with self.assertRaises(ValueError):
            self.r.command(key, "complete", "a", 1, "reply")
        html = render(*self.r.replay(key))
        self.assertNotIn("</script><b>oops", html)
        self.assertNotIn('src="/durable.js"', html)
        self.r.db.execute("DELETE FROM history WHERE seq=1")
        with self.assertRaisesRegex(ValueError, "Missing history"):
            self.r.replay(key)

    def test_compiler_finds_late_ticket_before_last_attempt(self):
        example = fault_example()
        self.assertEqual(example["diagnostic"], "AX-PROOF-001")
        model = example["inputs"]
        self.assertTrue(0 < model["ticket"] < model["s"]["attempt"] < model["limit"])
        self.assertTrue(model["success"])
