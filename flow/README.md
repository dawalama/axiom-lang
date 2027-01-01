# Axiom Flow

Build and run a workflow on your own data. The **Open invoices** example
filters a CSV, calculates totals by client and region, and combines both
tables into a report. You decide whether to export it.

![The Flow editor shows two summaries feeding one report, with approval required for export.](workspace.png)

## Try it locally

From the repository root with Python 3.10+, Cargo and Z3, run

```sh
bash flow/run.sh
```

Open [the workspace](http://127.0.0.1:8192/). The first build compiles the
Axiom planner and checks its contracts.

1. Select **Run workflow**. Inspect the report at **Approval**. Northwind
   has two open invoices totaling 1500.50.
2. Leave the page, then reopen the run under **Runs**. **Approve** enables
   **Download HTML report**. **Deny** skips export.
3. Choose **Edit workflow**. Select **CSV input** and paste or upload a
   dataset. Select a filter or summary to change the column names. A new
   run keeps its own input and workflow version. Earlier runs keep theirs.
4. To build your own workflow, select **New** and add **CSV input**.
   Select an existing step before adding a branch. Change connections
   under **Step settings**. A report can include several tables. Connect
   **Approval** to the report and **Export report** to the approval.

**Save** stores a valid workflow. **Run workflow** saves and starts it.
**Resume** processes available work, including retries whose delay has
elapsed. The local worker runs one activity at a time. Closing the server
pauses work. Restart with the same database to continue.

The browser supports six local step types. All CSV inputs in a workflow read
one UTF-8 dataset of up to 100 KB, 32 columns and 1,000 data rows. The
workspace is for one trusted operator. Approval controls the export step.
Anyone with access to the workspace can view the underlying data.

Flow stores definitions, inputs and results in `target/flow/workspace.db`.
Use `bash flow/run.sh --db /path/to/workspace.db` to keep data outside
the build directory. The CLI below uses a separate database by default.

## Check units before calculating totals

Open **Workflows → USD invoices** and select **CSV input**. Change the
second data row from `Paid,USD` to `Paid,cents`. Flow flags row 2 and blocks
both summaries, even though the filter excludes paid invoices. Restore
`USD` and open either summary. **Total [USD]** carries the unit through
approval and export. **Count** counts rows.

To apply this check to your own CSV, select **Add unit check**, choose
the value column and its companion unit column, then enter the exact
label you expect. Axiom finds the first mismatch among the labels the
CSV reader supplies. A missing column, blank label or mismatch stops a
new run before it claims an event ID. Flow cannot detect a mislabeled
value or infer a unit from a number. It performs no conversion.

A **Number** filter remembers the unit in effect when you enter its
value. If you change, add or remove that unit upstream, re-enter the
threshold in the new unit before running. For example, a minimum of
`600` USD becomes `60000` cents. This also applies to filters on totals.

## Explore a table before running

Select **Filter rows** in **Open invoices**. Keep the existing Status
condition, select **Add condition**, then choose **Amount**, **At least**
and enter `600`. **All conditions** keeps three of the seven rows.
**Any condition** keeps five. The preview uses the current input table
and shows eight rows per page. Use **Previous** and **Next** to browse
the results. Editing a condition or measure returns to the first page.
Previewing never saves, requests approval or delivers files.

- Combine up to eight conditions. Text comparisons match case by default.
  Select a column and check the **Text**, **Number** or **Date** selector
  in the condition. Flow suggests a type from the nonblank cells. Mixed
  values and integer codes with leading zeros default to Text. Override
  the suggestion before entering a value. Changing type clears the value.
- Text keeps `001` distinct from `1`. Number treats them as equal. The
  comparison type stays with the condition across incoming files. A bad
  number or date reports the input row and column. Number and Date skip
  blanks even for **Does not equal**. Use **Is empty** to find blanks.
- For dates such as `2026-10-22`, choose **Before**, **On or before**,
  **After** or **On or after**. Use `YYYY-MM-DD` for both the cutoff and
  column values. Blank dates do not match. If a date is invalid, Flow
  identifies the input row and column. Row numbers exclude the header.
- Select **Group rows** to group by up to three columns. Count rows alone
  or add Total, Average, Minimum and Maximum for one numeric column.
  Values and results support 29 integer digits and 10 fractional digits.
  Totals outside that range stop the step. Average rounds to two decimal
  places with ties to even. Equal extrema
  use the first matching row. Sort by group name or any selected measure.

## Compare an edit before saving

1. Open **Workflows → Open invoices** and select **Save**.
2. Change the **Filter rows** condition from `Open` to `Paid`.
3. Select the **clients** summary and choose **Compare with saved**.
   Cobalt changes from 820.00 to 305.00. One client enters the summary
   and three leave it.

**Saved CSV** evaluates both versions on the saved file. **Past runs**
evaluates the draft on each run’s original CSV and compares it with
the recorded summary. Expand a run to see the differences. Counts cover
up to ten runs per page, newest first. A run with missing output,
incompatible history or an invalid draft for that input appears as
**Unavailable**. A difference can also reflect changes to Flow since the run.

The comparison checks every group in
the selected summary and shows up to eight affected groups. It reports
changes to values, units, columns and ordering. Grouping columns and
their units must match so Flow can pair groups safely. The comparison
does not save edits, start runs, request approval or export files.
Matching output on one dataset cannot establish equivalence on other inputs.

## Check past approvals

In a saved workflow, select **Approval → Check past approvals**. Expand a
run to see how the draft would change the report or its export settings.
For example, switching an export from download to the reports folder
changes what an approval would authorize even when the totals match.

Flow uses the original CSV and compares the report with the one recorded
for that approval step. It checks the title, source, sections, column names,
units, rows and export destinations. Each changed section shows its first
differing cell when the columns match. Denied runs and runs without a
decision count separately. Incomplete evidence or an input the draft
cannot process appears as **Unavailable**.

This check never grants approval or writes an export. A new run still
requires a new decision, even if all recorded examples match.

### Reproduce a group difference

Expand a changed approval and select **Reduce example**. Flow looks for a
summary with the same grouping keys, checks the original result against
the recorded report and tries up to 32 smaller inputs. It keeps a change
only when the same group has the same approved and draft results, including
units. Other groups can change. The result may still contain unnecessary rows.

**Download replay case** saves both table paths and the retained CSV rows.
Treat the file as sensitive. After building Flow, run the command shown in
the editor from the repository root with the path to the downloaded file.

```sh
python3 flow/reduce_case.py flow-clients.json
```

Exit code zero means the difference reproduced. The example cannot tell
you which output is intended. Replay uses an in-memory workspace and
evaluates only table steps.

## Trace a missing column

In **Open invoices**, change the CSV header `Client` to `Customer`.
The `clients` group turns red. The report, approval and export have amber
borders because they depend on that group. The region totals still have
all their inputs.

Select a blocked step and choose **Fix clients**. Pick `Customer` as the
grouping column or use **Inspect columns** to return to the CSV and restore
the header. The warnings clear as you edit.

Flow checks column names before starting a run. You can save a configured
template and supply a matching CSV later. A file rejected for missing
columns creates no run and leaves its event ID available for a corrected
submission. Cell values are checked when previewing or running a step.

## Run a saved workflow on incoming files

Select **Save**, then **Run with CSV**. Choose a file and enter a stable
event ID such as `invoices-2026-12-28`. The new run uses the file while the
saved workflow keeps its original dataset. Find the event under **Runs**.

For local automation, expand **Trigger from a local script** in the dialog.
The command includes the workflow ID and saved version. Run it from the
repository root with the same database as the workspace. The script runs
available steps locally and prints a JSON receipt with the run ID, status,
duplicate flag and pending approvals. It can run while the browser is closed.

- Repeating an event ID with the same CSV opens the original run, even if
  the workflow has changed. Use **Resume** to continue interrupted work.
- Reusing that ID with different CSV text fails. Use a fresh ID for a new batch.
- A new event requires the current saved version. Refresh the command after
  editing the workflow.

Event IDs belong to one workflow in one database. SQLite records each ID
and run together. External workers still need their own delivery safeguards.

## Deliver an approved report to another process

Select **Export report** and enable **Send JSON to the reports folder**.
Run the workflow. The approval panel shows the destination before you
decide. Approval writes the reviewed tables as JSON and keeps the HTML
download available. Denial skips both. The receipt shows the file path,
delivery key and SHA-256 digest.

A local process can watch `target/flow/workspace.db.reports/` for
`<run-id>-<step-id>.json`. With a custom database the folder is
`<database-path>.reports`. Read completed JSON files in place. Ignore
hidden temporary files and deduplicate processing by filename.

Flow uses a hard link to publish a complete file without replacing an
existing one. Use a trusted local filesystem that supports hard links.
If a worker disappears after writing, reopen the run and choose **Resume**
once the lease expires. A replacement confirms identical bytes. A conflict
leaves the original untouched and consumes an attempt. Inspect the file
before retrying. Moving or deleting a report removes its duplicate protection.
Cancelling a run cannot retract a delivered file.

## Inspect a run

Select an event under **Run history** to see the state after that event.
Use **Previous** and **Next** to follow the same run through time.
Select a blocked step to trace its inputs. **Return to run** reloads the
current state. Inspecting history never runs activities or issues approvals.

## Inspect a worker crash

A worker publishes a solar bulletin. The destination saves it, but the worker
loses its connection before it can acknowledge delivery. Ten seconds later,
a second worker can claim the job. What happens if both reply?

Open **Crash recovery** from [Flow](../examples/flow/README.md), or build a standalone
inspector from the repository root with Python 3.10+, Cargo and Z3.

```sh
bash flow/build.sh
cd flow
python3 -B flowctl.py sample --offline > ../target/flow/bulletin.html
```

Open `target/flow/bulletin.html` in a browser. Step back from the rejected
reply to see the lease change hands. Step forward to inspect the accepted
receipt. Expand **Two attempts, one delivery** to inspect a real compiler
diagnostic from a separate, deliberately faulty edit.

## Run a workflow

The CLI accepts graphs in JSON. Each invocation opens the same SQLite database
under `target/flow` and replays the run before accepting a command. For storage
outside the build directory, put `--db /path/to/runs.db` before the command on
every invocation. The examples below run from `flow`.

```sh
id=$(python3 -B flowctl.py start bulletin.json '{"classType":"X2.1"}')
python3 -B flowctl.py work "$id"
python3 -B flowctl.py signal "$id" review '"approve"'
sleep 5
python3 -B flowctl.py work "$id"
python3 -B flowctl.py view "$id" > ../target/flow/run.html
```

The first worker classifies the flare and drafts the bulletin. A class
containing an uppercase C takes the routine route. Other classes wait for
`approve` or `deny`. Approval starts a five-second delay. Denial records
the decision and skips publication. The archive collects the active results.

`work` drains available built-in activities and exits. Call it again after a
timer, signal or retry. A clock advance alone never launches a worker.
`show` returns the state and history as JSON. `cancel` closes a run to further
results. It cannot undo an effect already performed by a worker.

## Write a graph and attach a worker

List nodes in dependency order. Each node has a unique `id` and an `activity`.
Use lowercase letters, digits and underscores, starting with a letter. A graph
holds up to 100 nodes. The run input, node IDs, activities and edges stay fixed.

| Field | Meaning |
| --- | --- |
| `after` | Earlier node IDs. Wait for all of them to finish or skip. If all skipped, skip this node. |
| `when` | A pair such as `["review","approve"]`. Run only when that dependency completed with the specified JSON value. |
| `delay` | Seconds after dependencies resolve before work or a signal becomes eligible. Default 0. |
| `choices` | Allowed JSON values for a node with activity `signal`. |
| `lease` | Seconds before another worker can claim the activity. Default 30. |
| `attempts` | Maximum claims including the first. Default 3. |
| `backoff` | Seconds to wait after a reported failure. Default 1. |

For example, save this as `readings.json` and register your own `summarize`
worker by polling for that name.

```json
[
  {"id":"draft","activity":"summarize","lease":90},
  {"id":"archive","activity":"archive","after":["draft"]}
]
```

```sh
id=$(python3 -B flowctl.py start readings.json '{"readings":[12,18,15]}')
python3 -B flowctl.py claim "$id" --activity summarize
python3 -B flowctl.py complete "$id" draft 1 '{"mean":15}'
python3 -B flowctl.py work "$id"
```

The first claim returns ticket 1. A real worker reads the returned `node`,
`ticket`, `deadline`, initial `data` and completed parent `inputs`. Use that
ticket for `complete` or `fail`. Send the stable `key` to destinations that
support idempotent requests. A null claim means no work was assigned. Inspect
`show` to distinguish a timer, pending signal, busy worker or terminal run.
Workers can claim independent nodes from separate processes. SQLite serializes
history writes. Worker code runs outside the transaction.

## Change a running workflow

In **Crash recovery**, use the four buttons under **Redirect publish**. They
show the same proposed change at different points in the recorded run. Flow
asks the compiled Axiom policy about each event when it builds the sample.
The inspector lets you examine the results without changing the run.

To try an actual edit, start a new run. Review the preview file before applying
it. The destination and payload are JSON metadata for workers. The local
receiver stores them with the receipt and makes no network request.

```sh
id=$(python3 -B flowctl.py start bulletin.json '{"classType":"X2.1"}')
python3 -B flowctl.py preview "$id" publish '{"destination":"news","payload":{"priority":"high"}}' > preview.json
cat preview.json
python3 -B flowctl.py apply "$id" preview.json
python3 -B flowctl.py work "$id"
python3 -B flowctl.py preview "$id" publish '{"destination":"other"}'
```

The last command exits 1 with `Reviewed`. Publication now depends on a pending
decision. The operator must be able to rely on the terms they saw.

| Policy decision | Meaning |
| --- | --- |
| `Allow` | The node is unclaimed and outside any pending or completed review. |
| `Reviewed` | A signal protects the node or a downstream action that consumes its output. |
| `Frozen` | A worker has claimed the node at least once, or the node has finished or been skipped. |
| `Stale` | The saved event position differs from the preview. Get a fresh preview. |

A patch can set `destination`, `payload`, `attempts`, `lease` or `backoff` on one
activity. Signals and closed runs reject edits. While a signal waits or after
it resolves, Flow protects all downstream actions and all inputs that feed
them, including parallel branches. This conservative rule includes inactive
routes. To change protected terms, start a separate run after reconciling any
receipts. A new run has new delivery keys.

The host replays the history and checks the preview under a SQLite write
lock. It rejects changed patches, mismatched runs and different policy
versions. A successful edit appends one event. Workers keep the original run
and node IDs. Preview files are consistency checks for trusted operators.
They do not authenticate a reviewer.

## What the proof covers

[tables.ax](tables.ax) checks which operators and fields each comparison type permits.
Flow sends the input and requested column names to Axiom as symbols.
Axiom resolves the requests in order and checks each position against
the requested name. Count has no source column. A missing input stops
the step before any rows are processed.

Each filter or summary uses one immutable plan for its output schema
and row calculations. The plan records the checked positions and units.
Changing column order or units invalidates it. For example, a price
total and its USD label use the same source even if another numeric
column sits next to price.

For unit checks, Axiom finds the first conflicting label. It proves that
a summary preserves units on grouping keys, totals, averages and extrema,
and leaves counts unitless. A filter returns the same units in the same
order when every numeric threshold matches. Otherwise it identifies the
first conflict and returns no units. The host reads labels, assigns symbols,
supplies metric names, validates the returned plan and connects the steps.
These guarantees depend on those inputs being accurate.

Axiom checks All and Any over a list of predicate
results and proves the first minimum and maximum positions for a nonempty
list of ranks. It also bounds the preview window and determines whether
another page exists. The host evaluates individual cell comparisons, assigns
decimal ranks, groups rows and sums values. For averages, the host divides
the exact total into whole cents and a remainder. Axiom proves when to
round up using the remainder, divisor and parity. The host applies the sign
and formats the result. Preview and
execution use the same [table operations](tableops.py).

[leases.ax](leases.ax) checks eligibility, expiry, matching tickets, retry
limits and closed leases. Its independent caller requires late replies to
leave the decision at `Wait`. The issuer must bind each ticket to its run and
node, advance the attempt on claim and supply an accurate clock. The host
implements that protocol, maps IDs and JSON conditions to planner inputs,
runs data transformations and manages storage and replay.

[graph.ax](graph.ax) decides readiness, skipped branches, joins and which
steps a review protects. It rejects exports wired to a different report
from the one under review. A graph gets a nonempty plan exactly when
it has 1–100 vertices, valid state codes, strictly increasing parent indices
that point backward, conditions bound to parents or absent, and valid
report approvals for exports. Rejection returns an empty, pinned plan.

Each accepted step gets one state code from 0 to 6. Assigned states stay
unchanged. A blocked step waits for all parents to finish or skip. It skips
if every parent skipped or its condition fails. Otherwise it becomes ready
or waits for a signal. Roots need no completed parent. The contract checks
these decisions for one planning pass.

An edit is protected when the edited step and a waiting or answered signal
can reach the same step. Each path includes its starting step. The planner
records both paths during its forward pass and proves that their overlap
determines `pinned`. The public result contains only the states and that
decision. Tests compare the decision with an independent traversal and
exercise restart and export behavior.
The proofs do not establish end-to-end correctness of the host or CSV totals.

[revision.ax](revision.ax) checks the edit decision, including
the rule that a previously attempted activity cannot change even during
backoff. The host compares the preview and preserves the delivery key. Those steps are covered by tests.

The local receiver stores a single receipt per run and node and checks the
payload on a repeated delivery. External activities can run more than once.
Their destinations need equivalent deduplication or reconciliation. History
replay checks the recorded decisions and resulting state hashes without
invoking activities. It assumes trusted storage, checks lease and planner versions on new runs,
and cannot detect a deleted suffix or authenticate signals. The CLI is for
trusted local workers. Tickets are counters, not credentials. Exported HTML
contains workflow data and results.

## Reference cases

- [solar.json](solar.json) follows the case-sensitive class routing in the
  [n8n NASA workflow](https://github.com/n8n-io/n8n-docs/blob/main/docs/_workflows/try-it-out/quickstart/tutorial.json).
  Supply one flare per run. A local receipt stands in for the outbound request.
- [approval.json](approval.json) models the pause and decision in
  [Temporal’s human approval sample](https://github.com/temporalio/samples-python/blob/main/strands_plugin/human_in_the_loop/workflow.py).
  Supply a JSON object with a `proposal` field. The approved action is simulated.
- [bulletin.json](bulletin.json) combines both patterns. The `demo` command uses
  a controlled clock, closes the worker after the receipt commits and opens
  another worker against the same database. The `sample` command runs the
  same rehearsal in temporary storage.

These are local behavioral adaptations. There is no live NASA feed, recurring
scheduler, agent model, tool execution or hosted workflow service in the tests.
Run `python3 -B -m unittest test_runtime test_graph test_workspace test_tables` after building to check both branches,
restart, stale replies, delay, cancellation and history corruption.
