"""Read-only comparison of a draft summary against saved or recorded output."""

import approval_impact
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
    return dict(
        version=saved["version"],
        draft_csv_ignored=draft["csv"] != saved["csv"],
        **difference(keys, before, other, after),
    )


def difference(keys, before, other, after):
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
        different=before != after,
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


PAGE_SIZE = 10


def historical(runtime, draft, target, cursor=None, *, approvals=False):
    """Replay logged decisions only. Evaluate the draft's table path on each run's input."""
    require(
        cursor is None or type(cursor) is int and 0 < cursor < 2**63,
        "Invalid history cursor",
    )
    starts = runtime.db.execute(
        """
        SELECT rowid,run FROM history
        WHERE seq=0 AND (? IS NULL OR rowid < ?)
          AND json_extract(entry,'$.data.workspace.id')=?
        ORDER BY rowid DESC LIMIT ?
        """,
        (cursor, cursor, draft["id"], PAGE_SIZE + 1),
    ).fetchall()
    items = []
    for _, key in starts[:PAGE_SIZE]:
        item = dict(id=key)
        items.append(item)
        try:
            # Edits replace the graph. Retain the version in effect at the signal.
            run, events = runtime.replay(
                key, probe=(lambda state, _: state["graph"]) if approvals else None
            )
            data = run["data"]
            meta = data["workspace"]
            require(meta["id"] == draft["id"], "Workflow mismatch")
            item.update(version=meta["version"], event=data.get("event"))
            if approvals:
                item.update(approval_impact.review(runtime, draft, target, run, events))
                continue
            spec = next((x for x in run["graph"] if x["id"] == target), None)
            require(
                spec and spec["activity"] == "summary",
                "This run did not include this summary.",
            )
            state = run["nodes"][target]
            require(
                state["status"] == "done" and "output" in state,
                "No completed summary in this run.",
            )
            groups, metrics, *_ = settings(runtime, "summary", spec["payload"])
            before = state["output"]
            require(
                isinstance(before, dict)
                and before.get("columns") == groups + metrics
                and isinstance(before.get("rows"), list)
                and isinstance(before.get("units", {}), dict)
                and all(
                    isinstance(row, list)
                    and len(row) == len(before["columns"])
                    and all(isinstance(cell, str) for cell in row)
                    for row in before["rows"]
                )
                and len({tuple(row[: len(groups)]) for row in before["rows"]})
                == len(before["rows"]),
                "Invalid recorded summary.",
            )
            other, after = summary(runtime, dict(draft, csv=data["csv"]), target)
            item["comparison"] = difference(tuple(groups), before, other, after)
        except ValueError as exc:
            item["problem"] = str(exc) or "This result cannot be compared."
        except (KeyError, TypeError, IndexError, StopIteration):
            item["problem"] = "Incomplete history or invalid step settings."
    return dict(
        items=items, next=starts[PAGE_SIZE - 1][0] if len(starts) > PAGE_SIZE else None
    )
