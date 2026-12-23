# Dispatch

[Try the worker race](https://dawalama.github.io/axiom-lang/dispatch.html#dispatch) · [Inspect a run](https://dawalama.github.io/axiom-lang/dispatch.html#trace)

Two workers compete for one job. The first worker times out and sends a late success after another assignment. Which result counts?

[The Axiom policy](job.ax) lets a worker claim an idle job with ticket zero. Each successful claim issues the next attempt number as a ticket. Completion and timeout both require the current worker **and** ticket. Even if the same worker wins again, a reply from its first attempt cannot finish the second. Completion is final. Three timeouts exhaust the job.

## Which part needs two workers?

`step` accepts any nonzero worker ID. Zero means unclaimed. The host decides which IDs belong to real workers. The retry policy allows three attempts regardless of the worker count.

`deliver` restricts the browser demo to IDs 1 and 2. Run `target/debug/axiomc audit --contracts examples/dispatch/job.ax` to prove that the guarantee from `step` keeps every resulting owner inside the demo’s set. The `sparse_workers` test uses IDs 42 and 7 to check that a matching ticket alone cannot finish a job.

## Run it

From the repository root with Rust, Cargo and Z3 installed, run

```sh
cargo build --locked -p axiom-cli
bash examples/dispatch/run.sh --trace > job.trace
```

The [Rust host](dispatch.rs) runs two threads and serializes messages through a single mailbox. Either worker can win. The host sends a timeout, transfers ownership, stops the mailbox, and rebuilds it by replaying its in-memory log. It checks that the late reply leaves the second lease intact and that the second worker can finish.

Open [the inspector](https://dawalama.github.io/axiom-lang/dispatch.html#trace) or open `docs/dispatch.html` locally and choose **Inspect a local run**. Each row after the `dispatch-v1` header contains the event, worker, ticket, resulting owner, attempt and completion flag. Worker 1 is A and 2 is B. Owner 0 means idle. The inspector checks the recorded outcomes before displaying the run. Its alternate message controls explore a different decision without rewriting history.

## What the checks cover

- The compiler verifies the postconditions of `deliver` under its input requirements. The job test exercises a stale ticket from the same worker.
- The Rust reference model represents waiting, running, finished and exhausted jobs separately. A breadth-first search visits 13 reachable states. Each has 24 possible messages across three events, two workers and four tickets. A disagreement prints a shortest message sequence to reproduce it.
- CI compares the generated table with the one used by the browser. To refresh it after reviewing an intentional policy change, run

```sh
bash examples/dispatch/run.sh --graph > /tmp/dispatch-states.js &&
  cp /tmp/dispatch-states.js docs/dispatch-states.js
```

The model assumes one serialized stream per job and trusted worker identities. The host simulates timeouts. The example has no durable log, authentication or guarantee that external work executes only once. Traces contain application events and snapshots. They are separate from the aggregated metrics that `axiomc viz --metrics` reads.

## Choose the next job

[The scheduler](schedule.ax) chooses work before a worker claims it. Run a simulated photo workflow with and without a failed thumbnail.

```sh
bash examples/dispatch/run.sh --schedule
bash examples/dispatch/run.sh --schedule --fail
bash examples/dispatch/run.sh --schedule --recover
```

Reading the photo unlocks two jobs. Making the thumbnail has higher priority than extracting colors. Publication needs both. If the thumbnail fails, color extraction still runs and publication stays blocked. With `--recover`, the thumbnail is cancelled. Once the other work finishes the host requests a retry. Only a successful retry releases publication. The Rust driver simulates these outcomes without reading image files.

For `schedule(n, states, edges, priorities)`, supply one to five jobs numbered from zero. The caller supplies one state and priority per job, with priorities from 0 to 9. Supply up to 25 pairs of valid IDs in a flat edge list. The pair `[a, b]` means job a needs job b. The caller is responsible for ID and element ranges.

| Code | Meaning |
| --- | --- |
| 0 | Pending on input, waiting on output |
| 1 | Succeeded |
| 2 | Failed |
| 3 | Blocked by a failure or cancellation anywhere upstream |
| 4 | Ready |
| 5 | Cancelled |
| 6 | Retry requested on input, classified like a pending job |

A cycle returns an empty list. Otherwise the output contains each job’s status followed by the highest-priority ready job ID, or `n` when none is ready. When priorities tie, retries come first, then the smallest ID. Each call reads a fresh snapshot. The host decides when to replace a failed or cancelled state with a retry request.

Run `target/debug/axiomc audit --mutations --swap-args examples/dispatch/schedule.ax --limit=1000` to check whether the scheduler catches a caller reversing two arguments. For example, states and priorities have the same list type. The scheduler checks that a job that is not ready leaves the choice unchanged and that the winner’s priority is at least that of each ready challenger at the point of selection.

The contracts check individual dependency updates, how a known parent affects the failure and waiting flags, and which of two jobs wins a priority tie. Given a job’s transitive prerequisites, classification reports a cycle exactly when the set contains the job itself. The proof does not establish that the traversal builds the complete set. The [independent reference](../../benchmarks/agent-build-eval/scheduler_task.py) checks the complete scheduling result on finite cases. Run `python3 -B benchmarks/agent-build-eval/check_scheduler.py` from the repository root to compare them.
