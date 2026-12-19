"""Public session requirements, independent of the hidden oracle."""

# Each row gives the new status from 2, 3, 4, 5 respectively. None means reject.
TRANSITIONS = {
    10: (3, None, 5, None),
    11: (None, 2, None, 4),
    12: (4, 5, None, None),
    13: (None, None, 2, 3),
}


# Source states and destination for each server event.
SERVER = {
    1: ((0,), 1),
    2: ((1,), 4),
    3: ((1,), 2),
    4: ((2,), 1),
    5: ((1, 2), 3),
    6: ((3,), 1),
}


def public_rules(stage):
    rows = ["Server event: allowed source(s) -> destination. Otherwise reject."]
    for event, (states, target) in SERVER.items():
        rows.append(f"{event}: {'/'.join(map(str, states))} -> {target}")
    if stage >= 2:
        rows.append(
            "Ready and nonempty key only. 7 absent -> 1, 8 present -> remove, 9 status 1 -> 2. Otherwise reject."
        )
    if stage == 3:
        rows.append(
            "Ready and nonempty key only. New status from 2, 3, 4, 5 respectively. Dash or unlisted input means reject."
        )
        for event, targets in TRANSITIONS.items():
            rows.append(f"{event}: " + ", ".join(str(t or "-") for t in targets))
    return "\n".join(rows)


def obligations(stage):
    if stage not in (1, 2, 3):
        raise ValueError(stage)

    def rule(guard, server="server", sessions="sessions", accepted="true"):
        return (
            f"    ensures (not ({guard}) or (result.accepted == {accepted} "
            f"and result.server == {server} and result.sessions == {sessions}))"
        )

    for event, (states, target) in SERVER.items():
        valid = " or ".join(f"server == {s}" for s in states)
        yield rule(f"event == {event} and ({valid})", server=str(target))
        yield rule(f"event == {event} and not ({valid})", accepted="false")
    if stage == 1:
        return
    # Reachable maps have no empty key. Implications leave unreachable inputs open.
    domain = "(utf8_len(key) > 0 or not map_contains(sessions, key))"
    ready = "server == 1 and utf8_len(key) > 0"
    for event, test, update in [
        (7, "not map_contains(sessions, key)", "map_insert(sessions, key, 1)"),
        (8, "map_contains(sessions, key)", "map_remove(sessions, key)"),
        (9, "map_get(sessions, key) == Some(1)", "map_insert(sessions, key, 2)"),
    ]:
        valid = f"{ready} and {test}"
        yield rule(f"event == {event} and {valid}", sessions=update)
        yield rule(f"event == {event} and {domain} and not ({valid})", accepted="false")
    if stage == 2:
        return
    for event, targets in TRANSITIONS.items():
        eligible = []
        for status, target in enumerate(targets, 2):
            if target is None:
                continue
            test = f"map_get(sessions, key) == Some({status})"
            eligible.append(test)
            yield rule(
                f"event == {event} and {ready} and {test}",
                sessions=f"map_insert(sessions, key, {target})",
            )
        valid = f"{ready} and ({' or '.join(eligible)})"
        yield rule(f"event == {event} and {domain} and not ({valid})", accepted="false")


def prefix(stage):
    from tasks import interface

    return interface("sessions") + "\n".join(obligations(stage)) + "\n{\n"


def activity_feedback(diagnostics):
    """Render failed immutable activity clauses using only the public rules."""
    # Every activity has two accepted origins and one catch-all rejection.
    clauses = list(obligations(3))[len(list(obligations(2))) :]
    by_predicate = {
        clause.strip().removeprefix("ensures (").removesuffix(")"): event
        for clause, event in zip(
            clauses, (e for e in TRANSITIONS for _ in range(3)), strict=True
        )
    }
    failed = set()
    for diagnostic in diagnostics:
        if diagnostic.get("severity") == "warning":
            continue
        event = by_predicate.get(diagnostic.get("expected_predicate"))
        if event is None or diagnostic.get("id") != "AX-PROOF-001":
            return None
        failed.add(event)
    if not failed:
        return None
    lines = [
        "AX-PROOF-001. The following events have unproved postconditions. "
        "Check each starting status separately. On a ready server with a nonempty key:"
    ]
    for event in sorted(failed):
        for status, target in enumerate(TRANSITIONS[event], 2):
            action = (
                "reject unchanged"
                if target is None
                else f"accept and set status {target}"
            )
            lines.append(f"event {event}, current status {status} -> {action}")
    lines.append(
        "Reject other inputs for these events. Preserve the server and all unrelated keys."
    )
    return "\n".join(lines)
