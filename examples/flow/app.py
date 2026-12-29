"""Local single-user workflow lab. Image generation requires explicit consent."""

import argparse
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import secrets
import sqlite3
import sys

import boards
import orders
import replay
import verification
from engine import BUILD, HERE, Engine, TEMPLATES, require


def unique(pairs):
    obj = dict(pairs)
    require(len(obj) == len(pairs), "Duplicate JSON key")
    return obj


def dispatch(engine, request):
    require(type(request) is dict, "Expected an object")
    kind = request.get("op")
    if kind == "order":
        return orders.run(request)
    if kind == "verify":
        return verification.run(request.get("mode"))
    if kind == "compare":
        record = engine.read(request.get("id"))
        require(
            replay.same(record["revision"], request.get("revision")),
            "Reload the saved run",
        )
        return replay.compare(record, request.get("nodes"))
    if kind == "replay":
        return replay.check(engine.read(request.get("id")))
    if kind == "board":
        return boards.handle(engine, request)
    if kind == "list":
        return dict(templates=TEMPLATES, recent=engine.recent())
    if kind == "preview":
        # No disk connection or human commands during an agent preview.
        preview = Engine(":memory:")
        try:
            key = request.get("template")
            require(type(key) is str and key in TEMPLATES, "Unknown workflow")
            t = TEMPLATES[key]
            state = preview.start(
                key, request.get("input", t["input"]), request.get("nodes", t["nodes"])
            )
            while state["status"] in ("Ready", "Retry"):
                state = preview.advance(state["id"], state["revision"])
            state.pop("id")
            state["preview"] = True
            return state
        finally:
            preview.close()
    if kind == "start":
        return engine.start(
            request.get("template"), request.get("input"), request.get("nodes")
        )
    if kind == "read":
        return engine.read(request.get("id"))
    if kind == "step":
        return engine.advance(
            request.get("id"), request.get("revision"), request.get("command")
        )
    raise ValueError("Unknown operation")


class Handler(BaseHTTPRequestHandler):
    def send(self, body, mime, code=200):
        self.send_response(code)
        self.send_header("Content-Type", mime + "; charset=utf-8")
        self.send_header("Cache-Control", "no-store")
        self.send_header("X-Frame-Options", "DENY")
        self.send_header(
            "Content-Security-Policy",
            "default-src 'self'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
        )
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        paths = {
            "/": ("studio.html", "text/html"),
            "/durable": (BUILD / "tables/inspect.html", "text/html"),
            "/durable.js": (HERE.parents[1] / "flow/inspect.js", "text/javascript"),
            "/orders": ("orders.html", "text/html"),
            "/orders.js": ("orders.js", "text/javascript"),
            "/verify": ("verify.html", "text/html"),
            "/verify.js": ("verify.js", "text/javascript"),
            "/characters": ("characters.html", "text/html"),
            "/characters/example": ("characters.png", "image/png"),
            "/characters.js": ("characters.js", "text/javascript"),
            "/api.js": ("api.js", "text/javascript"),
            "/studio.js": ("studio.js", "text/javascript"),
        }
        if self.headers.get("Host") != self.server.host or self.path not in paths:
            self.send_error(404)
            return
        file, mime = paths[self.path]
        if mime == "image/png":
            self.send((HERE / file).read_bytes(), mime)
            return
        self.send(
            (HERE / file).read_text().replace("__TOKEN__", self.server.token).encode(),
            mime,
        )

    def do_POST(self):
        if self.path != "/api" or self.headers.get("Host") != self.server.host:
            self.send(b'{"error":"Invalid studio address"}', "application/json", 403)
            return
        if self.headers.get("X-Flow") != self.server.token:
            # Only this rejection guarantees that dispatch has not started.
            self.send(
                b'{"code":"stale_session","error":"Studio restarted. Refresh the page to reconnect."}',
                "application/json",
                403,
            )
            return
        try:
            size = int(self.headers.get("Content-Length", "0"))
            require(0 < size <= 1100000, "Invalid request size")
            request = json.loads(self.rfile.read(size), object_pairs_hook=unique)
            if size > 65536:
                require(
                    isinstance(request, dict)
                    and request.get("op") == "board"
                    and isinstance(request.get("portraitData"), str)
                    and size - len(request["portraitData"]) <= 65536,
                    "Invalid request size",
                )
            result = dispatch(self.server.engine, request)
            self.send(json.dumps(result).encode(), "application/json")
        except (ValueError, RecursionError) as exc:
            self.send(json.dumps({"error": str(exc)}).encode(), "application/json", 400)
        except (sqlite3.Error, OSError, RuntimeError):
            self.send(
                b'{"error":"Storage or worker failure. Reload the run."}',
                "application/json",
                500,
            )


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=8190)
    parser.add_argument("--db", default=str(BUILD / "runs.db"))
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument(
        "--replay", action="store_true", help="check an exported run from stdin"
    )
    mode.add_argument(
        "--compare",
        action="store_true",
        help="compare a saved run with proposed nodes from stdin",
    )
    mode.add_argument("--json", action="store_true", help="read one request from stdin")
    args = parser.parse_args()
    if args.replay or args.compare:
        try:
            data = json.load(sys.stdin, object_pairs_hook=unique)
            if args.compare:
                require(
                    type(data) is dict and set(data) == {"run", "nodes"},
                    "Expected run and nodes",
                )
                result = replay.compare(data["run"], data["nodes"])
            else:
                result = replay.check(data)
        except (ValueError, RecursionError) as exc:
            result = dict(status="invalid", error=str(exc))
        print(json.dumps(result))
        if result["status"] != ("compatible" if args.compare else "matched"):
            raise SystemExit(1)
        return
    if args.json:
        request = json.load(sys.stdin, object_pairs_hook=unique)
        require(
            isinstance(request, dict) and request.get("op") == "preview",
            "CLI accepts only preview",
        )
        print(json.dumps(dispatch(None, request)))
        return
    engine = Engine(args.db)
    try:
        with HTTPServer(("127.0.0.1", args.port), Handler) as server:
            server.engine = engine
            server.host = f"127.0.0.1:{server.server_port}"
            server.token = secrets.token_hex(24)
            print("Axiom Flow  http://" + server.host, flush=True)
            server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        engine.close()


if __name__ == "__main__":
    main()
