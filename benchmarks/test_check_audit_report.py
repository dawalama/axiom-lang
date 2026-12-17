import unittest

from check_audit_report import SHORTLIST, check_mutations, check_publication, verify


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

    def test_publication_requires_complete_current_counts(self):
        models = {SHORTLIST: dict(proved=7)}
        page = (f'<td data-model="{SHORTLIST}">7</td> Axiom v1 with Z3 '
                '7 proof obligations verified 7 obligations with zero failed and zero unknown '
                'four-project model catches 2 of 2 mutations')
        readme = 'proves 7 obligations 2/2 killed'
        mutation = dict(status="ok", profile="verified-release", mutants_total=2,
                        mutants_killed=2, mutants_survived=0, mutants_inconclusive=0,
                        surviving_mutants=[])
        check_publication(page, readme, models, mutation, "1")
        with self.assertRaises(ValueError):
            check_mutations(page, readme, models[SHORTLIST], mutation, "state")
        for old, new in [('>7<', '>6<'), ('7 proof', '6 proof'), ('7 obligations', '6 obligations'),
                         ('2 of 2', '1 of 2'), ('v1', 'v0'), (SHORTLIST, 'missing.ax')]:
            with self.subTest(old=old), self.assertRaises(ValueError):
                check_publication(page.replace(old, new), readme, models, mutation, "1")
        with self.assertRaises(ValueError):
            check_publication(page, readme.replace('2/2', '1/2'), models, mutation, "1")
        for change in (dict(mutants_inconclusive=1), dict(mutants_survived=1),
                       dict(mutants_killed=1), dict(status="warning"), dict(profile="dev")):
            with self.subTest(change=change), self.assertRaises(ValueError):
                check_publication(page, readme, models, {**mutation, **change}, "1")
