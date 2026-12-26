"""Cumulative dictionary lookup cases. Each row tests valid(ids, pos) and calculate."""

from itertools import product
from random import Random

ERROR = 1_000_001

INITIAL = """Build a dictionary decoder. All indices are zero-based. Lists contain
0..64 elements. Integer inputs are in 0..1000000 inclusive. valid(ids, size)
reports whether every entry in ids is below size. Empty ids are valid.
Repeats and arbitrary order are allowed. In release one, view is empty.
calculate(data, ids, view, pos) returns data[ids[pos]] if the entire ids
table is valid for data and pos exists in ids. Otherwise return 1000001.
Call valid for table checks. Avoid duplicate scans.
calculate([81, 93], [1, 0, 1], [], 2) returns 93."""

CHANGE = """Support a nonempty view containing indices into ids. Use pos as an
index into view and decode the selected ids entry. Use valid to check both
complete tables, including entries never selected. Return 1000001 on any
failure, including pos outside view. Preserve empty-view behavior and the
valid API. calculate([81, 93], [1, 0, 1], [1, 2], 0) returns 81."""


def expected(data, ids, view, pos):
    """Materialize both tables. An invalid entry anywhere aborts the operation."""
    valid = all(index < pos for index in ids)
    try:
        decoded = [data[index] for index in ids]
        visible = [decoded[index] for index in view] if view else decoded
        return [valid, visible[pos]]
    except IndexError:
        return [valid, ERROR]


def _inputs():
    small = [list(row) for n in range(3) for row in product(range(3), repeat=n)]
    for data, ids, view, pos in product(
        ([], [0], [17, 31], [1_000_000, 0, 7]), small, small, (0, 1, 2, 1_000_000)
    ):
        yield [data, ids, view, pos]

    rng = Random(72041)
    for _ in range(128):
        data = [rng.randrange(ERROR) for _ in range(rng.choice((3, 31, 64)))]
        ids = rng.choices(range(len(data)), k=rng.choice((3, 32, 64)))
        view = rng.choices(range(len(ids)), k=rng.choice((4, 63, 64)))
        for table in ([], view):
            length = len(table or ids)
            for pos in (0, length - 1, length, 1_000_000):
                yield [data, ids, table, pos]
            # The visible entry stays intact. A remote fault must still reject it.
            other = ((table or [0])[0] + 1) % len(ids)
            broken = ids.copy()
            broken[other] = len(data)
            yield [data, broken, table, 0]
            if table:
                yield [data, ids, table[:-1] + [len(ids)], 0]


def cases(stage):
    if stage not in (1, 2):
        raise ValueError("expected release 1 or 2")
    for args in _inputs():
        ticket = 2 if args[2] else 1
        if ticket <= stage:
            yield ticket, args, expected(*args)
