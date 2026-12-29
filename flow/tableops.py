"""Table activities shared by the draft preview and the durable worker."""

from datetime import date
import re
from decimal import Decimal, InvalidOperation, localcontext
import operator
from runtime import require

TEXT = {
    "eq": operator.eq,
    "ne": operator.ne,
    "contains": operator.contains,
    "missing": lambda a, b: b not in a,
    "starts": str.startswith,
    "ends": str.endswith,
}
ORDERED = {"gt": operator.gt, "gte": operator.ge, "lt": operator.lt, "lte": operator.le}
TYPES = ("text", "number", "date")
OPS = [*TEXT, "empty", "filled", *ORDERED]
METRICS = ["Count", "Total", "Average", "Minimum", "Maximum"]


ISO_DATE = re.compile(r"[0-9]{4}-[0-9]{2}-[0-9]{2}")


def calendar_day(text):
    try:
        if ISO_DATE.fullmatch(text.strip()):
            return date.fromisoformat(text.strip())
    except ValueError:
        pass
    raise ValueError("Expected a valid date in YYYY-MM-DD format")


def rule_type(rule):
    if "type" in rule:
        require(rule["type"] in TYPES, "Choose Text, Number or Date")
        return rule["type"]
    # Untyped workflows use text equality, even for numeric-looking identifiers.
    if rule["op"] in ORDERED:
        value = rule.get("value", "")
        if isinstance(value, str) and re.match(r"^[0-9]{4}-", value.strip()):
            return "date"
        return "number"
    return "text"


def controls(runtime):
    return {
        kind: {op: runtime.table_query("controls", [kind, op]) for op in OPS}
        for kind in TYPES
    }


def decimal(text):
    try:
        value = Decimal(text)
    except InvalidOperation as exc:
        raise ValueError("Expected a decimal number") from exc
    require(
        value.is_finite()
        and value.as_tuple().exponent >= -10
        and value.adjusted() <= 25,
        "Expected a finite decimal with at most 10 fractional digits",
    )
    return value


def options(runtime):
    return {op: runtime.table_query("fields", [op]) for op in OPS}


def settings(runtime, kind, c):
    require(isinstance(c, dict), "Configure this step")
    if kind == "filter":
        rules = c.get(
            "rules", [dict(column=c.get("column"), op="eq", value=c.get("equals"))]
        )
        mode = c.get("mode", "all")
        require(
            mode in ("all", "any") and isinstance(rules, list) and 1 <= len(rules) <= 8,
            "Use 1–8 conditions and choose All or Any",
        )
        parsed = []
        for rule in rules:
            require(
                isinstance(rule, dict) and rule.get("op") in OPS,
                "Choose a filter operator",
            )
            col, op, value = rule.get("column"), rule["op"], rule.get("value", "")
            require(isinstance(col, str) and col.strip(), "Choose a column")
            comparison = rule_type(rule)
            if "unit" in rule:
                require(
                    comparison == "number"
                    and isinstance(rule["unit"], str)
                    and rule["unit"].strip()
                    and len(rule["unit"]) <= 32,
                    "Invalid numeric filter unit",
                )
            fields = runtime.table_query("controls", [comparison, op])
            require(
                fields["allowed"], f"Unsupported {comparison} comparison for “{col}”"
            )
            require(
                isinstance(value, str) and (not fields["value"] or value != ""),
                "Enter a value or choose Is empty",
            )
            match = rule.get("match", True)
            require(type(match) is bool, "Invalid case option")
            if fields["value"] and comparison == "date":
                value = calendar_day(value)
            elif fields["value"] and comparison == "number":
                value = decimal(value)
            elif fields["case_option"] and not match:
                value = value.casefold()
            parsed.append((col, op, value, match, rule.get("unit")))
        return mode, parsed
    groups = c.get("groups", [c.get("group")])
    metrics = c.get("metrics", ["Count", "Total"])
    amount = c.get("amount")
    sort = c.get("sort", "")
    desc = c.get("desc", False)
    require(
        isinstance(groups, list)
        and 1 <= len(groups) <= 3
        and all(isinstance(g, str) and g.strip() for g in groups)
        and len(set(groups)) == len(groups),
        "Choose up to three distinct group columns",
    )
    require(
        isinstance(metrics, list)
        and metrics
        and all(m in METRICS for m in metrics)
        and len(set(metrics)) == len(metrics),
        "Choose at least one measure",
    )
    require(
        not set(groups).intersection(metrics),
        "Group and measure names must be different",
    )
    require(
        metrics == ["Count"] or isinstance(amount, str) and amount.strip(),
        "Choose a numeric column",
    )
    require(
        (sort == "" or sort in metrics) and type(desc) is bool,
        "Choose a valid sort order",
    )
    return groups, metrics, amount, sort, desc


def compare(raw, op, value, match):
    if op == "empty":
        return not raw.strip()
    if op == "filled":
        return bool(raw.strip())
    if isinstance(value, (Decimal, date)):
        parse = calendar_day if isinstance(value, date) else decimal
        compare_values = ORDERED[op] if op in ORDERED else TEXT[op]
        return bool(raw.strip()) and compare_values(parse(raw), value)
    return TEXT[op](raw if match else raw.casefold(), value)


class MissingColumn(ValueError):
    pass


def bind(runtime, kind, cfg, source):
    """Return the output schema and input positions without evaluating rows."""
    columns = source["columns"]
    if kind == "filter":
        needed = [name for name, *_ in cfg[1]]
        output = columns
    else:
        groups, metrics, amount, _, _ = cfg
        needed = groups + ([] if metrics == ["Count"] else [amount])
        output = groups + metrics
    # Intern names in one namespace. Only integers cross the line protocol.
    symbols = {}
    ids = [symbols.setdefault(name, len(symbols) + 1) for name in columns + needed]
    width = len(columns)
    first, positions = runtime.table_query("bind", [width, *ids])
    require(
        type(first) is int
        and 0 <= first <= len(needed)
        and isinstance(positions, list)
        and len(positions) == len(needed),
        "Invalid column mapping",
    )
    if first < len(needed):
        raise MissingColumn(f"Missing column “{needed[first]}”.")
    require(
        all(
            type(i) is int and 0 <= i < width and columns[i] == name
            for i, name in zip(positions, needed, strict=True)
        ),
        "Invalid column mapping",
    )
    units = project(runtime, kind, cfg, source, positions, output, symbols)
    schema = dict(columns=output)
    if units:
        schema["units"] = units
    return schema, positions


def project(runtime, kind, cfg, source, positions, output, names):
    columns = source["columns"]
    width = len(columns)
    inherited = source.get("units", {})
    symbols = {None: 0}

    def symbol(label):
        return symbols.setdefault(label, len(symbols))

    ids = [symbol(inherited.get(name)) for name in columns]
    # Encode the declared names independently of the worker’s position plan.
    header = [names[name] for name in columns]
    if kind == "filter":
        checks = [
            (pos, name, unit)
            for pos, (name, _, value, _, unit) in zip(positions, cfg[1], strict=True)
            if isinstance(value, Decimal)
        ]
        pairs = [v for pos, _, label in checks for v in (pos, symbol(label))]
        requested = [names[name] for _, name, _ in checks]
        decision = runtime.table_query(
            "thresholds", [width, *ids, *pairs, "|", *header, *requested]
        )
        require(isinstance(decision, dict), "Invalid threshold decision")
        first = decision.get("first")
        require(
            type(first) is int and 0 <= first <= len(checks),
            "Invalid threshold decision",
        )
        if first < len(checks):
            _, name, expected = checks[first]
            actual = inherited.get(name)
            old = f"“{expected}”" if expected else "no unit"
            new = f"“{actual}”" if actual else "no unit"
            raise ValueError(
                f"“{name}” filter uses {old}, but its input has {new}. Re-enter the filter value."
            )
        projected = decision.get("units")
        origins = columns
    else:
        groups, metrics, amount, _, _ = cfg
        origins = groups + [None if m == "Count" else amount for m in metrics]
        requested = [names[name] if name is not None else 0 for name in origins]
        keys = positions[: len(groups)]
        amount_pos = positions[-1] if len(positions) > len(groups) else width
        projected = runtime.table_query(
            "project",
            [
                width,
                *ids,
                amount_pos,
                len(keys),
                *keys,
                *metrics,
                "|",
                *header,
                *requested,
            ],
        )
    labels = list(symbols)
    require(
        isinstance(projected, list)
        and len(projected) == len(output)
        and all(
            type(v) is int and 0 <= v < len(labels) and labels[v] == inherited.get(name)
            for name, v in zip(origins, projected, strict=True)
        ),
        "Invalid unit projection",
    )
    return {name: labels[v] for name, v in zip(output, projected, strict=True) if v}


def transform(runtime, kind, c, source):
    columns, rows = source["columns"], source["rows"]
    cfg = settings(runtime, kind, c)
    schema, positions = bind(runtime, kind, cfg, source)
    if kind == "filter":
        mode, rules = cfg
        tests = [
            (i, op, val, match)
            for i, (_, op, val, match, _) in zip(positions, rules, strict=True)
        ]
        flags = []
        for pos, row in enumerate(rows, 1):
            bits = []
            for i, op, val, match in tests:
                try:
                    bits.append(int(compare(row[i], op, val, match)))
                except ValueError as exc:
                    raise ValueError(
                        f"Input row {pos}, column “{columns[i]}”. {exc}"
                    ) from exc
            flags.append(bits)
        decisions = runtime.table_batch(mode, flags)
        kept = [row for row, keep in zip(rows, decisions, strict=True) if keep]
        return dict(schema, rows=kept)

    groups, metrics, _, sort, desc = cfg
    keys = positions[: len(groups)]
    field = None if metrics == ["Count"] else positions[-1]
    buckets = {}
    for pos, row in enumerate(rows, 1):
        group = tuple(row[i] for i in keys)
        try:
            value = decimal(row[field]) if field is not None else Decimal(0)
        except ValueError as exc:
            raise ValueError(
                f"Input row {pos}, column “{columns[field]}”. {exc}"
            ) from exc
        buckets.setdefault(group, []).append(value)
    ordered = sorted(buckets.items())
    inputs = []
    for _, values in ordered:
        ranks = {v: i for i, v in enumerate(sorted(set(values)))}
        inputs.append([ranks[v] for v in values])
    bounds = runtime.table_batch("bounds", inputs)
    output = []
    with localcontext() as ctx:
        ctx.prec = 50
        for (key, values), b in zip(ordered, bounds, strict=True):
            total = sum(values, Decimal(0))
            count = b["count"]
            stats = {
                "Count": count,
                "Total": total,
                "Minimum": values[b["low"]],
                "Maximum": values[b["high"]],
            }
            if "Average" in metrics:
                stats["Average"] = (total / count).quantize(Decimal("0.01"))
            output.append(
                [
                    *key,
                    *[
                        format(stats[m], "f") if m != "Count" else str(count)
                        for m in metrics
                    ],
                ]
            )
    if sort:
        pos = len(groups) + metrics.index(sort)
        output.sort(key=lambda r: Decimal(r[pos]), reverse=desc)
    elif desc:
        output.reverse()
    return dict(schema, rows=output)


def profile(rows, i):
    values = [row[i].strip() for row in rows if row[i].strip()]
    blanks = len(rows) - len(values)
    kind = "text"
    numeric = False
    if values:
        try:
            if ISO_DATE.fullmatch(values[0]):
                for v in values:
                    calendar_day(v)
                kind = "date"
            else:
                for v in values:
                    decimal(v)
                numeric = True
                if not any(re.fullmatch(r"0[0-9]+", v) for v in values):
                    kind = "number"
        except ValueError:
            pass
    return dict(kind=kind, blanks=blanks, aggregate=numeric and blanks == 0)


def preview(runtime, flow, target, cursor=0):
    require(type(cursor) is int and 0 <= cursor <= 1000, "Invalid preview position")
    from activities import checked_csv

    graph = flow["graph"]
    require(isinstance(graph, list) and 0 < len(graph) <= 100, "Invalid workflow")
    by_id = {n["id"]: n for n in graph}
    chain = []
    node = by_id[target]
    while node["activity"] != "csv":
        require(
            node["activity"] in ("filter", "summary")
            and len(node.get("after", [])) == 1
            and len(chain) < len(graph),
            "Connect a table input",
        )
        chain.append(node)
        node = by_id[node["after"][0]]
    source = checked_csv(runtime, dict(node, data=flow))
    for node in reversed(chain[1:]):
        source = transform(runtime, node["activity"], node["payload"], source)
    profiles = [profile(source["rows"], i) for i in range(len(source["columns"]))]
    info = dict(
        columns=source["columns"],
        total=len(source["rows"]),
        profiles=profiles,
        units=source.get("units", {}),
        dates=[
            col for col, p in zip(source["columns"], profiles) if p["kind"] == "date"
        ],
        numeric=[col for col, p in zip(source["columns"], profiles) if p["aggregate"]],
        examples=[
            list(dict.fromkeys(r[i] for r in source["rows"] if r[i]))[:30]
            for i in range(len(source["columns"]))
        ],
    )
    require(chain, "Select a filter or summary")
    if chain[0]["activity"] == "filter":
        info["rule_types"] = [
            rule_type(r) for r in chain[0]["payload"].get("rules", [{"op": "eq"}])
        ]
    try:
        output = transform(runtime, chain[0]["activity"], chain[0]["payload"], source)
        page = runtime.table_query("window", [len(output["rows"]), cursor, 8])
        info.update(
            page=page,
            count=len(output["rows"]),
            sample=dict(
                output,
                rows=output["rows"][page["first"] : page["end"]],
            ),
        )
    except ValueError as exc:
        info.update(problem=str(exc))
    return info
