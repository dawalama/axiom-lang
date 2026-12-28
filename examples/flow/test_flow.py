import copy
import itertools
import tempfile
import unittest
from pathlib import Path

from engine import Engine, TEMPLATES, TERMINAL


class FlowTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "test.db"
        self.e = Engine(self.path)
        self.addCleanup(lambda: self.e.close())

    def start(self, name="invoice", nodes=None, **overrides):
        t = TEMPLATES[name]
        self.s = self.e.start(name, {**t["input"], **overrides}, nodes or t["nodes"])

    def step(self, event="advance"):
        self.s = self.e.advance(self.s["id"], self.s["revision"], event)

    def run_until_pause(self):
        for _ in range(64):
            if self.s["status"] in TERMINAL | {"Waiting"}:
                return self.s["status"]
            self.step()
        self.fail("unbounded run")

    def test_invoices_and_stale_approval(self):
        self.start()
        with self.assertRaises(ValueError):
            self.step("approve")
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.assertEqual(self.s["steps"]["quick"]["status"], "Skipped")
        before = self.s
        self.step("approve")
        with self.assertRaises(ValueError):
            self.e.advance(before["id"], before["revision"], "approve")
        self.assertEqual(self.run_until_pause(), "Done")
        self.assertEqual(self.s["remaining"], 560)
        self.assertEqual(len(self.s["outbox"]), 1)
        for event in ("cancel", "advance", "approve"):
            with self.assertRaises(ValueError):
                self.step(event)

    def test_support_and_cancel(self):
        self.start("support")
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.step("reject")
        self.assertEqual(self.s["status"], "Rejected")
        self.assertFalse(self.s["outbox"])
        self.start(failures=2, amount=50)
        while self.s["status"] != "Retry":
            self.step()
        self.step("cancel")
        self.assertEqual(self.s["status"], "Cancelled")
        self.assertFalse(self.s["outbox"])

    def test_restart_and_scoped_grant(self):
        self.start("release", amount=45)
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.step("approve")
        self.assertEqual(self.s["status"], "Retry")
        self.e.close()
        self.e = Engine(self.path)
        self.assertEqual(self.e.read(self.s["id"]), self.s)
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.assertEqual(self.s["remaining"], 55)
        self.step("approve")
        self.assertEqual(self.run_until_pause(), "Done")
        self.assertEqual(self.s["remaining"], 10)
        self.assertEqual([a["action"] for a in self.s["outbox"]], ["stage", "ship"])

    def test_partial_completion_and_exhaustion(self):
        self.start("release", amount=60)
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.step("approve")
        self.assertEqual(self.run_until_pause(), "Refused")
        self.assertEqual(len(self.s["outbox"]), 1)
        self.start(amount=45, failures=3)
        self.assertEqual(self.run_until_pause(), "Failed")
        self.assertEqual(self.s["attempts"], 3)
        self.assertEqual(self.s["remaining"], 1200)

    def test_graph_edits_cannot_suppress_required_action_or_review(self):
        nodes = copy.deepcopy(TEMPLATES["invoice"]["nodes"])
        nodes[-2]["after"] = ["quick"]
        nodes[-1]["after"] = ["pay", "hold"]
        self.start(nodes=nodes)
        self.assertEqual(self.run_until_pause(), "Failed")
        self.assertFalse(self.s["outbox"])
        nodes = [nodes[0], nodes[-2], nodes[-1]]
        nodes[1]["after"] = ["start"]
        nodes[2]["after"] = ["pay"]
        self.start(nodes=nodes, amount=1)
        self.assertEqual(self.run_until_pause(), "Waiting")
        nodes[1]["after"] = ["end"]
        with self.assertRaises(ValueError):
            self.start(nodes=nodes)

    def test_fail_closed_on_bad_advice(self):
        hint = TEMPLATES["invoice"]["input"]["advice"]
        for edit in (
            dict(approved=True),
            dict(route="pay"),
            dict(confidence=True),
            dict(confidence=101),
            dict(confidence=-1),
            dict(reason=""),
        ):
            with self.assertRaises(ValueError):
                self.start(advice={**hint, **edit})

    def test_receipt_prefix_before_production_and_completion(self):
        for change in (
            "UPDATE outbox SET action='other' WHERE action='stage'",
            "UPDATE outbox SET amount=0 WHERE action='stage'",
            "UPDATE outbox SET label='Other' WHERE action='stage'",
            "DELETE FROM outbox WHERE action='stage'",
        ):
            self.start("release", failures=0)
            while self.s["index"] < 5:
                self.step()
            with self.e.db:
                self.e.db.execute(change + " AND run=?", (self.s["id"],))
            self.step()
            self.assertEqual(self.s["status"], "Failed")
            self.assertEqual(self.s["remaining"], 70)
        self.start("release", failures=0)
        while self.s["index"] < 6:
            self.step()
        with self.e.db:
            self.e.db.execute(
                "UPDATE outbox SET rowid=-1 WHERE action='ship' AND run=?",
                (self.s["id"],),
            )
        self.step()
        self.assertEqual(self.s["status"], "Failed")

    def test_compare_preserves_pending_approval_retry_and_receipts(self):
        from app import dispatch
        import replay

        self.start("release", amount=40)
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.step("approve")
        self.assertTrue(self.s["approved"])
        nodes = copy.deepcopy(self.s["nodes"])
        nodes.insert(5, dict(id="report", kind="note", label="Report", after=["stage"]))
        nodes[6]["after"] = ["report"]
        request = dict(
            op="compare", id=self.s["id"], revision=self.s["revision"], nodes=nodes
        )
        report = dispatch(self.e, request)
        self.assertEqual(report["status"], "compatible")
        self.assertEqual(
            [(d["action"], d["status"]) for d in report["future"]["decisions"]],
            [
                ("stage", "Done"),
                ("ship", "Waiting"),
                ("ship", "Retry"),
                ("ship", "Done"),
            ],
        )
        self.assertEqual(self.e.read(self.s["id"]), self.s)
        self.step()
        with self.assertRaisesRegex(ValueError, "Reload"):
            dispatch(self.e, request)
        self.assertEqual(replay.compare(self.s, nodes)["receipts"], 1)
        nodes[4]["label"] = "Different request"
        self.assertEqual(replay.compare(self.s, nodes)["field"], "history")
        damaged = copy.deepcopy(self.s)
        damaged["outbox"][0]["action"] = "ship"
        with self.assertRaisesRegex(ValueError, "outbox"):
            replay.compare(damaged, self.s["nodes"])
        self.assertEqual(self.e.read(self.s["id"]), self.s)

    def test_compare_detects_lost_review_and_invalid_order(self):
        import replay

        self.start("release", failures=0)
        self.step()
        nodes = copy.deepcopy(self.s["nodes"])
        nodes[1]["kind"] = "note"
        result = replay.compare(self.s, nodes)
        self.assertEqual(result["field"], "decision")
        self.assertEqual(
            (result["before"]["status"], result["after"]["status"]), ("Done", "Waiting")
        )
        self.start("release", nodes=nodes, failures=0)
        self.step()
        restored = replay.compare(self.s, TEMPLATES["release"]["nodes"])
        self.assertEqual(
            (restored["before"]["status"], restored["after"]["status"]),
            ("Waiting", "Done"),
        )
        nodes[4]["id"], nodes[5]["id"] = "ship", "stage"
        nodes[5]["after"], nodes[6]["after"] = ["ship"], ["stage"]
        with self.assertRaisesRegex(ValueError, "order"):
            replay.compare(self.s, nodes)

    def test_transaction_rollback(self):
        self.start(amount=499)
        while self.s["nodes"][self.s["index"]]["kind"] != "action":
            self.step()
        self.e.db.execute(
            "CREATE TRIGGER crash BEFORE INSERT ON events BEGIN SELECT RAISE(ABORT,'crash'); END"
        )
        with self.assertRaisesRegex(Exception, "crash"):
            self.step()
        self.assertEqual(self.e.read(self.s["id"]), self.s)
        self.e.db.execute("DROP TRIGGER crash")
        self.assertEqual(self.run_until_pause(), "Done")
        self.assertEqual(len(self.s["outbox"]), 1)

    def test_policy_matrix(self):
        # Independent outcome table. Include invalid raw confidence at the native boundary.
        for cost, budget, score, yes, grant, stop, ok, used in itertools.product(
            [0, 499, 500, 501, 2**64 - 1],
            [0, 499, 500, 2**64 - 1],
            [0, 89, 90, 100, 101],
            range(2),
            range(2),
            range(2),
            range(2),
            range(3),
        ):
            row = (
                cost,
                budget,
                grant,
                1,
                yes,
                score,
                90,
                500,
                3,
                used,
                0 if ok else 3,
                stop,
            )
            result = self.e.ask("step", *row)
            event = {"Recorded": "Done", "Exhausted": "Failed"}.get(
                result[1], result[1]
            )
            cursor = self.e.schedule(
                dict(index=0, attempts=int(result[3]), approved=bool(grant)),
                event,
                False,
            )
            result.append(str(int(cursor["approved"])))
            fast = yes and score in range(90, 101) and cost < 500
            if stop or cost > budget:
                outcome = "Refused"
            elif not grant and not fast:
                outcome = "Waiting"
            elif ok:
                outcome = "Recorded"
            else:
                outcome = "Retry" if used < 2 else "Exhausted"
            charged = cost if outcome == "Recorded" else 0
            attempt = int(outcome in ("Retry", "Exhausted", "Recorded"))
            expected = [
                str(int(fast)),
                outcome,
                str(budget - charged),
                str(used + attempt),
                str(int(grant and outcome == "Retry")),
            ]
            self.assertEqual(result, expected, row)

    def test_cursor_transition_matrix(self):
        events = [
            "Done",
            "Skipped",
            "Waiting",
            "Retry",
            "Failed",
            "Refused",
            "Cancelled",
            "Rejected",
        ]
        for index, attempts, grant, event, last in itertools.product(
            [0, 7, 31], [0, 1, 3], [False, True], events, [False, True]
        ):
            state = dict(index=index, attempts=attempts, approved=grant)
            result = self.e.schedule(state, event, last)
            advance = event in ("Done", "Skipped")
            status = event
            if advance:
                status = ("Done" if event == "Done" else "Failed") if last else "Ready"
            self.assertEqual(
                result,
                dict(
                    index=index + int(advance),
                    attempts=0 if advance else attempts,
                    approved=grant and event == "Retry",
                    status=status,
                ),
            )

    def test_retry_grant_does_not_survive_cancellation(self):
        self.start("release", amount=40, failures=1)
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.step("approve")
        self.assertTrue(self.s["approved"])
        self.step("cancel")
        self.assertEqual(self.s["status"], "Cancelled")
        self.assertFalse(self.s["approved"])

    def test_scheduler_upgrade_requires_matching_saved_history(self):
        from engine import SCHEDULER_UPGRADE
        from replay import check

        self.start("release", amount=40, failures=1)
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.step("approve")
        key = self.s["id"]
        with self.e.db:
            self.e.db.execute(
                "UPDATE runs SET snapshot=json_set(snapshot,'$.version',?) WHERE id=?",
                (SCHEDULER_UPGRADE[0], key),
            )
        prior = self.e.read(key)
        self.assertEqual(check(prior)["status"], "matched")
        with self.e.db:
            self.e.db.execute(
                "UPDATE runs SET snapshot=json_set(snapshot,'$.remaining',90) WHERE id=?",
                (key,),
            )
        with self.assertRaisesRegex(ValueError, "Policy source"):
            self.step()
        with self.e.db:
            self.e.db.execute(
                "UPDATE runs SET snapshot=json_set(snapshot,'$.remaining',100) WHERE id=?",
                (key,),
            )
        self.step()
        self.assertEqual(self.s["version"], self.e.version)
        self.assertEqual(self.s["remaining"], 60)
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.assertFalse(self.s["approved"])

    def test_live_verifier_lab_is_isolated(self):
        import verification
        from app import dispatch

        saved = self.e.recent()
        for mode in verification.MODES:
            report = dispatch(self.e, dict(op="verify", mode=mode))
            proof = report["proof"]
            trace = report["trace"]
            self.assertEqual(report["paths"]["cancel"]["receipts"], [])
            self.assertEqual(report["paths"]["reject-stage"]["status"], "Rejected")
            self.assertEqual(report["paths"]["approve"]["balance"], 20)
            for name, outcome in report["paths"].items():
                diverges = name == "approve" and mode in ("bug", "weakened")
                self.assertEqual(
                    outcome["replay"]["status"], "mismatch" if diverges else "matched"
                )
                if diverges:
                    self.assertEqual(outcome["replay"]["revision"], 8)
                else:
                    self.assertEqual(
                        outcome["replay"]["events"],
                        outcome["events"][-1]["revision"]
                        + int(outcome["status"] == "Done"),
                    )
            if mode in ("original", "restored"):
                self.assertEqual(proof["downstream"]["failed"], 0)
                self.assertEqual(trace["receipts"], ["stage"])
                self.assertEqual(report["paths"]["reject-ship"]["receipts"], ["stage"])
                self.assertEqual(report["replay"]["status"], "matched")
            else:
                self.assertEqual(proof["witness"]["event"], "Step::Done")
                self.assertTrue(trace["events"][2]["after"])
                self.assertEqual(trace["receipts"], ["stage", "ship"])
                self.assertEqual(report["replay"]["revision"], 8)
                self.assertEqual(proof["failed"], int(mode == "bug"))
                if mode == "weakened":
                    self.assertTrue(proof["comparison"]["spec_approval_required"])
                    self.assertGreater(proof["downstream"]["failed"], 0)
        self.assertEqual(self.e.recent(), saved)

    def test_verifier_lab_rejects_incomplete_evidence(self):
        from unittest.mock import patch
        import verification

        with self.assertRaises(ValueError):
            verification.run("other")
        for result in (
            {},
            dict(
                status="ok",
                diagnostics=[],
                verification=dict(proved=1, failed=0, unknown=1),
            ),
            dict(
                status="error",
                verification=dict(proved=2, failed=1, unknown=0),
                diagnostics=[],
            ),
        ):
            with patch("verification.compiler", return_value=result):
                with self.assertRaises(ValueError):
                    verification.run("bug")

    def test_dry_run_is_isolated(self):
        from app import dispatch

        for name, expected in (
            ("invoice", "Waiting"),
            ("support", "Waiting"),
            ("release", "Done"),
        ):
            preview = dispatch(self.e, {"op": "preview", "template": name})
            self.assertTrue(preview["preview"])
            self.assertEqual(preview["status"], expected)
            self.assertNotIn("id", preview)
        self.assertFalse(self.e.recent())

    def test_cannot_promote_before_staging(self):
        nodes = copy.deepcopy(TEMPLATES["release"]["nodes"])
        nodes[4]["id"], nodes[5]["id"] = "ship", "stage"
        nodes[5]["after"], nodes[6]["after"] = ["ship"], ["stage"]
        with self.assertRaisesRegex(ValueError, "order"):
            self.start("release", nodes=nodes)

    def test_generated_run_histories(self):
        for name, t in TEMPLATES.items():
            p = t["policy"]
            for price, confidence, route, failures in itertools.product(
                (0, p["review_at"] - 1, p["review_at"], p["budget"], p["budget"] + 1),
                (p["minimum"] - 1, p["minimum"]),
                ("review", "proceed"),
                (0, p["attempts"] - 1, p["attempts"]),
            ):
                auto = (
                    price < p["review_at"]
                    and confidence >= p["minimum"]
                    and route == "proceed"
                )
                self.start(
                    name,
                    amount=price,
                    failures=failures,
                    advice=dict(confidence=confidence, route=route, reason="fixture"),
                )
                left = p["budget"]
                completed = []
                expected = "Done"
                for action in p["sequence"]:
                    if price > left:
                        expected = "Refused"
                        break
                    if not auto:
                        self.assertEqual(self.run_until_pause(), "Waiting")
                        self.assertEqual(self.s["events"][-1]["node"], action)
                        self.step("approve")
                    if failures == p["attempts"]:
                        expected = "Failed"
                        break
                    left -= price
                    completed.append(action)
                self.assertEqual(self.run_until_pause(), expected)
                self.assertEqual(self.s["remaining"], left)
                self.assertEqual([o["action"] for o in self.s["outbox"]], completed)
                self.assertEqual(len(self.s["events"]), self.s["revision"])

    def test_replay_in_memory_with_approval_and_retries(self):
        from app import dispatch
        from replay import check

        self.start("release", amount=45)
        with self.assertRaises(ValueError):
            check(self.s)
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.assertEqual(check(self.s)["status"], "matched")
        self.step("approve")
        self.assertEqual(self.run_until_pause(), "Waiting")
        self.step("approve")
        self.assertEqual(self.run_until_pause(), "Done")
        saved = self.e.recent()
        result = dispatch(self.e, dict(op="replay", id=self.s["id"]))
        self.assertEqual(
            result, dict(status="matched", events=self.s["revision"], receipts=2)
        )
        self.assertEqual(self.e.recent(), saved)
        self.assertEqual(self.e.read(self.s["id"]), self.s)

    def test_replay_rejects_missing_or_divergent_evidence(self):
        from replay import check

        self.start(amount=5)
        self.assertEqual(self.run_until_pause(), "Done")
        for bad in (
            dict(events=[]),
            dict(version="unknown"),
            dict(policy={}),
            dict(events=[{}]),
        ):
            with self.assertRaises(ValueError):
                check({**self.s, **bad})
        for bad, field in [
            (dict(outbox=[]), "outbox"),
            (dict(remaining=0), "remaining"),
            (dict(events=self.s["events"][:-1]), "revision"),
        ]:
            self.assertEqual(check({**self.s, **bad})["field"], field)
        events = copy.deepcopy(self.s["events"])
        events[1]["fast"] = 0
        events[2]["detail"] = "changed"
        report = check({**self.s, "events": events})
        self.assertEqual((report["status"], report["revision"]), ("mismatch", 2))
