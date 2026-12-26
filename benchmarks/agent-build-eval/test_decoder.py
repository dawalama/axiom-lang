import json
import unittest

from decoder_task import ERROR, cases, expected


class DecoderTests(unittest.TestCase):
    def test_direct_lookup_agrees_with_materialization(self):
        seen = set()
        for _, args, result in cases(2):
            data, ids, view, pos = args
            key = json.dumps(args)
            self.assertNotIn(key, seen)
            seen.add(key)
            value = ERROR
            if (
                max(ids, default=-1) < len(data)
                and max(view, default=-1) < len(ids)
                and pos < len(view or ids)
            ):
                value = data[ids[view[pos] if view else pos]]
            self.assertEqual(result, [max(ids, default=-1) < pos, value], args)

    def test_evolution_retains_every_original_case(self):
        first = list(cases(1))
        self.assertTrue(first)
        self.assertEqual(first, [r for r in cases(2) if r[0] == 1])
        self.assertTrue(all(not r[1][2] for r in first))

    def test_unselected_errors_still_invalidate_table(self):
        self.assertEqual(expected([9], [0, 1], [0], 0), [False, ERROR])
        self.assertEqual(expected([9], [0], [0, 1], 0), [False, ERROR])
        self.assertEqual(expected([], [], [], 0), [True, ERROR])
        self.assertEqual(expected([8, 9], [1, 0], [1, 1, 0], 2), [True, 9])
