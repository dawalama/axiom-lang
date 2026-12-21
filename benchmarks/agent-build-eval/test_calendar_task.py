import unittest

import calendar_task
from cases import cases
from tasks import prompt


class Calendar(unittest.TestCase):
    def test_operations_match_independent_month_table(self):
        previous = []
        for stage in (1, 2, 3):
            rows = cases("calendar", stage)
            self.assertEqual(rows[: len(previous)], previous)
            self.assertEqual(len(rows), len({args for _, args, _ in rows}))
            self.assertEqual(sum(group == "public" for group, _, _ in rows), stage * 2)
            previous = rows
        for _, (op, y, m, d), actual in previous:
            lengths = list(calendar_task.MONTHS)
            if y % 400 == 0 or (y % 4 == 0 and y % 100 != 0):
                lengths[1] += 1
            size = lengths[m - 1] if 1 <= m <= 12 else 0
            valid = 1 <= d <= size
            expected = [size, int(valid), sum(lengths[: m - 1]) + d if valid else 0][
                op - 1
            ]
            self.assertEqual(actual, expected, (op, y, m, d))

    def test_contracts_only_add_operations(self):
        previous = ""
        for stage in (1, 2, 3):
            clauses = calendar_task.prefix(stage).removesuffix("{\n")
            self.assertTrue(clauses.startswith(previous))
            self.assertEqual(clauses.count("requires ("), 1)
            self.assertEqual(clauses.count("ensures ("), stage * 13)
            self.assertNotIn(f"op != {stage+1}", clauses)
            previous = clauses
        with self.assertRaises(ValueError):
            calendar_task.prefix(4)

    def test_prompts(self):
        for language, signature in calendar_task.API.items():
            text = prompt("calendar", language, 1)
            self.assertIn(signature, text)
            self.assertNotIn("Op 2 returns", text)
        fixed = prompt("calendar", "axiom", 3, fixed_rules=True)
        self.assertIn("inside calculate", fixed)
        self.assertNotIn("inside step", fixed)
        self.assertNotIn(calendar_task.prefix(3), fixed)
