"""Single-node patches. Graph shape and run input stay immutable."""

EDITABLE = {"destination", "payload", "lease", "backoff", "attempts"}


def review_scope(run):
    # A pending or answered signal pins downstream effects and all their inputs,
    # including data that joins from an otherwise independent branch.
    pinned = set()
    for spec in run["graph"]:
        key = spec["id"]
        if (
            spec["activity"] == "signal"
            and run["nodes"][key]["status"] in ("waiting", "done")
        ) or pinned.intersection(spec.get("after", ())):
            pinned.add(key)
    for spec in reversed(run["graph"]):
        if spec["id"] in pinned:
            pinned.update(spec.get("after", ()))
    return pinned
