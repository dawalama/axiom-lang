import unittest

from check_audit_report import GROW_BOUNDARY, SHORTLIST, check_counterexample, check_mutations, check_publication, verify, verify_contracts


class AuditReportTests(unittest.TestCase):
    def test_verification_requires_complete_success(self):
        counts = dict(proved=7, failed=0, unknown=0, solver="Z3")
        self.assertEqual(verify(dict(status="ok", verification=counts)), counts)
        for change in (dict(failed=1), dict(unknown=1), dict(proved=0),
                       dict(proved=True), dict(solver="")):
            with self.subTest(change=change), self.assertRaises(ValueError):
                verify(dict(status="ok", verification={**counts, **change}))
        with self.assertRaises(KeyError):
            verify(dict(status="ok", verification=dict(proved=7, failed=0)))
        with self.assertRaises(ValueError):
            verify(dict(status="error", verification=counts))

    def test_contract_replay_requires_explicit_evidence(self):
        counts = dict(proved=2, failed=0, unknown=0, solver="Z3")
        report = dict(status="ok", verification=counts, public_without_ensures=[],
                      audit=dict(mode="contracts", unique=None),
                      verification_manifest=dict(proved_statically=["contract_only_calls"]))
        self.assertEqual(verify_contracts(report), counts)
        for change in (dict(audit={}), dict(public_without_ensures=["bare"]),
                       dict(verification_manifest=dict(proved_statically=[])),
                       dict(verification=dict(counts, unknown=1))):
            with self.subTest(change=change), self.assertRaises(ValueError):
                verify_contracts({**report, **change})
        with self.assertRaises(KeyError):
            verify_contracts(dict(status="ok", verification=counts))

    def test_publication_requires_complete_current_counts(self):
        models = {SHORTLIST: dict(proved=7)}
        page = ('Audits · Axiom v1</span> <span data-model-count>1</span> '
                f'<td data-model="{SHORTLIST}">7</td> Axiom v1 with Z3 '
                '7 proof obligations verified 7 obligations with zero failed and zero unknown '
                'four-project model catches 2 of 2 mutations')
        readme = 'proves 7 obligations 2/2 killed'
        mutation = dict(status="ok", profile="verified-release", mutants_total=2,
                        mutants_killed=2, mutants_survived=0, mutants_inconclusive=0,
                        surviving_mutants=[], mutants_skipped=0)
        check_publication(page, readme, models, mutation, "1")
        with self.assertRaises(ValueError):
            check_mutations(page, readme, models[SHORTLIST], mutation, "state")
        for old, new in [('>7<', '>6<'), ('7 proof', '6 proof'), ('7 obligations', '6 obligations'),
                         ('2 of 2', '1 of 2'), ('Audits · Axiom v1', 'Audits · Axiom v0'),
                         ('data-model-count>1', 'data-model-count>2'),
                         ('v1 with Z3', 'v0 with Z3'), (SHORTLIST, 'missing.ax')]:
            with self.subTest(old=old), self.assertRaises(ValueError):
                check_publication(page.replace(old, new), readme, models, mutation, "1")
        with self.assertRaises(ValueError):
            check_publication(page, readme.replace('2/2', '1/2'), models, mutation, "1")
        for change in (dict(mutants_skipped=1), dict(mutants_inconclusive=1), dict(mutants_survived=1),
                       dict(mutants_killed=1), dict(status="warning"), dict(profile="dev")):
            with self.subTest(change=change), self.assertRaises(ValueError):
                check_publication(page, readme, models, {**mutation, **change}, "1")

    def test_only_reviewed_boundary_survives_full_shortlist_audit(self):
        fn, change = GROW_BOUNDARY
        survivor = dict(function=fn, mutation=change)
        report = dict(status="warning", profile="verified-release", mutants_total=67,
                      mutants_killed=66, mutants_survived=1, mutants_inconclusive=0,
                      mutants_skipped=0, surviving_mutants=[survivor])
        def check(data):
            check_mutations("four-project model catches 66 of 67 mutations",
                            "proves 313 obligations 66/67 killed", dict(proved=313),
                            data, "four-project")
        check(report)
        for replacement in ([], [dict(survivor, function="other")],
                            [dict(survivor, mutation="different")]):
            with self.assertRaises(ValueError):
                check(dict(report, surviving_mutants=replacement))

    def test_rdc_requires_the_expected_counterexample(self):
        witness = {"Assignment.claimed": "TaskId::First", "Assignment.spawned": "TaskId::Second",
                   "Assignment.spawn_project": "Project::Beta"}
        error = dict(id="AX-PROOF-001", category="postcondition_violation",
                     solver_counterexample=witness)
        report = dict(status="error", verification=dict(failed=1, unknown=0), diagnostics=[error])
        check_counterexample(1, report)
        for status, data in [(0, report), (1, dict(report, diagnostics=[])),
                             (1, dict(report, verification=dict(failed=1, unknown=1))),
                             (1, dict(report, diagnostics=[dict(error, solver_counterexample={})]))]:
            with self.assertRaises(ValueError):
                check_counterexample(status, data)
