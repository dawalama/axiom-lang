import json
import tempfile
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

import quota
import run
from search_task import cases, oracle, API
from tasks import prompt


class Search(unittest.TestCase):
    def test_progression(self):
        earlier = []
        for stage in (1, 2, 3):
            rows = cases(stage)
            self.assertEqual(rows[: len(earlier)], earlier)
            self.assertEqual(len(rows), len({repr(args) for _, args, _ in rows}))
            for language, signature in API.items():
                self.assertIn(signature, prompt("search", language, stage))
            earlier = rows

    def test_requirements(self):
        from search_task import check_requirements

        text = Path(__file__).with_name("search-requirements.txt").read_text()
        declaration = text[text.index(API["axiom"]) :]
        self.assertTrue(check_requirements(declaration + "{ return 0; }"))
        for bad in (
            "",
            declaration + "requires (false) {}",
            declaration + "ensures (result == 0) {}",
            declaration.replace(">= lo", "> lo") + "{}",
        ):
            self.assertFalse(check_requirements(bad))

    def test_reference(self):
        for _, (op, xs, lo, hi), value in cases(3):
            expected = [
                sum(x < lo for x in xs),
                sum(x <= lo for x in xs),
                xs.count(lo),
                sum(lo <= x <= hi for x in xs),
                min(((abs(x - lo), i) for i, x in enumerate(xs)), default=(0, 0))[1],
            ]
            self.assertEqual(value, expected[op - 1])
        self.assertEqual(oracle(5, [2, 2, 6], 4, 0), 0)
        self.assertEqual(oracle(4, [2, 2, 6], 6, 2), 0)


class Cooldown(unittest.TestCase):
    def test_retry_after(self):
        self.assertEqual(quota.delay(None), 18000)
        self.assertEqual(quota.delay("NaN"), 18000)
        self.assertEqual(quota.delay("23.2"), 24)
        with patch("quota.time.time", return_value=0):
            self.assertEqual(quota.delay("Thu, 01 Jan 1970 00:01:00 GMT"), 60)

    def test_resume(self):
        with tempfile.TemporaryDirectory() as tmp:
            args = SimpleNamespace(
                out=Path(tmp),
                action="generate",
                follow=True,
                stages=1,
                turns=2,
                no_syntax_card=False,
                fixed_interface=False,
                optional_contracts=False,
                syntax_fix=False,
                fixed_rules=False,
                pair_match=False,
                pair_if=False,
            )
            job = ("tinfoil:example", "search", "python", 1)
            root = args.out / job[0] / "search/python/1/s1t0"
            marker = quota.marker(args.out, job[0])
            with (
                patch("quota.time.time", return_value=100),
                patch(
                    "tinfoil_worker.complete", side_effect=quota.Limited()
                ) as provider,
            ):
                self.assertIsNone(run.attempt(args, job))
                self.assertIsNone(run.attempt(args, job))
                provider.assert_called_once()
                self.assertFalse((root / "usage.json").exists())
                self.assertEqual(quota.remaining(marker), 18000)
                self.assertEqual(quota.remaining(quota.marker(args.out, "gpt-6")), 0)
            with (
                patch("quota.time.time", return_value=18100),
                patch(
                    "tinfoil_worker.complete",
                    return_value=("source", dict(input=12, output=1)),
                ) as provider,
            ):
                self.assertIsNone(run.attempt(args, job))
                run.save(root / "grade.json", dict(public_feedback=""))
                self.assertTrue(run.attempt(args, job))
                provider.assert_called_once()
                self.assertEqual(
                    json.loads((root / "usage.json").read_text())["input"], 12
                )


class Truncation(unittest.TestCase):
    def test_cutoff_consumes_turn_without_grading_empty_source(self):
        from tinfoil_worker import Truncated, parse_completion
        from verify_artifacts import inspect

        with self.assertRaises(Truncated) as error:
            parse_completion(
                dict(
                    model="m",
                    choices=[dict(finish_reason="length")],
                    usage=dict(prompt_tokens=10, completion_tokens=20, total_tokens=30),
                ),
                "m",
            )
        with tempfile.TemporaryDirectory() as tmp:
            args = SimpleNamespace(
                out=Path(tmp),
                action="grade",
                stages=1,
                turns=1,
                activity_check=False,
                rule_feedback=False,
                input_feedback=False,
                fixed_rules=False,
            )
            job = ("tinfoil:m", "search", "axiom", 1)
            folder = args.out / "tinfoil:m/search/axiom/1/s1t0"
            with patch("tinfoil_worker.complete", side_effect=error.exception):
                run.generate(folder, "search", "axiom", 1, "tinfoil:m", 0, "", "", True)
            with patch("grade.evaluate") as grader:
                self.assertTrue(run.work(args, job))
                grader.assert_not_called()
            self.assertEqual(inspect(folder, None), "missing_source")
            self.assertEqual(
                json.loads((folder / "usage.json").read_text())["output"], 20
            )
            grade = json.loads((folder / "grade.json").read_text())
            self.assertFalse(grade["correct"])
            self.assertEqual(grade["status"], "truncated")
            from report import summarize

            run.save(
                folder / "grade.json",
                dict(
                    grade,
                    status="scored",
                    correct=True,
                    passed=grade["total"],
                    public_feedback="",
                ),
            )
            with self.assertRaisesRegex(ValueError, "Truncation"):
                list(summarize(folder.parent, "axiom", 1, 1))
            self.assertTrue(grade["public_feedback"])


class ProviderErrors(unittest.TestCase):
    def test_codex_quota_only_on_failed_request(self):
        import subprocess

        with tempfile.TemporaryDirectory() as tmp:
            result = subprocess.CompletedProcess(
                [], 1, stdout="", stderr="You've hit your usage limit"
            )
            with patch("run.subprocess.run", return_value=result):
                with self.assertRaises(quota.Limited):
                    run.codex(Path(tmp), "model", "prompt")
                result.stderr = "authentication failed"
                with self.assertRaises(subprocess.CalledProcessError):
                    run.codex(Path(tmp), "model", "prompt")

    def test_shorter_concurrent_limit_cannot_clear_wait(self):
        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("quota.time.time", return_value=100),
        ):
            path = quota.marker(Path(tmp), "model")
            quota.pause(path, quota.Limited())
            quota.pause(path, quota.Limited("10"))
            self.assertEqual(quota.remaining(path), 18000)


class ReasoningBudget(unittest.TestCase):
    def test_freeze_budget(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            run.freeze_budget(root, 32768)
            run.freeze_budget(root, 32768)
            with self.assertRaises(ValueError):
                run.freeze_budget(root, 8192)

    def test_long_generation(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "s1t0"
            with patch(
                "tinfoil_worker.complete",
                return_value=("source", dict(input=20, output=9400)),
            ) as worker:
                run.generate(
                    path,
                    "search",
                    "python",
                    1,
                    "tinfoil:example",
                    0,
                    "",
                    "",
                    True,
                    max_tokens=32768,
                )
            self.assertEqual(worker.call_args.kwargs["max_tokens"], 32768)
            self.assertEqual(
                json.loads((path / "usage.json").read_text())["max_tokens"], 32768
            )
            run.freeze_budget(path, 8192)
            with self.assertRaises(ValueError):
                run.freeze_budget(path, 32768)

    def test_guard_rejects_passing_code_with_changed_contract(self):
        from report import summarize

        with tempfile.TemporaryDirectory() as tmp:
            args = SimpleNamespace(
                out=Path(tmp),
                action="grade",
                stages=1,
                turns=1,
                activity_check=False,
                rule_feedback=False,
                input_feedback=False,
                fixed_rules=False,
                preserve_search=True,
            )
            job = ("tinfoil:example", "search", "axiom", 1)
            root = args.out / "tinfoil:example/search/axiom/1"
            path = root / "s1t0"
            path.mkdir(parents=True)
            run.save(
                path / "usage.json", dict(input=10, output=20, cached=None, seconds=1)
            )
            (path / "solution.ax").write_text(API["axiom"] + " {return 0;}")
            good = dict(
                correct=True,
                status="scored",
                public_feedback="",
                passed=584,
                total=584,
                lines=1,
                bytes=10,
                public_seconds=0,
            )
            with patch("grade.evaluate", return_value=good.copy()):
                self.assertTrue(run.work(args, job))
            grade = json.loads((path / "grade.json").read_text())
            self.assertFalse(grade["correct"])
            self.assertEqual(grade["status"], "changed_contract")
            self.assertTrue(grade["public_feedback"])
            with self.assertRaises(ValueError):
                list(summarize(root, "axiom", 1, 1))
            run.save(path / "grade.json", dict(good, preserve_search=True))
            with self.assertRaises(ValueError):
                list(summarize(root, "axiom", 1, 1, preserve_search=True))
