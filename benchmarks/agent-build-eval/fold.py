"""Experimental source generator for ordered folds over fixed-width U64 frames."""

import re


def fold(step, width, kind, fields, properties=()):
    """Emit extra postconditions and a body for an Axiom function ending in events.

    The caller declares the signature including events: List[U64]. A single
    field names the initial accumulator. For multiple fields, their names
    match the parameters and the fields of the accumulator record. The step
    takes those values followed by one argument per frame slot, in order.
    Extra properties are trusted Axiom loop invariants referring to acc.
    """
    if type(width) is not int or not 1 <= width <= 32:
        raise ValueError("frame width must be an integer between 1 and 32")
    if not isinstance(fields, (list, tuple)) or not fields:
        raise ValueError("provide at least one state parameter")
    if not isinstance(properties, (list, tuple)) or any(
        not isinstance(p, str) or not p.strip() for p in properties
    ):
        raise ValueError("expected a sequence of Axiom invariant expressions")
    for name in (step, kind, *fields):
        if not isinstance(name, str) or not re.fullmatch(
            r"[A-Za-z_][A-Za-z0-9_]*", name
        ):
            raise ValueError("expected an Axiom identifier")
    if len(set(fields)) != len(fields) or set(fields) & {
        "acc",
        "prior",
        "i",
        "n",
        "events",
        "result",
    }:
        raise ValueError("duplicate or reserved state parameter")

    def parts(value):
        if len(fields) == 1:
            return [value]
        return [f"{value}.{name}" for name in fields]

    def initial(value):
        return " and ".join(f"{x} == {y}" for x, y in zip(parts(value), fields))

    def call(state, start):
        args = list(state)
        for slot in range(width):
            index = start
            if start == "0":
                index = str(slot)
            elif slot:
                index = f"{start} + {slot}"
            args.append(f"unwrap_some(list_get(events, {index}))")
        return f"{step}({', '.join(args)})"

    seed = fields[0]
    if len(fields) > 1:
        seed = kind + " { " + ", ".join(f"{f}: {f}" for f in fields) + " }"

    # Relate each completed frame to its incoming accumulator. Alignment
    # excludes intermediate offsets when deriving the one-frame postcondition.
    invariants = [
        "i <= n",
        f"i % {width} == 0",
        f"i != 0 or ({initial('acc')})",
        f"i == 0 or (i >= {width} and acc == {call(parts('prior'), f'i - {width}')})",
        f"i != {width} or ({initial('prior')})",
        *properties,
    ]
    return "\n".join(
        [
            f"    ensures (list_len(events) >= {width} or ({initial('result')}))",
            f"    ensures (list_len(events) < {width} or list_len(events) >= {2 * width} or result == {call(fields, '0')})",
            "{",
            "    let n: U64 = list_len(events);",
            f"    let acc: {kind} = {seed};",
            f"    let prior: {kind} = acc;",
            "    let i: U64 = 0;",
            f"    while (n - i >= {width})",
            *(f"        invariant ({prop})" for prop in invariants),
            "        decreases (n - i)",
            "    {",
            "        prior = acc;",
            f"        acc = {call(parts('acc'), 'i')};",
            f"        i = i + {width};",
            "    }",
            f"    assert(n - i < {width});",
            "    return acc;",
            "}",
        ]
    )
