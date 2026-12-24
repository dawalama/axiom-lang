import unittest

from workflow_host import Journal
from workflow_replay import (
    CANCEL,
    CHILD,
    COMPLETE,
    EMPTY,
    FINISH,
    LEASE,
    LIMITS,
    MAX_EVENTS,
    RECOVER,
    UNDO,
    check_replay,
    checkpoints,
    corpus,
    deliver,
    histories,
    paths,
    probes,
    replay,
    resume,
)


class WorkflowReplayTests(unittest.TestCase):
    def test_journal_and_every_cut(self):
        jobs = ("parent", "child")
        for history in histories():
            self.assertLessEqual(len(history), MAX_EVENTS)
            cuts = list(checkpoints(history))
            final = replay(EMPTY, history)
            with Journal(":memory:", {"parent": [], "child": ["parent"]}) as journal:
                for i, (state, rest) in enumerate(cuts):
                    if i:
                        event = history[i - 1]
                        if all(0 <= x <= top for x, top in zip(event, LIMITS)):
                            journal.deliver(jobs[event[0]], *event[1:])
                    snapshot = journal.replay()
                    self.assertEqual(state, snapshot["parent"] + snapshot["child"])
                    self.assertEqual(replay(state, rest), final)

    def test_single_delivery_invariants(self):
        states = paths()
        self.assertEqual(len(states), 171)
        for state, prefix in states.items():
            self.assertEqual(replay(EMPTY, prefix), state)
            for event in probes(state):
                after = deliver(state, event)
                job = event[0]
                if any(x > top for x, top in zip(event, LIMITS)):
                    self.assertEqual(state, after)
                    continue
                other = slice(4, 8) if job == 0 else slice(0, 4)
                self.assertEqual(after[other], state[other])
                rev = job * 4 + 3
                self.assertEqual(after[rev], state[rev] + int(after != state))
                if event[4] and event[4] != state[rev] + 1:
                    self.assertEqual(after, state)
                if after[4] in (2, 3, 4):
                    self.assertEqual(after[0], 4)

    def test_stale_completion_and_reverse_order(self):
        live = replay(EMPTY, FINISH[:3] + (RECOVER, LEASE))
        self.assertEqual(live[:4], (3, 13, 2, 5))
        self.assertEqual(deliver(live, COMPLETE), live)
        self.assertEqual(deliver(deliver(live, CANCEL), COMPLETE)[0], 6)
        done = replay(EMPTY, FINISH + CHILD)
        self.assertEqual(deliver(done, UNDO), done)
        undone = replay(done, ((1, 6, 0, 0, 0), UNDO))
        self.assertEqual(undone, (7, 0, 1, 5) * 2)

    def test_competing_actions(self):
        for winner, loser in ((COMPLETE, CANCEL), (CANCEL, COMPLETE)):
            first = (*winner[:4], 4)
            second = (*loser[:4], 4)
            applied = replay(EMPTY, FINISH[:3] + (first,))
            self.assertEqual(applied[0], 4 if winner == COMPLETE else 6)
            self.assertEqual(deliver(applied, second), applied)

    def test_corpus(self):
        rows, splits = corpus()
        self.assertEqual(len(splits), 14683)
        self.assertEqual(sum(row[1] == 1 for row in rows), 14672)
        self.assertEqual(sum(row[1] == 2 for row in rows), 21801)
        for index, (row_id, stage, state, data, answer, _) in enumerate(rows):
            self.assertEqual(row_id, index)
            run = deliver if stage == 1 else resume
            self.assertEqual(run(state, data), answer)
        for full, prefix, suffix in splits:
            self.assertEqual(rows[prefix][4], rows[suffix][2])
            self.assertEqual(rows[prefix][3] + rows[suffix][3], rows[full][3])
            self.assertEqual(rows[full][4], rows[suffix][4])

    def test_replay_progress(self):
        for history in histories():
            self.assertIsNone(check_replay(deliver, resume, EMPTY, sum(history, ())))

        # Preserving the input can satisfy safety and split checks while losing work.
        def ignore(state, data):
            return state

        def skip_last(state, data):
            return resume(state, data[:-5])

        for broken in (ignore, skip_last):
            self.assertEqual(check_replay(deliver, broken, EMPTY, sum(FINISH, ())), 5)
        self.assertIsNone(check_replay(deliver, resume, EMPTY, CHILD[0] + (1, 2)))
        with self.assertRaises(ValueError):
            resume(EMPTY, (0,) * (MAX_EVENTS * 5 + 1))

    def test_agreeing_invalid_results_fail(self):
        for invalid in (None, (), (False,) * 8, (-1,) * 8, (99,) * 8):
            with self.subTest(invalid=invalid):

                def broken(state, data):
                    return invalid if data else state

                self.assertEqual(check_replay(broken, broken, EMPTY, LEASE), 5)
                self.assertEqual(check_replay(broken, broken, EMPTY, (1,)), 1)
        self.assertEqual(check_replay(deliver, lambda s, d: (False,) * 8, EMPTY, ()), 0)
        self.assertEqual(
            check_replay(lambda s, d: (False,) * 8, resume, EMPTY, LEASE), 5
        )
