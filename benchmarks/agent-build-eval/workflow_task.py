"""Cumulative single-job transition benchmark for a journaled workflow host."""

from itertools import product

POLICY = """Inputs in order are phase, owner, attempt, revision, op, worker, ticket,
ready, reversible, expected. Return [phase, owner, attempt, revision] in that order.
All numbers are nonnegative integers. The host supplies booleans ready (all parents
completed) and reversible (no live or completed dependent). One job per call.
For a rejected event return the entire original state. On success advance revision
exactly once, keep attempt unless explicitly changed, and clear owner unless leasing.
No side effects. Every failed guard rejects. No other transitions are allowed.
owner and worker range 0..1000000. attempt and ticket range 0..3. revision is
0..1000000 and at 1000000 reject everything. Ignore unused arguments.
Inputs are reachable states only. Initially all four fields are zero.
For stages 1 through 7 expected is always zero. Only events introduced so far occur."""

STAGES = (
    "Submit (op 0) only in absent phase 0. Enter pending phase 1.",
    "Activate (op 1) only in pending with ready true. Enter available phase 2.",
    "Lease (op 2) only in available with ready true, worker nonzero and attempt < 3. "
    "Enter running phase 3, set owner to worker, increment attempt. Complete (op 3) "
    "only in running with worker == owner and ticket == attempt. Enter done phase 4.",
    "Expire (op 4) with the same guards as complete. Enter available if attempt < 3, "
    "otherwise exhausted phase 5. Do not reset attempt.",
    "Cancel (op 5) only in pending, available or running. Enter cancelled phase 6. "
    "A later completion cannot revive a cancelled job.",
    "Compensate (op 6) only in done with reversible true. Enter undone phase 7.",
    "Recover (op 7) only in running. Ignore worker and ticket. Apply the same "
    "destination rule as expire. A new lease must use a new attempt.",
    "Conditional delivery applies to all ops. expected ranges 0..1000001. Zero "
    "means unconditional. Otherwise require expected == revision + 1 in addition "
    "to all existing guards. A stale delivery must leave every field unchanged.",
)

INITIAL = (0, 0, 0, 0)


def transition(phase, owner, attempt, revision, op, worker, ticket, ready, reversible, expected):
    """Full reference reducer. Each stage restricts the domain of events."""
    state = phase, owner, attempt, revision
    if revision == 1_000_000 or expected not in (0, revision + 1):
        return state
    current = phase == 3 and (worker, ticket) == (owner, attempt)
    if op == 0 and phase == 0:
        dest = 1
    elif op == 1 and phase == 1 and ready:
        dest = 2
    elif op == 2 and phase == 2 and ready and worker and attempt < 3:
        return 3, worker, attempt + 1, revision + 1
    elif op == 3 and current:
        dest = 4
    elif (op == 4 and current) or (op == 7 and phase == 3):
        dest = 5 if attempt == 3 else 2
    elif op == 5 and phase in (1, 2, 3):
        dest = 6
    elif op == 6 and phase == 4 and reversible:
        dest = 7
    else:
        return state
    return dest, 0, attempt, revision + 1


def deliveries(stage):
    for op in range((1, 2, 4, 5, 6, 7, 8, 8)[stage - 1]):
        for worker, ticket, ready, reversible in product(
            (0, 1, 2, 1_000_000), range(4), (False, True), (False, True)
        ):
            yield op, worker, ticket, ready, reversible, 0


def reachable(stage):
    states = {INITIAL}
    frontier = [INITIAL]
    events = list(deliveries(stage))
    for state in frontier:
        for event in events:
            new = transition(*state, *event)
            if new not in states:
                states.add(new)
                frontier.append(new)
    return sorted(states)


def cases(stage):
    """Unique cumulative input rows, first included at the earliest applicable stage."""
    if not 1 <= stage <= 8:
        raise ValueError(stage)
    seen = set()
    for level in range(1, stage + 1):
        for state, event in product(reachable(level), deliveries(level)):
            rev = state[-1]
            versions = (0,) if level < 8 else sorted({0, rev, rev + 1, rev + 2, 1_000_001})
            for version in versions:
                row = state + event[:-1] + (version,)
                if row not in seen:
                    seen.add(row)
                    yield level, row, transition(*row)


EXAMPLES = (
    INITIAL + (0, 0, 0, False, False, 0),
    (1, 0, 0, 1, 1, 0, 0, False, True, 0),
    (2, 0, 0, 2, 2, 2, 0, True, False, 0),
    (3, 2, 1, 3, 4, 2, 1, False, False, 0),
    (3, 2, 1, 3, 5, 0, 0, True, False, 0),
    (4, 0, 1, 4, 6, 1, 0, False, True, 0),
    (3, 2, 3, 7, 7, 0, 0, True, True, 0),
    (3, 2, 1, 3, 3, 2, 1, True, False, 3),
)
