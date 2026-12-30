"""Check table decisions against independent examples, through the real worker."""

from itertools import permutations, product
import unittest
from unittest.mock import patch
from runtime import Runtime
from server import Workspace
from tableops import bind, evaluate, settings, transform


class Tables(unittest.TestCase):
    def setUp(self):
        self.r = Runtime(":memory:")
        self.addCleanup(self.r.close)
        self.w = Workspace(self.r)

    def test_unit_projection(self):
        source = dict(
            columns=["price", "distance", "route"],
            units={"price": "USD", "distance": "km"},
            rows=[["2", "4", "A"], ["5", "4", "A"]],
        )
        cfg = dict(
            groups=["route", "distance"],
            amount="price",
            metrics=["Maximum", "Count", "Minimum", "Average", "Total"],
        )
        output = transform(self.r, "summary", cfg, source)
        self.assertEqual(
            output["units"],
            dict(
                distance="km", Maximum="USD", Minimum="USD", Average="USD", Total="USD"
            ),
        )
        again = transform(
            self.r, "summary", dict(group="route", amount="Total"), output
        )
        self.assertEqual(again["units"], {"Total": "USD"})
        counts = transform(
            self.r, "summary", dict(groups=["distance"], metrics=["Count"]), source
        )
        self.assertEqual(counts["units"], {"distance": "km"})
        self.assertEqual(counts["rows"], [["4", "2"]])

    def test_named_schema_across_column_orders(self):
        # The oracle reads records by name, independent of positional binding.
        records = [
            dict(price="2", distance="4", route="A"),
            dict(price="5", distance="4", route="A"),
        ]
        labels = {"price": "USD", "distance": "km"}
        for columns in permutations(records[0]):
            source = dict(
                columns=list(columns),
                units=labels,
                rows=[[r[c] for c in columns] for r in records],
            )
            for measure, group in permutations(labels):
                total = sum(int(r[measure]) for r in records)
                for metrics in permutations(["Total", "Count", "Maximum"]):
                    stats = {
                        "Total": str(total),
                        "Count": "2",
                        "Maximum": str(max(int(r[measure]) for r in records)),
                    }
                    summary = transform(
                        self.r,
                        "summary",
                        dict(groups=["route"], amount=measure, metrics=list(metrics)),
                        source,
                    )
                    self.assertEqual(summary["columns"], ["route", *metrics])
                    self.assertEqual(
                        summary["rows"], [["A", *(stats[k] for k in metrics)]]
                    )
                    self.assertEqual(
                        summary["units"],
                        dict(Total=labels[measure], Maximum=labels[measure]),
                    )
                    rule = dict(
                        column="Total",
                        type="number",
                        unit=labels[measure],
                        op="gte",
                        value=str(total),
                    )
                    out = transform(
                        self.r,
                        "filter",
                        dict(rules=[rule, dict(rule, op="lte")]),
                        summary,
                    )
                    self.assertEqual(out, summary)
                    with self.assertRaisesRegex(ValueError, "Re-enter"):
                        transform(
                            self.r,
                            "filter",
                            dict(rules=[rule, dict(rule, unit=labels[group])]),
                            summary,
                        )

    def test_redirected_position_is_rejected_even_with_equal_units(self):
        query = self.r.table_query

        def redirect(op, values):
            reply = query(op, values)
            if op in ("project", "thresholds"):
                reply["sources"][-1] = 1
            return reply

        for unit in ["km", "USD"]:
            source = dict(
                columns=["price", "distance", "route"],
                units={"price": "USD", "distance": unit},
                rows=[["2", "4", "A"], ["5", "4", "A"]],
            )
            with patch.object(self.r, "table_query", side_effect=redirect):
                for kind, config in [
                    ("summary", dict(group="route", amount="price")),
                    (
                        "filter",
                        dict(
                            rules=[
                                dict(
                                    column="price",
                                    type="number",
                                    op="gte",
                                    unit="USD",
                                    value="2",
                                )
                            ]
                        ),
                    ),
                ]:
                    with self.assertRaisesRegex(ValueError, "Invalid column mapping"):
                        transform(self.r, kind, config, source)

    def test_missing_threshold_constraint_cannot_authorize_rows(self):
        source = dict(columns=["price"], units={"price": "USD"}, rows=[["100"]])
        cfg = dict(
            rules=[
                dict(column="price", op="gte", type="number", value="10", unit="cents")
            ]
        )
        query = self.r.table_query

        def drop_constraint(op, values):
            if op == "thresholds":
                values = values.copy()
                values[2] = "-"
            return query(op, values)

        with patch.object(self.r, "table_query", side_effect=drop_constraint):
            with self.assertRaisesRegex(ValueError, "Invalid threshold decision"):
                transform(self.r, "filter", cfg, source)

    def test_valid_symbol_for_wrong_unit_is_rejected(self):
        source = dict(
            columns=["price", "distance", "route"],
            units={"price": "USD", "distance": "km"},
            rows=[["2", "4", "A"]],
        )
        query = self.r.table_query

        def wrong_label(op, values):
            reply = query(op, values)
            if op == "project":
                reply["units"][-1] = 2
            return reply

        with patch.object(self.r, "table_query", side_effect=wrong_label):
            with self.assertRaisesRegex(ValueError, "Invalid unit projection"):
                transform(
                    self.r, "summary", dict(group="route", amount="price"), source
                )

    def test_schema_worker_rejects_invalid_requests(self):
        for op, values in [
            ("project", [1, 2, 1, "Total", "|", 1, 1, 0]),
            ("project", [1, 2, 1, "Count", "|", 1, 1, 1]),
            ("project", [1, 2, 1, "Unknown", "|", 1, 1, 1]),
            ("project", [1, 2, 1, "|", 1, 1]),
            ("project", [2, 1, 1, 1, "Total", "Average", "|", 1, 2, 1, 1, 2]),
            ("thresholds", [1, 2, "|", 1, 1]),
            ("thresholds", [1, 2, 1, 2, "|", 1, 1]),
        ]:
            with self.assertRaisesRegex(ValueError, "Invalid table decision"):
                self.r.table_query(op, values)
        self.assertEqual(
            self.r.table_query(
                "project", [1, 2, 1, "Count", "Average", "|", 1, 1, 0, 1]
            ),
            dict(sources=[0, 1, 0], units=[2, 0, 2]),
        )

    def test_row_evaluator_uses_frozen_bindings(self):
        source = dict(
            columns=["price", "distance", "route"],
            units={"price": "USD", "distance": "km"},
            rows=[["2", "4", "A"], ["5", "4", "A"]],
        )
        cfg = settings(self.r, "summary", dict(group="route", amount="price"))
        query = self.r.table_query
        replies = []

        def capture(op, values):
            reply = query(op, values)
            replies.append(reply)
            return reply

        with patch.object(self.r, "table_query", side_effect=capture):
            plan = bind(self.r, "summary", cfg, source)
        self.assertEqual(len(replies), 1)
        replies[0]["sources"][-1] = 1
        replies[0]["units"][-1] = 2
        cfg[0][0] = "distance"
        cfg[1].reverse()
        with self.assertRaises(AttributeError):
            plan.field = 1
        self.assertEqual(
            evaluate(self.r, plan, source),
            dict(
                columns=["route", "Count", "Total"],
                units={"Total": "USD"},
                rows=[["A", "2", "7"]],
            ),
        )
        for changed in [
            dict(source, columns=["distance", "price", "route"]),
            dict(source, units={"price": "cents"}),
        ]:
            with self.assertRaisesRegex(ValueError, "Input schema changed"):
                evaluate(self.r, plan, changed)

    def test_missing_schema_evidence_blocks_inspection_and_run(self):
        flow = self.w.library()["unit_example"]
        query = self.r.table_query
        for target, broken in [
            ("thresholds", {"first": 0}),
            ("project", {"units": [0, 0]}),
            ("project", {"units": [0, 0, 99]}),
        ]:

            def reply(op, values):
                return broken if op == target else query(op, values)

            with patch.object(self.r, "table_query", side_effect=reply):
                with self.assertRaisesRegex(ValueError, "Invalid unit projection"):
                    self.w.action(dict(op="run", flow=flow))
                issues = self.w.action(dict(op="inspect", flow=flow))["issues"]
                self.assertIn("export", issues)
                self.assertFalse(self.w.library()["runs"])

    def test_repeated_threshold_positions(self):
        for labels in product(range(3), repeat=3):
            for expected in product(range(3), repeat=3):
                checks = list(zip([2, 0, 2], expected))
                first = next(
                    (i for i, (p, v) in enumerate(checks) if labels[p] != v), 3
                )
                self.assertEqual(
                    self.r.table_query(
                        "thresholds", [3, *labels, *expected, "|", 1, 2, 3, 3, 1, 3]
                    ),
                    dict(sources=[2, 0, 2], units=list(labels))
                    if first == 3
                    else dict(conflict=first),
                )

    def test_omit_every_valid_interval(self):
        for size in range(9):
            ids = [i % 3 for i in range(size)]
            for first in range(size + 1):
                for end in range(first, size + 1):
                    self.assertEqual(
                        self.r.table_query("omit", [first, end, *ids]),
                        ids[:first] + ids[end:],
                    )
        for invalid in [[1, 0, 0], [0, 2, 0]]:
            with self.assertRaises(ValueError):
                self.r.table_query("omit", invalid)

    def test_first_difference(self):
        for n in range(6):
            for values in product(range(3), repeat=n):
                first = next((i for i, v in enumerate(values) if v != 1), n)
                self.assertEqual(self.r.table_query("difference", [1, *values]), first)

    def test_threshold_units_across_summary_and_filter(self):
        flow = self.w.library()["unit_example"]
        graph = flow["graph"]
        rule = dict(column="Total", op="gte", type="number", value="600", unit="USD")
        graph.insert(
            4,
            dict(
                id="large",
                activity="filter",
                after=["clients"],
                payload=dict(rules=[rule]),
            ),
        )
        graph[5]["after"][0] = "large"
        inspect = dict(op="inspect", flow=flow)
        preview = dict(op="preview", flow=flow, node="large")
        self.assertEqual(self.w.action(preview)["count"], 3)
        flow["csv"] = flow["csv"].replace("USD", "cents")
        graph[0]["payload"]["units"][0]["expected"] = "cents"
        for unit in ["cents", None]:
            if not unit:
                del graph[0]["payload"]
            issues = self.w.action(inspect)["issues"]
            self.assertEqual(issues["brief"]["cause"], "large")
            self.assertNotIn("regions", issues)
            self.assertIn("Re-enter", self.w.action(preview)["problem"])
            with self.assertRaisesRegex(ValueError, "Re-enter"):
                self.w.action(dict(op="run", flow=flow))
            if unit:
                rule["unit"] = unit
            else:
                del rule["unit"]
            self.assertEqual(self.w.action(inspect)["issues"], {})
            self.assertEqual(self.w.action(preview)["count"], 3)

    def test_rule_modes_and_first_extrema(self):
        for n in range(1, 6):
            for flags in product(range(2), repeat=n):
                self.assertIs(self.r.table_query("all", flags), all(flags))
                self.assertIs(self.r.table_query("any", flags), any(flags))
            for values in product(range(3), repeat=n):
                self.assertEqual(
                    self.r.table_query("bounds", values),
                    dict(
                        low=values.index(min(values)),
                        high=values.index(max(values)),
                        count=n,
                    ),
                )
        for op, values in [("all", []), ("any", [2]), ("bounds", [])]:
            with self.assertRaises(ValueError):
                self.r.table_query(op, values)

    def test_operators(self):
        for op, expected in {
            "eq": [1],
            "ne": [0, 2, 3],
            "contains": [1, 2],
            "missing": [0, 3],
            "starts": [1, 2],
            "ends": [1],
            "empty": [3],
            "filled": [0, 1, 2],
            "gt": [2],
            "gte": [1, 2],
            "lt": [0],
            "lte": [0, 1],
        }.items():
            with self.subTest(op=op):
                source = dict(columns=["x"], rows=[["-1"], ["2"], ["20"], [" "]])
                rule = dict(column="x", op=op, value="2")
                rows = transform(self.r, "filter", dict(rules=[rule]), source)["rows"]
                self.assertEqual(rows, [source["rows"][i] for i in expected])
        fields = self.w.library()["operators"]
        self.assertFalse(fields["empty"]["value"])
        self.assertTrue(fields["lt"]["number"])
        self.assertFalse(fields["gt"]["case_option"])
        self.assertTrue(fields["eq"]["case_option"])

    def test_draft_matches_run(self):
        f = self.w.library()["example"]
        f["graph"][1]["payload"] = dict(
            mode="all",
            rules=[
                dict(column="Status", op="eq", value="open", match=False),
                dict(column="Amount", op="gte", value="600"),
            ],
        )
        f["graph"][2]["payload"] = dict(
            groups=["Region", "Client"],
            metrics=["Count", "Total", "Average", "Minimum", "Maximum"],
            amount="Amount",
            sort="Total",
            desc=True,
        )
        preview = self.w.action(dict(op="preview", flow=f, node="clients"))
        self.assertEqual((preview["total"], preview["count"]), (3, 3))
        self.assertEqual(
            preview["sample"]["rows"][0],
            ["West", "Northwind", "1", "1250.50", "1250.50", "1250.50", "1250.50"],
        )
        self.assertFalse(self.w.library()["runs"])
        self.assertFalse(self.w.library()["flows"])
        run = self.w.action(dict(op="run", flow=f))["run"]
        self.assertEqual(run["nodes"]["clients"]["output"], preview["sample"])
        self.assertEqual(run["nodes"]["review"]["status"], "waiting")

    def test_aggregates_against_exact_fractions(self):
        # Compute by named keys using rational arithmetic and Python's
        # independent nearest-even integer rounding.
        from fractions import Fraction
        from random import Random

        rng = Random(932)
        metrics = ["Average", "Maximum", "Total", "Count", "Minimum"]
        cfg = dict(
            groups=["route", "day"],
            metrics=metrics,
            amount="price",
            sort="Average",
            desc=True,
        )
        rows = []
        for group in range(96):
            for _ in range(group % 13 + 1):
                n = rng.randrange(-(10**14), 10**14)
                rows.append(
                    [
                        str(group % 8),
                        str(group // 8),
                        f"{'-' if n<0 else ''}{abs(n)//10**10}.{abs(n)%10**10:010}",
                    ]
                )
        for i, v in enumerate(
            [
                "1.005",
                "1.015",
                "-1.005",
                "-1.015",
                "-0.005",
                "0.0050000001",
                "0.0049999999",
            ]
        ):
            rows.append(["ties", str(i), v])
        rng.shuffle(rows)
        source = dict(columns=["route", "day", "price"], rows=rows)
        expected = {}
        for route, day, price in rows:
            expected.setdefault((route, day), []).append(Fraction(price))

        def stats(values):
            total = sum(values)
            return [
                Fraction(round(total * 100 / len(values)), 100),
                max(values),
                total,
                len(values),
                min(values),
            ]

        keys = sorted(
            sorted(expected), key=lambda key: stats(expected[key])[0], reverse=True
        )

        def check(output):
            self.assertEqual([tuple(r[:2]) for r in output["rows"]], keys)
            for row in output["rows"]:
                self.assertEqual(
                    list(map(Fraction, row[2:])), stats(expected[tuple(row[:2])])
                )

        output = transform(self.r, "summary", cfg, source)
        check(output)
        again = transform(
            self.r,
            "summary",
            dict(group="route", amount="Total", metrics=["Total"]),
            output,
        )
        self.assertEqual(
            {k: Fraction(v) for k, v in again["rows"]},
            {k: sum(Fraction(v) for a, _, v in rows if a == k) for k, _ in keys},
        )
        # Ensure the oracle detects both arithmetic and grouping mistakes.
        for idx in [0, 2, 4]:
            changed = [r.copy() for r in output["rows"]]
            changed[0][idx] = "999999"
            with self.assertRaises(AssertionError):
                check(dict(output, rows=changed))

    def test_rounding_context_range_and_empty_groups(self):
        from decimal import localcontext, ROUND_HALF_UP

        cfg = dict(group="k", amount="x", metrics=["Total", "Average"])
        source = dict(columns=["k", "x"], rows=[["a", "1.005"], ["b", "-1.015"]])
        with localcontext() as ctx:
            ctx.rounding = ROUND_HALF_UP
            ctx.prec = 2
            self.assertEqual(
                transform(self.r, "summary", cfg, source)["rows"],
                [["a", "1.005", "1.00"], ["b", "-1.015", "-1.02"]],
            )
        self.assertEqual(
            transform(self.r, "summary", cfg, dict(source, rows=[]))["rows"], []
        )
        source["rows"] = [["a", "9" * 26]] * 1000
        out = transform(self.r, "summary", cfg, source)
        again = transform(self.r, "summary", dict(group="k", amount="Total"), out)
        self.assertEqual(again["rows"], [["a", "1", "9" * 26 + "000"]])
        source["rows"] = [["a", "9" * 29]] * 2
        with self.assertRaisesRegex(ValueError, "Total exceeds"):
            transform(self.r, "summary", cfg, source)
        self.assertEqual(
            transform(self.r, "summary", dict(cfg, metrics=["Average"]), source)[
                "rows"
            ],
            [["a", "9" * 29 + ".00"]],
        )
        for request in [[0, 0, 1], [1, 1, 0], [0, 1, 2]]:
            with self.assertRaises(ValueError):
                self.r.table_query("round", request)

    def test_decimal_ties_and_count_only(self):
        source = dict(
            columns=["name", "x"], rows=[["a", "10.00"], ["a", "10"], ["a", "-1.01"]]
        )
        config = dict(
            groups=["name"],
            metrics=["Minimum", "Maximum", "Total", "Average"],
            amount="x",
        )
        self.assertEqual(
            transform(self.r, "summary", config, source)["rows"],
            [["a", "-1.01", "10.00", "18.99", "6.33"]],
        )
        source["rows"].append(["a", "invalid"])
        with self.assertRaises(ValueError):
            transform(self.r, "summary", config, source)
        self.assertEqual(
            transform(
                self.r, "summary", dict(groups=["name"], metrics=["Count"]), source
            )["rows"],
            [["a", "4"]],
        )

    def test_invalid_settings(self):
        f = self.w.library()["example"]
        for cfg in [
            dict(rules=[]),
            dict(rules=[dict(column="Status", op="unknown")]),
            dict(column="Status", equals="Open", mode="invalid"),
        ]:
            f["graph"][1]["payload"] = cfg
            with self.assertRaises(ValueError):
                self.w.action(dict(op="run", flow=f))
        self.assertFalse(self.w.library()["runs"])

    def test_preview_pages_and_changed_query(self):
        f = self.w.library()["example"]
        f["csv"] = "Client,Region,Amount,Status\n" + "".join(
            f"C{i},East,{i},Open\n" for i in range(1000)
        )
        for node in ("outstanding", "clients"):
            req = dict(op="preview", flow=f, node=node)
            cursor = 0
            seen = []
            for i in range(125):
                page = self.w.action(dict(req, cursor=cursor))
                self.assertEqual(
                    page["page"],
                    dict(
                        first=cursor,
                        end=cursor + 8,
                        previous=max(0, cursor - 8),
                        more=i < 124,
                    ),
                )
                seen.extend(row[0] for row in page["sample"]["rows"])
                cursor = page["page"]["end"]
            keys = [f"C{i}" for i in range(1000)]
            self.assertEqual(seen, keys if node == "outstanding" else sorted(keys))
        f["graph"][1]["payload"] = dict(
            rules=[dict(column="Amount", op="lt", value="9")]
        )
        end = self.w.action(dict(req, cursor=8))
        self.assertEqual(len(end["sample"]["rows"]), 1)
        self.assertFalse(end["page"]["more"])
        f["graph"][1]["payload"]["rules"][0]["value"] = "0"
        empty = self.w.action(dict(req, cursor=8))
        self.assertEqual(empty["page"], dict(first=0, end=0, previous=0, more=False))
        for cursor in [-1, True, "0", 1001]:
            with self.assertRaises(ValueError):
                self.w.action(dict(req, cursor=cursor))
        self.assertFalse(self.w.library()["runs"])

    def test_bad_batch_is_rejected_atomically(self):
        for operation, bad in [("all", [2]), ("any", []), ("bounds", [])]:
            with self.assertRaises(ValueError):
                self.r.table_batch(operation, [[1], bad, [0]])
            self.assertEqual(self.r.table_batch("any", [[1], [0]]), [True, False])

    def test_calendar_cutoff_preview_and_execution(self):
        f = dict(
            name="Activity",
            csv='id,last_active\n1,"2026-10-21"\n2,"2026-10-22"\n3,"2026-12-09"\n4,""\n5,"2024-02-29"\n',
            graph=[
                dict(id="csv1", activity="csv"),
                dict(id="filter1", activity="filter", after=["csv1"]),
            ],
        )
        for op, expected in [
            ("lt", ["1", "5"]),
            ("lte", ["1", "2", "5"]),
            ("gt", ["3"]),
            ("gte", ["2", "3"]),
        ]:
            with self.subTest(op=op):
                f["graph"][1]["payload"] = dict(
                    mode="all",
                    rules=[dict(column="last_active", op=op, value="2026-10-22")],
                )
                preview = self.w.action(dict(op="preview", flow=f, node="filter1"))
                self.assertEqual(preview["dates"], ["last_active"])
                self.assertEqual(
                    [row[0] for row in preview["sample"]["rows"]], expected
                )
                run = self.w.action(dict(op="run", flow=f))["run"]
                self.assertEqual(run["nodes"]["filter1"]["output"], preview["sample"])
        f["csv"] += '6,"2026-02-29"\n'
        error = self.w.action(dict(op="preview", flow=f, node="filter1"))
        self.assertIn("Input row 6, column “last_active”", error["problem"])
        f["graph"][1]["payload"]["rules"][0]["value"] = "2026-13-01"
        with self.assertRaisesRegex(ValueError, "valid date"):
            self.w.action(dict(op="run", flow=f))

    def test_explicit_types_preserve_identifier_and_number_semantics(self):
        source = dict(columns=["code"], rows=[["001"], ["1"], ["1.0"], [""]])
        for kind, expected in [
            (None, ["1"]),
            ("text", ["1"]),
            ("number", ["001", "1", "1.0"]),
        ]:
            rule = dict(column="code", op="eq", value="1")
            if kind:
                rule["type"] = kind
            result = transform(self.r, "filter", dict(rules=[rule]), source)
            self.assertEqual([row[0] for row in result["rows"]], expected)
        rule["op"] = "ne"
        self.assertFalse(
            transform(self.r, "filter", dict(rules=[rule]), source)["rows"]
        )

    def test_controls_match_worker_validation(self):
        for kind, controls in self.w.library()["controls"].items():
            for op, options in controls.items():
                with self.subTest(kind=kind, op=op):
                    shared = op in ("eq", "ne", "filled", "empty")
                    ordered = op in ("lt", "lte", "gt", "gte")
                    allowed = shared or (ordered == (kind != "text"))
                    self.assertEqual(options["allowed"], allowed)
                    self.assertEqual(
                        options["case_option"],
                        allowed and kind == "text" and op not in ("empty", "filled"),
                    )
                    rule = dict(
                        type=kind,
                        column="id",
                        op=op,
                        value="2026-10-22" if kind == "date" else "12",
                    )
                    args = (
                        self.r,
                        "filter",
                        dict(rules=[rule]),
                        dict(columns=["id"], rows=[]),
                    )
                    if allowed:
                        transform(*args)
                    else:
                        with self.assertRaises(ValueError):
                            transform(*args)

    def test_saved_date_does_not_become_number_on_new_file(self):
        f = dict(
            name="Dates",
            csv="id,last_active\n001,2026-10-21\n2,\n",
            graph=[
                dict(id="input", activity="csv"),
                dict(
                    id="recent",
                    activity="filter",
                    after=["input"],
                    payload=dict(
                        rules=[
                            dict(
                                column="last_active",
                                type="date",
                                op="eq",
                                value="2026-10-21",
                            )
                        ]
                    ),
                ),
            ],
        )
        preview = self.w.action(dict(op="preview", flow=f, node="recent"))
        self.assertEqual([p["kind"] for p in preview["profiles"]], ["text", "date"])
        self.assertEqual(preview["profiles"][1]["blanks"], 1)
        self.assertEqual(preview["sample"]["rows"], [["001", "2026-10-21"]])
        saved = self.w.action(dict(op="save", flow=f))["flow"]
        result = self.w.action(
            dict(
                op="submit",
                id=saved["id"],
                version=1,
                event="new-file",
                csv="id,last_active\n001,20261021\n",
            )
        )
        self.assertIn("Input row 1, column “last_active”", result["message"])
        self.assertNotIn("output", result["run"]["nodes"]["recent"])
        f["csv"] += "3,2026-02-29\n"
        preview = self.w.action(dict(op="preview", flow=f, node="recent"))
        self.assertEqual(preview["profiles"][1]["kind"], "text")
        self.assertEqual(preview["rule_types"], ["date"])
        self.assertIn("Input row 3", preview["problem"])
