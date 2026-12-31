"""Local, append-only workflow history. Workers execute outside the transaction."""

import hashlib
import json
from pathlib import Path
import re
import sqlite3
import subprocess
import time
import uuid

EDITABLE = {"destination", "payload", "lease", "backoff", "attempts"}
STATES = ("blocked", "ready", "waiting", "done", "skipped", "running", "failed")

HERE = Path(__file__).resolve().parent
BUILD = HERE.parent / "target/flow/tables"


def encode(obj):
    return json.dumps(obj, sort_keys=True, allow_nan=False, separators=(",", ":"))


def fingerprint(run, proposal):
    return hashlib.sha256(encode([run, proposal]).encode()).hexdigest()


def require(ok, why):
    if not ok:
        raise ValueError(why)


def validate(graph):
    require(isinstance(graph, list) and 1 <= len(graph) <= 100, "Expected 1–100 nodes")
    seen = set()
    for node in graph:
        require(
            isinstance(node, dict)
            and node.keys()
            <= {
                "id",
                "activity",
                "after",
                "delay",
                "when",
                "choices",
                "payload",
                "destination",
                "attempts",
                "lease",
                "backoff",
            },
            "Unknown node field",
        )
        for key in ("id", "activity"):
            require(
                isinstance(node.get(key), str)
                and re.fullmatch(r"[a-z][a-z0-9_]{0,62}", node[key]),
                "Invalid node name",
            )
        parents = node.get("after", [])
        require(
            node["id"] not in seen
            and isinstance(parents, list)
            and all(isinstance(p, str) for p in parents),
            "Expected unique IDs and earlier dependencies",
        )
        if "destination" in node:
            require(
                isinstance(node["destination"], str) and node["destination"].strip(),
                "Invalid destination",
            )
        if "choices" in node:
            require(
                node["activity"] == "signal"
                and isinstance(node["choices"], list)
                and node["choices"],
                "Expected signal choices",
            )
        if "when" in node:
            cond = node["when"]
            require(
                isinstance(cond, list) and len(cond) == 2 and isinstance(cond[0], str),
                "Expected [parent, value]",
            )
        for key, low, high in (
            ("attempts", 1, 100),
            ("lease", 1, 86400),
            ("delay", 0, 31536000),
            ("backoff", 0, 86400),
        ):
            v = node.get(key, low)
            require(type(v) is int and low <= v <= high, f"Invalid {key}")
        seen.add(node["id"])


class Runtime:
    def __init__(self, database, clock=time.time):
        self.clock = clock
        self.version = hashlib.sha256((HERE / "leases.ax").read_bytes()).hexdigest()
        self.edit_version = hashlib.sha256(
            (HERE / "revision.ax").read_bytes()
        ).hexdigest()
        self.graph_version = hashlib.sha256(
            (HERE / "graph.ax").read_bytes()
        ).hexdigest()
        manifest = json.loads((BUILD / "axiom.manifest.json").read_text())
        proof = manifest["verification"]
        require(
            manifest["profile"] == "verified-release"
            and proof["proved"] > 0
            and proof["failed"] == proof["unknown"] == 0
            and len(manifest["sources"]) == 5
            and {Path(s["path"]).name: s["sha256"] for s in manifest["sources"]}
            == {
                "leases.ax": self.version,
                "reduce.ax": hashlib.sha256(
                    (HERE.parent / "lib/reduce.ax").read_bytes()
                ).hexdigest(),
                "revision.ax": self.edit_version,
                "graph.ax": self.graph_version,
                "tables.ax": hashlib.sha256(
                    (HERE / "tables.ax").read_bytes()
                ).hexdigest(),
            },
            "Rebuild Flow",
        )
        self.worker = subprocess.Popen(
            [BUILD / "target/debug/tables"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            text=True,
        )
        self.db = sqlite3.connect(database)
        self.db.execute(
            "CREATE TABLE IF NOT EXISTS history(run TEXT, seq INTEGER, entry TEXT NOT NULL, PRIMARY KEY(run,seq))"
        )

    def close(self):
        self.worker.stdin.close()
        self.worker.wait()
        self.worker.stdout.close()
        self.db.close()

    def table_batch(self, op, groups):
        require(op in ("all", "any", "bounds", "round"), "Unknown table operation")
        if not groups:
            return []
        raw = ";".join(" ".join(map(str, row)) for row in groups)
        print(op, raw, file=self.worker.stdin, flush=True)
        results = json.loads(self.worker.stdout.readline())
        require(
            isinstance(results, list) and len(results) == len(groups),
            "Invalid table batch",
        )
        for group, result in zip(groups, results, strict=True):
            if op == "bounds":
                require(
                    isinstance(result, dict)
                    and type(result.get("count")) is int
                    and result["count"] == len(group)
                    and all(
                        type(result.get(k)) is int and 0 <= result[k] < len(group)
                        for k in ("low", "high")
                    ),
                    "Invalid group bounds",
                )
            else:
                require(type(result) is bool, "Invalid row decision")
        return results

    def table_query(self, op, values):
        if op not in (
            "fields",
            "window",
            "controls",
            "difference",
            "project",
            "thresholds",
            "omit",
        ):
            return self.table_batch(op, [values])[0]
        print(op, *values, file=self.worker.stdin, flush=True)
        result = json.loads(self.worker.stdout.readline())
        require(result is not None, "Invalid table decision")
        return result

    def query(self, op, s, *args):
        print(
            op,
            s["attempt"],
            int(s["status"] == "running"),
            s["deadline"],
            int(s["status"] in ("done", "failed", "skipped")),
            *args,
            file=self.worker.stdin,
            flush=True,
        )
        return self.worker.stdout.readline().strip()

    def decide(self, s, node, now, ticket=0, success=False):
        result = self.query(
            "lease", s, node.get("attempts", 3), now, ticket, int(success)
        )
        require(
            result in {"Wait", "Claim", "Commit", "Retry", "Stop"},
            "Missing Axiom decision",
        )
        return result

    def start(self, graph, data):
        with self.db:
            return self.insert_start(graph, data)

    def insert_start(self, graph, data):
        """Append the initial event in the caller's database transaction."""
        self.check_graph(graph)
        key = uuid.uuid4().hex
        initial = dict(
            graph=graph,
            data=data,
            version=self.version,
            planner=self.graph_version,
            at=int(self.clock()),
            op="start",
        )
        self.db.execute("INSERT INTO history VALUES (?,0,?)", (key, encode(initial)))
        return key

    def check_graph(self, graph):
        validate(graph)
        self.resolve(graph, {})

    def resolve(self, graph, states, target=None):
        ids = {node["id"]: i for i, node in enumerate(graph)}
        n = len(graph)
        vertices = []
        for node in graph:
            cond = node.get("when")
            guard = states.get(cond[0], {}) if cond else {}
            vertices.append(
                dict(
                    parents=sorted(ids.get(p, n) for p in node.get("after", [])),
                    condition=ids.get(cond[0], n + 1) if cond else n,
                    matches=bool(
                        cond
                        and "output" in guard
                        and encode(guard["output"]) == encode(cond[1])
                    ),
                    report=node["activity"] == "report",
                    publish=node["activity"] == "publish",
                    approve=bool(cond and cond[1] == "approve"),
                    signal=node["activity"] == "signal",
                    state=STATES.index(
                        states.get(node["id"], {}).get("status", "blocked")
                    ),
                )
            )
        print(
            "graph",
            encode(dict(nodes=vertices, target=ids.get(target, n))),
            file=self.worker.stdin,
            flush=True,
        )
        result = json.loads(self.worker.stdout.readline())
        require(
            0 < len(result["states"]) == n
            and type(result["pinned"]) is bool
            and all(type(i) is int and 0 <= i < len(STATES) for i in result["states"]),
            "Invalid dependencies. Connect each input once to an earlier step and include the condition source. Export requires the same report as its approval.",
        )
        return [STATES[i] for i in result["states"]], result["pinned"]

    def unlock(self, run, now):
        states = run["nodes"]
        plan, _ = self.resolve(run["graph"], states)
        for node, status in zip(run["graph"], plan, strict=True):
            s = states[node["id"]]
            if s["status"] == status:
                continue
            require(
                s["status"] == "blocked" and status in ("waiting", "ready", "skipped"),
                "Invalid transition",
            )
            s["status"] = status
            if status != "skipped":
                s["deadline"] = now + node.get("delay", 0)
        if all(status in ("done", "skipped") for status in plan):
            run["status"] = "done"

    def plan(self, run, position, proposal):
        require(run["status"] == "open", "Closed run")
        require(
            set(proposal) == {"run", "node", "patch", "expected", "policy"}
            and proposal["run"] == run["id"]
            and proposal["policy"] == self.edit_version,
            "Wrong run or edit policy",
        )
        node, patch, expected = (
            proposal["node"],
            proposal["patch"],
            proposal["expected"],
        )
        require(
            node in run["nodes"] and type(expected) is int and 0 <= expected < 2**64,
            "Invalid edit target",
        )
        require(
            isinstance(patch, dict) and patch and patch.keys() <= EDITABLE,
            "Edit only delivery terms or retry settings",
        )
        old = next(n for n in run["graph"] if n["id"] == node)
        require(old["activity"] != "signal", "Signals are fixed")
        new = old | patch
        validate([new if n is old else n for n in run["graph"]])
        require(encode(old) != encode(new), "Empty edit")
        _, locked = self.resolve(run["graph"], run["nodes"], node)
        result = self.query("edit", run["nodes"][node], int(locked), expected, position)
        require(
            result in {"Stale", "Frozen", "Reviewed", "Allow"}, "Missing edit decision"
        )
        return result, old, new

    def preview(self, key, node, patch):
        run, history = self.replay(key)
        return self.preview_at(run, len(history) - 1, node, patch)

    def preview_at(self, run, position, node, patch):
        proposal = dict(
            run=run["id"],
            node=node,
            patch=patch,
            expected=position,
            policy=self.edit_version,
        )
        return self.evaluate(run, position, proposal)

    def evaluate(self, run, position, proposal):
        result, old, new = self.plan(run, position, proposal)
        return dict(
            decision=result,
            before=old,
            after=new,
            proposal=proposal,
            fingerprint=fingerprint(run, proposal),
        )

    def apply(self, run, cmd, position):
        now, op = cmd["at"], cmd["op"]
        require(
            run["status"] == "open" and now >= run["at"], "Closed run or reversed clock"
        )
        if op == "edit":
            proposal = cmd["value"]["proposal"]
            require(cmd["node"] == proposal["node"], "Edit node changed")
            checked = self.evaluate(run, position, proposal)
            decision = checked["decision"]
            require(decision == "Allow", f"Edit rejected: {decision}")
            require(encode(cmd["value"]) == encode(checked), "Preview changed")
            run["graph"] = [
                checked["after"] if n["id"] == cmd["node"] else n for n in run["graph"]
            ]
            run["at"] = now
            return "Edited"
        run["at"] = now
        if op == "cancel":
            run["status"] = "cancelled"
            return "Cancelled"
        node = next(n for n in run["graph"] if n["id"] == cmd["node"])
        s = run["nodes"][node["id"]]
        if op == "signal":
            require(
                s["status"] == "waiting" and now >= s["deadline"],
                "Signal is not pending",
            )
            if "choices" in node:
                require(
                    encode(cmd["value"]) in map(encode, node["choices"]),
                    "Unexpected signal value",
                )
            result = "Signal"
        else:
            require(s["status"] in ("ready", "running"), "Activity is not available")
            ticket = cmd.get("ticket", 0)
            require(
                (op == "claim" and ticket == 0)
                or (
                    op in ("complete", "fail")
                    and type(ticket) is int
                    and 0 < ticket < 2**64
                ),
                "Invalid command",
            )
            result = self.decide(s, node, now, ticket, op == "complete")
            if result == "Wait":
                return result
        if result == "Claim":
            s.update(
                status="running",
                attempt=s["attempt"] + 1,
                deadline=now + node.get("lease", 30),
            )
        elif result == "Retry":
            s.update(status="ready", deadline=now + node.get("backoff", 1))
        elif result == "Stop":
            s.update(status="failed")
            run["status"] = "failed"
        else:
            s.update(status="done", output=cmd["value"])
            self.unlock(run, now)
        return result

    def replay(self, key, *, probe=None):
        rows = self.db.execute(
            "SELECT seq,entry FROM history WHERE run=? ORDER BY seq", (key,)
        )
        seq, raw = next(rows, (None, None))
        require(seq == 0, "Missing start")
        start = json.loads(raw)
        require(
            start["version"] == self.version
            and start["op"] == "start"
            and start.get("planner", self.graph_version) == self.graph_version,
            "Incompatible history",
        )
        validate(start["graph"])
        run = dict(
            **start,
            id=key,
            status="open",
            nodes={
                n["id"]: dict(status="blocked", attempt=0, deadline=0)
                for n in start["graph"]
            },
        )
        self.unlock(run, start["at"])
        history = [
            dict(op="start", at=start["at"], changes=json.loads(encode(run["nodes"])))
        ]
        if probe:
            history[0]["preview"] = probe(run, 0)
        for seq, raw in rows:
            require(seq == len(history), "Missing history event")
            event = json.loads(raw)
            before = json.loads(encode(run["nodes"]))
            require(
                self.apply(run, event, seq - 1) == event["decision"],
                f"Decision changed at {seq}",
            )
            require(
                event["digest"] == hashlib.sha256(encode(run).encode()).hexdigest(),
                f"State changed at {seq}",
            )
            event["changes"] = {
                k: v.copy() for k, v in run["nodes"].items() if before[k] != v
            }
            if probe:
                event["preview"] = probe(run, seq)
            history.append(event)
        return run, history

    def command(self, key, op, node=None, ticket=None, value=None, activity=None):
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            run, events = self.replay(key)
            now = int(self.clock())
            event = dict(op=op, at=now)
            if op == "claim":
                if run["status"] != "open":
                    return None
                for spec in run["graph"]:
                    node = spec["id"]
                    s = run["nodes"][node]
                    if s["status"] not in ("ready", "running"):
                        continue
                    decision = self.decide(s, spec, now)
                    if decision == "Stop" or (
                        decision == "Claim"
                        and (
                            activity is None
                            or (
                                spec["activity"] == activity
                                if isinstance(activity, str)
                                else spec["activity"] in activity
                            )
                        )
                    ):
                        break
                else:
                    return None
            if op != "cancel":
                require(node in run["nodes"], "Unknown node")
                event["node"] = node
            if op in ("complete", "fail"):
                event["ticket"] = ticket
            if op in ("signal", "complete", "fail", "edit"):
                event["value"] = value
            decision = self.apply(run, event, len(events) - 1)
            if decision == "Wait":
                event.pop("value", None)
            event.update(
                decision=decision,
                digest=hashlib.sha256(encode(run).encode()).hexdigest(),
            )
            self.db.execute(
                "INSERT INTO history VALUES (?,?,?)", (key, len(events), encode(event))
            )
            if decision == "Claim":
                return dict(
                    key=key + "/" + node,
                    node=node,
                    ticket=s["attempt"],
                    activity=spec["activity"],
                    deadline=s["deadline"],
                    data=run["data"],
                    **{k: spec[k] for k in ("destination", "payload") if k in spec},
                    inputs={
                        p: run["nodes"][p]["output"]
                        for p in spec.get("after", [])
                        if run["nodes"][p]["status"] == "done"
                    },
                )
            return None if op == "claim" else decision
