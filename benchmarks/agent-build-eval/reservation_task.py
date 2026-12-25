"""A shipment goes to the earliest largest eligible reservation."""

from itertools import product
from random import Random

INITIAL = """Allocate a single shipment from stock to competing reservations. Each
demand entry is an outstanding quantity. Slots are one-based. Choose the largest
positive demand before limiting it by stock. Ties go to the earliest slot.
Grant as much of the winner's demand as stock allows. With zero stock or no
eligible demand, return slot 0 and qty 0. Every input integer is in 0..1000000.
Each list has at most 64 entries. Initially expiry is empty and now and cancel
are zero. calculate(3, [4, 8, 8], [], 0, 0) gives slot 2 and qty 3."""

CHANGE = """Cancel excludes one slot. Zero or nonexistent slots have no effect.
An empty expiry list means no deadlines. Otherwise it must have exactly one
entry per demand or return the zero award. A zero deadline never expires.
A positive deadline at or before now excludes that slot. Use original slot
numbers. Apply both exclusions before selecting a winner. Preserve all earlier
cases. calculate(4, [9, 7, 7], [4, 0, 5], 4, 2) gives slot 3 and qty 4."""


def oracle(stock, demand, expiry, now, cancel):
    if not stock or (expiry and len(expiry) != len(demand)):
        return {"slot": 0, "qty": 0}
    ranked = [
        (-amount, slot)
        for slot, amount in enumerate(demand, 1)
        if amount
        and slot != cancel
        and (not expiry or not expiry[slot - 1] or expiry[slot - 1] > now)
    ]
    if not ranked:
        return {"slot": 0, "qty": 0}
    negative, slot = min(ranked)
    return {"slot": slot, "qty": min(stock, -negative)}


def _inputs():
    for size in range(5):
        for demand in product((0, 1, 2, 5), repeat=size):
            for stock in (0, 1, 3, 6):
                yield stock, demand, (), 0, 0
                for cancel in (0, 1, size, size + 1):
                    for expiry in (
                        (),
                        (1,) * size,
                        (0, 2, 3, 1)[:size],
                        (0,) * (size + 1),
                    ):
                        yield stock, demand, expiry, 2, cancel
    rng = Random(7043)
    for _ in range(500):
        size = rng.choice([1, 5, 31, 63, 64])
        demand = tuple(rng.choices([0, 1, 2, 999999, 1000000], k=size))
        stock = rng.choice([1, 5, 1000000])
        yield stock, demand, (), 0, 0
        expiry = tuple(rng.choices([0, 1, 2, 3, 1000000], k=size))
        yield (
            stock,
            demand,
            expiry,
            rng.choice([0, 2, 1000000]),
            rng.randint(0, size + 1),
        )


def cases():
    """Yield the introducing ticket, arguments and expected award in stable order."""
    for args in dict.fromkeys(_inputs()):
        stage = 1 if args[2:] == ((), 0, 0) else 2
        yield stage, args, oracle(*args)


def winner_rule(count, winner):
    """Trusted Axiom rule for a one-based winner after scanning count slots.

    The selector uses demand, expiry, now and cancel. Check eligibility
    directly so a faulty eligibility helper cannot redefine the oracle.
    """

    def active(index):
        return (
            f"({index} + 1 != cancel and (list_len(expiry) == 0 or "
            f"expiry[{index}] == 0 or expiry[{index}] > now))"
        )

    j = f"({winner} - 1)"
    return f"""({winner} == 0 or ({winner} <= {count} and {active(j)} and demand[{j}] > 0)) and
        (probe >= {count} or demand[probe] == 0 or not {active('probe')} or
        ({winner} > 0 and {winner} <= {count} and
            (demand[{j}] > demand[probe] or
             (demand[{j}] == demand[probe] and {winner} <= probe + 1))))"""
