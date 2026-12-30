"""Read-only comparison of one summary on a common, saved dataset."""

from runtime import require
from tableops import bind, evaluate, settings, step_input


def summary(runtime, flow, target):
    node, source = step_input(runtime, flow, target)
    require(node["activity"] == "summary", "Choose a summary present in both versions")
    plan = bind(
        runtime, "summary", settings(runtime, "summary", node["payload"]), source
    )
    return plan.columns[: len(plan.keys)], evaluate(runtime, plan, source)


def compare(runtime, saved, draft, target):
    keys, before = summary(runtime, saved, target)
    other, after = summary(runtime, dict(draft, csv=saved["csv"]), target)
    require(
        keys == other
        and all(
            before.get("units", {}).get(k) == after.get("units", {}).get(k)
            for k in keys
        ),
        "Grouping columns or their units changed. Groups cannot be matched safely.",
    )
    width = len(keys)

    def index(table):
        return {
            tuple(row[:width]): dict(
                zip(table["columns"][width:], row[width:], strict=True)
            )
            for row in table["rows"]
        }

    old, new = index(before), index(after)
    unit_change = before.get("units", {}) != after.get("units", {})
    counts = dict(added=0, removed=0, changed=0)
    examples = []
    for key in sorted(old.keys() | new.keys()):
        if not unit_change and old.get(key) == new.get(key):
            continue
        status = (
            "added" if key not in old else "removed" if key not in new else "changed"
        )
        counts[status] += 1
        if len(examples) < 8:
            examples.append(
                dict(key=key, status=status, before=old.get(key), after=new.get(key))
            )
    return dict(
        version=saved["version"],
        draft_csv_ignored=draft["csv"] != saved["csv"],
        groups=keys,
        before=dict(
            columns=before["columns"], units=before.get("units", {}), count=len(old)
        ),
        after=dict(
            columns=after["columns"], units=after.get("units", {}), count=len(new)
        ),
        order_changed=[k for k in old if k in new] != [k for k in new if k in old],
        counts=counts,
        examples=examples,
    )
