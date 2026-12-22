import json
import unittest
from itertools import product

import grade
import resolver_task as resolver
from cases import cases
from tasks import prompt


class Resolver(unittest.TestCase):
    def test_stages(self):
        prior = []
        for stage in range(1, 6):
            rows = cases("resolver", stage)
            self.assertEqual(rows[:len(prior)], prior)
            self.assertEqual(len(rows), len({json.dumps(args) for _, args, _ in rows}))
            for language, signature in resolver.API.items():
                text = prompt("resolver", language, stage)
                self.assertIn(signature, text)
                for i, requirement in enumerate(resolver.STAGES, 1):
                    self.assertEqual(requirement in text, i <= stage)
            prior = rows
        self.assertEqual(
            [answer for group, _, answer in prior if group == "public"],
            [[0, 1], [2, 1, 2], [1, 1], [1, 0], [1, 0]],
        )
        self.assertEqual(grade.parameter_names("resolver"), ["size", "roots", "edges", "preferred"])

    def test_conflicts_and_orphans(self):
        self.assertEqual(resolver.oracle(1, [0, 1, 1, 0, 2, 2], [], [0]), [])
        self.assertEqual(resolver.oracle(1, [], [0, 1, 0, 1, 1], [1]), [0])
        self.assertEqual(resolver.oracle(1, [0, 1, 2], [0, 2, 0, 1, 1], [2]), [1])
        self.assertEqual(resolver.oracle(1, [0, 1, 2], [0, 2, 0, 2, 2], [0]), [2])

    def test_preferences_and_tie_breaking(self):
        roots = [0, 1, 2]
        edges = [0, 1, 1, 1, 1, 0, 2, 1, 2, 2]
        self.assertEqual(resolver.oracle(2, roots, edges, [2, 1]), [2, 2])
        self.assertEqual(resolver.oracle(2, roots, edges, [1, 1]), [1, 1])
        self.assertEqual(resolver.oracle(2, roots, edges, [0, 1]), [1, 1])

    def test_independent_packages_have_a_unique_best_assignment(self):
        # Without edges, every requested package can satisfy its own preference.
        for size in range(1, 6):
            roots = [value for package in range(size) for value in (package, 1, 2)]
            for preferred in product(range(3), repeat=size):
                with self.subTest(preferred=preferred):
                    expected = [version or 2 for version in preferred]
                    self.assertEqual(
                        resolver.oracle(size, roots, [], list(preferred)), expected
                    )

    def test_resolve_after_dependency_change(self):
        roots = [0, 1, 2, 1, 2, 2]
        old = resolver.oracle(2, roots, [], [0, 0])
        self.assertEqual(old, [2, 2])
        changed = [0, 2, 1, 1, 1]
        self.assertEqual(resolver.oracle(2, roots, changed, old), [1, 2])
        self.assertEqual(resolver.oracle(2, roots, changed + [0, 1, 1, 1, 1], old), [])
