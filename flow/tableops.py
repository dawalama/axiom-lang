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


def threshold(value):
    if re.match(r"^[0-9]{4}-", value.strip()):
        return calendar_day(value)
    return decimal(value)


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
            fields = runtime.table_query("fields", [op])
            require(
                isinstance(value, str) and (not fields["value"] or value != ""),
                "Enter a value or choose Is empty",
            )
            match = rule.get("match", True)
            require(type(match) is bool, "Invalid case option")
            if fields["number"]:
                value = threshold(value)
            elif fields["case_option"] and not match:
                value = value.casefold()
            parsed.append((col, op, value, match))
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
    if op in ORDERED:
        parse = calendar_day if isinstance(value, date) else decimal
        return bool(raw.strip()) and ORDERED[op](parse(raw), value)
    return TEXT[op](raw if match else raw.casefold(), value)


def transform(runtime, kind, c, source):
    columns, rows = source["columns"], source["rows"]

    def index(name):
        require(name in columns, f"Missing column “{name}”. Choose an input column.")
        return columns.index(name)

    cfg = settings(runtime, kind, c)
    if kind == "filter":
        mode, rules = cfg
        tests = [(index(name), op, val, match) for name, op, val, match in rules]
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
        return dict(columns=columns, rows=kept)

    groups, metrics, amount, sort, desc = cfg
    keys = [index(g) for g in groups]
    field = None if metrics == ["Count"] else index(amount)
    buckets = {}
    for row in rows:
        group = tuple(row[i] for i in keys)
        buckets.setdefault(group, []).append(
            decimal(row[field]) if field is not None else Decimal(0)
        )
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
    return dict(columns=groups + metrics, rows=output)


def numeric_column(rows, i):
    try:
        for row in rows:
            decimal(row[i])
        return True
    except ValueError:
        return False


def preview(runtime, flow, target, cursor=0):
    require(type(cursor) is int and 0 <= cursor <= 1000, "Invalid preview position")
    from activities import read_csv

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
    source = read_csv(dict(data=flow))
    for node in reversed(chain[1:]):
        source = transform(runtime, node["activity"], node["payload"], source)
    info = dict(
        columns=source["columns"],
        total=len(source["rows"]),
        dates=[
            col
            for i, col in enumerate(source["columns"])
            if any(ISO_DATE.fullmatch(row[i].strip()) for row in source["rows"])
        ],
        numeric=[
            col
            for i, col in enumerate(source["columns"])
            if numeric_column(source["rows"], i)
        ],
        examples=[
            list(dict.fromkeys(r[i] for r in source["rows"] if r[i]))[:30]
            for i in range(len(source["columns"]))
        ],
    )
    require(chain, "Select a filter or summary")
    try:
        output = transform(runtime, chain[0]["activity"], chain[0]["payload"], source)
        page = runtime.table_query("window", [len(output["rows"]), cursor, 8])
        info.update(
            page=page,
            count=len(output["rows"]),
            sample=dict(
                columns=output["columns"],
                rows=output["rows"][page["first"] : page["end"]],
            ),
        )
    except ValueError as exc:
        info.update(problem=str(exc))
    return info
