"""Local data activities. All inputs are values, never executable expressions."""

import csv
from decimal import Decimal, InvalidOperation, localcontext
import io
from runtime import require


def read_csv(job):
    raw = job["data"]["csv"]
    require(
        isinstance(raw, str) and len(raw.encode()) <= 100000, "CSV must fit in 100 KB"
    )
    try:
        reader = csv.reader(io.StringIO(raw.lstrip("\ufeff")), strict=True)
        fields = next(reader, [])
        rows = [row for row in reader if row]
    except csv.Error as exc:
        raise ValueError("Malformed CSV") from exc
    require(
        0 < len(fields) <= 32
        and len(set(fields)) == len(fields)
        and all(k.strip() for k in fields),
        "Use 1–32 unique column names",
    )
    require(
        len(rows) <= 1000 and all(len(row) == len(fields) for row in rows),
        "Use up to 1,000 rows with matching columns",
    )
    return dict(columns=fields, rows=rows)


def table(job):
    tables = [
        v for v in job["inputs"].values() if isinstance(v, dict) and "columns" in v
    ]
    require(len(tables) == 1, "Connect exactly one table")
    return tables[0]


def select_rows(job):
    source = table(job)
    config = job["payload"]
    index = source["columns"].index(config["column"])
    rows = [r for r in source["rows"] if r[index] == config["equals"]]
    return dict(columns=source["columns"], rows=rows)


def summarize(job):
    source = table(job)
    config = job["payload"]
    group = source["columns"].index(config["group"])
    amount = source["columns"].index(config["amount"])
    totals = {}
    with localcontext() as ctx:
        ctx.prec = 50
        for row in source["rows"]:
            try:
                value = Decimal(row[amount])
            except InvalidOperation as exc:
                raise ValueError("Expected a decimal in the amount column") from exc
            require(
                value.is_finite()
                and value.as_tuple().exponent >= -10
                and value.adjusted() <= 25,
                "Expected a finite decimal with at most 10 fractional digits",
            )
            count, total = totals.get(row[group], (0, Decimal(0)))
            totals[row[group]] = count + 1, total + value
    return dict(
        columns=[config["group"], "Count", "Total"],
        rows=[[k, str(n), format(v, "f")] for k, (n, v) in sorted(totals.items())],
    )


def report(job):
    sections = [
        dict(name=k, **v)
        for k, v in job["inputs"].items()
        if isinstance(v, dict) and "columns" in v
    ]
    require(sections, "Connect at least one table")
    return dict(title=job["payload"]["title"], sections=sections)


def publish(job):
    reports = [
        v for v in job["inputs"].values() if isinstance(v, dict) and "sections" in v
    ]
    require(len(reports) == 1, "Connect a report")
    return dict(artifact=reports[0])


LOCAL = {
    "csv": read_csv,
    "filter": select_rows,
    "summary": summarize,
    "report": report,
    "publish": publish,
}
