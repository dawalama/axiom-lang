"""Snapshot storage for the Axiom character board. No client-supplied revisions or approvals are stored."""

import base64
import hashlib
import json
import uuid

import artwork

from engine import require, text, natural
from replay import same

# Replay only the explicit sequence of supported snapshot formats.
PORTRAIT_VERSION = "4d02906935e524286000bc15bada4cc54414db3b1df63d09bb2b84298a9b9675"
LEGACY_VERSIONS = (
    "67d5481223a4ab64311423a5eaa35d3c9f3e6ed829d7815100ed9d6e3336d908",
    "e4d1736fa282819a42918b260f973f8fb0ded5417a3f0c21d7820d23b07c9981",
    PORTRAIT_VERSION,
)
PRODUCTION_VERSION = "b7cdff58864a376331046dd58e2fc6ec0472d058dba34b505a01955f0f42de14"
COMMANDS = ("edit", "approve", "build", "publish")


def image_bytes(engine, digest, upload=None):
    require(isinstance(digest, str) and len(digest) == 64, "Invalid image ID")
    if upload is None:
        row = engine.db.execute(
            "SELECT data FROM portraits WHERE id=?", (digest,)
        ).fetchone()
        require(row, "Missing portrait")
        data = row[0]
    else:
        require(isinstance(upload, str) and upload.isascii(), "Invalid portrait")
        data = base64.b64decode(upload, validate=True)
    require(
        len(data) <= 768 * 1024
        and data.startswith(b"\xff\xd8\xff")
        and data.endswith(b"\xff\xd9")
        and hashlib.sha256(data).hexdigest() == digest,
        "Invalid or mismatched portrait",
    )
    if upload is not None:
        engine.db.execute(
            "INSERT OR IGNORE INTO portraits VALUES (?,?)", (digest, data)
        )
    return data


def evaluate(engine, command, expected, brief, prior):
    require(
        isinstance(brief, dict)
        and set(brief) - {"image"} == {"name", "story", "hair", "suit", "mood"}
        and text(brief["name"], 80)
        and text(brief["story"], 480),
        "Provide a name, description and three style choices",
    )
    # Only a typed brief and the expected revision come from the editor.
    message = dict(
        command=command,
        expected=expected,
        brief={"image": "", **brief},
        previous={"image": "", **prior["brief"]} if prior else None,
        board=prior.get("board"),
    )
    return ask_board(engine, message)


def ask_board(engine, message):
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
        version = saved.get("version")
        require(
            version in LEGACY_VERSIONS
            and (
                not prior
                or LEGACY_VERSIONS.index(prior["version"])
                <= LEGACY_VERSIONS.index(version)
            )
            and isinstance(brief, dict)
            and (version == PORTRAIT_VERSION or "image" not in brief),
            f"Incompatible board at revision {revision}",
        )
        # These snapshots have no command log. Require exactly one legal
        # transition that reproduces every field, including the old plan.
        matches = 0
        for cmd in COMMANDS if prior else ("create",):
            response = evaluate(engine, cmd, expected, brief, prior)
            if not response:
                continue
            candidate = dict(response, id=key, version=version, brief=brief)
            bind_review(engine, prior, candidate, cmd, expected, saved.get("review"))
            if same(saved, candidate):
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
            state.get("version") in LEGACY_VERSIONS
            and engine.studio_version == PRODUCTION_VERSION,
            "Board rules changed. Start a new board.",
        )
        check_history(engine, key, state)
    return state


def assets(engine, state):
    revision = state.get("renderRevision", state["board"]["revision"])
    rows = engine.db.execute(
        "SELECT kind,digest,data FROM artwork WHERE board=? AND revision=?",
        (state["id"], revision),
    )
    images = {}
    for kind, digest, data in rows:
        require(
            kind in ("design", "scene") and artwork.digest(data) == digest,
            "Damaged artwork",
        )
        images[kind] = data
    return images


def fingerprints(images):
    return {kind: artwork.digest(data) for kind, data in images.items()}


def evidence(values):
    require(
        isinstance(values, dict)
        and values.keys() <= {"design", "scene"}
        and all(isinstance(v, str) and len(v) == 64 for v in values.values()),
        "Invalid artwork review",
    )
    return {"design": "", "scene": "", **values}


def production(engine, state, expected, images, review):
    require(natural(expected, 2**53 - 1), "Invalid revision")
    result = ask_board(
        engine,
        dict(
            command="production",
            board=state["board"],
            expected=expected,
            actual=evidence(fingerprints(images)),
            reviewed=evidence(review),
            accepted=evidence(state.get("review", {})),
        ),
    )
    require(
        isinstance(result, dict)
        and result.keys()
        == {"design", "scene", "discard_scene", "build", "publish", "exportable"}
        and all(type(value) is bool for value in result.values()),
        "Invalid production plan",
    )
    return result


def bind_review(engine, prior, state, command, expected, review):
    if command in ("build", "publish") and prior["brief"].get("image"):
        images = assets(engine, prior)
        plan = production(engine, prior, expected, images, review)
        require(
            plan[command], "Review both the design and storyboard before continuing"
        )
        state.update(
            renderRevision=prior.get("renderRevision", expected),
            review=fingerprints(images),
        )


def render_image(engine, req):
    stage = req["command"]
    if stage == "portrait":
        brief = req.get("brief")
        require(
            isinstance(brief, dict)
            and text(brief.get("name"), 80)
            and text(brief.get("story"), 480),
            "Enter a name and story",
        )
        data = artwork.generate(
            engine,
            stage,
            brief,
            [],
            req.get("consent"),
            req.get("provider", "openrouter"),
        )
        return dict(image=artwork.digest(data), portraitData=artwork.encode(data))
    state = read(engine, req.get("id"))
    revision = req.get("revision")
    brief = state["brief"]
    refs = [image_bytes(engine, brief.get("image"))]
    images = assets(engine, state)
    review = req.get("review")
    plan = production(engine, state, revision, images, review)
    require(plan[stage], "Review the current identity and artwork first")
    if stage == "scene":
        refs.append(images["design"])
    data = artwork.generate(
        engine,
        stage,
        brief,
        refs,
        req.get("consent"),
        req.get("provider", "openrouter"),
    )
    with engine.db:
        engine.db.execute("BEGIN IMMEDIATE")
        latest = read(engine, state["id"])
        plan = production(engine, latest, revision, assets(engine, latest), review)
        require(
            plan[stage],
            "Board changed while generating. Reload to continue.",
        )
        # Archive the complete pair before replacing either half. This shares
        # the write transaction with invalidation and the new render.
        if stage in images:
            for item in images.values():
                engine.db.execute(
                    "INSERT OR IGNORE INTO archived_images VALUES (?,?)",
                    (artwork.digest(item), item),
                )
            engine.db.execute(
                "INSERT INTO artwork_history(board,revision,design,scene) VALUES (?,?,?,?)",
                (state["id"], revision, review["design"], review.get("scene")),
            )
        if stage == "design" and plan["discard_scene"]:
            engine.db.execute(
                "DELETE FROM artwork WHERE board=? AND revision=? AND kind='scene'",
                (state["id"], revision),
            )
        engine.db.execute(
            "INSERT OR REPLACE INTO artwork VALUES(?,?,?,?,?)",
            (state["id"], revision, stage, artwork.digest(data), data),
        )
        return hydrate(engine, state)


def hydrate(engine, state):
    # Keep saved recipes separate from the live preview.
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
    result = dict(state, recipes=found)
    digest = state["brief"].get("image")
    if digest:
        result["portraitData"] = base64.b64encode(image_bytes(engine, digest)).decode(
            "ascii"
        )
        images = assets(engine, state)
        result["artwork"] = {k: artwork.encode(v) for k, v in images.items()}
        result["review"] = fingerprints(images)
        plan = production(
            engine, state, state["board"]["revision"], images, result["review"]
        )
        for gate in ("publish", "exportable"):
            require(not state["plan"][gate] or plan[gate], "Missing reviewed artwork")
        result["production"] = plan
    return result


def history(engine, key):
    require(isinstance(key, str), "Invalid board ID")
    rows = engine.db.execute(
        "SELECT revision,snapshot FROM boards WHERE id=? ORDER BY revision DESC", (key,)
    )
    entries = []
    for revision, raw in rows:
        state = json.loads(raw)
        b = state["board"]
        render = state.get("renderRevision", revision)
        kinds = [
            kind
            for (kind,) in engine.db.execute(
                "SELECT kind FROM artwork WHERE board=? AND revision=?", (key, render)
            )
        ]
        label = (
            "Published"
            if b["published"] == revision
            else "Accepted"
            if state["plan"]["publish"]
            else "Storyboard"
            if "scene" in kinds
            else "Design"
            if "design" in kinds
            else "Approved"
            if state["plan"]["approved"]
            else "Brief"
        )
        entries.append(dict(revision=revision, label=label))
        for seq, scene in engine.db.execute(
            "SELECT seq,scene FROM artwork_history WHERE board=? AND revision=? ORDER BY seq DESC",
            (key, revision),
        ):
            entries.append(
                dict(
                    revision=revision,
                    take=seq,
                    label="Earlier storyboard" if scene else "Earlier design",
                )
            )
    require(entries, "Unknown board")
    return entries


def preview(engine, key, revision, take):
    # Read-only projection. No action flags, shot references or approvals.
    require(isinstance(key, str) and natural(revision, 2**53 - 1), "Invalid revision")
    row = engine.db.execute(
        "SELECT snapshot FROM boards WHERE id=? AND revision=?", (key, revision)
    ).fetchone()
    require(row, "Unknown revision")
    state = json.loads(row[0])
    brief = state["brief"]
    result = dict(brief=brief)
    if brief.get("image"):
        result["portraitData"] = artwork.encode(image_bytes(engine, brief["image"]))
    if take is None:
        images = assets(engine, state)
        if "renderRevision" in state:
            require(fingerprints(images) == state["review"], "Missing reviewed artwork")
    else:
        require(natural(take, 2**53 - 1), "Invalid take")
        row = engine.db.execute(
            "SELECT design,scene FROM artwork_history WHERE board=? AND revision=? AND seq=?",
            (key, revision, take),
        ).fetchone()
        require(row, "Unknown take")
        images = {}
        for kind, digest in zip(("design", "scene"), row):
            if digest is None:
                continue
            saved = engine.db.execute(
                "SELECT data FROM archived_images WHERE digest=?", (digest,)
            ).fetchone()
            require(
                saved and artwork.digest(saved[0]) == digest, "Damaged archived artwork"
            )
            images[kind] = saved[0]
    result["artwork"] = {k: artwork.encode(v) for k, v in images.items()}
    return result


def handle(engine, req):
    command = req.get("command")
    key = req.get("id")
    if command == "providers":
        return artwork.options(engine)
    if command == "extend":
        return artwork.extend(engine, req)
    if command == "history":
        return history(engine, key)
    if command == "revision":
        return preview(engine, key, req.get("revision"), req.get("take"))
    if command in ("portrait", "design", "scene"):
        return render_image(engine, req)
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
        require(isinstance(brief, dict), "Invalid brief")
        if "portraitData" in req:
            require(command in ("create", "edit"), "Unexpected upload")
            image_bytes(engine, brief.get("image"), req["portraitData"])
        result = evaluate(engine, command, expected, brief, prior)
        require(
            result,
            "Rejected by Axiom. Check the brief, current revision and allowed operation.",
        )
        state = dict(result, id=key, brief=brief, version=engine.studio_version)
        bind_review(engine, prior, state, command, expected, req.get("review"))
        engine.db.execute(
            "INSERT INTO boards VALUES (?,?,?)",
            (key, state["board"]["revision"], json.dumps(state)),
        )
        return hydrate(engine, state)
