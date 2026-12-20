import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from loop_bounds import attempt, proposals
from sequence_probe import PUBLIC, RECORDS_PUBLIC, cases, expected, render, request


def ident(name):
    return {"kind": {"kind": "ident", "name": name}}


def increment(name):
    return {
        "kind": "assign",
        "name": name,
        "value": {
            "kind": {
                "op": "add",
                "left": ident(name),
                "right": {"kind": {"kind": "int_lit", "value": 1}},
            }
        },
    }


def example():
    return {
        "kind": "while",
        "decreases": {"kind": {"op": "sub", "right": ident("offset")}},
        "invariants": [{"span": {"start": 2, "end": 6}}],
        "body": [
            increment("offset"),
            increment("seen"),
            {"kind": "while", "body": [increment("nested")], "invariants": []},
        ],
    }


class Sequence(unittest.TestCase):
    def test_proposes_only_additive_local_facts(self):
        src = "πtrue".encode()
        self.assertEqual(
            list(proposals(example(), src)),
            [("seen <= offset", "π(true) and (seen <= offset)".encode())],
        )
        self.assertEqual(list(proposals(dict(example(), decreases=None), src)), [])

    def test_unverified_proposal_never_accepted(self):
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("loop_bounds.command", return_value=json.dumps(example())),
        ):
            src = Path(tmp) / "original.txt"
            src.write_text("πtrue")
            for status in (
                "review_diff",
                "audit_incomplete",
                "test_incomplete",
                "missing",
            ):
                with (
                    patch("loop_bounds.inspect", return_value=status),
                    self.assertRaises(ValueError),
                ):
                    attempt(src, Path(tmp) / status)
            self.assertEqual(src.read_text(), "πtrue")

    def test_oracles(self):
        for records, public in [(False, PUBLIC), (True, RECORDS_PUBLIC)]:
            for xs, ys in public:
                self.assertEqual(expected(xs, "records" if records else "runs"), ys)
            private = cases("records" if records else "runs")
            self.assertEqual(len(private), 4050 if records else 4051)
            for _, (xs,), ys in private:
                self.assertNotIn(xs, [x for x, _ in public])
                out = []
                high = -1
                count = 0
                for i, x in enumerate(xs):
                    if records:
                        if x > high:
                            count += 1
                            high = x
                        out.append(count)
                    elif i and x == xs[i - 1]:
                        out[-1] += 1
                    else:
                        out.append(1)
                self.assertEqual(out, ys)

    def test_missing_slot_and_missing_feedback(self):
        with self.assertRaises(ValueError):
            render("loop", "@setup\n@step\nfoo\n@finish")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp) / "axiom"
            (root / "0").mkdir(parents=True)
            for accepted in (False, 1, None):
                (root / "0/public.json").write_text(
                    json.dumps(dict(accepted=accepted, feedback=""))
                )
                with self.assertRaises(ValueError):
                    request(root, 1)

    def test_missing_grade_evidence_cannot_pass(self):
        from sequence_probe import validate, digest

        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / "public.json").write_text(
                json.dumps(dict(accepted=True, feedback=""))
            )
            private = cases()
            row = dict(
                model="test",
                arm="axiom",
                turn=0,
                status="pass",
                cases=len(private),
                cases_sha256=digest(json.dumps(private)),
            )
            for failures in (None, False, 1):
                with self.assertRaises(ValueError):
                    validate(
                        folder,
                        dict(row, failures=failures),
                        "test",
                        "axiom",
                        0,
                        False,
                        "runs",
                    )
            with self.assertRaises(FileNotFoundError):
                validate(
                    folder, dict(row, failures=0), "test", "axiom", 0, False, "runs"
                )

    def test_next_greater_oracle_against_monotone_stack(self):
        from sequence_probe import GREATER_PUBLIC

        rows = cases("greater")
        self.assertGreater(len(rows), 4000)
        for xs, ys in GREATER_PUBLIC:
            self.assertEqual(expected(xs, "greater"), ys)
        for _, (xs,), ys in rows:
            self.assertNotIn(xs, [x for x, _ in GREATER_PUBLIC])
            stack = []
            result = [0] * len(xs)
            for i, x in enumerate(xs):
                while stack and xs[stack[-1]] < x:
                    result[stack.pop()] = x
                stack.append(i)
            self.assertEqual(result, ys)

    def test_median_matches_sum_minus_extremes(self):
        from sequence_probe import MEDIAN_PUBLIC

        data = cases("median")
        self.assertGreater(len(data), 4000)
        for xs, ys in MEDIAN_PUBLIC:
            self.assertEqual(expected(xs, "median"), ys)
        for _, (xs,), ys in data:
            self.assertNotIn(xs, [x for x, _ in MEDIAN_PUBLIC])
            out = xs.copy()
            for i, window in enumerate(zip(xs, xs[1:], xs[2:]), 1):
                out[i] = sum(window) - min(window) - max(window)
            self.assertEqual(ys, out)

    def test_replay_rejects_incomplete_evidence(self):
        from first_attempt import stage
        from sequence_probe import HEAD

        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            source = HEAD + "return xs;\n}"
            with self.assertRaises(ValueError):
                stage(folder, "changed declaration")
            with patch("first_attempt.inspect", return_value="rejected"):
                for code, ids in [
                    (None, ["AX-PROOF-006"]),
                    (1, []),
                    (1, ["AX-PROOF-006", "AX-SMT-005"]),
                ]:
                    check = dict(
                        exit_code=code,
                        result=dict(
                            diagnostics=[dict(id=i, severity="error") for i in ids]
                        ),
                    )
                    (folder / "check.json").write_text(json.dumps(check))
                    with self.assertRaises(ValueError):
                        stage(folder, source)
            with (
                patch("first_attempt.inspect", return_value="audit_incomplete"),
                self.assertRaises(ValueError),
            ):
                stage(folder, source)
