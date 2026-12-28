"""Submit one CSV to a versioned workflow in the local workspace."""

import argparse
from contextlib import closing
import json
from pathlib import Path
import sqlite3

from runtime import BUILD, Runtime, require
from server import Workspace


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("workflow")
    parser.add_argument("version", type=int)
    parser.add_argument("event")
    parser.add_argument("file", type=Path)
    parser.add_argument("--db", type=Path, default=BUILD.parent / "workspace.db")
    args = parser.parse_args()
    try:
        require(args.db.is_file(), "Save a workflow in the workspace first")
        with args.file.open("rb") as f:
            raw = f.read(100001)
        require(len(raw) <= 100000, "CSV must fit in 100 KB")
        with closing(Runtime(args.db)) as runtime:
            result = Workspace(runtime).action(
                dict(
                    op="submit",
                    id=args.workflow,
                    version=args.version,
                    event=args.event,
                    csv=raw.decode("utf-8-sig"),
                )
            )
            run = result["run"]
            print(
                json.dumps(
                    dict(
                        run=run["id"],
                        version=run["data"]["workspace"]["version"],
                        status=run["status"],
                        duplicate=result["duplicate"],
                        waiting=[
                            k
                            for k, v in run["nodes"].items()
                            if v["status"] == "waiting"
                        ],
                        message=result["message"],
                    )
                )
            )
            if run["status"] == "failed" or any(
                x["status"] == "ready" and x["attempt"] for x in run["nodes"].values()
            ):
                raise SystemExit(1)
    except (ValueError, OSError, sqlite3.Error) as exc:
        parser.error(str(exc))


if __name__ == "__main__":
    main()
