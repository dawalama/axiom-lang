"""Check a maximum by proving that it occurs and dominates every input."""

import json
import subprocess
import tempfile
import unittest
from pathlib import Path

from grade import AX, STRICT, strict_success
from index_probe import _ast, _require_copy, index_probe

PEAK = """// Peak reading — either index is valid when two readings tie.
struct Peak { index: U64, value: U64 }

pub fn calculate(events: List[U64]) -> Peak
    ensures (list_len(events) != 0 or (result.index == 0 and result.value == 0))
    ensures (list_len(events) == 0 or result.index < list_len(events))
    ensures (list_len(events) == 0 or result.value == unwrap_some(list_get(events, result.index)))
{
    let n = list_len(events);
    let i: U64 = 0;
    let best = Peak { index: 0, value: 0 };
    while (i < n)
        invariant (i <= n)
        invariant (i != 0 or (best.index == 0 and best.value == 0))
        invariant (i == 0 or best.index < i)
        invariant (i == 0 or best.value == unwrap_some(list_get(events, best.index)))
        decreases (n - i)
    {
        let x = unwrap_some(list_get(events, i));
        if (x >= best.value) { best = Peak { index: i, value: x }; }
        i = i + 1;
    }
    return best;
}
"""
POST = (
    "probe >= list_len(events) or result.value >= unwrap_some(list_get(events, probe))"
)
INV = "probe >= i or best.value >= unwrap_some(list_get(events, probe))"


def generate(source):
    return index_probe(source, "calculate", ensures=POST, invariant=INV)


class ProbeTests(unittest.TestCase):
    def report(self, *args, code=0):
        p = subprocess.run(
            [AX, *args, "--format=json"], text=True, capture_output=True, timeout=60
        )
        self.assertEqual(p.returncode, code, p.stderr + p.stdout)
        return json.loads(p.stdout)

    def check_program(self, path, base, expected=None):
        diff = self.report("diff", base, path)
        self.assertTrue(diff["comparison_complete"])
        self.assertFalse(diff["spec_approval_required"])
        code = int(expected is not None)
        for args in (("check", path, STRICT), ("audit", "--contracts", path)):
            report = self.report(*args, code=code)
            if expected is None:
                self.assertTrue(strict_success(report), report)
            else:
                self.assertEqual(report["verification"]["unknown"], 0)
                self.assertTrue(
                    any(
                        d["id"] == "AX-PROOF-001"
                        and expected in d["expected_predicate"]
                        for d in report["diagnostics"]
                    )
                )
        audit = self.report("audit", "--mutations", path, STRICT, code=code)
        if not code:
            self.assertEqual(audit["mutants_inconclusive"], 0)
            self.assertEqual(audit["mutants_skipped"], 0)
            # Choosing the first equal maximum instead of the last is allowed.
            for mutant in audit["surviving_mutants"]:
                self.assertIn("x >= best.value", mutant["mutation"])

    def test_maximum(self):
        with tempfile.TemporaryDirectory() as folder:
            base = Path(folder) / "peak.ax"
            proof = Path(folder) / "proof.ax"
            bad = Path(folder) / "bad.ax"
            base.write_text(PEAK)
            self.check_program(base, base)
            proof.write_text(generate(PEAK))
            self.check_program(proof, base)
            for value, expected in (
                ("unwrap_some(list_get(events, 0))", "probe"),
                ("18446744073709551615", "result.value =="),
            ):
                with self.subTest(value=value):
                    late = (
                        "if (n >= 100) { return Peak { index: 0, value: "
                        + value
                        + " }; }"
                    )
                    bad.write_text(
                        generate(PEAK.replace("return best;", late + " return best;"))
                    )
                    self.check_program(bad, proof, expected)

    def test_copy_cannot_compute_a_different_answer_for_each_probe(self):
        real, copy = _ast(generate(PEAK).encode())["items"][1:]
        _require_copy(real, copy)
        # Both functions can satisfy their own postconditions while computing
        # different answers. The extra branch chooses the queried reading.
        changed = generate(PEAK)
        head, tail = changed.rsplit("return best;", 1)
        changed = (
            head
            + "if (probe < n) { return Peak { index: probe, value: unwrap_some(list_get(events, probe)) }; } return best;"
            + tail
        )
        with tempfile.TemporaryDirectory() as folder:
            proof = Path(folder) / "proof.ax"
            altered = Path(folder) / "altered.ax"
            proof.write_text(generate(PEAK))
            altered.write_text(changed)
            self.check_program(altered, proof)
        modified = _ast(changed.encode())["items"][-1]
        with self.assertRaisesRegex(ValueError, "changed the implementation"):
            _require_copy(real, modified)

    def test_missing_or_ambiguous_obligations(self):
        for src in (
            PEAK.replace("events", "probe"),
            PEAK.replace("calculate", "probe_calculate"),
            PEAK.replace("    ensures", "    requires (true)\n    ensures", 1),
        ):
            with self.assertRaises(ValueError):
                generate(src)
        for post, inv in (("true", INV), (POST, "true"), ("probe == 0", "")):
            with self.assertRaises(ValueError):
                index_probe(PEAK, "calculate", ensures=post, invariant=inv)
