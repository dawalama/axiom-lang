#!/usr/bin/env python3
"""
Full-pipeline stateful regression mutant runner (WM1-WM6) for the
Stateful Workflow Orchestration benchmark (Axiom, Rust+serde, TypeScript).
"""

import argparse
import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "benchmarks"))
from baseline_mutants import run_baselines
from axiom_mutants import check_mutant, require_clean

AXIOM_FILE = ROOT / "benchmarks/workflow-eval/axiom/workflow_v8.ax"
AXIOMC = ROOT / "target/debug/axiomc"

MUTANTS = [
    {
        "id": "WM1_start_completed_job",
        "desc": "Allow start_job to transition Completed -> Running",
        "axiom": (
            "state == JobState::Retrying) and attempts <= max_retries",
            "state == JobState::Retrying or state == JobState::Completed) and attempts <= max_retries",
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
            "next_state: JobState::Failed, next_attempts: next_attempts",
            "next_state: JobState::Retrying, next_attempts: next_attempts",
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
            "    if (is_terminal(state)) {",
            "    if (state == JobState::Failed or state == JobState::Cancelled) {",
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
            "    let updated: Map[Str, U64] = map_insert(done_steps, step_id, finished_at);",
            '    let corrupted: Map[Str, U64] = map_insert(done_steps, "step_1", 0);\n'
            "    let updated: Map[Str, U64] = map_insert(corrupted, step_id, finished_at);",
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
            "    if (raw > 300000) {\n        return 300000;\n    }",
            "",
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
            "    if (state == JobState::Failed and is_admin) {",
            "    if (state == JobState::Failed) {",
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--axiom-only", action="store_true")
    args = parser.parse_args()
    require_clean(AXIOMC, AXIOM_FILE)
    if args.axiom_only:
        results = {m["id"]: check_mutant(AXIOMC, AXIOM_FILE, *m["axiom"]) for m in MUTANTS}
        print(json.dumps(results, indent=2))
        return
    results = run_baselines(AXIOM_FILE.parents[1], "workflow", MUTANTS)
    totals = {
        "axiom": {"static": 0, "unit": 0, "escaped": 0},
        "rust": {"static": 0, "unit": 0, "escaped": 0},
        "ts": {"static": 0, "unit": 0, "escaped": 0},
    }

    def baseline(unit):
        return {"static": False, "unit": unit, "escaped": not unit}

    for m in MUTANTS:
        caught = check_mutant(AXIOMC, AXIOM_FILE, *m["axiom"])
        ax = {"static": caught, "unit": False, "escaped": not caught}
        row = results[m["id"]]
        rs, ts = baseline(row["rust"]), baseline(row["ts"])
        for lang, r in [("axiom", ax), ("rust", rs), ("ts", ts)]:
            totals[lang]["static"] += int(r["static"])
            totals[lang]["unit"] += int(r["unit"])
            totals[lang]["escaped"] += int(r["escaped"])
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
