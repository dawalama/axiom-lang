"""Local data activities. All inputs are values, never executable expressions."""

import csv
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


def unit_rules(spec):
    payload = spec.get("payload", {})
    require(isinstance(payload, dict), "Invalid CSV settings")
    rules = payload.get("units", [])
    require(isinstance(rules, list) and len(rules) <= 31, "Invalid unit checks")
    measures, labels = set(), set()
    for rule in rules:
        require(
            isinstance(rule, dict)
            and all(
                isinstance(rule.get(k), str) and rule[k].strip()
                for k in ("column", "label", "expected")
            ),
            "Choose a value column, a unit column and an expected unit",
        )
        column, label = rule["column"], rule["label"]
        require(column not in measures, "Use one unit check per value column")
        measures.add(column)
        labels.add(label)
        require(
            measures.isdisjoint(labels), "Use separate columns for values and units"
        )
        require(len(rule["expected"]) <= 32, "Use a unit of up to 32 characters")
    return rules


def checked_csv(runtime, job, source=None):
    source = read_csv(job) if source is None else source
    units = {}
    for rule in unit_rules(job):
        column, label, expected = rule["column"], rule["label"], rule["expected"]
        for name in (column, label):
            require(
                name in source["columns"],
                f"Missing column “{name}” for the unit check on “{column}”",
            )
        index = source["columns"].index(label)
        rows = source["rows"]
        symbols = {expected: 0}
        ids = [symbols.setdefault(row[index], len(symbols)) for row in rows]
        first = runtime.table_query("difference", [0, *ids])
        require(
            type(first) is int and 0 <= first <= len(rows), "Invalid unit check result"
        )
        if first < len(rows):
            actual = rows[first][index]
            found = f"“{actual[:48]}”" if actual.strip() else "a blank value"
            raise ValueError(
                f"Data row {first+1}, “{column}” expects “{expected}”. Found {found} in “{label}”."
            )
        units[column] = expected
    return dict(source, units=units) if units else source


def table(job):
    tables = [
        v for v in job["inputs"].values() if isinstance(v, dict) and "columns" in v
    ]
    require(len(tables) == 1, "Connect exactly one table")
    return tables[0]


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
    "report": report,
}
