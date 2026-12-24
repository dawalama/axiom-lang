"""Small SQLite reference host. Replay the accepted events under a fixed DAG."""

import json
import sqlite3
from contextlib import contextmanager
from graphlib import TopologicalSorter

from workflow_task import INITIAL, transition


def _validate(op, worker, ticket, expected):
    for value, maximum in zip(
        (op, worker, ticket, expected), (7, 1_000_000, 3, 1_000_001)
    ):
        if type(value) is not int or not 0 <= value <= maximum:
            raise ValueError("invalid workflow event")


class Journal:
    """One connection per caller. An accepted event commits before delivery returns."""

    def __init__(self, path, dependencies):
        parents = {job: frozenset(deps) for job, deps in dependencies.items()}
        if any(not isinstance(j, str) or not j for j in parents):
            raise ValueError("job IDs must be nonempty strings")
        if any(not deps <= parents.keys() for deps in parents.values()):
            raise ValueError("unknown parent")
        tuple(TopologicalSorter(parents).static_order())
        self._parents = parents
        self._children = {job: set() for job in parents}
        for job, deps in parents.items():
            for parent in deps:
                self._children[parent].add(job)
        graph = json.dumps({j: sorted(ps) for j, ps in parents.items()}, sort_keys=True)
        self._db = sqlite3.connect(path, isolation_level=None)
        try:
            with self._write():
                self._db.execute(
                    "CREATE TABLE IF NOT EXISTS config (graph TEXT NOT NULL)"
                )
                self._db.execute(
                    "CREATE TABLE IF NOT EXISTS events (seq INTEGER PRIMARY KEY, "
                    "job TEXT NOT NULL, op INTEGER NOT NULL, worker INTEGER NOT NULL, "
                    "ticket INTEGER NOT NULL, expected INTEGER NOT NULL)"
                )
                stored = self._db.execute("SELECT graph FROM config").fetchall()
                if not stored:
                    self._db.execute("INSERT INTO config VALUES (?)", (graph,))
                elif stored != [(graph,)]:
                    raise ValueError("journal dependency graph mismatch")
        except BaseException:
            self.close()
            raise

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()

    def close(self):
        self._db.close()

    @contextmanager
    def _write(self):
        self._db.execute("BEGIN IMMEDIATE")
        try:
            yield
            self._db.commit()
        except BaseException:
            self._db.rollback()
            raise

    def _apply(self, states, job, op, worker, ticket, expected):
        _validate(op, worker, ticket, expected)
        before = states[job]
        ready = all(states[p][0] == 4 for p in self._parents[job])
        reversible = all(states[c][0] in (0, 5, 6, 7) for c in self._children[job])
        after = transition(*before, op, worker, ticket, ready, reversible, expected)
        states[job] = after
        return before != after

    def replay(self):
        states = dict.fromkeys(self._parents, INITIAL)
        rows = self._db.execute(
            "SELECT seq,job,op,worker,ticket,expected FROM events ORDER BY seq"
        )
        for i, (seq, *event) in enumerate(rows, 1):
            if i != seq or not self._apply(states, *event):
                raise ValueError("inconsistent workflow journal")
        return states

    def deliver(self, job, op, worker=0, ticket=0, expected=0):
        with self._write():
            states = self.replay()
            event = job, op, worker, ticket, expected
            if self._apply(states, *event):
                self._db.execute(
                    "INSERT INTO events(job,op,worker,ticket,expected) VALUES (?,?,?,?,?)",
                    event,
                )
            return states[job]
