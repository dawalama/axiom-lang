#!/usr/bin/env python3
"""
Full-pipeline stateful regression mutant runner (WM1-WM6) for the
Stateful Workflow Orchestration benchmark (Axiom v0.6.1, Rust+serde, TypeScript).
"""

import json
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
AXIOM_FILE = ROOT / "benchmarks/workflow-eval/axiom/workflow_v8.ax"
RUST_DIR = ROOT / "benchmarks/workflow-eval/rust"
RUST_FILE = RUST_DIR / "src/lib.rs"
TS_DIR = ROOT / "benchmarks/workflow-eval/ts"
TS_FILE = TS_DIR / "workflow.ts"
AXIOMC = ROOT / "target/debug/axiomc"

MUTANTS = [
    {
        "id": "WM1_start_completed_job",
        "desc": "Allow start_job to transition Completed -> Running",
        "axiom": (
            '            JobState::Completed => { return Err("job is terminal"); },',
            '            JobState::Completed => { return Ok(JobState::Running); },',
        ),
        "rust": (
            '    if matches!(state, JobState::Pending | JobState::Retrying) && attempts <= max_retries {',
            '    if matches!(state, JobState::Pending | JobState::Retrying | JobState::Completed) && attempts <= max_retries {',
        ),
        "ts": (
            '  if (state !== "Pending" && state !== "Retrying") {',
            '  if (state !== "Pending" && state !== "Retrying" && state !== "Completed") {',
        ),
    },
    {
        "id": "WM2_infinite_retry_loop",
        "desc": "record_failure stays Retrying even when retry budget exhausted",
        "axiom": (
            "                    return Ok(FailTransition {\n"
            "                        next_state: JobState::Failed,\n"
            "                        next_attempts: next_attempts,\n"
            "                    });",
            "                    return Ok(FailTransition {\n"
            "                        next_state: JobState::Retrying,\n"
            "                        next_attempts: next_attempts,\n"
            "                    });",
        ),
        "rust": (
            "    let next_state = if next_attempts <= max_retries {\n"
            "        JobState::Retrying\n"
            "    } else {\n"
            "        JobState::Failed\n"
            "    };",
            "    let next_state = JobState::Retrying;",
        ),
        "ts": (
            '  const next_state: JobState =\n'
            '    next_attempts <= max_retries ? "Retrying" : "Failed";',
            '  const next_state: JobState = "Retrying";',
        ),
    },
    {
        "id": "WM3_cancel_completed_job",
        "desc": "cancel_job allows cancelling a Completed job",
        "axiom": (
            '        JobState::Completed => { return Err("cannot cancel terminal job"); },',
            '        JobState::Completed => { return Ok(JobState::Cancelled); },',
        ),
        "rust": (
            "    if is_terminal(state) {",
            "    if matches!(state, JobState::Failed | JobState::Cancelled) {",
        ),
        "ts": (
            "  if (is_terminal(state)) {",
            '  if (state === "Failed" || state === "Cancelled") {',
        ),
    },
    {
        "id": "WM4_step_map_frame_corruption",
        "desc": "complete_step corrupts existing step_1 timestamp while inserting step_id",
        "axiom": (
            "        let updated: Map[Str, U64] = map_insert(done_steps, step_id, finished_at);",
            '        let corrupted: Map[Str, U64] = map_insert(done_steps, "step_1", 0);\n'
            "        let updated: Map[Str, U64] = map_insert(corrupted, step_id, finished_at);",
        ),
        "rust": (
            "    let mut updated = done_steps.clone();\n"
            "    updated.insert(step_id.to_string(), finished_at);",
            "    let mut updated = done_steps.clone();\n"
            '    updated.insert("step_1".to_string(), 0);\n'
            "    updated.insert(step_id.to_string(), finished_at);",
        ),
        "ts": (
            "  const updated: Record<string, number> = { ...done_steps };\n"
            "  updated[step_id] = finished_at;",
            "  const updated: Record<string, number> = { ...done_steps };\n"
            '  updated["step_1"] = 0;\n'
            "  updated[step_id] = finished_at;",
        ),
    },
    {
        "id": "WM5_unbounded_backoff",
        "desc": "retry_backoff_ms drops the 300,000 ms cap",
        "axiom": (
            "    if (raw > 300000) {\n"
            "        return 300000;\n"
            "    } else {\n"
            "        return raw;\n"
            "    }",
            "    return raw;",
        ),
        "rust": (
            "    base_ms\n"
            "        .saturating_mul(attempt.saturating_add(1))\n"
            "        .min(MAX_BACKOFF_MS)",
            "    base_ms.saturating_mul(attempt.saturating_add(1))",
        ),
        "ts": (
            "  return Math.min(raw, MAX_BACKOFF_MS);",
            "  return raw;",
        ),
    },
    {
        "id": "WM6_non_admin_privilege_escalation",
        "desc": "admin_resume_job allows non-admin to resume a Failed job",
        "axiom": (
            "    if (not is_admin) {\n"
            '        return Err("admin required to resume failed job");\n'
            "    } else {",
            "    if (false) {\n"
            '        return Err("admin required to resume failed job");\n'
            "    } else {",
        ),
        "rust": (
            "    if state == JobState::Failed && is_admin {",
            "    if state == JobState::Failed {",
        ),
        "ts": (
            '  if (state === "Failed" && is_admin === true) {',
            '  if (state === "Failed") {',
        ),
    },
]


def run(cmd, cwd=ROOT):
    return subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)


def test_axiom(orig_text, old, new):
    assert old in orig_text, f"Axiom target not found: {old!r}"
    mutated = orig_text.replace(old, new, 1)
    try:
        AXIOM_FILE.write_text(mutated)
        res = run([str(AXIOMC), "check", str(AXIOM_FILE), "--profile=verified-release", "--format=json"])
        static_caught = res.returncode != 0
        return {"static": static_caught, "unit": False, "escaped": not static_caught}
    finally:
        AXIOM_FILE.write_text(orig_text)


def test_rust(orig_text, old, new):
    assert old in orig_text, f"Rust target not found: {old!r}"
    mutated = orig_text.replace(old, new, 1)
    try:
        RUST_FILE.write_text(mutated)
        chk = run(["cargo", "check", "--offline"], cwd=RUST_DIR)
        static_caught = chk.returncode != 0
        unit_caught = False
        if not static_caught:
            tst = run(["cargo", "test", "--offline"], cwd=RUST_DIR)
            unit_caught = tst.returncode != 0
        return {
            "static": static_caught,
            "unit": unit_caught,
            "escaped": not (static_caught or unit_caught),
        }
    finally:
        RUST_FILE.write_text(orig_text)


def test_ts(orig_text, old, new):
    assert old in orig_text, f"TS target not found: {old!r}"
    mutated = orig_text.replace(old, new, 1)
    try:
        TS_FILE.write_text(mutated)
        chk = run(
            [
                "tsc",
                "--strict",
                "--module",
                "commonjs",
                "--target",
                "es2020",
                "--esModuleInterop",
                "--outDir",
                str(TS_DIR / "dist"),
                str(TS_FILE),
            ]
        )
        static_caught = chk.returncode != 0
        unit_caught = False
        if not static_caught:
            tst = run(["node", str(TS_DIR / "unit_tests.js")])
            unit_caught = tst.returncode != 0
        return {
            "static": static_caught,
            "unit": unit_caught,
            "escaped": not (static_caught or unit_caught),
        }
    finally:
        TS_FILE.write_text(orig_text)
        run(
            [
                "tsc",
                "--strict",
                "--module",
                "commonjs",
                "--target",
                "es2020",
                "--esModuleInterop",
                "--outDir",
                str(TS_DIR / "dist"),
                str(TS_FILE),
            ]
        )


def main():
    ax_orig = AXIOM_FILE.read_text()
    rs_orig = RUST_FILE.read_text()
    ts_orig = TS_FILE.read_text()

    totals = {
        "axiom": {"static": 0, "unit": 0, "escaped": 0},
        "rust": {"static": 0, "unit": 0, "escaped": 0},
        "ts": {"static": 0, "unit": 0, "escaped": 0},
    }
    rows = []

    for m in MUTANTS:
        ax = test_axiom(ax_orig, *m["axiom"])
        rs = test_rust(rs_orig, *m["rust"])
        ts = test_ts(ts_orig, *m["ts"])
        for lang, r in [("axiom", ax), ("rust", rs), ("ts", ts)]:
            totals[lang]["static"] += int(r["static"])
            totals[lang]["unit"] += int(r["unit"])
            totals[lang]["escaped"] += int(r["escaped"])
        rows.append({"id": m["id"], "desc": m["desc"], "axiom": ax, "rust": rs, "ts": ts})
        print(
            f"{m['id']:35s} | "
            f"Axiom: {'STATIC' if ax['static'] else 'ESCAPED':7s} | "
            f"Rust: {'STATIC' if rs['static'] else ('UNIT' if rs['unit'] else 'ESCAPED'):7s} | "
            f"TS: {'STATIC' if ts['static'] else ('UNIT' if ts['unit'] else 'ESCAPED'):7s}"
        )

    print("\nSUMMARY (6 stateful mutants WM1-WM6):")
    print(json.dumps(totals, indent=2))


if __name__ == "__main__":
    main()
