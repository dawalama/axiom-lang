"""Experimental source generator for ordered folds over fixed-width U64 frames."""

import re


def _validate_width(width):
    if type(width) is not int or not 1 <= width <= 32:
        raise ValueError("frame width must be an integer between 1 and 32")


def fold(step, width, kind, fields, properties=()):
    """Emit extra postconditions and a body for an Axiom function ending in events.

    The caller declares the signature including events: List[U64]. A single
    field names the initial accumulator. For multiple fields, their names
    match the parameters and the fields of the accumulator record. The step
    takes those values followed by one argument per frame slot, in order.
    Extra properties are trusted Axiom loop invariants referring to acc.
    """
    post, body = _generate(step, width, kind, fields, properties)
    return post + "\n" + body


def _generate(step, width, kind, fields, properties=(), progress=None, history=None):
    _validate_width(width)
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

    def relation(length, value):
        return f"{history}({', '.join(fields)}, events, {length}, {value})"

    if history is not None:
        invariants.append(relation("i", "acc"))

    def guarantees(result):
        clauses = (
            f"    ensures (list_len(events) >= {width} or ({initial(result)}))\n"
            f"    ensures (list_len(events) < {width} or list_len(events) >= {2 * width} or {result} == {call(fields, '0')})"
        )

        if history is not None:
            length = f"list_len(events) - (list_len(events) % {width})"
            clauses += f"\n    ensures ({relation(length, result)})"
        return clauses

    exit_lines = [f"    assert(n - i < {width});", "    return acc;"]
    header = []
    if progress:
        # A normal-exit assertion alone is bypassed by an early return.
        header = [
            f"    ensures (result.consumed <= list_len(events) and list_len(events) - result.consumed < {width})",
            f"    ensures (result.consumed % {width} == 0)",
            guarantees("result.state"),
        ]
        exit_lines = [f"    return {progress} {{ state: acc, consumed: i }};"]

    body = "\n".join(
        [
            *header,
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
            *exit_lines,
            "}",
        ]
    )
    return guarantees("result"), body


def fold_from_ast(program, step, name, *, history=None):
    """Generate a complete fold declaration from a trusted axiomc ast result.

    The caller chooses the step. Its state is either the first parameter
    (same type as the result), or a record unpacked into leading parameters
    in declaration order. Each remaining U64 parameter consumes one slot.
    An optional history predicate takes the initial state arguments, events,
    consumed slot count and resulting state. It must hold at each frame boundary.
    Always check the combined Axiom source before using it.
    """
    if not isinstance(name, str) or not re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name):
        raise ValueError("expected a function name")

    progress = "Fold" + "".join(part[:1].upper() + part[1:] for part in name.split("_"))
    worker = f"traverse_{name}"

    def named_type(node):
        ty = node["kind"]
        if ty["kind"] != "name":
            raise ValueError("expected a named type")
        return ty["name"]

    def unique(items, key, kind):
        matches = [item for item in items if item["name"] == key]
        if len(matches) != 1 or matches[0]["kind"] != kind:
            raise ValueError(f"expected exactly one {kind} named {key}")
        return matches[0]

    try:
        items = program["items"]
        if any(item["name"] in (name, progress, worker) for item in items):
            raise ValueError("fold name already in use")
        fn = unique(items, step, "fn")
        if (
            fn["is_test"] is not False
            or fn["requires"] != []
            or not isinstance(fn["ensures"], list)
            or not fn["ensures"]
        ):
            raise ValueError("expected a total step with a postcondition")
        params = fn["params"]
        if not params or any(p["kind"] != "value" for p in params):
            raise ValueError("expected state and event values only")
        kind = named_type(fn["ret"])
        args = [(p["name"], named_type(p["ty"])) for p in params]
        if args[0][1] == kind:
            state = args[:1]
        else:
            record = unique(items, kind, "struct")
            state = [(f["name"], named_type(f["ty"])) for f in record["fields"]]
            if len(state) < 2 or args[: len(state)] != state:
                raise ValueError(
                    "step must start with the result record's fields in order"
                )
        if history is not None:
            if not isinstance(history, str) or not re.fullmatch(
                r"[A-Za-z_][A-Za-z0-9_]*", history
            ):
                raise ValueError("expected a history predicate name")
            predicate = unique(items, history, "fn")
            inputs = predicate["params"]
            if (
                predicate["is_test"] is not False
                or predicate["requires"] != []
                or not isinstance(predicate["ensures"], list)
                or not predicate["ensures"]
                or named_type(predicate["ret"]) != "Bool"
                or len(inputs) != len(state) + 3
                or any(p["kind"] != "value" for p in inputs)
            ):
                raise ValueError(
                    "expected a total Boolean history predicate with a postcondition"
                )
            buffer = inputs[-3]["ty"]["kind"]
            if (
                [named_type(p["ty"]) for p in inputs[:-3]] != [ty for _, ty in state]
                or buffer["kind"] != "list"
                or named_type(buffer["elem"]) != "U64"
                or named_type(inputs[-2]["ty"]) != "U64"
                or named_type(inputs[-1]["ty"]) != kind
            ):
                raise ValueError("history predicate does not match the step")
        events = args[len(state) :]
        if not events or any(ty != "U64" for _, ty in events):
            raise ValueError("expected one or more U64 frame parameters")
    except (KeyError, TypeError) as exc:
        raise ValueError("incomplete axiomc AST") from exc

    fields = [field for field, _ in state]
    post, body = _generate(
        step, len(events), kind, fields, progress=progress, history=history
    )
    inputs = ", ".join(f"{field}: {ty}" for field, ty in state)
    params = f"{inputs}, events: List[U64]"
    args = ", ".join([*fields, "events"])
    return f"""struct {progress} {{ state: {kind}, consumed: U64 }}

fn {worker}({params}) -> {progress}
{body}

pub fn {name}({params}) -> {kind}
{post}
{{
    let acc = {worker}({args});
    return acc.state;
}}"""


def check_fold(step, restore, state, data, *, width, valid, outcome=None):
    """Return the first failing prefix length in slots, or None for success.

    Both callbacks receive an immutable state and a tuple of U64 slots. The
    step consumes one frame. The restore function consumes a whole prefix.
    An optional independent outcome(previous, frame, actual) must return
    True on each complete frame, even when step and restore agree.
    """
    _validate_width(width)
    if not valid(state):
        raise ValueError("invalid initial state")
    previous = restore(state, ())
    if not valid(previous) or previous != state:
        return 0
    for end in range(width, len(data) + 1, width):
        actual = restore(state, data[:end])
        if not valid(actual):
            return end
        frame = data[end - width : end]
        expected = step(previous, frame)
        if not valid(expected) or actual != expected:
            return end
        if outcome is not None and outcome(previous, frame, actual) is not True:
            return end
        previous = actual
    if len(data) % width:
        tail = restore(state, data)
        if not valid(tail) or tail != previous:
            return len(data)
    return None
