import unittest

from workflow_host import Journal


class JournalTests(unittest.TestCase):
    graph = {"fetch": [], "publish": ["fetch"]}

    def setUp(self):
        import tempfile
        from pathlib import Path

        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.path = Path(folder.name) / "events.db"

    def test_dependencies_and_reverse_order(self):
        with Journal(self.path, self.graph) as db:
            db.deliver("fetch", 0)
            db.deliver("publish", 0)
            self.assertEqual(db.deliver("publish", 1), (1, 0, 0, 1))
            for name in self.graph:
                db.deliver(name, 1)
                db.deliver(name, 2, 42)
                self.assertEqual(db.deliver(name, 3, 42, 1), (4, 0, 1, 4))
            self.assertEqual(db.deliver("fetch", 6), (4, 0, 1, 4))
            self.assertEqual(db.deliver("publish", 6), (7, 0, 1, 5))
            self.assertEqual(db.deliver("fetch", 6), (7, 0, 1, 5))
            before = db.replay()
        with Journal(self.path, self.graph) as db:
            self.assertEqual(before, db.replay())
        with self.assertRaises(ValueError):
            Journal(self.path, {"fetch": []})

    def test_reopen_cancel_and_late_completion(self):
        with Journal(self.path, self.graph) as db:
            db.deliver("fetch", 0)
            db.deliver("fetch", 1)
            db.deliver("fetch", 2, 13)
        with Journal(self.path, self.graph) as db:
            self.assertEqual(db.replay()["fetch"], (3, 13, 1, 3))
            self.assertEqual(db.deliver("fetch", 7), (2, 0, 1, 4))
            leased = db.deliver("fetch", 2, 13)
            self.assertEqual(db.deliver("fetch", 3, 13, 1), leased)
            self.assertEqual(db.deliver("fetch", 5), (6, 0, 2, 6))
            self.assertEqual(db.deliver("fetch", 3, 13, 2), (6, 0, 2, 6))

    def test_concurrent_revision(self):
        from concurrent.futures import ThreadPoolExecutor
        from threading import Barrier

        with Journal(self.path, self.graph) as db:
            db.deliver("fetch", 0)
            db.deliver("fetch", 1)
        barrier = Barrier(2)

        def claim(worker):
            with Journal(self.path, self.graph) as db:
                barrier.wait(timeout=5)
                return db.deliver("fetch", 2, worker, expected=3)

        with ThreadPoolExecutor(2) as pool:
            a, b = pool.map(claim, (7, 8))
        self.assertEqual(a, b)
        self.assertIn(a, ((3, 7, 1, 3), (3, 8, 1, 3)))
        with Journal(self.path, self.graph) as db:
            self.assertEqual(db.deliver("fetch", 5, expected=3), a)
            self.assertEqual(db.replay()["fetch"], a)

    def test_exhaustion_and_duplicate_submission(self):
        with Journal(self.path, self.graph) as db:
            for _ in range(2):
                self.assertEqual(db.deliver("fetch", 0), (1, 0, 0, 1))
            db.deliver("fetch", 1)
            for n in range(1, 4):
                self.assertEqual(db.deliver("fetch", 2, 979), (3, 979, n, 2 * n + 1))
                db.deliver("fetch", 4, 979, n)
            self.assertEqual(db.deliver("fetch", 2, 99), (5, 0, 3, 8))
            self.assertEqual(db.deliver("publish", 0), (1, 0, 0, 1))
            self.assertEqual(db.deliver("publish", 1), (1, 0, 0, 1))

    def test_invalid_inputs_and_inconsistent_log(self):
        import sqlite3

        with self.assertRaises(ValueError):
            Journal(self.path, {"x": ["y"]})
        with self.assertRaises(ValueError):
            Journal(self.path, {"x": ["y"], "y": ["x"]})
        with Journal(self.path, self.graph) as db:
            with self.assertRaises(ValueError):
                db.deliver("fetch", 0, ticket=-1)
            with self.assertRaises(KeyError):
                db.deliver("unknown", 0)
            self.assertEqual(db.deliver("fetch", 0), (1, 0, 0, 1))
        connection = sqlite3.connect(self.path)
        try:
            with connection:
                connection.execute("INSERT INTO events VALUES (2,'fetch',0,0,0,0)")
        finally:
            connection.close()
        with Journal(self.path, self.graph) as db:
            with self.assertRaises(ValueError):
                db.replay()

    def test_process_exit_before_commit(self):
        import subprocess
        import sys

        with Journal(self.path, self.graph) as db:
            db.deliver("fetch", 0)
        # Simulate loss of the process after a write but before COMMIT.
        result = subprocess.run(
            [
                sys.executable,
                "-c",
                """
import os, sqlite3, sys
db = sqlite3.connect(sys.argv[1])
db.execute("BEGIN IMMEDIATE")
db.execute("INSERT INTO events VALUES (2,'fetch',1,0,0,0)")
os._exit(19)
""",
                str(self.path),
            ],
            timeout=10,
        )
        self.assertEqual(result.returncode, 19)
        with Journal(self.path, self.graph) as db:
            self.assertEqual(db.replay()["fetch"], (1, 0, 0, 1))
            self.assertEqual(db.deliver("fetch", 1), (2, 0, 0, 2))
