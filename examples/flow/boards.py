"""Snapshot storage for the Axiom character board. No client-supplied revisions or approvals are stored."""

import json
import uuid

from engine import require, text, natural


def read(engine, key):
    require(isinstance(key, str), "Invalid board ID")
    row = engine.db.execute(
        "SELECT snapshot FROM boards WHERE id=? ORDER BY revision DESC LIMIT 1", (key,)
    ).fetchone()
    require(row, "Unknown board")
    state = json.loads(row[0])
    require(
        state["version"] == engine.studio_version,
        "Board rules changed. Start a new board.",
    )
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
        command in ("create", "edit", "approve", "build", "publish"),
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
        result = json.loads(reply)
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
