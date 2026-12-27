# Axiom Flow

An AI suggestion says a 640-credit invoice is safe to pay with 98% confidence.
The workflow pauses. Its owner requires approval at 500 credits, regardless
of confidence. Inspect the decision, try a different amount, or change the
graph and run it again.

![Flow pauses a 640-credit request for approval. The active path is green and the skipped branch is dashed.](studio.png)

## Open the studio

From the repository root, with [Axiom's build prerequisites](../../README.md#try-it)
and Python 3.10 or later, run

```sh
bash examples/flow/run.sh
```

Open [127.0.0.1:8190](http://127.0.0.1:8190). The script builds the compiler,
verifies the rules and starts a local server. Use `--port 8191` to change the
port. Only the local SQLite outbox receives actions. Flow templates never send
money, contact customers, deploy code or call a model. Character Studio offers
separate, opt-in paid image generation.

- **Preview** runs the draft in memory until it stops or needs an operator.
- **Step** commits one event. **Run** continues to the next pause or terminal state.
  Select an event to see its decision, attempt count and remaining budget.
- **Approve** authorizes the waiting action and attempts it immediately.
  Its retries retain approval. A later action needs its own decision.
- **New run** copies the graph and inputs into a draft. Each run has its own
  budget. **Saved runs** reopens a snapshot. **Export JSON** includes inputs,
  policy, events and receipts.

For a visual project, open [Character Studio](http://127.0.0.1:8190/characters)
on the same server. Generate a character from a story, upload artwork or use the offline sample drawing.
[Its walkthrough](CHARACTERS.md) covers selective rebuilds,
versioned storyboard references and the [boundary between Axiom and host code](CHARACTERS.md#where-the-code-runs).

## Try three experiments

| Workflow | Change | Expected result |
| --- | --- | --- |
| [Invoice approval](workflows/invoice.json) | Compare 499 and 500 credits with the sample suggestion. Then try 1,201. | The first takes the fast path, the second waits and the third exceeds the budget. |
| [Support triage](workflows/support.json) | Keep the 10-credit cost. Compare a `proceed` suggestion at 84% and 85%. | Only 85% takes the fast path. A `review` suggestion always pauses an affordable action. |
| [Release promotion](workflows/release.json) | Set the cost to 60 and approve staging. Leave failures per action at one. | The first attempt fails without spending. The retry records staging. Production is refused with 40 credits left. The staging receipt remains. |

Failures per action simulates transient errors at the local connector.
Try stopping the server after a retry, restarting it and loading the run.
The default database is `target/flow/runs.db`. Use `--db /absolute/path/file.db`
outside the build directory to keep it across `cargo clean`.

## Replay a decision

After at least one step, choose **Replay** on a saved run. Flow starts an isolated
in-memory database, supplies the recorded inputs and replays each command
through the installed engine. It compares the events in order, then the final
snapshot and all receipts. A paused run can match up to its last saved step.
The temporary database and its receipts are discarded.

To check an exported record, save the contents of **Export JSON** as `run.json`
and run this from the repository root.

```sh
bash examples/flow/run.sh --replay < run.json
```

Only `matched` exits successfully. A mismatch reports the first differing
event or final field. An empty trace, incompatible Flow source or template
policy, or impossible command is invalid. The temporary run gets its own ID.
Replay checks consistency with supplied inputs and commands. It cannot authenticate
an approval or detect an internally consistent rewrite of the entire record.

## Give an agent a safe preview

Select **AI packet** to copy the decision request and policy. Supply your own
case context to a local model. Replace the packet with its answer and select
**Import suggestion** to save a run at step zero. The engine accepts exactly
three fields. The reason is display text. Confidence is an untrusted integer
from 0 through 100, with no guarantee of calibration.

```json
{"route":"review","confidence":72,"reason":"Two accounts match the invoice."}
```

For a programmatic preview, pipe one JSON object into the runner. The response
on stdout contains the decisions and simulated outbox. No saved run or approval
command is available through this interface.

```sh
echo '{"op":"preview","template":"invoice"}' | bash examples/flow/run.sh --json
```

After the build, use `python3 -B examples/flow/app.py --json` for repeated
requests. Optionally supply a full `input` object and a `nodes` array in the
format of the template. The host loads policy from its own template.

## Edit a workflow

**Edit graph** opens the draft's JSON. Keep one start first and one end last.
Each dependency in `after` must name an earlier node. The engine processes
2–32 nodes in order, including independent branches. Joins use all selected
branches and ignore inactive paths. Every node must lead to the end.

| Node | Behavior |
| --- | --- |
| `start` | Receives the run inputs. |
| `suggest` | Makes the supplied suggestion available for subsequent steps. |
| `route` | Selects `.fast` or `.manual` using the automatic approval conditions. Connect both outputs. |
| `note` | Adds a trace entry. A label like “Test report” does not execute a test suite. |
| `join` | Combines active dependencies at a named step. |
| `action` | Checks policy and attempts to record one local receipt. |
| `end` | Requires the full sequence of receipts before completion. |

Action IDs and order come from the trusted template. Even if a graph removes
a route, every action checks its own budget and approval. Without a suggestion
the engine requires operator review for affordable actions. To add a template,
copy a file under `workflows/`, set the owner policy, supply the initial inputs
and graph, and restart the server.

## What the checks cover

[The Axiom core](flow.ax) specifies branch selection, readiness, operator commands,
approval, charging and retry limits for one decision at a time.
[The host](engine.py) validates the graph and inputs, provides the current facts
and calls the compiled library through a [Rust adapter](bridge.rs).
It commits the event, snapshot and receipt together. A stale revision cannot
repeat a command. A unique key protects each local action within one run.
A run pins its template and Axiom source digest. A different core requires a new run.

This is a single-user demonstration. Anyone with local studio access can act
as the operator. The proofs assume accurate host inputs. They do not establish
operator identity, whole-graph correctness, database durability or exactly-once
delivery to external services. Keep real credentials and sensitive data out
of the examples.

```sh
bash examples/flow/run.sh test
```

The suite checks contracts without relying on helper implementations, runs
Axiom tests and mutation checks, then exercises [policy and history tests](test_flow.py)
against the built library. The history tests include cancellation, stale
approvals, rollback and restart. The mutation generator has no sites for
`observe`, so the graph tests also exercise joins and skipped branches.
