import unittest

from refund_replay import FIELDS, caller_inputs, replay

from refund_history import cases, first_difference, histories, transition, with_checks


class RefundHistory(unittest.TestCase):
    def test_redirect_and_back_does_not_restore_approval(self):
        state = (0, 7, 100, 0, 0)
        for event, expected in [
            ((0, 7, 0), (1, 7, 100, 0, 1)),
            ((1, 7, 1), (2, 7, 100, 0, 2)),
            ((3, 9, 2), (0, 9, 100, 0, 3)),
            ((2, 7, 3), (0, 9, 100, 0, 3)),
            ((3, 7, 3), (0, 7, 100, 0, 4)),
            ((2, 7, 2), (0, 7, 100, 0, 4)),
            ((2, 7, 4), (0, 7, 100, 0, 4)),
            ((0, 7, 4), (1, 7, 100, 0, 5)),
            ((2, 7, 5), (3, 7, 25, 0, 6)),
            ((2, 7, 5), (3, 7, 25, 0, 6)),
        ]:
            state = transition(state, 75, event)
            self.assertEqual(state, expected)

    def test_hold_blocks_retry_without_spending_or_revoking(self):
        state = (2, 7, 100, 10, 3)
        held = transition(state, 75, (4, 100, 3))
        self.assertEqual(held, (2, 7, 100, 100, 4))
        self.assertEqual(transition(held, 75, (2, 7, 4)), held)
        self.assertEqual(transition(held, 75, (1, 7, 4)), held)
        self.assertEqual(transition(held, 75, (4, 101, 4)), held)
        self.assertEqual(transition(held, 75, (3, 9, 4)), (0, 9, 100, 100, 5))
        released = transition(held, 75, (4, 25, 4))
        self.assertEqual(released, (2, 7, 100, 25, 5))
        self.assertEqual(transition(released, 75, (2, 7, 3)), released)
        self.assertEqual(transition(released, 75, (2, 7, 5)), (3, 7, 25, 25, 6))

    def test_edges_against_independent_acceptance_conditions(self):
        for state, cost, (op, value, expected), out in cases(2):
            phase, target, balance, hold, rev = state
            accepted = (
                rev == expected
                and rev < 1_000_000
                and target > 0
                and phase < 3
                and cost > 0
                and hold <= balance
                and (
                    (op == 3 and value > 0 and value != target)
                    or (op == 4 and value <= balance and value != hold)
                    or (
                        op < 3
                        and (phase == 0) == (op == 0)
                        and value == target
                        and cost <= balance - hold
                    )
                )
            )
            if not accepted:
                self.assertEqual(out, state)
            else:
                self.assertEqual(
                    out,
                    (
                        (1, 2, 3, 0, phase)[op],
                        value if op == 3 else target,
                        balance - cost if op == 2 else balance,
                        value if op == 4 else hold,
                        rev + 1,
                    ),
                )

    def test_history_grading_requires_complete_typed_evidence(self):
        start = (2, 1, 100, 0, 2)
        events = [(3, 2, 2), (2, 2, 3)]
        expected = (0, 2, 100, 0, 3)
        self.assertIsNone(first_difference(start, 30, events, [expected, expected]))
        wrong = (2, 2, 100, 0, 3)
        diff = first_difference(start, 30, events, [wrong, (3, 2, 70, 0, 4)])
        self.assertEqual(diff["index"], 1)
        self.assertEqual(diff["expected"], expected)
        for bad in ([], [wrong], [expected] * 3, [(False, 2, 100, 0, 3), expected]):
            with self.assertRaises(ValueError):
                first_difference(start, 30, events, bad)
        with self.assertRaises(ValueError):
            first_difference(start, 30, [], [])
        with self.assertRaises(ValueError):
            first_difference(start, 30, iter(()), iter(()))

    def test_checks_are_cumulative(self):
        redirect = with_checks("source", 1)
        self.assertIn("fn redirect_retry(", redirect)
        self.assertNotIn("fn release_retry(", redirect)
        both = with_checks("source", 2)
        self.assertTrue(both.startswith(redirect))
        self.assertIn("fn release_retry(", both)

    def test_narrow_hold_rejection_is_visible(self):
        state = (2, 1, 65536, 0, 0)
        event = (4, 65536, 0)
        expected = (2, 1, 65536, 65536, 1)
        self.assertIn((state, 65536, event, expected), cases(2))
        self.assertTrue(
            any(s == state and events[0] == event for s, _, events in histories(2))
        )
        self.assertEqual(
            first_difference(state, 65536, [event], [state])["expected"], expected
        )

    def test_cumulative_paths(self):
        previous = set()
        for stage in range(3):
            current = set(histories(stage))
            self.assertLess(previous, current)
            for state, cost, events in current:
                original = state[2]
                for event in events:
                    self.assertIn(event[0], range(3 + stage))
                    self.assertGreaterEqual(event[2], 0)
                    state = transition(state, cost, event)
                    self.assertEqual(state[2], original - cost * int(state[0] == 3))
                    self.assertLessEqual(state[3], state[2])
            previous = current


class RefundReplay(unittest.TestCase):
    source = "// reviewed step\n"
    combined = with_checks(source, 2)
    state = (2, 7, 65536, 0, 4)

    def report(self, redirect=False):
        args = {"s": dict(zip(FIELDS, self.state)), "cost": 75}
        if redirect:
            args["replacement"] = 8
        marker = "result.target == replacement" if redirect else "assert(held."
        line = self.combined.split(marker)[0].count("\n") + 1
        return {
            "status": "error",
            "verification": {"failed": 1, "unknown": 0},
            "diagnostics": [{
                "id": "AX-PROOF-001" if redirect else "AX-PROOF-011",
                "location": {"line": line},
                "counterexample_inputs": args,
            }],
        }

    def test_choose_caller_by_location(self):
        for redirect in (True, False):
            args = caller_inputs(self.source, self.combined, self.report(redirect))
            self.assertEqual(args, (self.state, 75, 8 if redirect else 0))

    def test_reject_unrelated_or_incomplete_evidence(self):
        report = self.report()
        with self.assertRaises(ValueError):
            caller_inputs("other", self.combined, report)
        report["verification"]["unknown"] = 1
        with self.assertRaises(ValueError):
            caller_inputs(self.source, self.combined, report)
        report = self.report()
        report["diagnostics"][0]["location"]["line"] = 1
        with self.assertRaises(ValueError):
            caller_inputs(self.source, self.combined, report)
        for value in (False, -1, 2**64, 999998):
            report = self.report()
            report["diagnostics"][0]["counterexample_inputs"]["s"]["revision"] = value
            with self.assertRaises(ValueError):
                caller_inputs(self.source, self.combined, report)
        del report["diagnostics"][0]["counterexample_inputs"]["s"]["revision"]
        with self.assertRaises(ValueError):
            caller_inputs(self.source, self.combined, report)

    def test_failed_release_reuses_observed_revision(self):
        result = replay(self.state, 75, 0, lambda _: "2 7 65536 65536 5\n" * 5)
        self.assertEqual(result["status"], "diverged")
        self.assertEqual(result["first_difference"]["index"], 3)
        self.assertEqual([e[2] for e in result["events"]], [4, 5, 5, 4, 5])

    def test_matching_runtime_does_not_confirm_bug(self):
        result = replay(self.state, 75, 8, lambda _: "0 8 65536 0 5\n" * 2)
        self.assertEqual(result["status"], "no_divergence")
        self.assertIsNone(result["first_difference"])

    def test_reject_partial_extra_and_invalid_output(self):
        row = "0 8 65536 0 5\n"
        for data in (row, row * 3, row + "1 2", row + f"0 8 {2**64} 0 5"):
            with self.assertRaises(ValueError):
                replay(self.state, 75, 8, lambda _: data)
