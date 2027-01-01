"""Compare the compiled planner with an independent two-pass traversal."""

from itertools import combinations, product
import json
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

    def test_approval_protects_an_edit_across_unequal_paths(self):
        graph = [
            dict(id="input", activity="job"),
            dict(id="transform", activity="job", after=["input"]),
            dict(id="review", activity="signal"),
            dict(id="join", activity="job", after=["transform", "review"]),
        ]
        for phase in ("waiting", "done"):
            states = {"review": dict(status=phase)}
            plan, pinned = self.r.resolve(graph, states, "input")
            self.assertTrue(pinned)
            # Disconnecting the join leaves the step states unchanged.
            separate = graph[:-1] + [dict(graph[-1], after=["transform"])]
            self.assertEqual(self.r.resolve(separate, states, "input"), (plan, False))
        self.assertFalse(self.r.resolve(graph, {}, "input")[1])

    def test_plan_size_boundaries(self):
        graph = [dict(id=str(i), activity="job") for i in range(101)]
        for n in (0, 101):
            with self.assertRaisesRegex(ValueError, "Invalid dependencies"):
                self.r.resolve(graph[:n], {})
        for n in (1, 100):
            self.assertEqual(self.r.resolve(graph[:n], {})[0], ["ready"] * n)

    def test_rejected_graph_has_no_partial_plan(self):
        # Exercise inputs the host normally sorts or rejects before planning.
        root = dict(
            parents=[],
            state=3,
            condition=3,
            matches=False,
            signal=False,
            publish=False,
            report=False,
            approve=False,
        )
        for changes in (
            dict(parents=[1, 0]),
            dict(parents=[0, 0]),
            dict(parents=[2]),
            dict(parents=[0], condition=1),
            dict(state=7),
            dict(publish=True),
        ):
            graph = dict(nodes=[root, root, dict(root, **changes)], target=3)
            print("graph", json.dumps(graph), file=self.r.worker.stdin, flush=True)
            self.assertEqual(
                json.loads(self.r.worker.stdout.readline()),
                dict(states=[], pinned=True),
                changes,
            )

    def test_routing_across_four_step_graphs(self):
        # Every forward edge set, with conditional branches and a signal.
        ids = "abcd"
        edges = list(combinations(ids, 2))
        for flags in product((False, True), repeat=len(edges)):
            graph = []
            for key in ids:
                parents = [
                    p for (p, child), on in zip(edges, flags) if on and child == key
                ]
                step = dict(
                    id=key, activity="signal" if key == "c" else "job", after=parents
                )
                if parents and key != "d":
                    step["when"] = [parents[0], "yes"]
                graph.append(step)
            for status, value in product(
                ("blocked", "done", "skipped", "failed"), ("yes", "no")
            ):
                states = {"a": dict(status=status, output=value)}
                expected = {}
                for step in graph:
                    key = step["id"]
                    parents = {expected[p] for p in step["after"]}
                    if key == "a" and status != "blocked":
                        phase = status
                    elif parents - {"done", "skipped"}:
                        phase = "blocked"
                    elif parents == {"skipped"}:
                        phase = "skipped"
                    elif (
                        "when" in step
                        and states.get(step["when"][0], {}).get("output") != "yes"
                    ):
                        phase = "skipped"
                    else:
                        phase = "waiting" if step["activity"] == "signal" else "ready"
                    expected[key] = phase
                self.assertEqual(
                    self.r.resolve(graph, states)[0],
                    list(expected.values()),
                    (graph, states),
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
