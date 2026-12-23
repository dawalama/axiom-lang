"""Compare the compiled Dispatch scheduler with the independent reference."""

import json
from pathlib import Path
import subprocess

from scheduler_task import acyclic_cases, cases


def main():
    rows = [*cases(), *acyclic_cases()]
    requests = []
    for _, (size, states, edges, priorities), _ in rows:
        requests.append(" ".join(map(str, [size, *states, *priorities, *edges])))
    run = subprocess.run(
        ["bash", "examples/dispatch/run.sh", "--schedule", "--cases"],
        cwd=Path(__file__).resolve().parents[2],
        input="\n".join(requests) + "\n",
        stdout=subprocess.PIPE,
        text=True,
        check=True,
    )
    outputs = run.stdout.splitlines()
    if len(outputs) != len(rows):
        raise ValueError(f"Expected {len(rows)} responses, got {len(outputs)}")
    for (_, args, expected), line in zip(rows, outputs):
        if json.loads(line) != expected:
            raise ValueError(f"{args} expected {expected}, got {line}")
    print(f"Dispatch matches all {len(rows)} scheduler cases.")


if __name__ == "__main__":
    main()
