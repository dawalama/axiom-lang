import unittest
from graphlib import CycleError, TopologicalSorter

from scheduler_task import acyclic_cases, cases, oracle, recovery_cases


def reference(size, states, edges, priorities):
    graph = TopologicalSorter()
    for i in range(size):
        graph.add(i)
    for i in range(0, len(edges), 2):
        graph.add(edges[i], edges[i + 1])
    # Propagate ancestor flags in dependency order, including through completed jobs.
    flags = [set() for _ in states]
    out = states.copy()
    try:
        for i in graph.static_order():
            if states[i] in (0, 6):
                out[i] = 3 if 2 in flags[i] else 0 if 0 in flags[i] else 4
            for j in range(0, len(edges), 2):
                if edges[j + 1] == i:
                    parent = {5: 2, 6: 0}.get(states[i], states[i])
                    flags[edges[j]].update(flags[i], [parent])
    except CycleError:
        return []
    ranked = sorted((-priorities[i], states[i] != 6, i) for i in range(size) if out[i] == 4)
    return out + [ranked[0][-1] if ranked else size]


class Scheduler(unittest.TestCase):
    def test_independent_reference(self):
        for _, args, expected in cases():
            self.assertEqual(oracle(*args), expected, args)
            self.assertEqual(reference(*args), expected, args)

    def test_acyclic_graphs(self):
        count = 0
        for _, args, expected in acyclic_cases():
            self.assertTrue(expected, args)
            self.assertEqual(reference(*args), expected, args)
            count += 1
        self.assertEqual(count, 543 * 81)

    def test_recovery(self):
        for _, args, expected in recovery_cases():
            self.assertEqual(oracle(*args), expected, args)
            self.assertEqual(reference(*args), expected, args)

    def test_failure_overrides_wait_and_priority(self):
        self.assertEqual(oracle(4, [0, 2, 0, 0], [0, 2, 0, 2, 2, 1], [9, 8, 7, 1]),
                         [3, 2, 3, 4, 3])

    def test_tie_requires_a_rule(self):
        # The first two jobs tie. A more important job is waiting on them.
        priorities = [5, 5, 9]
        out = oracle(3, [0, 0, 0], [2, 0, 2, 1], priorities)
        ready = [i for i, status in enumerate(out[:-1]) if status == 4]
        allowed = [i for i in ready if all(priorities[i] >= priorities[j] for j in ready)]
        self.assertEqual(allowed, [0, 1])
        self.assertEqual(out[-1], min(allowed))
