# Dispatch

[Try the worker race](https://dawalama.github.io/axiom-lang/index.html#dispatch) · [Inspect a run](https://dawalama.github.io/axiom-lang/index.html#trace)

Two workers compete for one job. The first worker times out and sends a late success after another assignment. Which result counts?

[The Axiom policy](job.ax) lets a worker claim an idle job with ticket zero. Each successful claim issues the next attempt number as a ticket. Completion and timeout both require the current worker **and** ticket. Even if the same worker wins again, a reply from its first attempt cannot finish the second. Completion is final. Three timeouts exhaust the job.

## Run it

From the repository root with Rust, Cargo and Z3 installed, run

```sh
cargo build --locked -p axiom-cli
bash examples/dispatch/run.sh --trace > job.trace
```

The [Rust host](dispatch.rs) runs two threads and serializes messages through a single mailbox. Either worker can win. The host sends a timeout, transfers ownership, stops the mailbox, and rebuilds it by replaying its in-memory log. It checks that the late reply leaves the second lease intact and that the second worker can finish.

Open [the inspector](https://dawalama.github.io/axiom-lang/index.html#trace) or open `docs/index.html` locally and choose **Inspect a local run**. Each row after the `dispatch-v1` header contains the event, worker, ticket, resulting owner, attempt and completion flag. Worker 1 is A and 2 is B. Owner 0 means idle. The inspector checks the recorded outcomes before displaying the run. Its alternate message controls explore a different decision without rewriting history.

## What the checks cover

- The compiler verifies the postconditions of `deliver` under its input requirements. The job test exercises a stale ticket from the same worker.
- The Rust reference model represents waiting, running, finished and exhausted jobs separately. A breadth-first search visits 13 reachable states. Each has 24 possible messages across three events, two workers and four tickets. A disagreement prints a shortest message sequence to reproduce it.
- CI compares the generated table with the one used by the browser. To refresh it after reviewing an intentional policy change, run

```sh
bash examples/dispatch/run.sh --graph > /tmp/dispatch-states.js &&
  cp /tmp/dispatch-states.js docs/dispatch-states.js
```

The model assumes one serialized stream per job and trusted worker identities. The host simulates timeouts. The example has no durable log, authentication or guarantee that external work executes only once. Traces contain application events and snapshots. They are separate from the aggregated metrics that `axiomc viz --metrics` reads.
