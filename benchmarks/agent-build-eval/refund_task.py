"""Cumulative refund changes. Cases use exact integers shared by all four runtimes."""

from itertools import product

TICKETS = (
    "Append parameter hold. The held portion of captured funds is unavailable. Reject if used + hold + amount exceeds captured. Never clamp a request. Zero hold retains previous behavior.",
    "Append parameter minimum. Reject amounts below minimum EXCEPT when the request consumes the entire available balance (captured minus used minus hold), even if hold is positive. Zero minimum retains previous behavior.",
    "Append parameter cap. Zero disables this cap. If positive it is a hard maximum per request even on a final payout. An amount exactly equal to the cap is permitted subject to all earlier rules. A cap does not change the balance used for the minimum exception.",
)
MAXIMUM = 2**53 - 1


def oracle(captured, used, amount, revision, expected, hold=0, minimum=0, cap=0):
    """Compute the post-request total first, using unbounded arithmetic."""
    new = used + amount
    committed = new + hold
    if revision != expected or not amount or committed > captured:
        return used
    if cap and amount > cap:
        return used
    if amount < minimum and committed != captured:
        return used
    return new


def cases(stage):
    """Yield (first applicable stage, arguments, expected total) in stable order."""
    if stage not in range(4):
        raise ValueError("Expected stage 0 through 3")
    inputs = {}

    def add(c, u, a, r, e, h=0, m=0, k=0):
        first = 3 if k else 2 if m else 1 if h else 0
        if first <= stage:
            inputs[(c, u, a, r, e, h, m, k)[: 5 + stage]] = first

    # Retain the original partial-refund pilot, including both stale directions.
    values = (0, 1, 2, 3, 29, 30, 50, 70, 99, 100, 101, MAXIMUM - 1, MAXIMUM)
    for row in product(values, values, values, (1, 2), (1, 2)):
        add(*row)
    for c, u, a, h, m, k in product(range(5), repeat=6):
        for expected in (0, 1):
            add(c, u, a, 0, expected, h, m, k)
    for c in (100, MAXIMUM):
        for u, h in ((0, 0), (0, 1), (1, 2), (c - 30, 10), (c - 1, 1), (c, 1), (c, c)):
            available = max(0, c - u - h)
            for a in (1, 2, available - 1, available, available + 1, MAXIMUM):
                if 0 <= a <= MAXIMUM:
                    for m, k in product(
                        (0, a, min(MAXIMUM, a + 1)), (0, max(0, a - 1), a, MAXIMUM)
                    ):
                        for expected in (MAXIMUM, MAXIMUM - 1):
                            add(c, u, a, MAXIMUM, expected, h, m, k)
    for args, first in inputs.items():
        yield first, args, oracle(*args)


def preservation_check(previous, updated, stage):
    """Join two reviewed, standalone Axiom refund functions with a zero-default proof."""
    if stage not in (1, 2, 3):
        raise ValueError("Expected stage 1 through 3")
    if any(s.count("pub fn refund(") != 1 for s in (previous, updated)):
        raise ValueError("Expected a single public refund function per revision")
    names = ("captured", "used", "amount", "revision", "expected", "hold", "minimum")[
        : 4 + stage
    ]
    params = ", ".join(f"{name}: U64" for name in names)
    args = ", ".join(names)
    renamed = updated.replace("pub fn refund(", "pub fn revised(")
    return f"""{previous.strip()}

{renamed.strip()}

pub fn preserves({params}) -> Bool
    ensures (result == true)
{{
    return refund({args}) == revised({args}, 0);
}}
"""
