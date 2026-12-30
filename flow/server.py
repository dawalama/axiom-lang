"""Loopback-only Flow workspace. The browser cannot supply executable code."""

import argparse
from contextlib import closing
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import re
import secrets
import sqlite3
import uuid

from runtime import Runtime, HERE, BUILD, encode, require
from flowctl import work
import tableops
import impact
import reduce_case
from activities import checked_csv, read_csv, unit_rules
from delivery import folder

TYPES = {
    "csv": set(),
    "filter": {"csv", "filter", "summary"},
    "summary": {"csv", "filter", "summary"},
    "report": {"csv", "filter", "summary"},
    "signal": {"report"},
    "publish": {"report", "signal"},
}


def step_settings(runtime, spec, by_id):
    kind = spec["activity"]
    parents = spec.get("after", [])
    require(
        kind in TYPES and all(by_id[k]["activity"] in TYPES[kind] for k in parents),
        f"Check the connections to {spec['id']}",
    )
    require(
        kind == "publish" or "when" not in spec,
        "Only export has an approval condition",
    )
    if "destination" in spec:
        require(
            kind == "publish" and spec["destination"] == "reports",
            "Select a supported export destination",
        )
    if kind == "csv":
        unit_rules(spec)
        return
    if kind == "report":
        require(parents, "Connect a table to the report")
    elif kind != "publish":
        require(len(parents) == 1, f"Connect one input to {spec['id']}")
    if kind == "signal":
        require(spec.get("choices") == ["approve", "deny"], "Invalid review choices")
    if kind in ("filter", "summary"):
        return tableops.settings(runtime, kind, spec.get("payload"))
    for field in {
        "report": ["title"],
    }.get(kind, []):
        require(
            isinstance(spec.get("payload"), dict)
            and isinstance(spec["payload"].get(field), str)
            and spec["payload"][field].strip(),
            f"Set {field} on {spec['id']}",
        )


def inspect_columns(runtime, graph, csv):
    """Walk in dependency order. Only the source adapter reads data."""
    runtime.check_graph(graph)
    by_id = {n["id"]: n for n in graph}
    issues = {}
    outputs = {}
    origins = {}
    raw = None
    for spec in graph:
        key = spec["id"]
        parents = spec.get("after", [])
        cause = next((issues[p]["cause"] for p in parents if p in issues), None)
        if cause:
            issues[key] = dict(cause=cause, message=f"Blocked by {cause}.")
            continue
        try:
            cfg = step_settings(runtime, spec, by_id)
            if spec["activity"] == "csv":
                if raw is None:
                    raw = read_csv(dict(data=dict(csv=csv)))
                outputs[key] = checked_csv(runtime, spec, raw)
                origins[key] = key
            elif cfg is not None:
                source = parents[0]
                origins[key] = origins[source] if spec["activity"] == "filter" else key
                outputs[key] = tableops.bind(
                    runtime, spec["activity"], cfg, outputs[source]
                ).schema()
        except ValueError as exc:
            issues[key] = dict(cause=key, message=str(exc))
            if isinstance(exc, tableops.MissingColumn):
                issues[key]["source"] = origins[parents[0]]
    return issues


def check(runtime, graph, csv=None):
    if csv is None:
        # Saved templates may receive their data only at submission time.
        runtime.check_graph(graph)
        by_id = {n["id"]: n for n in graph}
        for spec in graph:
            step_settings(runtime, spec, by_id)
        return
    issues = inspect_columns(runtime, graph, csv)
    if issues:
        key = next(iter(issues))
        raise ValueError(f"{key} — {issues[key]['message']}")


class Workspace:
    def __init__(self, runtime):
        self.r = runtime
        self.db = runtime.db
        self.db.execute(
            "CREATE TABLE IF NOT EXISTS flows(id TEXT PRIMARY KEY,version INTEGER,definition TEXT)"
        )

        self.db.execute(
            "CREATE TABLE IF NOT EXISTS submissions(flow TEXT, event TEXT, run TEXT UNIQUE, PRIMARY KEY(flow,event))"
        )

    def submit(self, req):
        flow, event, csv = req["id"], req["event"], req["csv"]
        require(
            isinstance(event, str) and re.fullmatch(r"[a-zA-Z0-9._-]{1,80}", event),
            "Use 1–80 letters, digits, dots, hyphens or underscores for the event ID",
        )
        require(
            isinstance(csv, str) and 0 < len(csv.encode()) <= 100000,
            "Choose a nonempty CSV up to 100 KB",
        )
        # Serialize the version check and receipt with run creation. A retry
        # resolves the original event before looking at today's definition.
        with self.db:
            self.db.execute("BEGIN IMMEDIATE")
            prior = self.db.execute(
                "SELECT run FROM submissions WHERE flow=? AND event=?", (flow, event)
            ).fetchone()
            if prior:
                run, _ = self.r.replay(prior[0])
                require(
                    run["data"]["csv"] == csv,
                    "This event ID already has different data. Use a new ID.",
                )
                return prior[0], False
            row = self.db.execute(
                "SELECT definition FROM flows WHERE id=?", (flow,)
            ).fetchone()
            require(row, "Unknown saved workflow")
            saved = json.loads(row[0])
            require(
                type(req["version"]) is int and saved["version"] == req["version"],
                "Workflow changed. Reopen the saved version before submitting.",
            )
            check(self.r, saved["graph"], csv)
            require(
                any(n["activity"] == "csv" for n in saved["graph"]),
                "Connect a CSV input",
            )
            key = self.r.insert_start(
                saved["graph"],
                dict(
                    csv=csv,
                    event=event,
                    workspace={k: saved[k] for k in ("id", "name", "version")},
                ),
            )
            self.db.execute(
                "INSERT INTO submissions VALUES (?,?,?)", (flow, event, key)
            )
            return key, True

    def library(self):
        flows = [
            json.loads(row[0])
            for row in self.db.execute(
                "SELECT definition FROM flows ORDER BY rowid DESC"
            )
        ]
        runs = []
        for key, entry in self.db.execute(
            "SELECT run,entry FROM history WHERE seq=0 ORDER BY rowid DESC LIMIT 100"
        ):
            data = json.loads(entry)["data"]
            if isinstance(data, dict) and "workspace" in data:
                runs.append(
                    dict(
                        id=key,
                        name=data["workspace"]["name"],
                        event=data.get("event"),
                        version=data["workspace"]["version"],
                    )
                )
        guarded = json.loads((HERE / "report.json").read_text())
        guarded[0]["payload"] = dict(
            units=[dict(column="Amount", label="Amount_unit", expected="USD")]
        )
        return dict(
            unit_example=dict(
                name="USD invoices",
                graph=guarded,
                csv=(HERE / "unit-invoices.csv").read_text(),
            ),
            flows=flows,
            operators=tableops.options(self.r),
            controls=tableops.controls(self.r),
            metrics=tableops.METRICS,
            folder=str(folder(self.db)) if folder(self.db) else None,
            runs=runs,
            example=dict(
                name="Open invoices",
                graph=json.loads((HERE / "report.json").read_text()),
                csv=(HERE / "invoices.csv").read_text(),
            ),
        )

    def action(self, req):
        op = req["op"]
        if op == "headers":
            return dict(columns=read_csv(dict(data=req))["columns"])
        if op == "inspect":
            item = req["flow"]
            return dict(issues=inspect_columns(self.r, item["graph"], item["csv"]))
        if op in ("compare", "compare_history", "approval_impact", "reduce_case"):
            draft = req["flow"]
            row = self.db.execute(
                "SELECT definition FROM flows WHERE id=?", (draft.get("id"),)
            ).fetchone()
            require(row, "Save the workflow before comparing edits.")
            saved = json.loads(row[0])
            require(
                type(draft.get("version")) is int
                and draft["version"] == saved["version"],
                "The saved workflow changed. Reopen it before comparing.",
            )
            if op == "reduce_case":
                check(self.r, draft["graph"])
                return reduce_case.extract(self.r, draft, req["node"], req["run"])
            if op == "approval_impact":
                check(self.r, draft["graph"])
                return impact.historical(
                    self.r, draft, req["node"], req.get("cursor"), approvals=True
                )
            if op == "compare_history":
                return impact.historical(self.r, draft, req["node"], req.get("cursor"))
            return impact.compare(self.r, saved, draft, req["node"])
        if op == "preview":
            return tableops.preview(
                self.r, req["flow"], req["node"], req.get("cursor", 0)
            )
        if op == "list":
            return self.library()
        duplicate = False
        message = ""
        if op == "submit":
            key, created = self.submit(req)
            if not created:
                duplicate = True
                message = "Event already received. Opened its original run."
                op = "open"
        elif op in ("save", "run"):
            item = req["flow"]
            require(
                isinstance(item["name"], str) and 0 < len(item["name"].strip()) <= 90,
                "Name the workflow",
            )
            require(
                isinstance(item["csv"], str) and len(item["csv"].encode()) <= 100000,
                "CSV must fit in 100 KB",
            )
            check(self.r, item["graph"], item["csv"] if op == "run" else None)
            key = item.get("id") or uuid.uuid4().hex
            version = item.get("version", 0)
            require(type(version) is int and version >= 0, "Invalid version")
            saved = dict(
                id=key,
                name=item["name"],
                csv=item["csv"],
                graph=item["graph"],
                version=version + 1,
            )
            with self.db:
                if version:
                    updated = self.db.execute(
                        "UPDATE flows SET definition=?,version=version+1 WHERE id=? AND version=?",
                        (encode(saved), key, version),
                    )
                    require(
                        updated.rowcount == 1,
                        "The saved workflow changed. Reopen it before saving.",
                    )
                else:
                    self.db.execute(
                        "INSERT INTO flows VALUES (?,1,?)", (key, encode(saved))
                    )
            if op == "save":
                return dict(flow=saved)
            key = self.r.start(
                saved["graph"],
                dict(
                    csv=saved["csv"],
                    workspace={x: saved[x] for x in ("id", "name", "version")},
                ),
            )
        else:
            key = req["run"]
            run, events = self.r.replay(key)
            require("workspace" in run["data"], "Not a workspace run")
            if op == "signal":
                require(req["seq"] == len(events) - 1, "Reload the active run")
                self.r.command(key, "signal", req["node"], value=req["value"])
            elif op == "cancel":
                self.r.command(key, "cancel")
            else:
                require(op in ("open", "resume"), "Unknown operation")
        if op in ("signal", "run", "resume", "submit"):
            try:
                work(self.r, key)
            except (ValueError, TypeError, KeyError) as exc:
                message = str(exc)
        run, events = self.r.replay(key)
        now = int(self.r.clock())
        return dict(
            run=run,
            eligibility={
                n["id"]: self.r.decide(run["nodes"][n["id"]], n, now)
                for n in run["graph"]
                if run["status"] == "open"
                and run["nodes"][n["id"]]["status"] in ("ready", "running")
            },
            events=[
                {k: e[k] for k in ("op", "node", "decision", "at") if k in e}
                | {
                    "changes": {
                        key: {k: v for k, v in state.items() if k != "output"}
                        for key, state in e["changes"].items()
                    }
                }
                | ({"error": e["value"]} if e["op"] == "fail" and "value" in e else {})
                for e in events
            ],
            message=message,
            duplicate=duplicate,
        )


class Handler(BaseHTTPRequestHandler):
    # A speculative browser connection must not monopolize the serial worker.
    timeout = 1

    def local_host(self):
        port = self.server.server_port
        return self.headers.get("Host") in (f"127.0.0.1:{port}", f"localhost:{port}")

    def respond(self, body, mime="application/json", status=200):
        data = (encode(body) if mime == "application/json" else body).encode()
        self.send_response(status)
        self.send_header("Content-Type", mime + "; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header(
            "Content-Security-Policy",
            "default-src 'self'; style-src 'self' 'unsafe-inline'; object-src 'none'; frame-ancestors 'none'; base-uri 'none'",
        )
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        assets = {
            "/": ("workspace.html", "text/html"),
            "/editor.js": ("editor.js", "text/javascript"),
            "/ui.js": ("ui.js", "text/javascript"),
            "/ui.css": ("ui.css", "text/css"),
        }
        if not self.local_host() or self.path not in assets:
            return self.send_error(404)
        file, mime = assets[self.path]
        self.respond(
            (HERE / file).read_text().replace("__TOKEN__", self.server.token), mime
        )

    def do_POST(self):
        if (
            self.path != "/api"
            or not self.local_host()
            or self.headers.get("X-Flow") != self.server.token
        ):
            return self.respond({"error": "Refresh the workspace"}, status=403)
        try:
            size = int(self.headers.get("Content-Length", "0"))
            require(0 < size <= 800000, "Invalid request size")
            result = self.server.workspace.action(json.loads(self.rfile.read(size)))
        except (
            ValueError,
            TypeError,
            KeyError,
            IndexError,
            sqlite3.Error,
            RecursionError,
        ) as exc:
            return self.respond({"error": str(exc)}, status=400)
        self.respond(result)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=8192)
    parser.add_argument("--db", default=BUILD.parent / "workspace.db")
    args = parser.parse_args()
    with (
        closing(Runtime(args.db)) as r,
        HTTPServer(("127.0.0.1", args.port), Handler) as server,
    ):
        server.workspace = Workspace(r)
        server.host = f"127.0.0.1:{server.server_port}"
        server.token = secrets.token_hex(24)
        print(f"Axiom Flow   http://{server.host}", flush=True)
        server.serve_forever()
