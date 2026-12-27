"""Snapshot storage for the Axiom character board. No client-supplied revisions or approvals are stored."""

import json
import uuid

from engine import require, text, natural
from replay import same

# Only this response-encoding change has a checked compatibility diff.
# A matching history alone cannot approve an arbitrary change of policy.
BOARD_VIEW_UPGRADE = (
    "67d5481223a4ab64311423a5eaa35d3c9f3e6ed829d7815100ed9d6e3336d908",
    "e4d1736fa282819a42918b260f973f8fb0ded5417a3f0c21d7820d23b07c9981",
)
COMMANDS = ("edit", "approve", "build", "publish")


def evaluate(engine, command, expected, brief, prior):
    require(
        isinstance(brief, dict)
        and set(brief) == {"name", "story", "hair", "suit", "mood"}
        and text(brief["name"], 80)
        and text(brief["story"], 480),
        "Provide a name, description and three style choices",
    )
    # Only a typed brief and the expected revision come from the editor.
    message = dict(
        command=command,
        expected=expected,
        brief=brief,
        previous=prior.get("brief"),
        board=prior.get("board"),
    )
    print("board", json.dumps(message), file=engine.worker.stdin, flush=True)
    reply = engine.worker.stdout.readline()
    if not reply:
        raise RuntimeError("Axiom worker stopped")
    return json.loads(reply)


def check_history(engine, key, latest):
    prior = {}
    rows = engine.db.execute(
        "SELECT revision,snapshot FROM boards WHERE id=? ORDER BY revision", (key,)
    )
    for expected, (revision, raw) in enumerate(rows):
        saved = json.loads(raw)
        require(
            revision == expected + 1 and isinstance(saved, dict),
            "Incomplete board history",
        )
        brief = saved.get("brief")
        # These snapshots have no command log. Require exactly one legal
        # transition that reproduces every field, including the old plan.
        matches = 0
        for cmd in COMMANDS if prior else ("create",):
            response = evaluate(engine, cmd, expected, brief, prior)
            if response and same(
                saved,
                dict(response, id=key, version=BOARD_VIEW_UPGRADE[0], brief=brief),
            ):
                matches += 1
        require(matches == 1, f"Incompatible board at revision {revision}")
        prior = saved
    require(same(prior, latest), "Board changed during replay")


def read(engine, key):
    require(isinstance(key, str), "Invalid board ID")
    row = engine.db.execute(
        "SELECT snapshot FROM boards WHERE id=? ORDER BY revision DESC LIMIT 1", (key,)
    ).fetchone()
    require(row, "Unknown board")
    state = json.loads(row[0])
    if state.get("version") != engine.studio_version:
        require(
            (state.get("version"), engine.studio_version) == BOARD_VIEW_UPGRADE,
            "Board rules changed. Start a new board.",
        )
        check_history(engine, key, state)
    return state


def hydrate(engine, state):
    # The renderer reads each original recipe, even while it is stale.
    found = {}
    for asset in ("portrait", "expressions", "costume", "poses"):
        rev = state["board"][asset]
        if rev and rev not in found:
            row = engine.db.execute(
                "SELECT snapshot FROM boards WHERE id=? AND revision=?",
                (state["id"], rev),
            ).fetchone()
            require(row, "Missing recipe snapshot")
            found[rev] = json.loads(row[0])["brief"]
    return dict(state, recipes=found)


def handle(engine, req):
    command = req.get("command")
    key = req.get("id")
    if command == "list":
        rows = engine.db.execute("""SELECT snapshot FROM boards WHERE rowid IN
            (SELECT max(rowid) FROM boards GROUP BY id) ORDER BY rowid DESC LIMIT 50""")
        return [
            dict(id=s["id"], name=s["brief"]["name"], revision=s["board"]["revision"])
            for (raw,) in rows
            for s in [json.loads(raw)]
        ]
    if command == "read":
        return hydrate(engine, read(engine, key))
    require(
        command in ("create", *COMMANDS),
        "Unknown board command",
    )
    with engine.db:
        engine.db.execute("BEGIN IMMEDIATE")
        if command == "create":
            key = uuid.uuid4().hex
            prior = {}
            expected = 0
        else:
            prior = read(engine, key)
            expected = req.get("revision")
            require(natural(expected, 2**53 - 1), "Invalid revision")
        brief = req.get("brief", prior.get("brief"))
        result = evaluate(engine, command, expected, brief, prior)
        require(
            result,
            "Rejected by Axiom. Check the brief, current revision and allowed operation.",
        )
        state = dict(result, id=key, brief=brief, version=engine.studio_version)
        engine.db.execute(
            "INSERT INTO boards VALUES (?,?,?)",
            (key, state["board"]["revision"], json.dumps(state)),
        )
        return hydrate(engine, state)
