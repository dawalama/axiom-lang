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
            [e["decision"] for e in publish],
            ["Edited", "Claim", "Claim", "Wait", "Commit"],
        )
        self.assertEqual(publish[3]["changes"], {})
        self.assertNotIn("value", publish[3])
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

    def test_edit_requires_exact_preview_and_current_run(self):
        graph = [{"id": "send", "activity": "notify", "destination": "inbox"}]
        key = self.r.start(graph, {})
        other = self.r.start(graph, {})
        plan = self.r.preview(
            key, "send", {"destination": "channel", "payload": {"amount": 30}}
        )
        self.assertEqual(plan["decision"], "Allow")
        with self.assertRaisesRegex(ValueError, "Wrong run"):
            self.r.command(other, "edit", "send", value=plan)
        for field in ("after", "before", "proposal"):
            changed = json.loads(json.dumps(plan))
            if field == "proposal":
                changed[field]["patch"]["payload"]["amount"] = 31
            else:
                changed[field]["destination"] = "other"
            with self.assertRaisesRegex(ValueError, "Preview changed"):
                self.r.command(key, "edit", "send", value=changed)
        self.assertEqual(len(self.r.replay(key)[1]), 1)
        self.r.command(key, "edit", "send", value=plan)
        job = self.open().command(key, "claim")
        self.assertEqual(job["destination"], "channel")
        self.assertEqual(job["payload"], {"amount": 30})
        self.assertEqual(job["key"], key + "/send")

    def test_review_pins_joint_inputs_and_old_preview_expires(self):
        key = self.r.start(
            [
                {"id": "source", "activity": "read"},
                {"id": "input", "activity": "read"},
                {"id": "gate", "activity": "signal", "after": ["source"]},
                {"id": "post", "activity": "notify", "after": ["input", "gate"]},
                {"id": "independent", "activity": "log"},
            ],
            {},
        )
        pending = self.r.preview(key, "post", {"payload": "new"})
        other = self.open()
        other.command(key, "claim")
        other.command(key, "complete", "source", 1, True)
        with self.assertRaisesRegex(ValueError, "Stale"):
            self.r.command(key, "edit", "post", value=pending)
        for stage in ["waiting", "approved"]:
            for node in ["input", "post"]:
                plan = self.r.preview(key, node, {"lease": 10})
                self.assertEqual(plan["decision"], "Reviewed")
                with self.assertRaisesRegex(ValueError, "Reviewed"):
                    self.r.command(key, "edit", node, value=plan)
            if stage == "waiting":
                self.r.command(key, "signal", "gate", value="approve")
        self.assertEqual(
            self.r.preview(key, "independent", {"lease": 10})["decision"], "Allow"
        )
        self.assertEqual(
            self.r.preview(key, "source", {"lease": 10})["decision"], "Frozen"
        )

    def test_ambiguous_delivery_freezes_terms_even_during_backoff(self):
        from flowctl import receipt

        key = self.r.start(
            [
                {
                    "id": "send",
                    "activity": "notify",
                    "destination": "inbox",
                    "payload": {"id": 9},
                }
            ],
            {},
        )
        first = self.r.command(key, "claim")
        ack = receipt(self.r.db, first)
        self.r.command(key, "fail", "send", 1, "lost acknowledgement")
        for change in (
            {"attempts": 9},
            {"payload": {"id": 10}},
            {"destination": "elsewhere"},
        ):
            preview = self.r.preview(key, "send", change)
            self.assertEqual(preview["decision"], "Frozen")
            with self.assertRaisesRegex(ValueError, "Frozen"):
                self.r.command(key, "edit", "send", value=preview)
        self.now = 2
        retry = self.open().command(key, "claim")
        self.assertEqual(ack, receipt(self.r.db, retry))
        for field in ["payload", "destination"]:
            with self.assertRaisesRegex(ValueError, "different payload"):
                receipt(self.r.db, retry | {field: "other"})
        self.assertEqual(
            self.r.db.execute("SELECT count(*) FROM deliveries").fetchone(), (1,)
        )

    def test_edit_policy_against_independent_table(self):
        from itertools import product

        for attempts, status, reviewed, current in product(
            (0, 1, 2, 99),
            ("blocked", "ready", "running", "done", "skipped"),
            (False, True),
            (4, 5, 6),
        ):
            state = dict(status=status, attempt=attempts, deadline=1)
            expected = (
                "Stale"
                if current != 5
                else "Frozen"
                if attempts or status not in {"blocked", "ready"}
                else "Reviewed"
                if reviewed
                else "Allow"
            )
            self.assertEqual(
                self.r.query("edit", state, int(reviewed), 5, current),
                expected,
            )

    def test_redirect_inspector_runs_the_policy_at_each_event(self):
        from flowctl import redirect_history

        key = demo(self.db)
        run, events = redirect_history(self.r, key)
        self.assertEqual(
            list(dict.fromkeys(e["preview"] for e in events)),
            ["Allow", "Reviewed", "Frozen", "Closed"],
        )
        self.assertEqual(events[1]["decision"], "Edited")
        self.assertNotIn("destination", events[1]["value"]["before"])
        self.assertEqual(events[1]["value"]["after"]["destination"], "bulletins")
        self.assertEqual(run, self.r.replay(key)[0])

    def test_tampered_edit_fails_replay(self):
        key = self.r.start([{"id": "send", "activity": "notify"}], {})
        for patch in (
            {"id": "alias"},
            {"after": ["other"]},
            {"attempts": 0},
            {"activity": "other"},
        ):
            with self.assertRaises(ValueError):
                self.r.preview(key, "send", patch)
        plan = self.r.preview(key, "send", {"lease": 12})
        self.r.command(key, "edit", "send", value=plan)
        (row,) = self.r.db.execute("SELECT entry FROM history WHERE seq=1").fetchone()
        event = json.loads(row)
        event["value"]["proposal"]["patch"]["lease"] = 20
        with self.r.db:
            self.r.db.execute(
                "UPDATE history SET entry=? WHERE seq=1", (json.dumps(event),)
            )
        with self.assertRaisesRegex(ValueError, "Preview changed"):
            self.open().replay(key)
