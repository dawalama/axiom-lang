"""Independent transition table and reachable-state checks for the workflow study."""

import unittest

from workflow_task import EXAMPLES, cases, reachable, transition


def table(row):
    phase, owner, count, rev, op, worker, ticket, ready, reversible, expected = row
    if expected and expected - 1 != rev:
        return row[:4]
    retry = (2, 2, 5)[count - 1]
    authenticated = worker == owner and count == ticket
    choices = {
        0: {0: 1},
        1: {1: 2 if ready else None, 5: 6},
        2: {2: 3 if worker and ready else None, 5: 6},
        3: {3: 4 if authenticated else None, 4: retry if authenticated else None,
            5: 6, 7: retry},
        4: {6: 7 if reversible else None},
    }
    target = choices.get(phase, {}).get(op)
    if target is None:
        return row[:4]
    return target, worker if target == 3 else 0, count + int(target == 3), rev + 1


class WorkflowTests(unittest.TestCase):
    def test_cumulative_cases(self):
        levels = {}
        for stage, row, answer in cases(8):
            self.assertNotIn(row, levels)
            levels[row] = stage
            self.assertEqual(answer, table(row), row)
            self.assertEqual(answer[1] != 0, answer[0] == 3)
            self.assertLessEqual(answer[2], 3)
        self.assertEqual(len(levels), 71168)
        for index, example in enumerate(EXAMPLES, 1):
            self.assertEqual(levels[example], index)

    def test_states(self):
        states = {(0, 0, 0, 0), (1, 0, 0, 1), (6, 0, 0, 2), (5, 0, 3, 8)}
        for n in range(1, 4):
            states.add((2, 0, n - 1, 2 * n))
            states.add((6, 0, n - 1, 2 * n + 1))
            states.add((6, 0, n, 2 * n + 2))
            states.add((4, 0, n, 2 * n + 2))
            states.add((7, 0, n, 2 * n + 3))
            for worker in (1, 2, 1_000_000):
                states.add((3, worker, n, 2 * n + 1))
        self.assertEqual(set(reachable(8)), states)

    def test_fencing(self):
        running = (3, 27, 1, 3)
        recovered = transition(*running, 7, 0, 0, False, False, 4)
        leased = transition(*recovered, 2, 27, 0, True, False, 5)
        self.assertEqual(leased, (3, 27, 2, 5))
        self.assertEqual(transition(*leased, 3, 27, 1, True, True, 0), leased)
        self.assertEqual(transition(*leased, 3, 27, 2, True, True, 4), leased)
