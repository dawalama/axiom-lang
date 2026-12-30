"""Exercise the workspace with the compiled planner and persisted event log."""

from contextlib import closing
import json
import socket
import sqlite3
import subprocess
import sys
from pathlib import Path
import tempfile
import unittest
from types import SimpleNamespace

from delivery import deliver, folder
from runtime import Runtime
from server import Handler, Workspace


class ConnectionTests(unittest.TestCase):
    def test_idle_browser_connection_releases_serial_server(self):
        messages = []

        class QuietHandler(Handler):
            def log_message(self, *args):
                messages.append(args)

        server = SimpleNamespace(server_port=8192)
        client, peer = socket.socketpair()
        with client, peer:
            peer.settimeout(2)
            self.assertTrue(0 < Handler.timeout < 2)
            QuietHandler(peer, ("127.0.0.1", 1), server)
            self.assertEqual(peer.gettimeout(), Handler.timeout)
            self.assertTrue(
                any(isinstance(args[-1], TimeoutError) for args in messages)
            )

    def test_editor_requires_local_address_and_bound_port(self):
        server = SimpleNamespace(server_port=8192)
        for host in [
            "localhost:8192",
            "127.0.0.1:8192",
            "localhost:8191",
            "other.test:8192",
        ]:
            req = SimpleNamespace(server=server, headers={"Host": host})
            self.assertEqual(
                Handler.local_host(req), host in ("localhost:8192", "127.0.0.1:8192")
            )


class WorkspaceTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "test.db"
        self.r = Runtime(self.path)
        self.addCleanup(self.r.close)
        self.w = Workspace(self.r)
        self.example = self.w.library()["example"]

    def run_example(self):
        return self.w.action(dict(op="run", flow=self.example))

    def test_restart_and_version_isolation(self):
        result = self.run_example()
        run = result["run"]
        self.assertEqual(run["nodes"]["review"]["status"], "waiting")
        original = run["nodes"]["brief"]["output"]
        self.assertIn(["Northwind", "2", "1500.50"], original["sections"][0]["rows"])
        self.assertIn(["West", "3", "1880.75"], original["sections"][1]["rows"])
        saved = self.w.library()["flows"][0]
        saved["csv"] = "Client,Region,Amount,Status\nA,B,1,Open"
        self.w.action(dict(op="save", flow=saved))
        with self.assertRaisesRegex(ValueError, "changed"):
            self.w.action(dict(op="run", flow=saved))
        self.assertEqual(len(self.w.library()["runs"]), 1)
        with closing(Runtime(self.path)) as runtime:
            web = Workspace(runtime)
            reopened = web.action(dict(op="open", run=run["id"]))
            self.assertEqual(reopened, result)
            approval = dict(op="signal", run=run["id"], node="review", value="approve")
            with self.assertRaisesRegex(ValueError, "Reload"):
                web.action(dict(approval, seq=0))
            approved = web.action(dict(approval, seq=len(result["events"]) - 1))["run"]
            self.assertEqual(approved["status"], "done")
            self.assertEqual(
                approved["nodes"]["export"]["output"]["artifact"], original
            )
            self.assertEqual(approved["data"]["workspace"]["version"], 1)

    def test_guarded_input_and_report(self):
        flow = self.w.library()["unit_example"]
        preview = self.w.action(dict(op="preview", flow=flow, node="clients"))
        self.assertEqual(preview["units"], {"Amount": "USD"})
        self.assertEqual(preview["sample"]["units"], {"Total": "USD"})
        saved = self.w.action(dict(op="save", flow=flow))["flow"]
        req = dict(
            op="submit", id=saved["id"], version=1, event="test-unit", csv=saved["csv"]
        )
        for before, after, msg in [
            ("Amount_unit", "Currency", "Missing column"),
            ("Paid,USD", "Paid,cents", "Data row 2.*cents"),
            ("Open,USD", "Open,", "blank"),
        ]:
            csv = saved["csv"].replace(before, after)
            draft = dict(flow, csv=csv)
            issues = self.w.action(dict(op="inspect", flow=draft))["issues"]
            self.assertEqual(issues["export"]["cause"], "invoices")
            for action in [
                dict(req, csv=csv),
                dict(op="preview", flow=draft, node="clients"),
                dict(op="run", flow=draft),
            ]:
                with self.assertRaisesRegex(ValueError, msg):
                    self.w.action(action)
        self.assertFalse(self.w.library()["runs"])
        result = self.w.action(req)
        run = result["run"]
        approved = self.w.action(
            dict(
                op="signal",
                run=run["id"],
                node="review",
                value="approve",
                seq=len(result["events"]) - 1,
            )
        )["run"]
        sections = approved["nodes"]["export"]["output"]["artifact"]["sections"]
        self.assertEqual(sections[0], dict(name="clients", **preview["sample"]))
        self.assertEqual(sections[1]["units"], {"Total": "USD"})

    def test_invalid_unit_checks(self):
        f = self.w.library()["unit_example"]
        payload = f["graph"][0]["payload"]
        rule = payload["units"][0]
        for rules in [
            None,
            [rule, rule],
            [dict(rule, label="Amount")],
            [dict(rule, expected=" ")],
            [{}],
        ]:
            payload["units"] = rules
            with self.assertRaises(ValueError):
                self.w.action(dict(op="save", flow=f))

    def test_reduced_case_preserves_the_recorded_group(self):
        from reduce_case import replay

        result = self.run_example()
        draft = self.w.library()["flows"][0]
        draft["graph"][1]["payload"]["equals"] = "Paid"
        key = result["run"]["id"]
        req = dict(op="reduce_case", node="review", flow=draft, run=key)
        with self.assertRaisesRegex(ValueError, "approved"):
            self.w.action(req)
        self.w.action(
            dict(
                op="signal",
                run=key,
                node="review",
                value="approve",
                seq=len(result["events"]) - 1,
            )
        )
        changes = self.w.db.total_changes
        reduced = self.w.action(req)
        self.assertEqual((reduced["original"], reduced["retained"]), (7, 2))
        self.assertLessEqual(reduced["attempts"], 32)
        case = json.loads(json.dumps(reduced["case"]))
        self.assertEqual(case["key"], ["Cobalt"])
        self.assertNotIn("Northwind", case["csv"])
        self.assertEqual(
            [v["row"][-1] for v in replay(self.r, case)], ["820.00", "305.00"]
        )
        self.assertEqual(changes, self.w.db.total_changes)
        with self.assertRaisesRegex(ValueError, "did not reproduce"):
            replay(self.r, dict(case, csv=case["csv"].replace("820.00", "821.00")))
        with self.assertRaises(ValueError):
            replay(self.r, dict(case, draft=draft["graph"]))
        other = self.w.action(dict(op="save", flow=self.example))["flow"]
        with self.assertRaisesRegex(ValueError, "Different workflow"):
            self.w.action(dict(req, flow=other))

    def test_approval_impact_is_read_only_and_compares_delivery(self):
        from unittest.mock import patch

        result = self.run_example()
        run = result["run"]["id"]
        draft = self.w.library()["flows"][0]
        req = dict(op="approval_impact", node="review", flow=draft)

        def inspect():
            return self.w.action(req)["items"][0]

        self.assertEqual(inspect()["excluded"], "No decision")
        self.w.action(
            dict(
                op="signal",
                run=run,
                node="review",
                value="approve",
                seq=len(result["events"]) - 1,
            )
        )
        changes = self.w.db.total_changes
        draft["csv"] = "different file"
        self.assertFalse(inspect()["comparison"]["different"])
        draft["graph"][-1]["destination"] = "reports"
        with patch("flowctl.deliver", side_effect=AssertionError("unexpected export")):
            self.assertIn("download to reports", inspect()["comparison"]["reasons"][0])
            draft["graph"][1]["payload"]["equals"] = "Paid"
            draft["graph"][4]["payload"]["title"] = "Paid invoices"
            reasons = inspect()["comparison"]["reasons"]
            self.assertTrue(any("Title changed" in r for r in reasons))
            self.assertTrue(any("clients" in r for r in reasons))
            self.assertTrue(any("regions" in r for r in reasons))
            draft["graph"][4]["after"] = ["invoices"]
            self.assertTrue(
                any("Sections changed" in r for r in inspect()["comparison"]["reasons"])
            )
        self.assertEqual(changes, self.w.db.total_changes)

    def test_approval_impact_excludes_denials_and_invalid_evidence(self):
        req = self.submit_request()
        ids = []
        for value in ("approve", "approve", "deny"):
            result = self.w.action(dict(req, event=str(len(ids))))
            ids.append(result["run"]["id"])
            self.w.action(
                dict(
                    op="signal",
                    run=ids[-1],
                    node="review",
                    value=value,
                    seq=len(result["events"]) - 1,
                )
            )
        with self.w.db:
            self.w.db.execute("DELETE FROM history WHERE run=? AND seq=1", (ids[1],))
        draft = self.w.library()["flows"][0]
        draft["graph"][2]["payload"]["amount"] = "Absent"
        denied, broken, invalid = self.w.action(
            dict(op="approval_impact", node="review", flow=draft)
        )["items"]
        self.assertEqual(denied["excluded"], "Denied")
        self.assertIn("Missing history", broken["problem"])
        self.assertIn("Absent", invalid["problem"])
        for item in [denied, broken, invalid]:
            self.assertNotIn("comparison", item)

    def test_compare_history_uses_recorded_output_without_writes(self):
        incoming = self.submit_request()
        recorded = self.w.action(incoming)
        draft = self.w.library()["flows"][0]
        draft["graph"][1]["payload"]["equals"] = "Paid"
        draft = self.w.action(dict(op="save", flow=draft))["flow"]
        self.w.action(dict(incoming, version=2, event="west-002"))
        self.run_example()  # another workflow with the same name
        draft["csv"] = "ignored draft data"
        request = dict(op="compare_history", flow=draft, node="clients")
        changes = self.w.db.total_changes
        latest, prior = self.w.action(request)["items"]
        self.assertEqual(latest["version"], 2)
        self.assertFalse(latest["comparison"]["different"])
        self.assertEqual(prior["id"], recorded["run"]["id"])
        self.assertEqual(prior["event"], "west-001")
        self.assertEqual(
            prior["comparison"]["examples"],
            [
                dict(
                    key=("A",),
                    status="removed",
                    before={"Total": "1", "Count": "1"},
                    after=None,
                )
            ],
        )
        self.assertEqual(self.w.db.total_changes, changes)
        self.assertEqual(self.r.replay(prior["id"])[0], recorded["run"])
        self.w.action(dict(op="save", flow=draft))
        with self.assertRaisesRegex(ValueError, "changed"):
            self.w.action(request)

    def test_history_uses_stored_result_even_if_evaluation_changes(self):
        from unittest.mock import patch
        from tableops import evaluate

        self.run_example()
        draft = self.w.library()["flows"][0]

        def altered(*args):
            result = evaluate(*args)
            result["rows"][0][-1] = "999.00"
            return result

        with patch("impact.evaluate", side_effect=altered) as evaluator:
            result = self.w.action(
                dict(op="compare_history", flow=draft, node="clients")
            )
            evaluator.assert_called_once()
        example = result["items"][0]["comparison"]["examples"][0]
        self.assertEqual(example["before"]["Total"], "820.00")
        self.assertEqual(example["after"]["Total"], "999.00")

    def test_history_comparison_isolates_missing_and_corrupt_runs(self):
        req = self.submit_request()
        draft = self.w.library()["flows"][0]
        action = dict(op="compare_history", flow=draft, node="clients")
        self.assertEqual(self.w.action(action)["items"], [])
        good = self.w.action(req)
        bad = self.w.action(dict(req, event="bad"))["run"]["id"]
        self.w.action(
            dict(req, event="invalid", csv=req["csv"].replace(",1,", ",NaN,"))
        )
        with self.w.db:
            self.w.db.execute("DELETE FROM history WHERE run=? AND seq=1", (bad,))
        failed, corrupt, match = self.w.action(action)["items"]
        self.assertIn("No completed", failed["problem"])
        self.assertIn("Missing history", corrupt["problem"])
        self.assertEqual(match["id"], good["run"]["id"])
        self.assertFalse(match["comparison"]["different"])
        draft["graph"][2]["payload"]["group"] = "Region"
        self.assertIn(
            "cannot be matched", self.w.action(action)["items"][-1]["problem"]
        )

    def test_history_cursor_does_not_repeat_runs_when_new_input_arrives(self):
        from unittest.mock import patch

        req = self.submit_request()
        draft = self.w.library()["flows"][0]
        action = dict(op="compare_history", flow=draft, node="clients")
        first = self.w.action(req)["run"]["id"]
        last = self.w.action(dict(req, event="two"))["run"]["id"]
        with patch("impact.PAGE_SIZE", 1):
            page = self.w.action(action)
            self.assertEqual(page["items"][0]["id"], last)
            self.w.action(dict(req, event="three"))
            older = self.w.action(dict(action, cursor=page["next"]))
            self.assertEqual(older["items"][0]["id"], first)
            self.assertIsNone(older["next"])
        with self.assertRaisesRegex(ValueError, "cursor"):
            self.w.action(dict(action, cursor=True))

    def test_compare_saved_data_is_read_only_and_versioned(self):
        draft = self.w.action(dict(op="save", flow=self.example))["flow"]
        request = dict(op="compare", node="clients", flow=draft)
        changes = self.w.db.total_changes
        draft["csv"] = "incompatible draft data"
        draft["graph"][1]["payload"]["equals"] = "Paid"
        result = self.w.action(request)
        self.assertTrue(result["draft_csv_ignored"])
        self.assertEqual(result["counts"], dict(added=1, removed=3, changed=1))
        cobalt = next(row for row in result["examples"] if row["key"] == ("Cobalt",))
        self.assertEqual(cobalt["before"]["Total"], "820.00")
        self.assertEqual(cobalt["after"]["Total"], "305.00")
        self.assertEqual(changes, self.w.db.total_changes)
        self.assertFalse(self.w.library()["runs"])
        self.w.action(dict(op="save", flow=draft))
        with self.assertRaisesRegex(ValueError, "changed"):
            self.w.action(request)

    def test_compare_checks_every_group_and_distinguishes_sorting(self):
        self.example["csv"] = "Client,Region,Amount,Status\n" + "".join(
            f"A{i:02},West,{i},Open\n" for i in range(20)
        )
        draft = self.w.action(dict(op="save", flow=self.example))["flow"]
        request = dict(op="compare", node="clients", flow=draft)
        cfg = draft["graph"][2]["payload"]
        cfg.update(sort="Total", desc=True)
        result = self.w.action(request)
        self.assertTrue(result["order_changed"])
        self.assertEqual(result["examples"], [])
        draft["graph"][1]["payload"] = dict(
            rules=[dict(column="Amount", op="lt", value="19")]
        )
        result = self.w.action(request)
        self.assertEqual(result["counts"]["removed"], 1)
        self.assertEqual(result["examples"][0]["key"], ("A19",))
        cfg["group"] = "Region"
        with self.assertRaisesRegex(ValueError, "cannot be matched"):
            self.w.action(request)

    def test_compare_detects_unit_only_change(self):
        f = self.w.library()["unit_example"]
        draft = self.w.action(dict(op="save", flow=f))["flow"]
        del draft["graph"][0]["payload"]
        result = self.w.action(dict(op="compare", node="clients", flow=draft))
        self.assertEqual(result["counts"]["changed"], 4)
        self.assertEqual(result["before"]["units"], {"Total": "USD"})
        self.assertEqual(result["after"]["units"], {})

    def test_denial(self):
        result = self.run_example()
        denied = self.w.action(
            dict(
                op="signal",
                run=result["run"]["id"],
                node="review",
                seq=len(result["events"]) - 1,
                value="deny",
            )
        )["run"]
        self.assertEqual(denied["status"], "done")
        self.assertEqual(denied["nodes"]["export"]["status"], "skipped")
        self.assertNotIn("output", denied["nodes"]["export"])

    def test_planner_rejects_unreviewed_publication_without_web_validation(self):
        graph = self.example["graph"]
        graph.insert(-2, dict(graph[-3], id="other"))
        for parents, condition in [
            (["other", "review"], ["review", "approve"]),
            (["brief", "review"], ["review", "deny"]),
            (["brief"], None),
            (["brief", "review"], None),
            (["brief", "other"], ["other", "approve"]),
        ]:
            export = dict(id="export", activity="publish", after=parents)
            if condition:
                export["when"] = condition
            with (
                self.subTest(export=export),
                self.assertRaisesRegex(ValueError, "dependencies"),
            ):
                self.r.start(graph[:-1] + [export], {})
        self.assertFalse(self.r.db.execute("SELECT 1 FROM history").fetchone())

    def test_errors_survive_reopen(self):
        self.example["csv"] = "Client,Region,Amount,Status\nA,B,NaN,Open"
        result = self.run_example()
        reopened = self.w.action(dict(op="open", run=result["run"]["id"]))
        self.assertIn("finite decimal", reopened["events"][-1]["error"])
        self.assertEqual(reopened["run"]["nodes"]["review"]["status"], "blocked")

    def submit_request(self):
        flow = self.w.action(dict(op="save", flow=self.example))["flow"]
        return dict(
            op="submit",
            id=flow["id"],
            version=1,
            event="west-001",
            csv="Client,Region,Amount,Status\nA,B,1,Open",
        )

    def test_event_id_survives_restart_and_new_definition(self):
        req = self.submit_request()
        run = self.w.action(req)["run"]
        self.assertEqual(run["nodes"]["clients"]["output"]["rows"], [["A", "1", "1"]])
        saved = self.w.library()["flows"][0]
        self.assertEqual(saved["csv"], self.example["csv"])
        self.w.action(dict(op="save", flow=saved))
        with closing(Runtime(self.path)) as runtime:
            w = Workspace(runtime)
            prior = w.action(req)
            self.assertTrue(prior["duplicate"])
            self.assertEqual(prior["run"], run)
            with self.assertRaisesRegex(ValueError, "different data"):
                w.action(dict(req, csv=self.example["csv"]))
            with self.assertRaisesRegex(ValueError, "changed"):
                w.action(dict(req, event="west-002"))
            self.assertEqual(len(w.library()["runs"]), 1)
            new = w.action(dict(req, event="west-002", version=2))
            self.assertNotEqual(new["run"]["id"], run["id"])

    def test_event_failure_rolls_back_start(self):
        req = self.submit_request()
        self.r.db.execute(
            "CREATE TRIGGER reject BEFORE INSERT ON submissions BEGIN SELECT RAISE(ABORT,'unavailable'); END"
        )
        with self.assertRaisesRegex(sqlite3.IntegrityError, "unavailable"):
            self.w.action(req)
        self.assertFalse(self.w.library()["runs"])
        self.r.db.execute("DROP TRIGGER reject")
        self.assertFalse(self.w.action(req)["duplicate"])

    def test_local_script_and_browser_share_event(self):
        req = self.submit_request()
        path = self.path.with_suffix(".csv")
        path.write_bytes(req["csv"].encode())
        output = subprocess.check_output(
            [
                sys.executable,
                "-B",
                str(Path(__file__).with_name("submit.py")),
                req["id"],
                "1",
                req["event"],
                str(path),
                "--db",
                str(self.path),
            ]
        )
        receipt = json.loads(output)
        self.assertEqual(receipt["waiting"], ["review"])
        opened = self.w.action(req)
        self.assertTrue(opened["duplicate"])
        self.assertEqual(opened["run"]["id"], receipt["run"])
        self.assertEqual(self.w.library()["runs"][0]["event"], req["event"])

    def pending_delivery(self):
        self.example["graph"][-1]["destination"] = "reports"
        result = self.run_example()
        self.assertFalse(folder(self.r.db).exists())
        return result["run"]["id"]

    def test_lost_ack_and_restart(self):
        now = 100
        self.r.clock = lambda: now
        key = self.pending_delivery()
        self.r.command(key, "signal", "review", value="approve")
        first = self.r.command(key, "claim")
        result = deliver(self.r.db, first)
        path = Path(result["receipt"]["path"])
        self.assertEqual(json.loads(path.read_bytes()), result["artifact"])
        original = path.stat().st_ino
        self.assertFalse(result["receipt"]["reused"])
        with closing(Runtime(self.path, lambda: now)) as restarted:
            web = Workspace(restarted)
            request = dict(op="resume", run=key)
            waiting = web.action(request)
            self.assertEqual(waiting["eligibility"]["export"], "Wait")
            self.assertNotIn("output", waiting["run"]["nodes"]["export"])
            now = first["deadline"]
            self.assertEqual(
                web.action(dict(op="open", run=key))["eligibility"]["export"], "Claim"
            )
            self.assertEqual(
                restarted.command(key, "complete", "export", first["ticket"], result),
                "Wait",
            )
            done = web.action(request)
            receipt = done["run"]["nodes"]["export"]["output"]["receipt"]
            self.assertTrue(receipt["reused"])
            self.assertEqual(receipt["sha256"], result["receipt"]["sha256"])
            self.assertEqual(path.stat().st_ino, original)
            self.assertEqual(list(path.parent.iterdir()), [path])
            self.assertEqual(done["run"]["status"], "done")
            self.assertEqual(done["run"]["nodes"]["export"]["attempt"], 2)
            self.assertNotIn("output", done["events"][-1]["changes"]["export"])
            self.assertEqual(done, web.action(request))

    def test_conflicting_file_then_recovery(self):
        self.r.clock = lambda: 100
        key = self.pending_delivery()
        directory = folder(self.r.db)
        directory.mkdir()
        path = directory / (key + "-export.json")
        path.write_bytes(b"unrelated")
        events = self.r.replay(key)[1]
        failed = self.w.action(
            dict(
                op="signal",
                node="review",
                run=key,
                value="approve",
                seq=len(events) - 1,
            )
        )
        self.assertIn("Delivery conflict", failed["message"])
        self.assertEqual(failed["events"][-1]["decision"], "Retry")
        self.assertEqual(path.read_bytes(), b"unrelated")
        path.rename(directory / "original")
        self.r.clock = lambda: 101
        done = self.w.action(dict(op="resume", run=key))
        self.assertEqual(done["run"]["status"], "done")
        self.assertEqual(
            json.loads(path.read_bytes()), done["run"]["nodes"]["brief"]["output"]
        )
        self.assertEqual((directory / "original").read_bytes(), b"unrelated")

    def test_denial_does_not_write_files(self):
        key = self.pending_delivery()
        self.w.action(
            dict(
                op="signal",
                run=key,
                node="review",
                value="deny",
                seq=len(self.r.replay(key)[1]) - 1,
            )
        )
        self.assertFalse(folder(self.r.db).exists())

    def test_no_arbitrary_delivery_paths(self):
        self.example["graph"][-1]["destination"] = "../other"
        with self.assertRaisesRegex(ValueError, "destination"):
            self.run_example()
        self.assertFalse(self.w.library()["runs"])

    def test_cancel_closes_pending_approval(self):
        key = self.pending_delivery()
        cancelled = self.w.action(dict(op="cancel", run=key))
        self.assertEqual(cancelled["eligibility"], {})
        with self.assertRaisesRegex(ValueError, "Closed run"):
            self.w.action(
                dict(
                    op="signal",
                    run=key,
                    node="review",
                    value="approve",
                    seq=len(cancelled["events"]) - 1,
                )
            )
        self.assertFalse(folder(self.r.db).exists())

    def test_column_impact_stops_at_independent_branch(self):
        graph = self.example["graph"]
        graph.insert(
            3,
            dict(
                id="large",
                activity="filter",
                after=["clients"],
                payload=dict(rules=[dict(column="Total", op="gt", value="500")]),
            ),
        )
        graph[5]["after"] = ["large", "regions"]
        inspect = dict(op="inspect", flow=self.example)
        self.assertEqual(self.w.action(inspect)["issues"], {})
        graph[2]["payload"]["metrics"] = ["Count"]
        issues = self.w.action(inspect)["issues"]
        self.assertEqual(set(issues), {"large", "brief", "review", "export"})
        self.assertEqual(issues["large"]["source"], "clients")
        self.assertIn("Total", issues["large"]["message"])
        self.assertTrue(all(i["cause"] == "large" for i in issues.values()))
        with self.assertRaisesRegex(ValueError, "large.*Total"):
            self.run_example()
        self.assertFalse(self.w.library()["flows"])
        self.assertFalse(self.w.library()["runs"])
        graph[2]["payload"]["metrics"].append("Total")
        self.assertEqual(self.w.action(inspect)["issues"], {})
        self.assertEqual(
            self.run_example()["run"]["nodes"]["review"]["status"], "waiting"
        )

    def test_rejected_file_does_not_reserve_event_id(self):
        req = self.submit_request()
        bad = dict(req, csv="Client,Price,Region,Status\nA,8,B,Open")
        with self.assertRaisesRegex(ValueError, "clients.*Amount"):
            self.w.action(bad)
        self.assertFalse(self.w.library()["runs"])
        self.assertFalse(self.w.action(req)["duplicate"])
        self.assertTrue(self.w.action(req)["duplicate"])

    def test_template_checks_actual_input_and_count_only(self):
        self.example["csv"] = "Client,Region,Status\nA,B,Open"
        issues = self.w.action(dict(op="inspect", flow=self.example))["issues"]
        self.assertEqual(
            {k for k, i in issues.items() if i["cause"] == k}, {"clients", "regions"}
        )
        self.assertEqual(issues["clients"]["source"], "invoices")
        saved = self.w.action(dict(op="save", flow=self.example))["flow"]
        with self.assertRaisesRegex(ValueError, "Amount"):
            self.w.action(dict(op="run", flow=saved))
        self.assertEqual(self.w.library()["flows"][0]["version"], 1)
        good = self.w.action(
            dict(
                op="submit",
                id=saved["id"],
                version=1,
                event="valid",
                csv="Status,Region,Amount,Client\nOpen,B,42,A",
            )
        )
        self.assertEqual(
            good["run"]["nodes"]["clients"]["output"]["rows"], [["A", "1", "42"]]
        )
        for node in self.example["graph"][2:4]:
            node["payload"]["metrics"] = ["Count"]
        self.assertEqual(
            self.w.action(dict(op="inspect", flow=self.example))["issues"], {}
        )
        self.assertEqual(
            self.run_example()["run"]["nodes"]["clients"]["output"]["rows"],
            [["A", "1"]],
        )
