"""Recompute a recorded run against the installed rules, with an isolated outbox."""

import json
from contextlib import closing

from engine import Engine, SCHEDULER_UPGRADE, require


def same(left, right):
    # JSON equality must distinguish false from 0 and true from 1.
    return json.dumps(left, sort_keys=True) == json.dumps(right, sort_keys=True)


def check(record, *, allow_initial=False):
    require(type(record) is dict, "Expected an exported Flow run")
    events = record.get("events")
    require(type(events) is list and (events or allow_initial), "No events to replay")
    with closing(Engine(":memory:")) as engine:
        result = engine.start(
            record.get("template"), record.get("input"), record.get("nodes")
        )
        require(record.keys() == result.keys(), "Incomplete or unexpected run fields")
        if record["version"] != engine.version:
            require(
                (record["version"], engine.version) == SCHEDULER_UPGRADE,
                "Flow source differs",
            )
            record = dict(record, version=engine.version)
        require(same(record["policy"], result["policy"]), "Template policy differs")
        require(type(record["id"]) is str and record["id"], "Missing run ID")
        for revision, entry in enumerate(events, 1):
            require(
                type(entry) is dict and "command" in entry,
                f"Missing command at event {revision}",
            )
            try:
                result = engine.advance(result["id"], revision - 1, entry["command"])
            except ValueError as exc:
                raise ValueError(f"Event {revision}: {exc}") from exc
            actual = result["events"][-1]
            if not same(entry, actual):
                return dict(
                    status="mismatch",
                    revision=revision,
                    field="event",
                    recorded=entry,
                    replayed=actual,
                )
        # A new database assigns a new run ID. All other fields must match.
        for field, value in result.items():
            if field not in ("events", "id") and not same(record[field], value):
                return dict(
                    status="mismatch",
                    revision=len(events),
                    field=field,
                    recorded=record[field],
                    replayed=value,
                )
        return dict(
            status="matched", events=len(events), receipts=len(result["outbox"])
        )
