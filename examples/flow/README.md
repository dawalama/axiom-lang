# Workflow examples

To build a workflow with your own CSV, open [Axiom Flow](../../flow/README.md).

An AI suggestion says a 640-credit invoice is safe to pay with 98% confidence.
The workflow pauses. Its owner requires approval at 500 credits, regardless
of confidence. Inspect the decision, try a different amount, or change the
graph and run it again.

![Flow pauses a 640-credit request for approval. The active path is green and the skipped branch is dashed.](studio.png)

## Follow a worker crash

Choose **Crash recovery** to inspect a solar bulletin that reaches its
destination just before the worker loses its connection. Step through the
replacement attempt and the late reply, then compare the installed rule with
a proposed edit the compiler rejects. The [durable workflow guide](../../flow/README.md)
shows how to run your own graph, pause for approval and attach workers.

## Open the studio

From the repository root, with [Axiom's build prerequisites](../../README.md#try-it)
and Python 3.10 or later, run

```sh
bash examples/flow/run.sh
```

Open [127.0.0.1:8190](http://127.0.0.1:8190). The script builds the compiler,
verifies the rules and starts a local server. Use `--port 8191` to change the
port. Only the local SQLite outbox receives actions. Flow templates never send
money, contact customers, deploy code or call a model.

- **Preview** runs the draft in memory until it stops or needs an operator.
- **Step** commits one event. **Run** continues to the next pause or terminal state.
  Select an event to see its decision, attempt count and remaining budget.
- **Approve** authorizes the waiting action and attempts it immediately.
  Its retries retain approval. A later action needs its own decision.
- **New run** copies the graph and inputs into a draft. Each run has its own
  budget. **Saved runs** reopens a snapshot. **Export JSON** includes inputs,
  policy, events and receipts.

## Test a refund rule

Open the [order lab](http://127.0.0.1:8190/orders). A customer has received
$70 of a $100 payment. Try refunding the remaining $30 and replaying the same
request. Then choose **Greater than or equal**. The proposed rule blocks
overpayment but also denies the final $30. The compiler shows a counterexample
to the requirement that every valid request succeeds.

The [order model](../orders/order.ax) calls a separate [refund function](../orders/ledger.ax).
The order runs the verified build. The browser sends events and a choice of
two fixed guards to the local compiler. No edited code runs. **Start empty**
lets you try shipping before payment or cancelling a reservation. Closing
the page discards this simulation.

## Catch a leaked approval

Open the [verification lab](http://127.0.0.1:8190/verify). You approve staging.
Its first attempt fails. Should the retry need another approval? What about
production? Both actions cost 40 credits, exactly the review threshold.

![Verification lab showing the approval rule and the staging and production trace](verification.png)

1. **Check rule** keeps the approval for the retry and clears it when staging
   succeeds. Production waits for a separate approval with 60 of 100 credits left.
2. **Introduce bug** lets approval survive completion. Axiom rejects the change
   with `AX-PROOF-001`. In the default scenario the flag leaks at event 7.
   Replay finds the first different event at 8, when production attempts work
   instead of waiting. Its retry succeeds, leaving 20 credits.
3. **Weaken rule too** edits the contract to allow the leak. The function now
   passes its own check. `axiomc diff` flags the change with `AX-COMPAT-005`,
   and the independent [promotion contract](release.ax) fails.
4. **Restore & replay** checks the original rule and confirms that the trace
   matches. Try rejecting staging or cancelling a retry to see which steps
   the workflow can still reach.

Each check runs the local compiler on a fixed source variant in a temporary
directory. The solver supplies a single failing transition. The lab simulates
its approval flag on matching steps in an isolated release run. It never
installs the faulty code or writes receipts to your saved runs.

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

## Which edits preserve approval?

[The approval transfer model](edit.ax) checks a proposed retry against the
run and revision the reviewer saw. Stale revisions, a different run or a
mismatched receipt history block the edit. Moving the action leaves its grant
intact if its ID, destination, amount and policy remain identical. Changing
any of these terms requires review, even for a small amount.

The model assumes stable IDs, an accurate receipt comparison and a host
that commits against the checked revision. It is a standalone proof.
**Compare edit** keeps visited nodes fixed and never migrates a live grant.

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

## Compare a proposed edit

Start **Release promotion** at 40 credits and run until staging waits. Choose
**Compare edit**, then **Try adding a note** and **Compare**. The added summary
leaves the action decisions unchanged. Now change the label on the staging node
and compare again. Flow points to the first event that already used that node.

Flow keeps every visited node fixed, including skipped nodes and pending retries.
It replays the saved commands against both graphs in memory, then simulates
granting each future approval. It compares attempts, approval state, spending,
final status and ordered receipts. A compatible result covers these inputs and
this sequence of decisions. It does not change the saved run or prove that all
paths agree.

Agents can check the same scenario from an exported run and a proposed node
array. With `jq` installed, run

```sh
jq -n --slurpfile run run.json --slurpfile nodes nodes.json \
  '{run: $run[0], nodes: $nodes[0]}' | bash examples/flow/run.sh --compare
```

Only `compatible` exits successfully. A `changed` result identifies a difference
in history, decisions or outcome. An `invalid` result means the graph or saved
record failed validation.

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
approval, charging, retry limits and how the scheduler advances after each step.
[The promotion proof](release.ax) combines a retry, a successful completion
and the next authorization. It checks the next decision for every allowed
amount, balance, suggestion and policy under that sequence.

The same file models approval ownership across any finite sequence of allowed
steps. `initial` starts without approval. `follow` uses the compiled rules for
operator commands and scheduling to prove that an active grant still belongs
to the node being retried. The model assumes a fixed graph and tracks the
last approved index independently of the scheduler. It does not establish
identity across graph edits or prove that the host supplies accurate events.
[The host](engine.py) validates the graph and inputs, provides the current facts
and calls the compiled library through a [Rust adapter](bridge.rs).
Before each action and completion, the host checks receipt IDs, amounts and
labels in policy order. Axiom checks the required count and dependencies.
The host commits the event, snapshot and receipt together. A stale revision cannot
repeat a command. A unique key protects each local action within one run.
A run pins its template and Axiom source digest. Flow accepts a
previous digest only for an explicitly supported upgrade after an isolated
replay matches the saved run. Other changes require a new run.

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

## Other examples

[Character Studio](http://127.0.0.1:8190/characters) shares the local server.
Its [guide](CHARACTERS.md) covers saved artwork, revision checks and opt-in
paid image generation.
