import tempfile
import unittest
from pathlib import Path

from lru_cases import histories, freeze, BASE
from lru_run import OPUS, ORACLE, agy_response, read, evaluate
from lru_task import patch, render, prefix, prompt
from lru_report import validate_grade
from lru_followup import attach
from lru_eviction import CLAUSE


class PilotGuards(unittest.TestCase):
    def test_provider_evidence(self):
        events = [
            dict(event="init", init=dict(model=OPUS)),
            dict(
                event="result",
                result=dict(status="SUCCESS", num_turns=1, response="@@ body\npass"),
            ),
        ]
        answer, usage = agy_response(events)
        self.assertTrue(answer)
        self.assertIsNone(usage["input"])
        for bad in [
            events[:-1],
            [dict(event="init", init=dict(model="other")), events[1]],
            [
                events[0],
                dict(event="step_update", step_update={"step_type": "command"}),
                events[1],
            ],
        ]:
            with self.assertRaises(ValueError):
                agy_response(bad)
        for k, v in [("response", ""), ("num_turns", 2), ("status", "ERROR")]:
            with self.assertRaises(ValueError):
                agy_response(
                    [
                        events[0],
                        dict(event="result", result={**events[1]["result"], k: v}),
                    ]
                )

    def test_missing_or_bad_grades_are_never_successful(self):
        ok = dict(gate=True, feedback="", development=[0, 0], blind=[0, 0])
        self.assertTrue(validate_grade(ok, 2))
        self.assertFalse(validate_grade(dict(ok, blind=[1, 0]), 2))
        self.assertFalse(validate_grade(dict(gate=False, feedback="failed"), 2))
        for change in [
            dict(feedback="failed"),
            dict(blind=[]),
            dict(development=[0, False]),
            dict(gate=1),
            dict(blind=[0, 49]),
        ]:
            with self.assertRaises(ValueError):
                validate_grade(dict(ok, **change), 2)

    def test_ticket_scope_and_partial_edits(self):
        old = patch({}, "@@ body\nreturn 1;\n@@ helpers\nfn f() {}")
        edited = patch(old, "@@ body\nreturn 2;")
        self.assertEqual(edited["helpers"], old["helpers"])
        self.assertNotEqual(old["body"], edited["body"])
        for text in ["return 3;", "@@ body\n", "@@ body\na\n@@ body\nb"]:
            with self.assertRaises(ValueError):
                patch(old, text)
        msg = prompt("axiom", 1, [], {}, "", "")
        self.assertNotIn("peek", msg)
        self.assertNotIn("evict", msg)
        a = render("axiom", 2, edited)
        self.assertEqual(attach(a, True).replace(CLAUSE, ""), a)
        self.assertEqual(prefix("axiom", 2), prefix("axiom", 1))
        self.assertTrue(prefix("axiom", 4).startswith(prefix("axiom", 3)[:-2]))
        self.assertNotIn("ensures", prompt("rust", 3, [], {}, "", ""))

    def test_frozen_trace_domains(self):
        seen = set()
        for stage in range(1, 5):
            for seed in [19371, 917355]:
                traces = list(histories(stage, seed + stage))
                self.assertEqual(len(traces), 48)
                for capacity, ops in traces:
                    case = (capacity, tuple(ops))
                    self.assertNotIn(case, seen)
                    seen.add(case)
                    inserted = set()
                    self.assertEqual(len(ops), 18)
                    for op, k, v in ops:
                        self.assertIn(op, range(1, (2, 2, 4, 6)[stage - 1] + 1))
                        if op == 1 and stage < 4:
                            self.assertNotIn(k, inserted)
                            inserted.add(k)
                            if stage == 1:
                                self.assertLessEqual(len(inserted), capacity)


@unittest.skipUnless(
    (BASE / "runs/lru-ref/node_modules/lru-cache/package.json").exists(),
    "requires local pinned npm reference",
)
class Reference(unittest.TestCase):
    def test_reference_and_planted_errors(self):
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            self.assertEqual(freeze(d), ORACLE)
            suite = read(d / "oracle.json")
            for trace_group in suite.values():
                for trace in trace_group:
                    for (_, prev), (args, _) in zip(trace, trace[1:]):
                        self.assertEqual(args[:2], [prev["values"], prev["order"]])
            body = """values=values.copy()
order=order.copy()
reply=None
if op==1:
    if key in values: order.remove(key)
    elif len(order)==capacity: del values[order.pop(0)]
    order.append(key)
    values[key]=value
if op==2 and key in values:
    order.remove(key)
    order.append(key)
    reply=values[key]
if op==3: reply=values.get(key)
if op in (4,5): reply=int(key in values)
if op==5 and key in values:
    del values[key]
    order.remove(key)
if op==6:
    values={}
    order=[]
return dict(values=values,order=order,reply=reply)"""
            for i, variant in enumerate(
                [
                    body,
                    body.replace("reply=values[key]", "reply=values[key] or None"),
                    body.replace("order.pop(0)", "order.pop()"),
                    body.replace("op==2", "op in (2,3)"),
                    body.replace("op==6", "op==99"),
                    body.replace(
                        "reply=values[key]", "reply=None if key=='π' else values[key]"
                    ),
                ]
            ):
                (d / "solution.py").write_text(render("python", 4, dict(body=variant)))
                g = evaluate(d, "python", None, 4, suite)
                self.assertEqual(validate_grade(g, 4), i == 0)
                if i == 5:
                    self.assertTrue(g["gate"])
                    self.assertEqual(g["feedback"], "")
                    self.assertTrue(any(g["blind"]))
