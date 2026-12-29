"""Publish immutable reports to a local directory shared with other processes."""

import hashlib
import os
from pathlib import Path
import re
import tempfile

from activities import publish
from runtime import encode, require


def folder(db):
    database = db.execute("PRAGMA database_list").fetchone()[2]
    return Path(database + ".reports") if database else None


def deliver(db, job):
    result = publish(job)
    if "destination" not in job:
        return result
    require(job["destination"] == "reports", "Unknown report destination")
    require(
        re.fullmatch(r"[0-9a-f]{32}/[a-z][a-z0-9_]{0,62}", job["key"]),
        "Invalid delivery key",
    )
    directory = folder(db)
    require(directory is not None, "Delivery needs a persistent workspace")
    path = directory / (job["key"].replace("/", "-") + ".json")
    body = (encode(result["artifact"]) + "\n").encode()
    try:
        directory.mkdir(mode=0o700, exist_ok=True)
        require(not directory.is_symlink(), "Use a real reports directory")
        # Expose complete files only. Two workers can race here, but neither
        # can overwrite the other's delivery. Consumers retain the final file.
        with tempfile.NamedTemporaryFile(dir=directory, prefix=".pending-") as temp:
            temp.write(body)
            temp.flush()
            os.fsync(temp.fileno())
            try:
                os.link(temp.name, path)
                reused = False
            except FileExistsError:
                require(
                    not path.is_symlink() and path.is_file(),
                    "Expected a regular report file",
                )
                with path.open("rb") as prior:
                    require(
                        prior.read(len(body) + 1) == body,
                        f"Delivery conflict at {path}. Existing file kept.",
                    )
                reused = True
    except OSError as exc:
        raise ValueError(f"Cannot deliver to {directory}. {exc.strerror}") from exc
    result["receipt"] = dict(
        key=job["key"],
        path=str(path),
        sha256=hashlib.sha256(body).hexdigest(),
        reused=reused,
    )
    return result
