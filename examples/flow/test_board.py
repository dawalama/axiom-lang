from itertools import product
from unittest.mock import patch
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

    def test_uploaded_image_is_bound_to_approval(self):
        import base64
        import hashlib

        self.publish()
        for marker in (b"one", b"two"):
            data = b"\xff\xd8\xff" + marker + b"\xff\xd9"
            brief = dict(BRIEF, image=hashlib.sha256(data).hexdigest())
            payload = base64.b64encode(data).decode()
            with self.assertRaises(ValueError):
                self.send("edit", brief=brief)
            with self.assertRaises(ValueError):
                self.send(
                    "edit", brief=dict(brief, image="0" * 64), portraitData=payload
                )
            self.send("edit", brief=brief, portraitData=payload)
            self.assertFalse(self.s["plan"]["approved"])
            self.assertFalse(any(self.s["plan"][key] for key in ASSETS))
            with self.assertRaises(ValueError):
                self.send("approve", revision=self.s["board"]["revision"] - 1)
            self.send("approve")
            with self.assertRaises(ValueError):
                self.send("build")
            with patch("artwork.generate", side_effect=[b"sheet", b"story"]):
                self.send("design", review={})
                self.send("scene", review=self.s["review"])
            self.send("build", review=self.s["review"])
            self.send("publish", review=self.s["review"])
            self.send("read")
            self.assertEqual(self.s["portraitData"], payload)
        self.engine.db.execute("UPDATE portraits SET data=?", (b"damaged",))
        with self.assertRaisesRegex(ValueError, "mismatched"):
            self.send("read")

    def portrait(self):
        import artwork

        data = b"\xff\xd8\xffsample\xff\xd9"
        self.send(
            "edit",
            brief=dict(BRIEF, image=artwork.digest(data)),
            portraitData=artwork.encode(data),
        )

    def test_production_action_matrix(self):
        from boards import ask_board

        # Reach the four phases through the public protocol, then vary evidence
        # independently of the storage adapter and the browser.
        phases = [self.s["board"]]
        for cmd in ("approve", "build", "publish"):
            self.send(cmd)
            phases.append(self.s["board"])
        empty = {"design": "", "scene": ""}
        sheet = {"design": "a" * 64, "scene": ""}
        pair = dict(sheet, scene="b" * 64)
        other = dict(pair, design="c" * 64)
        orphan = dict(empty, scene=pair["scene"])
        cases = [empty, sheet, pair, other, orphan]
        for phase, actual, reviewed, accepted, late in product(
            range(4), cases, cases, [empty, pair], [False, True]
        ):
            board = phases[phase]
            result = ask_board(
                self.engine,
                dict(
                    command="production",
                    board=board,
                    expected=board["revision"] - int(late),
                    actual=actual,
                    reviewed=reviewed,
                    accepted=accepted,
                ),
            )
            actions = set()
            if not late:
                if phase == 1 and reviewed == actual:
                    if actual == empty:
                        actions = {"design"}
                    elif actual == sheet:
                        actions = {"design", "scene"}
                    elif actual in (pair, other):
                        actions = {"design", "scene", "discard_scene", "build"}
                if actual == accepted == pair:
                    if phase == 2 and reviewed == pair:
                        actions = {"publish"}
                    if phase == 3:
                        actions = {"exportable"}
            self.assertEqual(
                {k for k, v in result.items() if v},
                actions,
                (phase, actual, reviewed, accepted, late),
            )

    @patch("artwork.generate", side_effect=[b"sheet", b"shots"])
    def test_published_art_is_bound_to_accepted_bytes(self, provider):
        import artwork
        from boards import PORTRAIT_VERSION

        self.portrait()
        self.send("approve")
        for cmd in ("design", "scene", "build", "publish"):
            self.send(cmd, review=self.s["review"])
        with self.engine.db:
            self.engine.db.execute(
                "UPDATE boards SET snapshot=json_set(snapshot, '$.version', ?)",
                (PORTRAIT_VERSION,),
            )
        self.send("read")
        self.assertTrue(self.s["production"]["exportable"])
        with self.engine.db:
            self.engine.db.execute(
                "UPDATE artwork SET digest=?,data=? WHERE kind='design'",
                (artwork.digest(b"other"), b"other"),
            )
        with self.assertRaises(ValueError):
            self.send("read")

    @patch("artwork.generate")
    def test_render_order_review_and_replacement(self, provider):
        self.portrait()
        with self.assertRaises(ValueError):
            self.send("design", review={})
        self.send("approve")
        with self.assertRaises(ValueError):
            self.send("scene", review={})
        provider.assert_not_called()
        provider.side_effect = [b"first", b"scene", b"second", b"replacement"]
        self.send("design", review={})
        self.send("scene", review=self.s["review"])
        self.assertEqual(provider.call_args.args[3][1], b"first")
        old = self.s["review"]
        self.send("design", review=old)
        self.assertNotIn("scene", self.s["artwork"])
        self.send("scene", review=self.s["review"])
        with self.assertRaises(ValueError):
            self.send("build", review=old)
        self.send("build", review=self.s["review"])
        self.engine.db.execute("DELETE FROM artwork WHERE kind='scene'")
        self.engine.db.commit()
        with self.assertRaises(ValueError):
            self.send("publish", review=self.s["review"])

    @patch(
        "artwork.generate",
        side_effect=[
            b"design",
            b"first",
            b"second",
            ValueError("offline"),
            b"new design",
        ],
    )
    def test_history_keeps_replaced_pairs_without_restoring_approval(self, provider):
        import artwork

        self.portrait()
        self.send("approve")
        key = self.s["id"]
        revision = self.s["board"]["revision"]
        for command in ("design", "scene", "scene"):
            self.send(command, review=self.s["review"])
        with self.assertRaisesRegex(ValueError, "offline"):
            self.send("design", review=self.s["review"])
        self.send("read")
        self.assertEqual(self.s["artwork"]["scene"], artwork.encode(b"second"))
        self.send("design", review=self.s["review"])
        self.send("edit", brief=dict(self.s["brief"], story="A different ending"))
        latest = self.s

        def api(command, **args):
            return handle(self.engine, dict(id=key, command=command, **args))

        entries = api("history")
        takes = [item["take"] for item in entries if "take" in item]
        self.assertEqual(len(takes), 2)
        for take, scene in zip(takes, (b"second", b"first")):
            record = api("revision", revision=revision, take=take)
            self.assertEqual(
                record["artwork"],
                dict(design=artwork.encode(b"design"), scene=artwork.encode(scene)),
            )
            self.assertEqual(set(record), {"brief", "portraitData", "artwork"})
        self.assertEqual(
            api("revision", revision=revision)["artwork"],
            dict(design=artwork.encode(b"new design")),
        )
        with self.assertRaises(ValueError):
            api("revision", revision=revision + 1, take=takes[0])
        self.assertEqual(latest, api("read"))
        with self.engine.db:
            self.engine.db.execute("UPDATE archived_images SET data=?", (b"damaged",))
        with self.assertRaisesRegex(ValueError, "Damaged"):
            api("revision", revision=revision, take=takes[0])

    def test_stale_token_returns_json_before_dispatch(self):
        from app import Handler
        from types import SimpleNamespace
        import json
        from unittest.mock import Mock

        handler = object.__new__(Handler)
        handler.server = SimpleNamespace(host="localhost", token="current")
        handler.path = "/api"
        handler.headers = {"Host": "localhost", "X-Flow": "old"}
        handler.send = Mock()
        with patch("app.dispatch") as dispatch:
            handler.do_POST()
            dispatch.assert_not_called()
        body, mime, status = handler.send.call_args.args
        self.assertEqual((mime, status), ("application/json", 403))
        self.assertEqual(json.loads(body)["code"], "stale_session")

    def test_late_render_is_discarded(self):
        self.portrait()
        self.send("approve")

        def concurrent_edit(*args):
            self.send("edit", brief=dict(self.s["brief"], story="A different story"))
            return b"obsolete"

        with patch("artwork.generate", side_effect=concurrent_edit):
            with self.assertRaisesRegex(ValueError, "Board changed"):
                self.send("design", review={})
        self.assertEqual(
            self.engine.db.execute("SELECT count(*) FROM artwork").fetchone()[0], 0
        )

    @patch("artwork.key", return_value="test")
    @patch("artwork.request_image", side_effect=ValueError("no image"))
    @patch("artwork.LIMIT", 1)
    @patch("importlib.util.find_spec", return_value=True)
    def test_consent_failure_and_budget(self, found, provider, key):
        self.portrait()
        self.send("approve")
        with self.assertRaisesRegex(ValueError, "Confirm"):
            self.send("design", review={})
        with self.assertRaisesRegex(ValueError, "no image"):
            self.send("design", review={}, consent=True)
        with self.assertRaisesRegex(ValueError, "limit"):
            self.send("design", review={}, consent=True)
        self.send("read")
        self.assertEqual(self.s["artwork"], {})
        provider.assert_called_once()

    @patch(
        "artwork.setting",
        side_effect=lambda name, default="": "fake-key"
        if name.endswith("_KEY")
        else "1",
    )
    def test_local_allowances_are_separate_and_extension_is_once(self, setting):
        import json
        import artwork

        with self.engine.db:
            self.engine.db.execute("INSERT INTO image_calls(day) VALUES(date('now'))")
        options = artwork.options(self.engine)
        self.assertNotIn("fake-key", json.dumps(options))
        self.assertEqual([item["remaining"] for item in options], [0, 1, 1])
        change = dict(
            command="extend", provider="openrouter", day=options[0]["day"], limit=1
        )
        self.assertEqual(handle(self.engine, change)[0]["remaining"], 3)
        for update in ({}, {"provider": "other"}, {"provider": "openai"}):
            with self.assertRaises(ValueError):
                handle(self.engine, {**change, **update})
        self.assertEqual(
            self.engine.db.execute("SELECT count(*) FROM image_calls").fetchone()[0], 1
        )

    @patch("artwork.normalize", side_effect=lambda data, portrait: data)
    @patch("artwork.urllib.request.urlopen")
    def test_provider_protocols(self, send, normalize):
        import artwork
        import json

        data = artwork.encode(b"output")
        results = {
            "openrouter": dict(
                choices=[
                    dict(
                        message=dict(
                            images=[
                                dict(
                                    image_url=dict(url="data:image/jpeg;base64," + data)
                                )
                            ]
                        )
                    )
                ]
            ),
            "openai": dict(data=[dict(b64_json=data)]),
            "gemini": dict(
                steps=[
                    dict(type="model_output", content=[dict(type="image", data=data)])
                ]
            ),
        }
        for provider, response in results.items():
            for i, stage in enumerate(("portrait", "design", "scene")):
                refs = [b"portrait", b"design"][:i]
                send.return_value.__enter__.return_value.read.return_value = json.dumps(
                    response
                ).encode()
                self.assertEqual(
                    artwork.request_image("test-secret", stage, BRIEF, refs, provider),
                    b"output",
                )
                req = send.call_args.args[0]
                body = json.loads(req.data)
                self.assertNotIn("test-secret", req.full_url + req.data.decode())
                self.assertEqual(body["model"], artwork.PROVIDERS[provider][2])
                if provider == "openai":
                    self.assertTrue(
                        req.full_url.endswith("edits" if refs else "generations")
                    )
                    images = [
                        item["image_url"].split(",")[1]
                        for item in body.get("images", [])
                    ]
                elif provider == "gemini":
                    images = [item["data"] for item in body["input"][1:]]
                else:
                    images = [
                        item["image_url"]["url"].split(",")[1]
                        for item in body["messages"][0]["content"][1:]
                    ]
                self.assertEqual(images, [artwork.encode(ref) for ref in refs])
        send.return_value.__enter__.return_value.read.return_value = b"{}"
        with self.assertRaisesRegex(ValueError, "no usable image"):
            artwork.request_image("test-secret", "scene", BRIEF, refs, "gemini")
        self.assertEqual(send.call_count, 10)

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
        from boards import LEGACY_VERSIONS

        self.publish()
        key = self.s["id"]
        db = self.engine.db
        current = self.engine.studio_version
        self.engine.studio_version = "different"
        with self.assertRaisesRegex(ValueError, "rules changed"):
            self.send("read")
        self.engine.studio_version = current
        for index, version in enumerate(LEGACY_VERSIONS):
            with db:
                db.execute(
                    """UPDATE boards SET snapshot=json_set(snapshot, '$.version', ?)
                       WHERE id=? AND revision>?""",
                    (version, key, index),
                )
            self.send("read")
        with self.subTest("history integrity"):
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


class BoardContracts(unittest.TestCase):
    def test_shared_helper_cannot_drop_revision_or_image_check(self):
        import json
        import subprocess

        here = Path(__file__).resolve().parent
        compiler = here.parents[1] / "target/debug/axiomc"
        source = (here / "studio.ax").read_text()
        for guard, predicate in (
            ("    expected == b.revision and ", "expected == b.revision or"),
            (" or a.image != b.image", "old.image == proposal.image"),
        ):
            with self.subTest(guard=guard), tempfile.TemporaryDirectory() as directory:
                self.assertEqual(source.count(guard), 1)
                path = Path(directory) / "studio.ax"
                path.write_text(source.replace(guard, ""))
                (path.parent / "flow.ax").write_bytes((here / "flow.ax").read_bytes())
                result = subprocess.run(
                    [
                        compiler,
                        "check",
                        path,
                        "--profile=verified-release",
                        "--format=json",
                    ],
                    capture_output=True,
                    text=True,
                )
                self.assertNotEqual(result.returncode, 0)
                errors = json.loads(result.stdout)["diagnostics"]
                self.assertTrue(
                    any(
                        e["category"] == "postcondition_violation"
                        and predicate in e["expected_predicate"]
                        for e in errors
                    ),
                    errors,
                )
