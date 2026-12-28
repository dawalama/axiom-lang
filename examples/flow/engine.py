"""Single-writer DAG runner. The only connector is a local SQLite outbox."""

import hashlib
import json
from pathlib import Path
import re
import sqlite3
import subprocess
import uuid

HERE = Path(__file__).resolve().parent
BUILD = HERE.parents[1] / "target/flow"
BINARY = BUILD / "studio/target/debug/studio"
TEMPLATES = {
    p.stem: json.loads(p.read_text())
    for p in sorted((HERE / "workflows").glob("*.json"))
}
TERMINAL = {"Done", "Failed", "Rejected", "Cancelled", "Refused"}
# Only this pair is eligible for a replay-checked migration.
SCHEDULER_UPGRADE = (
    "013b412cc211276cb5a259282929aca9faf7c0365d7de5566ea69a4283c9f785",
    "2ac25e843b3a6c523c88398fedbd7b8a8465b4cfdfc7a0e2625c010213eb47ca",
)
COMMANDS = {"advance", "approve", "reject", "cancel"}


def require(ok, message):
    if not ok:
        raise ValueError(message)


def natural(value, limit=1_000_000):
    return type(value) is int and 0 <= value <= limit


def text(value, limit):
    return (
        isinstance(value, str)
        and 0 < len(value.strip()) <= limit
        and value.isprintable()
    )


def validate(data, nodes, policy):
    require(
        isinstance(data, dict) and set(data) == {"amount", "failures", "advice"},
        "Expected amount, failures and advice",
    )
    require(
        natural(data["amount"]) and natural(data["failures"], 10),
        "Invalid amount or failure count",
    )
    a = data["advice"]
    require(
        isinstance(a, dict)
        and set(a) == {"route", "confidence", "reason"}
        and a["route"] in ("proceed", "review")
        and natural(a["confidence"], 100)
        and text(a["reason"], 240),
        "Expected route, confidence (0–100) and a short reason",
    )

    require(isinstance(nodes, list) and 2 <= len(nodes) <= 32, "Provide 2–32 nodes")
    seen = {}
    used = set()
    actions = []
    for i, n in enumerate(nodes):
        require(
            isinstance(n, dict)
            and set(n)
            == ({"id", "kind", "label", "after"} if i else {"id", "kind", "label"}),
            "Invalid node fields",
        )
        key, kind = n["id"], n["kind"]
        require(
            text(key, 24)
            and re.fullmatch("[a-z][a-z0-9_]*", key)
            and key not in seen
            and text(n["label"], 40),
            "Use unique lowercase IDs and short labels",
        )
        require(
            kind in ("start", "note", "join", "route", "suggest", "action", "end")
            and (kind == "start") == (i == 0)
            and (kind == "end") == (i == len(nodes) - 1),
            "Use one start first and one end last",
        )
        if kind == "action":
            actions.append(key)
        parents = n.get("after", [])
        require(
            isinstance(parents, list)
            and (not i or parents)
            and len(parents) <= 32
            and all(text(p, 32) for p in parents)
            and len(set(parents)) == len(parents),
            "Expected distinct dependencies",
        )
        for edge in parents:
            parent, dot, port = edge.partition(".")
            require(
                parent in seen
                and (port in ("fast", "manual") if dot else True)
                and bool(dot) == (seen[parent] == "route"),
                "Use earlier nodes and .fast or .manual on routes",
            )
            used.add(edge)
        seen[key] = kind
    require(
        actions == policy["sequence"] and set(actions) == set(policy["actions"]),
        "Action IDs and order must match the fixed policy",
    )
    for key, kind in seen.items():
        if kind == "route":
            require(
                {key + ".fast", key + ".manual"} <= used, "Connect both route outputs"
            )
        elif kind != "end":
            require(key in used, "Disconnected node " + key)


class Engine:
    def __init__(self, path):
        self.version = hashlib.sha256((HERE / "flow.ax").read_bytes()).hexdigest()
        manifest = json.loads((BUILD / "studio/axiom.manifest.json").read_text())
        self.studio_version = hashlib.sha256(
            (HERE / "studio.ax").read_bytes()
        ).hexdigest()
        sources = {
            Path(item["path"]).name: item["sha256"] for item in manifest["sources"]
        }
        proof = manifest["verification"]
        require(
            manifest["profile"] == "verified-release"
            and len(manifest["sources"]) == 2
            and sources == {"flow.ax": self.version, "studio.ax": self.studio_version}
            and proof["proved"] > 0
            and proof["failed"] == proof["unknown"] == 0,
            "Rebuild with run.sh",
        )
        self.db = sqlite3.connect(path)
        self.db.executescript("""
            CREATE TABLE IF NOT EXISTS runs(id TEXT PRIMARY KEY, snapshot TEXT NOT NULL);
            CREATE TABLE IF NOT EXISTS events(run TEXT, revision INTEGER, entry TEXT NOT NULL,
                PRIMARY KEY(run, revision));
            CREATE TABLE IF NOT EXISTS outbox(run TEXT, action TEXT, amount INTEGER, label TEXT,
                PRIMARY KEY(run, action));
            CREATE TABLE IF NOT EXISTS image_calls(day TEXT NOT NULL, provider TEXT NOT NULL DEFAULT 'openrouter');
            CREATE TABLE IF NOT EXISTS image_allowance(day TEXT NOT NULL, provider TEXT NOT NULL,
                extra INTEGER NOT NULL, PRIMARY KEY(day,provider));
            CREATE TABLE IF NOT EXISTS archived_images(digest TEXT PRIMARY KEY, data BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS artwork_history(
                seq INTEGER PRIMARY KEY, board TEXT NOT NULL, revision INTEGER NOT NULL,
                design TEXT NOT NULL, scene TEXT);
            CREATE INDEX IF NOT EXISTS history_board ON artwork_history(board, revision);
            CREATE TABLE IF NOT EXISTS artwork(board TEXT, revision INTEGER, kind TEXT, digest TEXT NOT NULL,
                data BLOB NOT NULL, PRIMARY KEY(board,revision,kind));
            CREATE TABLE IF NOT EXISTS portraits(id TEXT PRIMARY KEY, data BLOB NOT NULL);
            CREATE TABLE IF NOT EXISTS boards(id TEXT, revision INTEGER, snapshot TEXT NOT NULL,
                PRIMARY KEY(id, revision));
        """)
        if "provider" not in {
            row[1] for row in self.db.execute("PRAGMA table_info(image_calls)")
        }:
            self.db.execute(
                "ALTER TABLE image_calls ADD COLUMN provider TEXT NOT NULL DEFAULT 'openrouter'"
            )
        self.worker = subprocess.Popen(
            [BINARY], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True
        )

    def close(self):
        self.worker.stdin.close()
        self.worker.wait()
        self.worker.stdout.close()
        self.db.close()

    def ask(self, *args):
        print(
            *(int(v) if type(v) is bool else v for v in args),
            file=self.worker.stdin,
            flush=True,
        )
        result = self.worker.stdout.readline().split()
        if not result:
            raise RuntimeError("Axiom worker stopped")
        return result

    def start(self, template, data, nodes):
        require(type(template) is str and template in TEMPLATES, "Unknown workflow")
        policy = TEMPLATES[template]["policy"]
        validate(data, nodes, policy)
        key = uuid.uuid4().hex
        state = dict(
            id=key,
            template=template,
            policy=policy,
            nodes=nodes,
            input=data,
            version=self.version,
            revision=0,
            index=0,
            status="Ready",
            steps={},
            remaining=policy["budget"],
            attempts=0,
            approved=False,
            advised=False,
        )
        with self.db:
            self.db.execute("INSERT INTO runs VALUES (?,?)", (key, json.dumps(state)))
        return self.read(key)

    def snapshot(self, key):
        require(type(key) is str, "Invalid run ID")
        row = self.db.execute("SELECT snapshot FROM runs WHERE id=?", (key,)).fetchone()
        require(row, "Unknown run")
        return json.loads(row[0])

    def read(self, key):
        state = self.snapshot(key)
        state["events"] = [
            json.loads(r[0])
            for r in self.db.execute(
                "SELECT entry FROM events WHERE run=? ORDER BY revision", (key,)
            )
        ]
        state["outbox"] = [
            dict(action=a, amount=b, label=c)
            for a, b, c in self.db.execute(
                "SELECT action,amount,label FROM outbox WHERE run=? ORDER BY rowid",
                (key,),
            )
        ]
        return state

    def recent(self):
        return [
            dict(id=k, template=s["template"], status=s["status"])
            for k, raw in self.db.execute(
                "SELECT id,snapshot FROM runs ORDER BY rowid DESC LIMIT 30"
            )
            for s in [json.loads(raw)]
        ]

    def advance(self, key, revision, command="advance"):
        require(
            type(command) is str and command in COMMANDS and natural(revision),
            "Invalid command",
        )
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            s = self.snapshot(key)
            if s["version"] != self.version:
                from replay import check

                require(
                    (s["version"], self.version) == SCHEDULER_UPGRADE
                    and check(self.read(key), allow_initial=True)["status"]
                    == "matched",
                    "Policy source changed. Start a new run.",
                )
                s["version"] = self.version
            require(revision == s["revision"], "Stale revision. Reload the run.")
            (signal,) = self.ask(
                "resume", s["status"] == "Waiting", s["status"] in TERMINAL, command
            )
            require(signal != "Ignore", "Command unavailable in this state")
            node = s["nodes"][s["index"]]
            if signal == "Stop":
                s["status"] = "Rejected" if command == "reject" else "Cancelled"
                status, detail, fast = s["status"], "Stopped by operator", False
            else:
                if signal == "Grant":
                    s["approved"] = True
                status, detail, fast = self.run_node(s, node)
            s["revision"] += 1
            entry = dict(
                revision=s["revision"],
                command=command,
                node=node["id"],
                status=status,
                detail=detail,
                remaining=s["remaining"],
                attempt=s["attempts"],
                fast=fast,
            )
            s["steps"][node["id"]] = entry
            s.update(self.schedule(s, status, node["kind"] == "end"))
            self.db.execute(
                "INSERT INTO events VALUES (?,?,?)",
                (key, s["revision"], json.dumps(entry)),
            )
            self.db.execute(
                "UPDATE runs SET snapshot=? WHERE id=?", (json.dumps(s), key)
            )
        return self.read(key)

    def schedule(self, state, event, last):
        index, attempts, approved, status = self.ask(
            "schedule",
            state["index"],
            state["attempts"],
            state["approved"],
            event,
            last,
        )
        require(
            approved in ("0", "1")
            and status in TERMINAL | {"Retry", "Ready", "Waiting"},
            "Invalid scheduler response",
        )
        return dict(
            index=int(index),
            attempts=int(attempts),
            approved=approved == "1",
            status=status,
        )

    def run_node(self, s, node):
        edges = []
        for ref in node.get("after", []):
            parent, _, port = ref.partition(".")
            prior = s["steps"][parent]
            edges.extend([port or "always", prior["status"], prior["fast"]])
        kind, data, policy = node["kind"], s["input"], s["policy"]
        hint = data["advice"]
        if edges:
            required = kind in ("action", "end")
            sequence = policy["sequence"]
            expected = sequence.index(node["id"]) if kind == "action" else len(sequence)
            receipts = []
            if required:
                receipts = self.db.execute(
                    "SELECT action,amount,label FROM outbox WHERE run=? ORDER BY rowid",
                    (s["id"],),
                ).fetchall()
                if len(receipts) == expected and receipts != [
                    (action, data["amount"], policy["actions"][action])
                    for action in sequence[:expected]
                ]:
                    return (
                        "Failed",
                        "Receipts differ from the required action sequence",
                        False,
                    )
            (ready,) = self.ask("inputs", required, expected, len(receipts), *edges)
            if ready == "Block":
                return "Failed", "Required action or dependency missing", False
            if ready == "Skip":
                return "Skipped", "Inactive branch", False
            if ready != "Run":
                raise RuntimeError("Unexpected dependency decision")
        if kind == "suggest":
            s["advised"] = True
            return (
                "Done",
                f'{hint["route"]} · {hint["confidence"]}% · {hint["reason"]}',
                False,
            )
        if kind not in ("route", "action"):
            return "Done", node["label"], False
        fast, outcome, balance, attempts = self.ask(
            "step",
            data["amount"],
            s["remaining"],
            s["approved"],
            s["advised"],
            hint["route"] == "proceed",
            hint["confidence"],
            policy["minimum"],
            policy["review_at"],
            policy["attempts"],
            s["attempts"],
            data["failures"],
            False,
        )
        if kind == "route":
            return "Done", "Fast path" if fast == "1" else "Manual path", fast == "1"
        s.update(remaining=int(balance), attempts=int(attempts))
        label = policy["actions"][node["id"]]
        if outcome == "Recorded":
            self.db.execute(
                "INSERT INTO outbox VALUES (?,?,?,?)",
                (s["id"], node["id"], data["amount"], label),
            )
            return "Done", f'{label} · {data["amount"]} credits recorded', False
        if outcome == "Waiting":
            reason = (
                "Amount reaches review limit"
                if data["amount"] >= policy["review_at"]
                else "No eligible suggestion"
            )
            return "Waiting", reason + " · " + label, False
        if outcome == "Refused":
            return "Refused", "Insufficient budget", False
        if outcome == "Exhausted":
            return "Failed", "Attempt limit reached", False
        if outcome != "Retry":
            raise RuntimeError("Unexpected decision")
        return "Retry", "Local connector unavailable", False
