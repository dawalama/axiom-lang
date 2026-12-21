import json
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

import ledger_adapter as adapter


def fixture():
    return dict(
        commands=[[1]],
        expected=[dict(errors=[], state=[[1, 0, 0, 0, 0]], transfers=[])],
    )


class LedgerAdapter(unittest.TestCase):
    def test_fresh_histories_and_command_only_input(self):
        source = b"""def step(s,opening,first,second):
    assert not s['accounts']
    assert first == second == [0]*7
    s['accounts'][opening]=[0]*4
    return s
"""
        with TemporaryDirectory() as tmp:
            cwd = Path(tmp)
            cmd = adapter.build(cwd, "python", source)
            records = {"one": fixture(), "two": fixture()}
            self.assertEqual(
                adapter.score_batch(cwd, cmd, records), {"one": "pass", "two": "pass"}
            )
            records["two"]["expected"][0]["state"][0][1] = 1
            self.assertEqual(
                adapter.score_batch(cwd, cmd, records), {"one": "pass", "two": "step 1"}
            )

    def test_no_missing_extra_or_wrongly_typed_evidence(self):
        good = "[[0,[[1,0,0,0,0]],[]]]"
        for output in [
            "",
            good + "\n" + good,
            "null",
            "[[true,[],[]]]",
            "[[8,[],[]]]",
            "invalid",
        ]:
            with (
                self.subTest(output=output),
                patch.object(adapter, "execute", return_value=output),
            ):
                with self.assertRaises(ValueError):
                    adapter.score_batch(None, None, {"a": fixture()})
        for output in ["[]", good.replace("1", "true")]:
            with patch.object(adapter, "execute", return_value=output):
                self.assertNotEqual(
                    adapter.score_batch(None, None, {"a": fixture()})["a"], "pass"
                )
        for records in [{}, {"a": dict(commands=[[1]], expected=[])}]:
            with self.assertRaises(ValueError):
                adapter.score_batch(None, None, records)

    def test_only_commands_are_sent(self):
        with patch.object(adapter, "execute", return_value="[]") as run:
            adapter.score_batch(None, None, {"secret": fixture()})
            self.assertEqual(json.loads(run.call_args.args[2]), [[1, [0] * 7, [0] * 7]])

    def test_linked_transfer_preserves_order(self):
        a = [1, 2, 3, 5, 3, 0, 0]
        b = [2, 2, 4, 9, 0, 0, 0]
        self.assertEqual(adapter.wire([[a, b]]), [[0, a, b]])
        self.assertEqual(
            adapter.decode([[7, [], []]])[0]["errors"],
            [[0, "LINKED_EVENT_FAILED"], [1, "EXCEEDS_CREDITS"]],
        )

    def test_unverified_build_cannot_proceed(self):
        with (
            TemporaryDirectory() as tmp,
            patch.object(adapter, "execute", return_value='{"status":"ok"}') as run,
        ):
            with self.assertRaisesRegex(ValueError, "incomplete verification"):
                adapter.build(Path(tmp), "axiom", b"")
            self.assertEqual(run.call_count, 1)
