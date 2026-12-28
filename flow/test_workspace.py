"""Exercise the workspace with the compiled planner and persisted event log."""

from contextlib import closing
from pathlib import Path
import tempfile
import unittest

from runtime import Runtime
from server import Workspace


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
