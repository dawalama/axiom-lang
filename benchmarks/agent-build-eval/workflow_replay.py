"""Two-job workflow histories, checkpoints and competing deliveries."""

from itertools import product
from random import Random

from workflow_task import INITIAL, transition

EMPTY = INITIAL + INITIAL
MAX_EVENTS = 24
STATE_LIMITS = (7, 1_000_000, 3, 1_000_000) * 2
LIMITS = (1, 7, 1_000_000, 3, 1_000_001)
# Events are (job ID, operation, worker, ticket, expected revision plus one).
SUBMIT = (0, 0, 0, 0, 0)
ACTIVATE = (0, 1, 0, 0, 0)
LEASE = (0, 2, 13, 0, 0)
COMPLETE = (0, 3, 13, 1, 0)
FINISH = (SUBMIT, ACTIVATE, LEASE, COMPLETE)
CHILD = tuple((1, *event[1:]) for event in FINISH)
UNDO = (0, 6, 0, 0, 0)
RECOVER = (0, 7, 0, 0, 0)
CANCEL = (0, 5, 0, 0, 0)


def deliver(state, event):
    if len(state) != 8 or len(event) != 5:
        raise ValueError("invalid checkpoint or event width")
    if any(type(v) is not int or not 0 <= v <= top for v, top in zip(event, LIMITS)):
        return state
    job, op, worker, ticket, expected = event
    if any(
        type(v) is not int or not 0 <= v <= limit
        for v, limit in zip(state, STATE_LIMITS)
    ):
        return state
    parent, child = state[:4], state[4:]
    ready = job == 0 or parent[0] == 4
    reversible = job == 1 or child[0] in (0, 5, 6, 7)
    updated = transition(
        *(parent if job == 0 else child),
        op,
        worker,
        ticket,
        ready,
        reversible,
        expected,
    )
    return parent + updated if job == 1 else updated + child


def replay(state, events):
    for event in events:
        state = deliver(state, event)
    return state


def paths():
    """Shortest path to each state under a representative worker alphabet."""
    result = {EMPTY: ()}
    pending = [EMPTY]
    for state in pending:
        for job, op in product((0, 1), range(8)):
            live = state[job * 4 : job * 4 + 4]
            workers = (1, 2) if op == 2 else (live[1],)
            for worker in workers:
                event = (job, op, worker, live[2], 0)
                after = deliver(state, event)
                if after not in result:
                    result[after] = result[state] + (event,)
                    pending.append(after)
    return result


def probes(state):
    for job, op in product((0, 1), range(8)):
        _, owner, attempt, revision = state[job * 4 : job * 4 + 4]
        worker = owner or 1
        yield job, op, worker, attempt, 0
        yield job, op, worker, attempt, revision + 1
        yield job, op, worker, attempt, revision + 2
        if revision:
            yield job, op, worker, attempt, revision
        if op in (2, 3, 4):
            yield job, op, 0, attempt, 0
            yield job, op, 1_000_000, attempt, 0
            yield job, op, worker, (attempt + 3) % 4, 0
    for index, bound in enumerate(LIMITS):
        bad = list(CANCEL)
        bad[index] = bound + 1
        yield tuple(bad)


def histories():
    """Adversarial traces plus seeded extensions of reachable prefixes."""
    yield ()
    yield CHILD[:2] + FINISH + CHILD[1:] + (UNDO, (1, 6, 0, 0, 0), UNDO)
    yield FINISH[:3] + (RECOVER, LEASE, COMPLETE, (0, 3, 13, 2, 0))
    yield FINISH[:3] + (RECOVER, LEASE, RECOVER, LEASE, RECOVER, COMPLETE)
    yield FINISH + CHILD[:3] + (UNDO, (1, 5, 0, 0, 0), UNDO, CHILD[3])
    for prefix, first, second in (
        (FINISH[:2], (*LEASE[:4], 3), (0, 2, 29, 0, 3)),
        (FINISH[:3], (*COMPLETE[:4], 4), (*CANCEL[:4], 4)),
        (FINISH, UNDO, CHILD[0]),
    ):
        yield prefix + (first, second)
        yield prefix + (second, first)
    rng = Random(812037)
    for state, prefix in paths().items():
        yield prefix
        for _ in range(3):
            events = list(prefix)
            current = state
            while len(events) < MAX_EVENTS:
                options = list(probes(current))
                if rng.randrange(2):
                    changes = [e for e in options if deliver(current, e) != current]
                    options = changes or options
                event = rng.choice(options)
                events.append(event)
                current = deliver(current, event)
            yield tuple(events)


def checkpoints(history):
    """Every prefix state paired with the unconsumed suffix."""
    state = EMPTY
    yield state, history
    for i, event in enumerate(history, 1):
        state = deliver(state, event)
        yield state, history[i:]


def resume(state, data):
    """Consume complete five-number frames. A partial tail has no effect."""
    if len(data) > MAX_EVENTS * 5:
        raise ValueError("event buffer exceeds benchmark bound")
    return replay(state, (data[i : i + 5] for i in range(0, len(data) - 4, 5)))


def check_replay(step, restore, state, data):
    """Check the empty case and each prefix against one call to step.

    Both callbacks take an immutable eight-field state and a flat tuple.
    Return the first failing prefix length in numbers, or None for success.
    This checks consistency. The single-event oracle must still check step.
    """
    if len(data) > MAX_EVENTS * 5:
        raise ValueError("event buffer exceeds benchmark bound")

    def valid(value):
        return (
            type(value) is tuple
            and len(value) == 8
            and all(type(v) is int and v >= 0 for v in value)
            and (value == state or all(v <= top for v, top in zip(value, STATE_LIMITS)))
        )

    previous = restore(state, ())
    if not valid(previous) or previous != state:
        return 0
    for end in range(5, len(data) + 1, 5):
        actual = restore(state, data[:end])
        expected = step(previous, data[end - 5 : end])
        if not valid(actual) or not valid(expected) or actual != expected:
            return end
        previous = actual
    if len(data) % 5:
        tail = restore(state, data)
        if not valid(tail) or tail != previous:
            return len(data)
    return None


def corpus():
    """Return indexed delivery and replay cases, and (full, prefix, suffix) IDs."""
    rows = {}
    splits = set()

    def add(stage, state, data, answer, public=False):
        key = stage, state, data
        if key not in rows:
            rows[key] = (len(rows), stage, state, data, answer, public)
        elif rows[key][4] != answer:
            raise ValueError("inconsistent checkpoint oracle")
        return rows[key][0]

    for state, event in (
        ((4, 0, 1, 4, 1, 0, 0, 1), (1, 1, 0, 0, 0)),
        ((4, 0, 1, 4, 4, 0, 1, 4), UNDO),
        (EMPTY, (2, 0, 0, 0, 0)),
    ):
        add(1, state, event, deliver(state, event), True)
    for state in paths():
        for event in probes(state):
            add(1, state, event, deliver(state, event))
    for index, limit in enumerate(STATE_LIMITS):
        invalid = EMPTY[:index] + (limit + 1,) + EMPTY[index + 1 :]
        for job in (0, 1):
            add(1, invalid, (job, 0, 0, 0, 0), invalid)

    for state, events in (
        (EMPTY, FINISH + CHILD[:2]),
        (replay(EMPTY, FINISH[:3]), (RECOVER, LEASE, COMPLETE)),
        (replay(EMPTY, FINISH), ()),
    ):
        add(2, state, sum(events, ()), replay(state, events), True)
    for history in histories():
        final = replay(EMPTY, history)
        data = sum(history, ())
        full = add(2, EMPTY, data, final)
        for i, (state, _) in enumerate(checkpoints(history)):
            prefix = add(2, EMPTY, data[: 5 * i], state)
            suffix = add(2, state, data[5 * i :], final)
            splits.add((full, prefix, suffix))
        if len(history) < MAX_EVENTS:
            for tail in range(1, 5):
                add(2, EMPTY, data + LEASE[:tail], final)
    return list(rows.values()), sorted(splits)
