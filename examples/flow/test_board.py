from itertools import product
import tempfile
import unittest
from pathlib import Path

from boards import handle
from engine import Engine

BRIEF = dict(
    name="Mira", story="A pilot keeping a bookshop on Mars.", hair=0, suit=1, mood=0
)
ASSETS = ("portrait", "expressions", "costume", "poses")


class Boards(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.path = Path(temp.name) / "boards.db"
        self.engine = Engine(self.path)
        self.addCleanup(lambda: self.engine.close())
        self.create()

    def create(self):
        self.s = handle(self.engine, dict(command="create", brief=BRIEF))

    def send(self, command, **args):
        req = dict(
            id=self.s["id"], revision=self.s["board"]["revision"], command=command
        )
        self.s = handle(self.engine, {**req, **args})

    def publish(self):
        for op in ("approve", "build", "publish"):
            self.send(op)

    def test_invalid_brief_is_atomic(self):
        for update in (
            dict(hair=3),
            dict(mood=-1),
            dict(suit=True),
            dict(story="界" * 161),
            dict(approved=True),
        ):
            with self.assertRaises(ValueError):
                self.send("edit", brief={**BRIEF, **update})
        self.send("read")
        self.assertEqual(self.s["board"]["revision"], 1)
        self.publish()

    def test_stale_and_mixed_commands(self):
        for cmd in ("build", "publish", "edit"):
            with self.assertRaises(ValueError):
                self.send(cmd)
        with self.assertRaises(ValueError):
            self.send("approve", brief=dict(BRIEF, hair=2))
        self.send("approve")
        self.send("build")
        with self.assertRaises(ValueError):
            self.send("publish", revision=2)
        self.send("publish")
        self.assertTrue(self.s["plan"]["exportable"])
        self.send("edit", brief=dict(BRIEF, hair=1))
        for cmd in ("publish", "build", "approve"):
            with self.assertRaises(ValueError):
                self.send(cmd, revision=4)
        self.assertEqual(self.s["references"], [dict(asset="", revision=0)] * 3)

    def test_dependency_matrix(self):
        # Independent graph traversal, with all nonempty input change combinations.
        graph = dict(
            portrait={"identity"},
            expressions={"portrait", "direction"},
            costume={"wardrobe"},
            poses={"costume", "portrait"},
        )
        for identity, wardrobe, direction in product((False, True), repeat=3):
            if not any((identity, wardrobe, direction)):
                continue
            self.create()
            self.publish()
            changed = {
                k
                for k, v in zip(
                    ("identity", "wardrobe", "direction"),
                    (identity, wardrobe, direction),
                )
                if v
            }
            for asset, deps in graph.items():
                if deps & changed:
                    changed.add(asset)
            next_brief = dict(
                BRIEF, hair=int(identity), suit=1 + int(wardrobe), mood=int(direction)
            )
            self.send("edit", brief=next_brief)
            self.assertEqual(self.s["plan"]["approved"], not identity)
            for asset in ASSETS:
                self.assertEqual(self.s["plan"][asset], asset not in changed)
            self.assertFalse(self.s["plan"]["exportable"])
            if identity:
                self.send("approve")
            self.send("build")
            generation = self.s["board"]["revision"]
            self.send("publish")
            for asset in ASSETS:
                stamp = self.s["board"][asset]
                self.assertEqual(stamp, generation if asset in changed else 3)
                self.assertEqual(
                    self.s["recipes"][stamp], next_brief if asset in changed else BRIEF
                )
            self.assertEqual(
                self.s["references"],
                [
                    dict(asset=a, revision=self.s["board"][a])
                    for a in ("poses", "expressions", "portrait")
                ],
            )

    def test_reopen_and_revert_do_not_resurrect_approval(self):
        self.publish()
        self.send("edit", brief=dict(BRIEF, story="Explorer"))
        self.send("edit", brief=BRIEF)
        prior = self.s
        self.engine.close()
        self.engine = Engine(self.path)
        self.send("read")
        self.assertEqual(self.s, prior)
        self.assertFalse(self.s["plan"]["approved"])
        self.assertFalse(self.s["plan"]["exportable"])
        self.assertTrue(self.s["plan"]["costume"])
        self.assertFalse(self.s["plan"]["poses"])

    def test_source_change_requires_an_allowed_upgrade_and_complete_replay(self):
        import json
        from unittest.mock import patch

        self.publish()
        key = self.s["id"]
        db = self.engine.db
        current = self.engine.studio_version
        self.engine.studio_version = "different"
        with self.assertRaisesRegex(ValueError, "rules changed"):
            self.send("read")
        with patch("boards.BOARD_VIEW_UPGRADE", (current, "different")):
            before = db.total_changes
            self.send("read")
            self.assertEqual(before, db.total_changes)
            with db:
                original = db.execute(
                    "SELECT snapshot FROM boards WHERE id=? AND revision=2", (key,)
                ).fetchone()[0]
                bad = json.loads(original)
                bad["plan"]["approved"] = False
                db.execute(
                    "UPDATE boards SET snapshot=? WHERE id=? AND revision=2",
                    (json.dumps(bad), key),
                )
            with self.assertRaisesRegex(ValueError, "revision 2"):
                self.send("read")
            with db:
                db.execute("DELETE FROM boards WHERE id=? AND revision=2", (key,))
            with self.assertRaisesRegex(ValueError, "Incomplete"):
                self.send("read")
