"""Regression checks for evidence that depends on more than the entry file."""

import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from verify_artifacts import inspect, invoke, tests_pass


class ImportedEvidence(unittest.TestCase):
    def test_imported_checks_and_both_diff_inputs_are_fresh(self):
        from subprocess import CompletedProcess

        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("verify_artifacts.compiler_digest", return_value="build"),
        ):
            folder = Path(tmp)
            imported = folder / "entry.txt"
            imported.write_text('import "helper.ax";')
            direct = folder / "other.txt"
            direct.write_text("fn f() -> U64 {return 0;}")
            for args in [
                ("check", imported),
                ("diff", imported, direct),
                ("diff", direct, imported),
                ("audit", "--mutations", imported),
                ("test", imported),
            ]:
                with (
                    self.subTest(args=args),
                    patch(
                        "verify_artifacts.subprocess.run",
                        side_effect=[
                            CompletedProcess([], 0, '{"status":"ok"}', ""),
                            CompletedProcess([], 1, '{"status":"error"}', ""),
                        ],
                    ) as proc,
                ):
                    self.assertEqual(invoke(folder, "proof", *args)["exit_code"], 0)
                    self.assertEqual(invoke(folder, "proof", *args)["exit_code"], 1)
                    self.assertEqual(proc.call_count, 2)

    def test_changed_dependency_invalidates_a_passing_check(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            src = folder / "solution.ax"
            dep = folder / "dep.ax"
            src.write_text('import "dep.ax";\n')
            original = "pub fn bump(x: U64) -> U64 requires (x < 10) ensures (result == x + 1) { return x + 1; }\n"
            dep.write_text(
                original
                + "@test\nfn example() -> Unit { assert(bump(1) == 2); return (); }\n"
            )
            self.assertEqual(inspect(folder, None), "checked")
            self.assertTrue(
                tests_pass(json.loads((folder / "test.json").read_text()), ["example"])
            )
            dep.write_text(original.replace("return x + 1", "return x"))
            self.assertEqual(inspect(folder, None), "rejected")
            dep.unlink()
            self.assertEqual(inspect(folder, None), "rejected")
            failure = json.loads((folder / "check.json").read_text())
            self.assertEqual(failure["result"]["diagnostics"][0]["id"], "AX-IO-001")

    def test_bad_discovery_or_incomplete_runtime_results_cannot_pass(self):
        good = dict(
            exit_code=0,
            result=dict(
                status="ok", passed=1, failed=0, tests=[dict(name="a", status="ok")]
            ),
        )
        self.assertFalse(tests_pass(good, ["a", "b"]))
        self.assertFalse(tests_pass(good, ["b"]))
        evidence = {
            "check": good,
            "diff": dict(
                exit_code=0,
                result=dict(comparison_complete=True, spec_approval_required=False),
            ),
            "audit": dict(
                exit_code=0,
                result=dict(
                    status="ok",
                    mutants_total=1,
                    mutants_killed=1,
                    mutants_survived=0,
                    mutants_inconclusive=0,
                ),
            ),
            "test": good,
        }

        def result(folder, name, *args, **kwargs):
            return evidence[name]

        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("verify_artifacts.invoke", side_effect=result),
            patch("verify_artifacts.strict_success", return_value=True),
            patch.object(Path, "read_bytes", return_value=b'import "dep.ax";'),
            patch.object(Path, "read_text", return_value='import "dep.ax";'),
        ):
            for items in (
                None,
                [],
                [{"kind": "fn"}],
                [{"kind": "unknown"}],
                [dict(kind="fn", name="b", is_test=True)],
            ):
                evidence["ast"] = dict(exit_code=0, result=dict(items=items))
                self.assertEqual(inspect(Path(tmp), None), "test_incomplete")
