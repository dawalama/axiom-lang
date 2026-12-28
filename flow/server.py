"""Loopback-only Flow workspace. The browser cannot supply executable code."""

import argparse
from contextlib import closing
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import secrets
import sqlite3
import uuid

from runtime import Runtime, HERE, BUILD, encode, require
from flowctl import work

TYPES = {
    "csv": set(),
    "filter": {"csv", "filter", "summary"},
    "summary": {"csv", "filter", "summary"},
    "report": {"csv", "filter", "summary"},
    "signal": {"report"},
    "publish": {"report", "signal"},
}


def check(runtime, graph):
    runtime.check_graph(graph)
    by_id = {n["id"]: n for n in graph}
    for spec in graph:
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
        if kind == "csv":
            continue
        if kind == "report":
            require(parents, "Connect a table to the report")
        elif kind != "publish":
            require(len(parents) == 1, f"Connect one input to {spec['id']}")
        if kind == "signal":
            require(
                spec.get("choices") == ["approve", "deny"], "Invalid review choices"
            )
        for field in {
            "report": ["title"],
            "filter": ["column", "equals"],
            "summary": ["group", "amount"],
        }.get(kind, []):
            require(
                isinstance(spec.get("payload"), dict)
                and isinstance(spec["payload"].get(field), str)
                and spec["payload"][field].strip(),
                f"Set {field} on {spec['id']}",
            )


class Workspace:
    def __init__(self, runtime):
        self.r = runtime
        self.db = runtime.db
        self.db.execute(
            "CREATE TABLE IF NOT EXISTS flows(id TEXT PRIMARY KEY,version INTEGER,definition TEXT)"
        )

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
                        version=data["workspace"]["version"],
                    )
                )
        return dict(
            flows=flows,
            runs=runs,
            example=dict(
                name="Open invoices",
                graph=json.loads((HERE / "report.json").read_text()),
                csv=(HERE / "invoices.csv").read_text(),
            ),
        )

    def action(self, req):
        op = req["op"]
        if op == "list":
            return self.library()
        if op in ("save", "run"):
            item = req["flow"]
            check(self.r, item["graph"])
            require(
                isinstance(item["name"], str) and 0 < len(item["name"].strip()) <= 90,
                "Name the workflow",
            )
            require(
                isinstance(item["csv"], str) and len(item["csv"].encode()) <= 100000,
                "CSV must fit in 100 KB",
            )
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
        message = ""
        if op in ("signal", "run", "resume"):
            try:
                work(self.r, key)
            except (ValueError, TypeError, KeyError) as exc:
                message = str(exc)
        run, events = self.r.replay(key)
        return dict(
            run=run,
            events=[
                {k: e[k] for k in ("op", "node", "decision", "at") if k in e}
                | ({"error": e["value"]} if e["op"] == "fail" and "value" in e else {})
                for e in events
            ],
            message=message,
        )


class Handler(BaseHTTPRequestHandler):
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
            "/ui.js": ("ui.js", "text/javascript"),
            "/ui.css": ("ui.css", "text/css"),
        }
        if self.headers.get("Host") != self.server.host or self.path not in assets:
            return self.send_error(404)
        file, mime = assets[self.path]
        self.respond(
            (HERE / file).read_text().replace("__TOKEN__", self.server.token), mime
        )

    def do_POST(self):
        if (
            self.path != "/api"
            or self.headers.get("Host") != self.server.host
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
