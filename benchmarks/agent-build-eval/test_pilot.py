import hashlib
import json
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from cases import PUBLIC, cases, money, sessions
from generate import parse_grok
from grade import Rejected, compare, evaluate, repair_feedback, strict_success
from report import summarize
from run import save, schedule
from types import SimpleNamespace
from threading import Event
from tasks import LANGUAGES, prompt


class Oracles(unittest.TestCase):
    def test_examples(self):
        self.assertEqual(
            [money(*row) for group in PUBLIC["money"] for row in group],
            [[15], [], [3, 4], [2, 0, 1], [2, 3]],
        )
        self.assertEqual(money(6, 7, 5000, 1, 0, []), [4, 3])
        self.assertEqual(money(3, 0, 10**6 + 1, 2, 0, []), [])
        self.assertEqual(money(4, 0, 0, 2, 0, [10**9 + 1, 1]), [])
        self.assertEqual(money(4, 10, 0, 1, 0, [1, 2, 3]), [])
        self.assertEqual(money(5, 4, 0, 1, 0, [1, 0, 1, 1]), [2, 0, 1, 1])

    def test_valid_allocations_must_return_shares(self):
        # A sum check guarded by a nonempty output misses dropped allocations.
        for count in range(1, 17):
            for amount in (0, 1, count, 10**9):
                quotient, remainder = divmod(amount, count)
                expected = [quotient + (i < remainder) for i in range(count)]
                self.assertEqual(money(5, amount, 0, 1, 0, [1] * count), expected)

    def test_conservation(self):
        for _, args, expected in cases("money", 3):
            if args[0] in (4, 5, 6) and expected:
                self.assertEqual(sum(expected), args[1])
                self.assertTrue(all(v >= 0 for v in expected))

    def test_activities_change_only_the_requested_flag(self):
        # Independent of the transition table. Offsets from 2 encode open activities.
        for flags in range(4):
            for event, bit, opening in [
                (10, 1, True),
                (11, 1, False),
                (12, 2, True),
                (13, 2, False),
            ]:
                state = {"B": 2 + flags, "other": 3}
                updated = flags | bit if opening else flags & ~bit
                self.assertEqual(
                    sessions(1, state, event, "B"),
                    dict(
                        server=1,
                        sessions={"B": 2 + updated, "other": 3},
                        accepted=flags != updated,
                    ),
                )
                self.assertEqual(state, {"B": 2 + flags, "other": 3})

    def test_coordinator(self):
        server, state = 0, {}
        for event, key, accepted, status in [
            (1, "", True, None),
            (7, "a", True, 1),
            (10, "a", False, 1),
            (9, "a", True, 2),
            (10, "a", True, 3),
            (12, "a", True, 5),
            (11, "a", True, 4),
            (13, "a", True, 2),
            (8, "a", True, None),
            (7, "a", True, 1),
            (2, "", True, 1),
            (5, "", False, 1),
            (1, "", False, 1),
        ]:
            result = sessions(server, state, event, key)
            self.assertIs(result["accepted"], accepted)
            self.assertEqual(result["sessions"].get("a"), status)
            server, state = result["server"], result["sessions"]
        self.assertEqual(server, 4)

    def test_activity_examples_are_separate_from_hidden_rows(self):
        from cases import activity_examples

        probes = list(activity_examples())
        self.assertEqual(len(probes), 16)
        existing = [row for _, row, _ in cases("sessions", 3)]
        for group, args, expected in probes:
            self.assertEqual(group, "activity")
            self.assertNotIn(args, existing)
            self.assertEqual(sessions(*args), expected)

    def test_optional_contract_request_is_isolated(self):
        for lang in LANGUAGES:
            normal = prompt("sessions", lang, 3)
            alternate = prompt("sessions", lang, 3, optional_contracts=True)
            self.assertEqual(
                normal.replace(
                    " Include meaningful behavioral postconditions of your own.", ""
                ),
                alternate,
            )
        self.assertIn(
            "verified-release", prompt("sessions", "axiom", 1, optional_contracts=True)
        )
        with self.assertRaises(ValueError):
            prompt("sessions", "axiom", 1, fixed=True, optional_contracts=True)

    def test_stage_retention(self):
        for task in PUBLIC:
            prior = []
            for stage in range(1, 4):
                rows = cases(task, stage)
                hidden = [r for r in rows if r[0] != "public"]
                self.assertEqual(hidden[: len(prior)], prior)
                self.assertGreater(len(hidden), len(prior))
                self.assertFalse(
                    set(repr(r[1]) for r in hidden)
                    & set(repr(r[1]) for r in rows if r[0] == "public")
                )
                prior = hidden

    def test_prompts(self):
        for lang in LANGUAGES:
            self.assertNotIn("basis points", prompt("money", lang, 1))
            self.assertIn("basis points", prompt("money", lang, 3))
            self.assertNotIn("__proto__", prompt("sessions", lang, 3))

    def test_axiom_syntax_card(self):
        axiom = prompt("money", "axiom", 1)
        self.assertIn("There is no implies", axiom)
        self.assertIn("let name: Type = expr;", axiom)
        self.assertLess(
            axiom.index("There is no implies"), axiom.index("statically verified")
        )
        for lang in ("python", "typescript", "rust"):
            self.assertNotIn("There is no implies", prompt("money", lang, 1))


class Scheduler(unittest.TestCase):
    def test_slow_trial_does_not_block_independent_repair(self):
        repaired = Event()
        calls = []

        def worker(args, trial):
            if trial == "slow":
                self.assertTrue(repaired.wait(8))
                return True
            calls.append(trial)
            if len(calls) == 1:
                return False
            repaired.set()
            return True

        with patch("run.work", side_effect=worker):
            schedule(SimpleNamespace(jobs=2, follow=True), ["slow", "fast"])
        self.assertEqual(calls, ["fast", "fast"])


class Scoring(unittest.TestCase):
    def test_syntax_repair_retains_raw_draft_and_rejects_missing_results(self):
        from run import fix_draft

        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("run.subprocess.run") as command,
        ):
            folder = Path(tmp)
            command.return_value.returncode = 0
            command.return_value.stdout = json.dumps(
                dict(
                    status="parsed", fixes_applied=["replace"], fixed_source="corrected"
                )
            )
            self.assertEqual(fix_draft(folder, "original"), "corrected")
            self.assertEqual((folder / "draft.txt").read_text(), "original")
            command.return_value.stdout = json.dumps(
                dict(status="parsed", fixes_applied=["replace"], fixed_source=None)
            )
            with self.assertRaises(ValueError):
                fix_draft(folder, "original")
            command.return_value.returncode = 1
            command.return_value.stdout = json.dumps(
                dict(status="error", diagnostics=[{"id": "AX-PARSE-001"}])
            )
            self.assertEqual(fix_draft(folder, "original"), "original")
            command.return_value.stdout = "{}"
            with self.assertRaises(ValueError):
                fix_draft(folder, "original")

    def test_malformed_or_missing_rows(self):
        rows = [("1", (), [1])]
        for bad in ("", "[1]\n[1]"):
            with self.assertRaises(Rejected):
                compare(rows, bad)
        for bad in ("true", "[true]", "null", "not JSON"):
            self.assertTrue(compare(rows, bad))

    def test_no_hidden_feedback(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "solution.py").write_text(
                "def calculate(*args): return [15] if args[0]==1 else []"
            )
            grade = evaluate(root, "money", "python", 1)
            self.assertFalse(grade["correct"])
            self.assertEqual(grade["public_feedback"], "")
            self.assertIn("first_failure", grade)

    def test_activity_feedback_excludes_hidden_examples(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "solution.py").write_text("""
def step(server, sessions, event, key):
    if event==1: server=1
    if event==7: sessions={key:1}
    if event==11: sessions={key:4}
    return dict(server=server,sessions=sessions,accepted=event in (1,7,11))
""")
            before = evaluate(root, "sessions", "python", 3)
            after = evaluate(root, "sessions", "python", 3, activity_check=True)
            self.assertEqual(before["public_feedback"], "")
            self.assertIn("demo", after["public_feedback"])
            self.assertNotIn('"B"', after["public_feedback"])
            self.assertGreater(after["activity_failures"], 0)
            for key in ("passed", "total", "first_failure", "failures_by_stage"):
                self.assertEqual(before[key], after[key])

    def test_hidden_crash(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "solution.py").write_text(
                "def calculate(*args): raise SystemExit(9) if args[5] else ValueError()"
            )
            grade = evaluate(root, "money", "python", 1)
            self.assertFalse(grade["correct"])
            self.assertEqual(grade["status"], "hidden_runtime_error")
            self.assertNotIn("Exit 9", grade["public_feedback"])

    def test_parse_grok_usage(self):
        text, usage = parse_grok(
            json.dumps(
                {
                    "text": "fn f() -> U64 { return 1; }",
                    "subtype": "success",
                    "is_error": False,
                    "stopReason": "end_turn",
                    "usage": {
                        "input_tokens": 10,
                        "cache_read_input_tokens": 4,
                        "output_tokens": 6,
                    },
                }
            )
        )
        self.assertIn("return 1", text)
        self.assertEqual(usage["input"], 14)
        self.assertEqual(usage["cached"], 4)
        self.assertEqual(usage["output"], 6)
        with self.assertRaises(ValueError):
            parse_grok(
                json.dumps(
                    {
                        "text": "",
                        "subtype": "success",
                        "is_error": False,
                        "usage": {"output_tokens": 1},
                    }
                )
            )

    def test_repair_feedback_keeps_two_errors(self):
        raw = json.dumps(
            {
                "status": "error",
                "diagnostics": [
                    {"severity": "warning", "id": "AX-SPEC-001", "message": "skip"},
                    {
                        "severity": "error",
                        "id": "AX-PROOF-001",
                        "message": "one",
                        "location": {"line": 4},
                        "expected_predicate": "result == 1",
                        "suggested_fix_kind": "fix_body_or_strengthen_callee_ensures",
                        "solver_counterexample": {"x": 0},
                    },
                    {
                        "severity": "error",
                        "id": "AX-PARSE-001",
                        "message": "two",
                        "location": {"line": 8},
                    },
                    {"severity": "error", "id": "AX-TYPE-006", "message": "three"},
                ],
            }
        )
        out = json.loads(repair_feedback(raw, "a\nb\nc\nreturn x;"))
        self.assertEqual(out["diagnostics"][0]["source"], "return x;")
        self.assertEqual(out["status"], "error")
        self.assertEqual([d["message"] for d in out["diagnostics"]], ["one", "two"])
        self.assertEqual(out["diagnostics"][0]["line"], 4)
        self.assertEqual(out["diagnostics"][0]["solver_counterexample"], {"x": 0})
        self.assertNotIn("three", repair_feedback(raw))
        self.assertEqual(repair_feedback("not json"), "not json")

    def test_missing_test_evidence(self):
        from verify_artifacts import tests_pass

        good = dict(status="ok", passed=1, failed=0, tests=[dict(status="ok")])
        self.assertTrue(tests_pass(dict(exit_code=0, result=good)))
        for change in [
            dict(tests=[]),
            dict(passed=True),
            dict(failed=None),
            dict(tests=[{}]),
            dict(failed=1),
        ]:
            self.assertFalse(tests_pass(dict(exit_code=0, result=good | change)))
        self.assertFalse(tests_pass(dict(exit_code=None, result=good)))

    def test_timeout_stays_incomplete_until_retried(self):
        from verify_artifacts import invoke
        import subprocess

        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("verify_artifacts.compiler_digest", return_value="abc"),
            patch(
                "verify_artifacts.subprocess.run",
                side_effect=subprocess.TimeoutExpired("check", 120),
            ) as run,
        ):
            for retry, calls in [(False, 1), (False, 1), (True, 2)]:
                result = invoke(Path(tmp), "check", "check", retry_timeouts=retry)
                self.assertIsNone(result["exit_code"])
                self.assertEqual(result["result"]["status"], "timeout")
                self.assertEqual(run.call_count, calls)

    def test_strict_evidence_is_required(self):
        good = dict(
            status="ok",
            verification=dict(proved=3, failed=0, unknown=0, solver="Z3"),
            diagnostics=[],
            verification_manifest=dict(
                not_checked=[],
                proved_statically=["integer_overflow", "requires_ensures_contracts"],
            ),
        )
        self.assertTrue(strict_success(good))
        self.assertFalse(strict_success({"status": "ok"}))
        for field in good["verification"]:
            proof = good["verification"].copy()
            del proof[field]
            self.assertFalse(strict_success(dict(good, verification=proof)))
        for wrong in [
            dict(failed=1),
            dict(unknown=1),
            dict(proved=False),
            dict(unknown=None),
        ]:
            self.assertFalse(
                strict_success(dict(good, verification=good["verification"] | wrong))
            )
        self.assertFalse(
            strict_success(dict(good, diagnostics=[{"severity": "error"}]))
        )
        skipped = good["verification_manifest"] | dict(
            not_checked=["smt_proofs_skipped"]
        )
        self.assertFalse(strict_success(dict(good, verification_manifest=skipped)))

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "solution.ax").write_text("")
            with patch("grade.subprocess.run") as run:
                run.return_value.returncode = 1
                run.return_value.stdout = json.dumps(good)
                result = evaluate(root, "money", "axiom", 1)
                self.assertFalse(result["correct"])
                self.assertIn("exited 1", result["public_feedback"])
                self.assertEqual(run.call_count, 1)

    def test_truncated_or_unmetered_grok_response_is_rejected(self):
        for reason, usage in [
            ("max_tokens", dict(input_tokens=5, output_tokens=6)),
            ("end_turn", dict(output_tokens=6)),
            ("end_turn", dict(input_tokens=1, output_tokens=2, total_tokens=10)),
        ]:
            with self.assertRaises(ValueError):
                parse_grok(
                    json.dumps(
                        dict(
                            is_error=False,
                            subtype="success",
                            text="sample",
                            stopReason=reason,
                            usage=usage,
                        )
                    )
                )

    def test_incomplete_proof(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "solution.ax").write_text("")
            with patch(
                "grade.command",
                return_value=json.dumps(
                    dict(status="ok", verification=dict(failed=0, unknown=1))
                ),
            ):
                grade = evaluate(root, "sessions", "axiom", 1)
            self.assertFalse(grade["correct"])
            self.assertEqual(grade["status"], "build_or_public_error")

    def test_missing_repair_and_usage(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            folder = root / "s1t0"
            folder.mkdir()
            (folder / "solution.py").write_text("def calculate():\n    return []\n")
            save(folder / "usage.json", dict(input=10, output=2, cached=1, seconds=1))
            save(
                folder / "grade.json",
                dict(public_feedback="compile", correct=False, public_seconds=1),
            )
            self.assertEqual(list(summarize(root, "python", 1, 2)), [])

    def test_adapters(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            for ext, src in [
                (
                    "ts",
                    "export function calculate(...args: any[]): number[] {return args[0]===1?[15]:[];}",
                ),
                (
                    "rs",
                    "pub fn calculate(op:u64,_:u64,_:u64,_:u64,_:u64,_:Vec<u64>) -> Vec<u64> {if op==1{vec![15]}else{vec![]}}",
                ),
            ]:
                (root / ("solution." + ext)).write_text(src)
                grade = evaluate(
                    root, "money", "typescript" if ext == "ts" else "rust", 1
                )
                self.assertEqual(grade["status"], "scored", grade)
                self.assertFalse(grade["correct"])
                self.assertEqual(grade["public_feedback"], "")


class Baseline(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name) / "stages.csv"
        rows = [
            "model,task,language,trial,stage,correct,first_pass,regression,lost_build,attempts,input_tokens,output_tokens,seconds"
        ]
        for lang in LANGUAGES:
            for trial in range(1, 6):
                for stage in range(1, 4):
                    passed = lang == "rust" or (lang != "axiom" and trial < 5)
                    rows.append(
                        f"model,sessions,{lang},{trial},{stage},{passed},{passed},False,False,1,10,5,1"
                    )
        self.path.write_text("\n".join(rows))
        self.references = {
            self.path: hashlib.sha256(self.path.read_bytes()).hexdigest()
        }

    def test_frozen_matrix(self):
        from baseline import metrics, original, suite

        for task in ("sessions", "money"):
            self.assertEqual(len(suite(task)), 3)

        def load(model):
            return original(model, "sessions", "axiom", self.references)

        self.assertIsNone(metrics(load("model"))["tokens_per_success"])
        with self.assertRaisesRegex(ValueError, "No complete baseline"):
            load("missing")
        self.path.write_text(self.path.read_text() + "\n")
        with self.assertRaisesRegex(ValueError, "Baseline changed"):
            load("model")
        with patch("baseline.cases", return_value=[]), self.assertRaises(ValueError):
            suite("money")

    def test_correctness_parity_is_independent_of_cost(self):
        from baseline import original, metrics, parity

        key = ("model", "sessions", "axiom")
        score = metrics(original(*key, self.references))
        self.assertFalse(parity(*key, score, self.references)["met"])
        self.assertIsNone(parity(*key, score, self.references)["tokens"])
        cheap = dict(score, trials=4, input=1, output=1, seconds=1)
        self.assertFalse(parity(*key, cheap, self.references)["met"])
        costly = dict(score, trials=5, input=1000000, seconds=2000)
        result = parity(*key, costly, self.references)
        self.assertEqual(result["peer"], "rust")
        self.assertTrue(result["met"])
        self.assertFalse(result["tokens"])
        self.assertFalse(result["time"])

    def test_missing_or_unverified_stage_is_rejected(self):
        from baseline import candidate, suite

        totals = suite("sessions")
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            trials = root / "model" / "sessions" / "axiom"
            for i in range(1, 6):
                (trials / str(i)).mkdir(parents=True)
            with self.assertRaises(ValueError):
                candidate(root, "model", "sessions", "axiom")
            p = trials / "1" / "s1t0"
            p.mkdir()
            (p / "solution.ax").write_text("")
            save(
                p / "usage.json",
                dict(input=1, cached=0, output=1, seconds=1, model="model"),
            )
            grade = dict(
                correct=True,
                status="scored",
                passed=totals[1],
                total=totals[1],
                public_seconds=1,
                public_feedback="",
                lines=0,
                bytes=0,
            )
            save(p / "grade.json", grade)
            save(p / "check.json", dict(exit_code=0, result={"status": "ok"}))
            with self.assertRaisesRegex(ValueError, "strict verification"):
                candidate(root, "model", "sessions", "axiom")
            save(p / "grade.json", grade | dict(public_feedback="repair"))
            with self.assertRaisesRegex(ValueError, "Inconsistent grade"):
                list(summarize(trials / "1", "axiom", 1, 2))

    def test_fixed_interface_supplies_only_declarations(self):
        from tasks import interface
        from run import generate

        with (
            tempfile.TemporaryDirectory() as tmp,
            patch("run.codex", return_value=("ensures (false) {}", {})),
        ):
            folder = Path(tmp) / "s1t0"
            generate(folder, "sessions", "axiom", 1, "model", 0, "", "", True, True)
            self.assertEqual(
                (folder / "solution.ax").read_text(),
                interface("sessions") + "ensures (false) {}\n",
            )
            self.assertTrue(
                (folder / "prompt.txt").read_text().endswith(interface("sessions"))
            )
        with self.assertRaises(ValueError):
            prompt("sessions", "python", 1, fixed=True)


class FixedRules(unittest.TestCase):
    def test_public_tables_and_contract_growth(self):
        from tasks import RULES
        from session_contract import TRANSITIONS
        from cases import activity_examples

        for _, (_, current, event, key), expected in activity_examples():
            target = TRANSITIONS[event][current[key] - 2]
            self.assertEqual(target is not None, expected["accepted"])
            self.assertEqual(target or current[key], expected["sessions"][key])
        for task, counts in [
            ("sessions", [12, 18, 30]),
            ("cache", [2, 5, 10]),
            ("inventory", [6, 11, 17]),
        ]:
            previous = ""
            for stage, count in enumerate(counts, 1):
                policy = RULES[task]
                declaration = policy.prefix(stage)
                self.assertTrue(declaration.startswith(previous))
                self.assertTrue(declaration.endswith("{\n"))
                self.assertEqual(
                    declaration.count("requires ("), 2 if task == "inventory" else 0
                )
                self.assertEqual(count, declaration.count("ensures ("))
                previous = declaration.removesuffix("{\n")
                for lang in LANGUAGES:
                    request = prompt(task, lang, stage, fixed_rules=True)
                    self.assertIn(policy.public_rules(stage), request)
                    self.assertNotIn("postconditions of your own", request)

    def test_cache_boundaries(self):
        from cases import cache

        self.assertEqual(cache(3, 7, 8, 0, 0, True), 1)
        self.assertEqual(cache(3, 8, 8, 9, 7, True), 0)
        self.assertEqual(cache(3, 8, 8, 8, 8, True), 3)
        self.assertEqual(cache(3, 8, 8, 8, 8, False), 0)
        self.assertEqual(cache(2, 8, 8, 9, 0, True), 2)

    def test_missing_or_changed_rules_block_reports(self):
        from run import main

        with tempfile.TemporaryDirectory() as tmp:
            args = ["run.py", "report", tmp, "--tasks", "cache", "--fixed-rules"]
            with patch("sys.argv", args), patch("sys.stderr"):
                with self.assertRaises(SystemExit):
                    main()
                save(Path(tmp) / "cache-rules.json", [])
                with self.assertRaises(SystemExit):
                    main()

    def test_no_contract_mode_mixing(self):
        for args in [{"optional_contracts": True}, {"fixed": True}]:
            with self.assertRaises(ValueError):
                prompt("sessions", "axiom", 2, fixed_rules=True, **args)
        with self.assertRaises(ValueError):
            prompt("money", "axiom", 2, fixed_rules=True)

    def test_activity_feedback_covers_all_affected_events_only(self):
        from session_contract import activity_feedback, obligations

        predicates = [c.strip()[9:-1] for c in obligations(3)]
        errors = [
            dict(id="AX-PROOF-001", expected_predicate=predicates[i])
            for i in [18, 18, 20, 29]
        ]
        feedback = activity_feedback(errors)
        self.assertEqual(feedback.count("event 10,"), 4)
        self.assertEqual(feedback.count("event 13,"), 4)
        self.assertNotIn("event 11,", feedback)
        self.assertIn("event 10, current status 4 -> accept and set status 5", feedback)
        self.assertIsNone(activity_feedback([]))
        self.assertIsNone(activity_feedback(errors + [{"id": "AX-PARSE-001"}]))
        self.assertIsNone(
            activity_feedback(
                [dict(id="AX-PROOF-001", expected_predicate=predicates[0])]
            )
        )

    def test_pair_hints_only_change_axiom_final_stage(self):
        for mode in ["pair_match", "pair_if"]:
            for lang in LANGUAGES:
                for stage in (1, 2, 3):
                    original = prompt("sessions", lang, stage, fixed_rules=True)
                    hinted = prompt(
                        "sessions", lang, stage, fixed_rules=True, **{mode: True}
                    )
                    if lang != "axiom" or stage != 3:
                        self.assertEqual(original, hinted)
                    else:
                        self.assertIn("per accepted pair", hinted)
                        self.assertEqual(
                            "match (action, current)" in hinted, mode == "pair_match"
                        )

    def test_inventory_conservation_and_atomicity(self):
        rows = cases("inventory", 3)
        self.assertEqual(len(rows), 145 * 6 * 4 * 10)
        self.assertEqual(len({args for _, args, _ in rows}), len(rows))
        for _, args, out in rows:
            stock, left, right, event, slot, qty = args
            balances = out["stock"], out["left"], out["right"]
            self.assertEqual(out["accepted"], balances != args[:3])
            self.assertGreaterEqual(min(balances), 0)
            self.assertLessEqual(max(balances[1:]), 5)
            self.assertLessEqual(sum(balances), 8)
            if out["accepted"]:
                self.assertGreater(qty, 0)
                self.assertIn(slot, (0,) if event == 4 else (1, 2))
                change = {3: -qty, 4: qty}.get(event, 0)
                self.assertEqual(sum(balances), stock + left + right + change)
                if event in (1, 2, 3, 6):
                    self.assertEqual(balances[3 - slot], args[3 - slot])
                if event == 6:
                    self.assertEqual(balances[slot], qty)

    def test_inventory_rejections_and_reversals(self):
        from cases import inventory

        state = (8, 0, 0)
        for request, expected in [
            ((1, 1, 5), (3, 5, 0, True)),
            ((1, 2, 4), (3, 5, 0, False)),
            ((5, 1, 3), (3, 2, 3, True)),
            ((6, 2, 3), (3, 2, 3, False)),
            ((6, 2, 1), (5, 2, 1, True)),
            ((3, 1, 2), (5, 0, 1, True)),
            ((4, 0, 3), (5, 0, 1, False)),
            ((4, 0, 2), (7, 0, 1, True)),
            ((2, 2, 1), (8, 0, 0, True)),
        ]:
            result = inventory(*state, *request)
            state = result["stock"], result["left"], result["right"]
            self.assertEqual((*state, result["accepted"]), expected)

    def test_input_feedback_keeps_public_arguments_and_preserves_verdict(self):
        from grade import parameter_names

        names = parameter_names("inventory")
        self.assertEqual(names, ["stock", "left", "right", "event", "slot", "qty"])
        self.assertEqual(
            parameter_names("sessions"), ["server", "sessions", "event", "key"]
        )
        model = {f"internal{i}": i for i in range(8)}
        model.update(dict.fromkeys(names, 0))
        raw = json.dumps(
            {
                "status": "error",
                "diagnostics": [{"id": "AX-PROOF-001", "solver_counterexample": model}],
            }
        )
        original = json.loads(repair_feedback(raw))
        prioritized = json.loads(repair_feedback(raw, input_names=names))
        self.assertEqual(original["status"], prioritized["status"])
        self.assertNotIn("qty", original["diagnostics"][0]["solver_counterexample"])
        diag = prioritized["diagnostics"][0]
        self.assertEqual(diag["id"], "AX-PROOF-001")
        self.assertEqual(diag["omitted_bindings"], 6)
        self.assertEqual(len(diag["solver_counterexample"]), 8)
        for name in names:
            self.assertEqual(diag["solver_counterexample"][name], 0)
