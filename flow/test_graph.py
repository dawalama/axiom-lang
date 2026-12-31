"""Compare the compiled planner with an independent two-pass traversal."""

from itertools import combinations, product
import unittest

from runtime import Runtime


def review_scope(run):
    # A pending or answered signal pins downstream effects and all their inputs,
    # including data that joins from an otherwise independent branch.
    pinned = set()
    for spec in run["graph"]:
        key = spec["id"]
        if (
            spec["activity"] == "signal"
            and run["nodes"][key]["status"] in ("waiting", "done")
        ) or pinned.intersection(spec.get("after", ())):
            pinned.add(key)
    for spec in reversed(run["graph"]):
        if spec["id"] in pinned:
            pinned.update(spec.get("after", ()))
    return pinned


class GraphTests(unittest.TestCase):
    def setUp(self):
        self.r = Runtime(":memory:")
        self.addCleanup(self.r.close)

    def test_branches(self):
        ids = "abcd"
        edges = list(combinations(ids, 2))
        for flags in product((False, True), repeat=len(edges)):
            for gate in ids:
                graph = [
                    dict(
                        id=i,
                        activity="signal" if i == gate else "a",
                        after=[p for (p, c), on in zip(edges, flags) if on and c == i],
                    )
                    for i in ids
                ]
                states = {
                    i: dict(status="waiting" if i == gate else "done") for i in ids
                }
                pinned = review_scope(dict(graph=graph, nodes=states))
                for target in ids:
                    self.assertEqual(
                        self.r.resolve(graph, states, target)[1],
                        target in pinned,
                        (graph, target),
                    )

    def test_bad_edges(self):
        for after, when in [
            (["a", "a"], None),
            (["b"], None),
            (["missing"], None),
            ([], ["a", True]),
            (["a"], ["missing", False]),
        ]:
            step = dict(id="b", activity="log", after=after)
            if when:
                step["when"] = when
            with self.assertRaises(ValueError):
                self.r.start([dict(id="a", activity="log"), step], {})
        self.assertEqual(
            self.r.db.execute("SELECT count(*) FROM history").fetchone()[0], 0
        )

    def test_replanning_preserves_each_assigned_state(self):
        assigned = ("ready", "waiting", "done", "skipped", "running", "failed")
        graph = [dict(id="start", activity="job")] + [
            dict(id=name, activity="job", after=["start"]) for name in assigned
        ]
        states = {name: dict(status=name) for name in assigned}
        for parent in ("running", "done", "skipped"):
            states["start"] = dict(status=parent)
            self.assertEqual(self.r.resolve(graph, states)[0], [parent, *assigned])

    def test_join_states(self):
        graph = [dict(id=i, activity="job") for i in "ab"] + [
            dict(id="c", activity="job", after=["a", "b"])
        ]
        for a, b in product(["done", "skipped", "running", "waiting"], repeat=2):
            states = dict(a=dict(status=a), b=dict(status=b))
            status = self.r.resolve(graph, states)[0][-1]
            expected = (
                "blocked"
                if {a, b} - {"done", "skipped"}
                else "ready"
                if "done" in (a, b)
                else "skipped"
            )
            self.assertEqual(status, expected)
