import unittest

from intervals import PUBLIC, cases, oracle
from tinfoil_worker import parse_completion


class Transfer(unittest.TestCase):
    def test_provider(self):
        msg = dict(role="assistant", content="answer")
        choice = dict(finish_reason="stop", message=msg)
        data = dict(
            model="example",
            choices=[choice],
            usage=dict(prompt_tokens=7, completion_tokens=2, total_tokens=9),
        )
        self.assertEqual(parse_completion(data, "example")[0], "answer")
        for bad in [
            dict(usage={}),
            dict(model="other"),
            dict(choices=[]),
            dict(choices=[dict(choice, finish_reason="length")]),
            dict(choices=[dict(choice, message=dict(msg, tool_calls=[1]))]),
            dict(usage=dict(data["usage"], total_tokens=10)),
        ]:
            with self.assertRaises(ValueError):
                parse_completion(dict(data, **bad), "example")

    def test_coverage_oracle_against_sort_and_scan(self):
        public = [xs for group in PUBLIC.values() for xs, _ in group]
        for stage in (1, 2):
            for xs, ys in PUBLIC[stage]:
                self.assertEqual(oracle(xs, stage), ys)
            batch = cases(stage)
            self.assertEqual(len(batch), 5356)
            for _, (xs,), expected in batch:
                self.assertNotIn(xs, public)
                result = []
                for a, b in sorted(zip(xs[::2], xs[1::2])):
                    if a >= b:
                        continue
                    if result and (a < result[-1] or (stage == 2 and a == result[-1])):
                        result[-1] = max(result[-1], b)
                    else:
                        result.extend([a, b])
                self.assertEqual(expected, result)

    def test_touching_and_bridging(self):
        self.assertEqual(oracle([0, 2, 2, 4], 1), [0, 2, 2, 4])
        self.assertEqual(oracle([0, 2, 2, 4], 2), [0, 4])
        self.assertEqual(oracle([0, 2, 2, 4, 1, 3], 1), [0, 4])
        self.assertEqual(oracle([0, 2, 3, 4, 3, 2], 2), [0, 2, 3, 4])

    def test_history_requires_consistent_settings(self):
        import json
        import tempfile
        from pathlib import Path
        from intervals import accepted

        with tempfile.TemporaryDirectory() as tmp:
            prior = Path(tmp)
            record = dict(model="first", ticket=1, public=True)
            for patch in [
                dict(model="second"),
                dict(public=1),
                dict(syntax_card=True),
                dict(ticket=2),
            ]:
                (prior / "grade.json").write_text(json.dumps(dict(record, **patch)))
                with self.assertRaises(ValueError):
                    accepted(prior, "first", False)

    def test_wrapper_replay_keeps_language_errors(self):
        from interval_replay import wrapper

        self.assertEqual(
            wrapper("axiom", "@@\n{\nlet mut n = 0;\n}").strip(),
            "@@ body\n\nlet mut n = 0;",
        )
        self.assertEqual(
            wrapper("typescript", "@@ body\nreturn [];\n}").strip(),
            "@@ body\nreturn [];",
        )
