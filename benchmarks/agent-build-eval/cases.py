"""Independent behavioral oracles. No expected output comes from a submission."""

from fractions import Fraction
from itertools import product
from random import Random

MAX = 10**9


def money(op, amount, operand, currency, other, weights):
    if amount > MAX or currency not in (1, 2):
        return []
    if op in (1, 2):
        if currency != other or operand > MAX:
            return []
        value = amount + (operand if op == 1 else -operand)
    elif op == 3:
        if operand > 10**6:
            return []
        value = amount * operand
    elif op in (4, 5):
        if (op == 4 and len(weights) != 2) or not sum(weights) or max(weights) > MAX:
            return []
        shares = [amount * w // sum(weights) for w in weights]
        recipients = [i for i, w in enumerate(weights) if w]
        for i in recipients[: amount - sum(shares)]:
            shares[i] += 1
        return shares
    elif op == 6:
        if operand > 10000:
            return []
        fee = round(Fraction(amount * operand, 10000))
        return [fee, amount - fee]
    else:
        raise ValueError(op)
    return [value] if 0 <= value <= MAX else []


SERVER = {(0, 1): 1, (1, 2): 4, (1, 3): 2, (2, 4): 1, (1, 5): 3, (2, 5): 3, (3, 6): 1}
ACTIVITY = {10: {2: 3, 4: 5}, 11: {3: 2, 5: 4}, 12: {2: 4, 3: 5}, 13: {4: 2, 5: 3}}


def sessions(server, current, event, key):
    updated = current.copy()
    if (server, event) in SERVER:
        return dict(server=SERVER[server, event], sessions=updated, accepted=True)
    if server == 1 and key:
        old = current.get(key)
        if event == 7 and old is None:
            updated[key] = 1
        elif event == 8 and old is not None:
            del updated[key]
        elif event == 9 and old == 1:
            updated[key] = 2
        elif old in ACTIVITY.get(event, {}):
            updated[key] = ACTIVITY[event][old]
    return dict(server=server, sessions=updated, accepted=updated != current)


PUBLIC = {
    "inventory": [[(5, 1, 2, 1, 1, 3)], [(3, 2, 1, 4, 0, 3)], [(1, 4, 3, 6, 1, 5)]],
    "cache": [
        [(1, 8, 8, 20, 30, False)],
        [(2, 8, 8, 20, 0, True)],
        [(3, 8, 8, 20, 8, True)],
    ],
    "money": [
        [(1, 10, 5, 1, 1, []), (2, 2, 3, 1, 1, [])],
        [(4, 7, 0, 1, 0, [1, 2])],
        [(5, 3, 0, 2, 0, [1, 0, 1]), (6, 5, 5000, 1, 0, [])],
    ],
    "sessions": [
        [(0, {}, 1, ""), (3, {}, 4, "")],
        [(1, {}, 7, "a")],
        [(1, {"a": 5}, 11, "a")],
    ],
}


def money_inputs(stage):
    if stage == 1:
        for args in product(
            (1, 2, 3),
            (0, 1, 7, MAX - 1, MAX, MAX + 1, 10**12),
            (0, 1, 2, 10**6, 10**6 + 1, MAX, MAX + 1, 10**12),
            (0, 1, 2, 3),
            (0, 1, 2, 10**12),
        ):
            yield (*args, [2, 1])
        return
    if stage == 3:
        for x, b, c in product(
            (0, 1, 3, 5, 7, 99, MAX - 1, MAX, MAX + 1),
            (0, 1, 2500, 5000, 7500, 9999, 10000, 10001, 10**12),
            (1, 2, 3),
        ):
            yield (6, x, b, c, 10**12, [1])
    op = stage + 2
    ratios = [
        [],
        [1],
        [1, 2, 3],
        [0, 0],
        [0, 1],
        [1, 0],
        [1, 1],
        [2, 3],
        [MAX, MAX - 1],
        [MAX + 1, 1],
        [10**12, 0],
        [MAX] * 16,
        [0, 1, 0, 1, 0, 1],
    ]
    for x, weights, c in product(
        (0, 1, 2, 5, 101, MAX - 1, MAX, MAX + 1), ratios, (0, 1, 2)
    ):
        yield (op, x, 10**12, c, 0, weights)
    rng = Random(226)
    for _ in range(200):
        n = 2 if stage == 2 else rng.randint(1, 16)
        yield (
            op,
            rng.randint(1, MAX),
            0,
            1,
            1,
            [rng.randrange(MAX + 1) for _ in range(n)],
        )


def session_inputs(stage):
    # Every reachable pair of local statuses, including a second unrelated session.
    limit = (0, 2, 5)[stage - 1]
    for a, b in product(range(limit + 1), repeat=2):
        current = {k: v for k, v in zip(("a", "B"), (a, b)) if v}
        for server in range(1 if current else 0, 5):
            for event in range(1, (6, 9, 13)[stage - 1] + 1):
                for key in (
                    ("",) if event <= 6 else ("", "a", "B", "A", " ", "π", "__proto__")
                ):
                    yield (server, current, event, key)
    if stage >= 2:
        for key in ("π", " ", "__proto__", "constructor", "01"):
            for status, event in product(
                range(1, limit + 1), range(7, (9, 13)[stage - 2] + 1)
            ):
                yield (1, {key: status, "a": 1}, event, key)


def cache(mode, age, fresh, refresh, fallback, failed):
    if fresh > age:
        return 1
    if mode == 1:
        return 0
    if failed and mode == 3:
        return 3 * int(fallback >= age)
    return 2 * int(refresh > age)


def cache_inputs(stage):
    maximum = 2**53 - 1
    for age in (0, 1, 17, 2**32, maximum - 1, maximum):
        bounds = sorted({0, max(0, age - 1), age, min(maximum, age + 1), maximum})
        for limits in product(bounds, repeat=3):
            for failed in (True, False):
                yield (stage, age, *limits, failed)


def inventory(stock, left, right, event, slot, qty):
    # Account 3 represents empty warehouse space. Every move conserves eight units.
    old = [stock, left, right, 8 - stock - left - right]
    balances = old.copy()
    if qty > 0 and (slot == 0 if event == 4 else slot in (1, 2)):
        debit, credit = {
            1: (0, slot),
            2: (slot, 0),
            3: (slot, 3),
            4: (3, 0),
            5: (slot, 3 - slot),
            6: (0, slot),
        }[event]
        delta = qty - old[slot] if event == 6 else qty
        balances[debit] -= delta
        balances[credit] += delta
        if min(balances) < 0 or max(balances[1:3]) > 5:
            balances = old
    return dict(
        stock=balances[0], left=balances[1], right=balances[2], accepted=balances != old
    )


def inventory_inputs(stage):
    for left, right in product(range(6), repeat=2):
        for stock in range(9 - left - right):
            for event, slot, qty in product(
                (stage * 2 - 1, stage * 2), range(4), range(10)
            ):
                yield stock, left, right, event, slot, qty


def cases(task, stage):
    if task == "calendar":
        from calendar_task import cases as calendar_cases

        return calendar_cases(stage)
    if task == "resolver":
        from resolver_task import cases as resolver_cases
        return resolver_cases(stage)
    if task == "search":
        from search_task import cases as search_cases

        return search_cases(stage)
    oracle, inputs = {
        "money": (money, money_inputs),
        "sessions": (sessions, session_inputs),
        "cache": (cache, cache_inputs),
        "inventory": (inventory, inventory_inputs),
    }[task]
    public = [row for group in PUBLIC[task][:stage] for row in group]
    groups = {"public": public}
    seen = set()
    for i in range(1, stage + 1):
        rows = []
        for row in inputs(i):
            token = repr(row)
            if token not in seen and row not in public:
                rows.append(row)
                seen.add(token)
        groups[str(i)] = rows
    return [
        (group, row, oracle(*row)) for group, rows in groups.items() for row in rows
    ]


def activity_examples():
    """Public property for stage 3, independent of the oracle's transition table."""
    for flags in range(4):
        for event, bit, opening in [
            (10, 1, True),
            (11, 1, False),
            (12, 2, True),
            (13, 2, False),
        ]:
            updated = flags | bit if opening else flags & ~bit
            args = (1, {"demo": 2 + flags}, event, "demo")
            expected = dict(
                server=1, sessions={"demo": 2 + updated}, accepted=flags != updated
            )
            yield ("activity", args, expected)
