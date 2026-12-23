"""Compare the compiled Dispatch scheduler with the independent reference."""

import json
from pathlib import Path
import subprocess

from scheduler_task import acyclic_cases, cases, recovery_cases

ROOT = Path(__file__).resolve().parents[2]


def main():
    # The order demo shows paid, cancelled and retry snapshots of the same graph.
    page = (ROOT / "docs/index.html").read_text()
    plans = json.loads(page.split("const plans = ")[1].split(";")[0])
    inputs = [[payment, 1, 0] for payment in (1, 5, 6)]
    if len(plans) != len(inputs):
        raise ValueError("Missing order snapshot")
    demo = [("demo", (3, states, [2, 1, 1, 0], [1, 2, 9]), plan)
            for states, plan in zip(inputs, plans)]
    report = (ROOT / "docs/benchmarks.html").read_text()
    rows = demo
    for suite, expected_size in [(cases, 28953), (acyclic_cases, 43983), (recovery_cases, 296397)]:
        start = len(rows)
        rows.extend(suite())
        count = len(rows) - start
        if count != expected_size or report.count(f">{count:,} / {count:,}</td>") != 1:
            raise ValueError(f"Review {suite.__name__} coverage and published totals ({count})")
    requests = []
    for _, (size, states, edges, priorities), _ in rows:
        requests.append(" ".join(map(str, [size, *states, *priorities, *edges])))
    run = subprocess.run(
        ["bash", "examples/dispatch/run.sh", "--schedule", "--cases"],
        cwd=ROOT,
        input="\n".join(requests) + "\n",
        stdout=subprocess.PIPE,
        text=True,
        check=True,
    )
    outputs = run.stdout.splitlines()
    if len(outputs) != len(rows):
        raise ValueError(f"Expected {len(rows)} responses, got {len(outputs)}")
    for (_, args, expected), line in zip(rows, outputs):
        if json.dumps(json.loads(line)) != json.dumps(expected):
            raise ValueError(f"{args} expected {expected}, got {line}")
    print(f"Dispatch matches all {len(rows)} scheduler cases.")


if __name__ == "__main__":
    main()
