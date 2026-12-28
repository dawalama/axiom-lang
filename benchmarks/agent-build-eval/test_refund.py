import unittest
from refund_task import cases, oracle, MAXIMUM, preservation_check


class RefundChanges(unittest.TestCase):
    def test_final_payout_and_hard_cap(self):
        for amount, limit, answer in (
            (19, 0, 70),
            (20, 0, 90),
            (20, 19, 70),
            (20, 20, 90),
            (21, 21, 70),
        ):
            self.assertEqual(oracle(100, 70, amount, 3, 3, 10, 30, limit), answer)
        self.assertEqual(oracle(100, 70, 20, 3, 2, 10, 30, 20), 70)
        self.assertEqual(oracle(100, 70, 15, 3, 3, 10, 16, 15), 70)
        self.assertEqual(oracle(MAXIMUM, 1, MAXIMUM, 0, 0), 1)
        self.assertEqual(oracle(MAXIMUM, 1, MAXIMUM - 2, 0, 0, 1), MAXIMUM - 1)

    def test_preservation_appends_only_the_new_default(self):
        for stage in (1, 2, 3):
            args = (
                "captured",
                "used",
                "amount",
                "revision",
                "expected",
                "hold",
                "minimum",
                "cap",
            )

            def signature(count):
                params = ", ".join(f"{name}: U64" for name in args[:count])
                return f"pub fn refund({params}) -> U64 ensures (result == used) {{ return used; }}"

            old = ", ".join(args[: 4 + stage])
            joined = preservation_check(
                signature(4 + stage), signature(5 + stage), stage
            )
            self.assertEqual(joined.count("pub fn refund("), 1)
            self.assertEqual(joined.count("pub fn revised("), 1)
            self.assertIn(f"return refund({old}) == revised({old}, 0);", joined)
        with self.assertRaises(ValueError):
            preservation_check("", "", 1)

    def test_cumulative_cases(self):
        previous = {}
        for stage in range(4):
            current = {}
            for first, args, answer in cases(stage):
                self.assertNotIn(args, current)
                self.assertEqual(len(args), 5 + stage)
                self.assertTrue(all(0 <= x <= MAXIMUM for x in args))
                c, u, a, r, e, *extra = args
                h, m, k = (extra + [0, 0, 0])[:3]
                room = c - u - h
                accept = (
                    r == e
                    and 0 < a <= room
                    and (a >= m or a == room)
                    and (k == 0 or a <= k)
                )
                self.assertEqual(answer, u + a if accept else u)
                current[args] = (first, answer)
            self.assertEqual(
                previous, {args[:-1]: v for args, v in current.items() if v[0] < stage}
            )
            self.assertTrue(any(v[0] == stage for v in current.values()))
            previous = current
