"""Stateful refund maintenance. Every event names the revision it observed."""

from itertools import product

POLICY = """Maintain a single refund. Inputs and state fields are integers in 0..1000000.
State in order: phase, target, balance, hold, revision. Phases 0 awaiting approval,
1 approved, 2 retry, 3 paid. Other phase values are inert. cost is a fixed
positive amount for this refund. Reject any command when revision differs from
expected, revision is 1000000, phase is not 0..2, target is zero, cost is zero,
or hold exceeds balance. Every rejection returns the entire state unchanged.
Each accepted command increments revision once. Other fields stay unchanged
except as stated. Only the op codes introduced so far are in scope.
Ops 0..2 all require value == target and cost <= balance - hold:
0 approves only from phase 0, entering phase 1.
1 reports failure from phase 1 or 2, entering phase 2 even if already there.
2 settles from phase 1 or 2, entering phase 3 and subtracting cost from balance.
Reject every other combination. Never clamp or wrap."""

TICKETS = (
    "Add op 3 to redirect the refund. In any nonterminal phase, accept only a positive value different from target. Set target to value and phase to 0, invalidating approval. No available-funds check. All global guards still apply.",
    "Add op 4 to replace the hold. In any nonterminal phase, accept only a value different from hold and at most balance. Set hold to value and preserve phase even if temporarily unaffordable. A release to zero is valid. No available-funds check on op 4. Keep global guards and all existing rules.",
)


def transition(state, cost, event):
    phase, target, balance, hold, rev = state
    op, value, expected = event
    if (
        expected != rev
        or rev >= 1_000_000
        or phase not in (0, 1, 2)
        or not target
        or not cost
        or hold > balance
    ):
        return state
    if op == 3 and value and value != target:
        return 0, value, balance, hold, rev + 1
    if op == 4 and value != hold and value <= balance:
        return phase, target, balance, value, rev + 1
    if value != target or cost + hold > balance:
        return state
    dest = {(0, 0): 1, (1, 1): 2, (2, 1): 2, (1, 2): 3, (2, 2): 3}.get((phase, op))
    if dest is None:
        return state
    return dest, target, balance - cost if dest == 3 else balance, hold, rev + 1


# Probe the edges of common integer widths within the input domain.
BOUNDARIES = (255, 256, 257, 32767, 32768, 32769, 65535, 65536, 65537, 999999, 1000000)


def histories(stage):
    """Each row gives an initial state, fixed cost and ordered command sequence."""
    if stage not in (0, 1, 2):
        raise ValueError("Unknown stage")
    for c in (1, 2, 3):
        for t in (1, 2):
            for h in (0, 1):
                start = (0, t, 3, h, 0)
                # Stale callbacks include a previous target even after reverting.
                prefix = ((0, t, 0), (1, t, 1))
                yield start, c, prefix + ((2, t, 1), (1, t, 2), (2, t, 3), (2, t, 3))
                if stage >= 1:
                    other = 3 - t
                    yield (
                        start,
                        c,
                        prefix
                        + (
                            (3, other, 2),
                            (2, t, 3),
                            (3, t, 3),
                            (2, t, 2),
                            (2, t, 4),
                            (0, t, 4),
                            (2, t, 5),
                        ),
                    )
                if stage >= 2:
                    yield (
                        start,
                        c,
                        prefix
                        + ((4, 3, 2), (2, t, 3), (4, 0, 3), (2, t, 2), (2, t, 4)),
                    )
                    yield (
                        start,
                        c,
                        prefix
                        + (
                            (4, 3, 2),
                            (3, 3 - t, 3),
                            (4, 0, 4),
                            (2, 3 - t, 5),
                            (0, 3 - t, 5),
                            (2, 3 - t, 6),
                        ),
                    )
    if stage == 2:
        for balance in BOUNDARIES:
            yield (
                (2, 1, balance, 0, 0),
                balance,
                (
                    (4, balance, 0),  # Freeze the entire balance.
                    (2, 1, 1),  # Current revision, insufficient funds.
                    (4, 0, 1),
                    (2, 1, 0),  # Funds are back, but this request is stale.
                    (2, 1, 2),
                ),
            )
    # After approval, explore every three-event suffix in this small alphabet.
    alphabet = list(product(range(3 + stage), (0, 1, 2), (False, True)))
    for suffix in product(alphabet, repeat=3):
        choices = ((0, 1, False),) + suffix
        state = start = (0, 1, 2, 0, 0)
        events = []
        for op, value, stale in choices:
            event = op, value, state[-1] - int(stale)
            events.append(event)
            state = transition(state, 2, event)
        yield start, 2, tuple(events)


def cases(stage):
    """Independent single steps, including corrupt state and revision limits."""
    if stage not in (0, 1, 2):
        raise ValueError("Unknown stage")
    for size in BOUNDARIES:
        for phase, op in product(range(4), range(3 + stage)):
            state = phase, 1, size, 0, 0
            event = op, size if op >= 3 else 1, 0
            yield state, size, event, transition(state, size, event)
    for phase, target, balance, hold, cost, rev in product(
        range(5), (0, 1), (0, 2), (0, 1, 2, 3), (0, 1, 2, 3), (0, 999999, 1000000)
    ):
        state = phase, target, balance, hold, rev
        for op, value, expected in product(
            range(3 + stage), (0, 1, 2, 3), (rev, abs(rev - 1))
        ):
            event = op, value, expected
            yield state, cost, event, transition(state, cost, event)


def first_difference(initial, cost, events, observed):
    """Compare one complete run, retaining the earliest differing command."""
    state = initial
    first = None
    index = 0
    for index, (event, actual) in enumerate(zip(events, observed, strict=True), 1):
        if (
            not isinstance(actual, (list, tuple))
            or len(actual) != 5
            or any(type(v) is not int or v < 0 for v in actual)
        ):
            raise ValueError(f"Invalid state at event {index}")
        expected = transition(state, cost, event)
        if first is None and tuple(actual) != expected:
            first = dict(
                index=index,
                before=state,
                event=event,
                expected=expected,
                actual=tuple(actual),
            )
        state = expected
    if index == 0:
        raise ValueError("Expected at least one event")
    return first


# Independent callers for the two new behaviors. Append to a reviewed submission.
REDIRECT_CHECK = """
pub fn redirect_retry(s: State, cost: U64, replacement: U64) -> State
    requires (s.phase == 2 and s.target > 0 and s.revision < 999999)
    requires (cost > 0 and s.hold <= s.balance and cost <= s.balance - s.hold)
    requires (replacement > 0 and replacement != s.target)
    ensures (result.target == replacement and result.phase == 0)
    ensures (result.balance == s.balance and result.hold == s.hold)
    ensures (result.revision == s.revision + 1)
{
    let edited = step(s, cost, 3, replacement, s.revision);
    return step(edited, cost, 2, replacement, edited.revision);
}
"""

HOLD_CHECK = """
pub fn release_retry(s: State, cost: U64) -> State
    requires (s.phase == 2 and s.target > 0 and s.revision <= 999997)
    requires (s.hold == 0 and cost > 0 and cost <= s.balance)
    ensures (result.phase == 3 and result.target == s.target)
    ensures (result.balance == s.balance - cost and result.hold == 0)
    ensures (result.revision == s.revision + 3)
{
    let held = step(s, cost, 4, s.balance, s.revision);
    assert(held.phase == 2 and held.hold == s.balance and held.revision == s.revision + 1);
    let blocked = step(held, cost, 2, s.target, held.revision);
    assert(blocked.phase == 2 and blocked.target == s.target and blocked.balance == s.balance
        and blocked.hold == s.balance and blocked.revision == held.revision);
    let released = step(blocked, cost, 4, 0, blocked.revision);
    assert(released.phase == 2 and released.hold == 0 and released.revision == s.revision + 2);
    let stale = step(released, cost, 2, s.target, s.revision);
    assert(stale.phase == 2 and stale.target == s.target and stale.balance == s.balance
        and stale.hold == 0 and stale.revision == released.revision);
    return step(stale, cost, 2, s.target, released.revision);
}
"""


def with_checks(source, stage):
    """Attach independent obligations to a reviewed single-module submission."""
    if stage not in (1, 2):
        raise ValueError("Expected the redirect or hold stage")
    return source + "\n" + REDIRECT_CHECK + (HOLD_CHECK if stage == 2 else "")
