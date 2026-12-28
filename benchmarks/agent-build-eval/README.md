# Agent benchmark

Measure first-attempt correctness, then check whether changes preserve working behavior.
Compare repairs, time and tokens separately. The [prompts](tasks.py) specify the
interfaces and the [oracles](cases.py) score public examples and hidden cases.

| Stage | Money | Sessions |
| --- | --- | --- |
| 1 | Bounded integer addition, subtraction and multiplication with currency checks | Server lifecycle, failures, recovery and terminal shutdown |
| 2 | Two-recipient weighted allocation | Connect, disconnect, authenticate, reject invalid IDs and duplicates |
| 3 | Up to 16 recipients and fees rounded to nearest even | Independent terminal and preview activities |

Each stage receives cumulative requirements and the previous submission. One repair
is available after a build error or public test failure. Hidden failures stay private.
Passing requires a build and all public and hidden cases. Axiom also requires
`verified-release`. A complete trial passes every requested stage. Track regressions on
earlier cases separately from lost builds.

## Maintain a refund rule

[Refund changes](refund_task.py) exercise three successive edits to a function
that returns the cumulative amount refunded. The original parameters are
`captured, used, amount, revision, expected`. Reject stale revisions, zero
amounts and requests that exceed the balance by returning `used` unchanged.
On success return `used + amount`. Inputs are nonnegative integers through
2⁵³ − 1. The caller advances the revision on success.

Append a held balance, a minimum with a final-payment exception, then a hard
per-request cap. Each new parameter defaults to zero for earlier cases.
`cases(stage)` yields the introducing stage, inputs and expected result.
Track previously passing cases separately from new ones and build failures.

For two reviewed standalone Axiom functions named `refund`,
`preservation_check(previous, updated, stage)` generates a caller that asks
whether the new function with its last argument set to zero agrees with the
previous one. Verify the generated module with `--profile=verified-release`.
The proof uses both contracts. An ambiguous contract can leave equality
unproved even if both implementations pass the behavioral tests.

Run `python3 -B -m unittest test_refund` in this directory.

## Retry a refund after an edit

[Refund histories](refund_history.py) start with approval, failed attempts and
settlement. The first edit allows a new destination and clears approval.
The second lets an operator place or release a hold without losing approval.
A retry checks the available balance again. A late request must preserve every
field, even when the destination changes back to its original value.

Use `cases(stage)` for single transitions and `histories(stage)` for sequences
at stages 0, 1 and 2. Feed the implementation’s own state into each successive
call. Pass the initial state, cost, events and observed states to
`first_difference` to find the earliest divergence. Keep the previous stages
in the evaluation to distinguish regressions from mistakes on new operations.

For Axiom, use `step(s: State, cost: U64, op: U64, value: U64, expected: U64) -> State`
with the five U64 fields in `POLICY` order. Widen the allowed operation range
as each ticket adds a command. Run `axiomc diff` against the preceding version.
Then use `with_checks(source, stage)` on the reviewed source at stage 1 or 2
and verify the resulting module with `--profile=verified-release`. The callers
check the new operations independently of the function’s own specification.

### Replay a failed refund caller

For a reviewed, single-file implementation, keep the original as
`candidate.ax` and the output of `with_checks` as `caller.ax`. Run from
this directory with Cargo and Z3 installed. The command executes generated code.

```sh
python3 -B refund_replay.py candidate.ax caller.ax --compiler ../../target/debug/axiomc
```

Add `--contracts` to replay a failure from `axiomc audit --contracts`.
This checks what the caller can prove using only the helper’s declared guarantees.
A regular check can also use the body of a small helper.

The tool rechecks the combined source and builds the original with
`verified-release`. It replays the first supported caller failure using the
solver’s inputs and the revisions returned at runtime. Read `first_difference`
for the earliest event where the implementation differs from the independent
refund rules. States use `[phase, target, balance, hold, revision]` and events
use `[op, value, expected_revision]`.

Both `diverged` and `no_divergence` exit 1. The proof remains unresolved.
If the trace matches, inspect the helper’s guarantees before changing its body.
Exit 2 means the replay could not run, for example because the caller passed,
the sources differ or the solver did not supply complete inputs.

Run `python3 -B -m unittest test_refund_history` in this directory.

### Can an order retry pay twice?

[Order replay](order_replay.py) uses the [Axiom Flow order model](../../examples/orders/order.ax).
It reserves an order, captures payment, ships it and delivers the same partial
refund twice. Both refunds would fit within the payment, so the balance limit
alone cannot catch a duplicate. The retry must carry the original revision.

Build the compiler with `cargo build -p axiom-cli`. From this directory run
each command separately. The first two deliberately exit 1.

```sh
python3 -B order_replay.py wrong
python3 -B order_replay.py partial
python3 -B order_replay.py exact
```

| Retry helper | Regular check | Contract audit | Generated Rust |
| --- | --- | --- | --- |
| `wrong` returns the latest revision | Fails | Fails | The fifth event pays again |
| `partial` returns the original but promises either revision | Passes | Fails | The fifth event leaves the order unchanged |
| `exact` promises and returns the original | Passes | Passes | The fifth event leaves the order unchanged |

The audit checks the caller using only declared guarantees. The regular check
can also inspect a small helper’s body. Read `replay_source` to see which check
supplied the inputs. The contract audit takes precedence when both fail.
The verified control uses a fixed two-cent order and a one-cent refund.

A Rust driver calls the verified components in the same sequence as the Axiom
caller. Compare the last two `trace` entries and inspect `first_difference`.
A matching trace covers one input. Any failed proof or runtime difference
exits 1. Incomplete evidence or a failed build exits 2.

## Change a workflow engine

A worker loses its lease. A replacement starts the job, then the first worker
reports success. The engine must ignore that late completion, even if the same
worker holds the new lease.

The [workflow task](workflow_task.py) adds eight requirements in order.
Each submission implements one pure function that returns the job's phase,
owner, attempt number and revision. Rejected events preserve all four fields.

| Ticket | What changes |
|---|---|
| 1. Submit | Each job ID can enter the workflow once. |
| 2. Activate | All prerequisites must be complete. |
| 3. Lease and complete | Only the current owner with the current ticket can finish. |
| 4. Retry | An expired lease permits another attempt up to the third lease. |
| 5. Cancel | Cancellation prevents late completion. |
| 6. Compensate | Undo dependent work before undoing its prerequisites. |
| 7. Recover | Explicitly release an interrupted lease after restart. |
| 8. Conditional delivery | Competing updates can require the same starting revision. Only one can advance it. |

Run `python3 -B -m unittest test_workflow test_workflow_host` in this directory.
An [independent table](test_workflow.py) checks the reference answers. Use
`cases(stage)` to replay cumulative inputs. Each row includes the ticket that
introduces it, the arguments and the expected result. The worker sample covers
zero, two ordinary IDs and the maximum ID. Each stage includes all earlier rows.

The [SQLite reference host](workflow_host.py) serializes writes and reconstructs
job states from accepted events. It owns the fixed dependency graph and supplies
the two dependency checks. Tests cover competing connections, reopening after a
process exits before commit, and rejecting stale tickets. The language comparison
measures the transition function. Storage, external side effects and distributed
coordination are outside that comparison.

### Resume two dependent jobs

The [replay benchmark](workflow_replay.py) moves dependency checks and
checkpoint recovery into the submitted code. The child can start only after its
parent finishes. The parent can undo its work only when the child is absent,
exhausted, cancelled or already undone.

1. Implement `deliver` using the job reducer. Select one job and compute both
   dependency flags from the current pair. Preserve every field of the other job.
2. Implement `resume` using `deliver`. Read events in order from a flat buffer of
   up to 120 numbers. Each frame contains the job ID, operation, worker, ticket
   and expected revision code. Zero means unconditional delivery. A positive
   code must equal the current revision plus one. Ignore invalid frames and a
   partial tail. Recovery happens only on an explicit recovery event.

Run `python3 -B -m unittest test_workflow_replay` here. The tests compare the
reference histories with the SQLite journal and restart at every event boundary.
The journal only stores accepted events. The replay input also includes rejected
attempts, duplicate deliveries and competing updates in both orders.

Use `corpus()` to obtain cases and checkpoint splits. A case contains its row ID,
ticket, starting state, event data, expected state and public-example flag. A
state holds the parent's four fields followed by the child's four fields. Each
split identifies a full history, prefix and suffix. Feed the submission's own
prefix result into the suffix and compare with its full replay.

A program that ignores every event also passes that split check. Use
`check_replay(step, restore, state, data)` to compare each complete prefix with
one more direct delivery. It returns the first failing prefix length or `None`.
Check direct deliveries against the reference separately because the two
functions can share a bug.

### Generate an ordered fold

A fold applies one step to each complete frame, carrying the result into the
next step. For example, a substitution step takes a symbol and a pair of
numbers. Starting with symbol 1, the frames `[1, 2, 2, 9]` change 1 to 2 and
then 2 to 9. A final unpaired number has no effect.

The experimental [Python generator](fold.py) reads the step signature from
the compiler's syntax tree. Build the compiler with `cargo build -p axiom-cli`.
From this directory, try the [substitution example](test_fold.py) in Python.

```python
import json
import subprocess
from pathlib import Path
from tempfile import TemporaryDirectory

from fold import fold_from_ast
from grade import AX, STRICT
from test_fold import SUBSTITUTE, TESTS

with TemporaryDirectory() as folder:
    path = Path(folder) / "rules.ax"
    path.write_text(SUBSTITUTE)
    ast = json.loads(subprocess.check_output([AX, "ast", path]))
    apply = fold_from_ast(ast, "substitute", "apply")
    path.write_text(SUBSTITUTE + apply + TESTS)
    subprocess.run([AX, "check", path, STRICT], check=True)
    subprocess.run([AX, "test", path, STRICT], check=True)
```

Choose a pure step without preconditions and with at least one postcondition.
The first argument can hold the entire state if its type matches the return
type. For a record split across several arguments, their names, types and order
must match the record fields. The remaining 1 to 32 `U64` arguments determine
the frame width. Use compiler output from trusted source and verify the
combined program. Parsing a signature alone establishes no guarantees.

The generated worker returns the state and a count of consumed slots. The
verifier checks that the count ends on a frame boundary and leaves fewer than
one frame. The result contract covers zero and one complete frame. A correct
count can still accompany a stale state. Use `check_fold` to compare every
prefix with direct application of the step.

If replay and the checker call the same faulty step, they can agree on a
wrong answer. Pass an independent rule to check the result of each frame.
For example, replacing a matching symbol with zero must work even though
Python treats zero as false.

```python
def matches(before, frame, after):
    find, replacement = frame
    return after == (replacement if before == find else before)
```

Pass `outcome=matches` to `check_fold`. The rule must return `True` for
each complete frame. The checker returns the first failing prefix length
in slots, or `None` if all checks pass. These checks cover the supplied
inputs. Keep the step's postconditions for inputs outside the test set.

#### Prove a result for histories of any length

When the expected state can be described directly from the input, write
one Boolean function for every complete prefix. For example, a log of
`(revision, value)` pairs keeps the last complete value. An unfinished
pair leaves the value unchanged.

```axiom
fn latest(old: U64, events: List[U64], used: U64, state: U64) -> Bool =
    used <= list_len(events) and
    state == if (used == 0) { old } else { unwrap_some(list_get(events, used - 1)) };
```

Include this function alongside the step before reading the syntax tree.
The [tested example](test_fold.py) calls
`fold_from_ast(ast, "write", "restore", history="latest")`.
The predicate takes the initial state arguments, the full input, the
number of consumed slots and the resulting state. Use an expression
function or a total function with a postcondition that defines its result.

The generator uses the rule as a loop invariant and a postcondition on
both the worker and the public function. The verifier checks the initial
state, each step and every return. Only the properties stated in the rule
are guaranteed. Keep independent tests for omissions in the rule.

For a custom signature, `fold("deliver", 5, "Pair", ["parent", "child"])`
emits clauses and a loop body to append to a declaration ending in
`events: List[U64]`. This lower-level form accepts trusted loop invariants
via `properties` and checks the remaining length at normal loop exit.
Run `python3 -B -m unittest test_fold` for both forms.

### Decode a table through a second index

The [dictionary decoder](decoder_task.py) tests whether a caller can use a
validator twice. The first ticket looks up a value through one table. The
second adds a view into that table. A bad entry anywhere invalidates the
lookup, even when the selected path is safe.

Give the agent `INITIAL` first, then `CHANGE` with its own first draft.
Keep the oracle and cases hidden. For each row from `cases(stage)`, compare
`[valid(ids, pos), calculate(data, ids, view, pos)]` with the expected pair.
The standalone check uses `pos` as a separate size bound. The decoder uses
the actual table lengths. Report failures on earlier rows separately.

Run `python3 -B -m unittest test_decoder` to compare a direct lookup with
the oracle that builds both complete tables. For Axiom, check
`axiomc audit --contracts` and `axiomc diff` separately. A first draft may
promise an answer for nonempty views before the task defines one. The
second ticket can break that promise while preserving every earlier case.

### Check a claim about every reading

For a bound on a prefix of a `List[U64]`, use `list_prefix_lt(xs, end, key)`
or `list_prefix_le(xs, end, key)` in the contract. The
[threshold example](../../examples/lower_bound.ax) shows how the caller
uses the strict bound to prove subtraction safe. For a maximum, pair an
index witnessing the value with
`list_prefix_le(xs, list_len(xs), result.value)`.

When the bound varies by position, use
`all_indices(list_len(xs), j, xs[j] <= limits[j])` with equal-length lists.
The [limits example](../../examples/limits.ax) shows how to check a batch
and use the guarantee at an arbitrary position in another function.
Run `axiomc audit --contracts examples/limits.ax` from the repository root
to check that the exported guarantee suffices for the caller.

#### Independent benchmark control

For a nonempty list, a maximum must occur in the input and be at least as
large as every reading. The [peak example](test_index_probe.py) returns an
index and a value. Its contract checks that the reading at that index equals
the value. To check the second claim, the benchmark introduces an arbitrary
`U64` index named `probe`.

```python
from index_probe import index_probe
from test_index_probe import PEAK

proof = index_probe(
    PEAK, "calculate",
    ensures="probe >= list_len(events) or result.value >= unwrap_some(list_get(events, probe))",
    invariant="probe >= i or best.value >= unwrap_some(list_get(events, probe))",
)
```

The [generator](index_probe.py) appends a temporary function and compares
the compiler's syntax trees to ensure the executable body stays identical.
Otherwise a function could return the queried reading and pass its own
comparison. Run `python3 -B -m unittest test_index_probe` to verify the
example and its negative controls.

Use trusted rules and a self-contained function with value inputs, a
postcondition and one top-level `while` with an invariant and a termination
measure. Preconditions are rejected by default. Set `allow_preconditions=True`
only after checking the original input domain. The copy must retain the exact
preconditions, so the proof covers only that domain. Reserve `probe` for the generated clauses.
Generation alone establishes no proof. Run strict verification and the
contract audit on the generated source. Keep the original source for builds.
Callers of the original function can rely only on its declared contract.

### Verify a choice and the caller that uses it

Suppose a router quotes the cheapest available link with enough capacity.
An in-range route number alone would allow an expensive link or a link
that cannot carry the traffic. The [choice rule](choice_rule.py) checks
the winner against an arbitrary competitor.

- A nonzero winner must name an eligible entry.
- For every eligible competitor, a winner must exist and be at least as
  good. This rules out returning zero when a choice exists.
- The application defines eligibility and ordering. Include the tie rule
  and allow an entry to compare equal to itself.

The [routing example](test_choice_rule.py) uses one-based route numbers
and reserves zero for no route. The rule's callbacks take zero-based index
expressions. The caller must also return the price of the selected route.

Pass `caller="quote"` and `caller_ensures=...` to `index_probe` to check
that the caller preserves the choice. Its temporary copy forwards the same
arbitrary index through one direct binding such as `let slot = select(...);`.
The generator checks that the original arguments, branches and return
logic stay unchanged. Regenerate both copies after every edit.

Run `python3 -B -m unittest test_choice_rule`. Keep independent examples
for policy boundaries. If the rule and implementation both reject a link
whose capacity exactly equals the request, they can agree on a wrong answer.

## Allocate stock to competing reservations

The [reservation task](reservation_task.py) asks for one shipment. Rank
orders by their outstanding demand, break ties by earliest slot, then
limit the award to available stock. The second ticket excludes cancelled
and expired orders. Replay the original cases as well as the new cases.

Run `python3 -B -m unittest test_reservation` to compare the ranking oracle
with a streaming implementation. The test also checks an independent rule
for the selector. For each eligible competitor, the chosen slot must have
greater demand or win the tie. The rule checks the deadline and cancellation
itself. This keeps a mistake in the eligibility helper from silently changing
what counts as a correct answer.

The selector assumes an empty expiry list or one deadline per order. The
public function must handle mismatched lengths before calling it. The
temporary proof covers selection only. Test stock limits and the final
quantity separately. Regenerate the proof for each changed implementation.

## Check job scheduling

The [scheduler specification](scheduler_task.py) defines a bounded task for
one to five jobs. The reference computes transitive prerequisites. A separate
[test](test_scheduler.py) propagates outcomes in topological order. Both reject
cycles, including those involving only completed jobs. The small cases cover
every directed graph and state vector for one to three jobs under two priority
patterns. A fixed seed supplies larger examples. A separate suite covers all
543 acyclic four-job graphs with all 81 original state vectors and priorities [1, 9, 9, 2].
The recovery suite covers the 544 additional state vectors per graph that include
a cancelled job or retry. It adds five examples and 1,000 mixed requests.
The checker also replays the three order snapshots published on the homepage.

Run `python3 -B -m unittest test_scheduler` from this directory. With the
compiler built, `python3 -B check_scheduler.py` compares the compiled Dispatch
example with the reference. These are behavioral checks. They do not measure
agent accuracy or prove correctness for every possible graph.

## Resolve package dependencies

Use `--tasks resolver --stages 5` for generation, grading and reporting.
The default of three stages stops before cycles and version preferences.
Agents first intersect version ranges, then follow dependencies, resolve
conflicts, handle cycles and preserve preferred versions when possible.
Each ticket reruns the earlier cases.

The [oracle](resolver_task.py) checks every assignment for up to five packages
with two releases each. A valid result includes exactly the packages reachable
from the requested roots. Of all valid results, choose one that retains the
most nonzero preferred versions, then the largest version list in package
order. An impossible request returns an empty list. A request with no roots
returns a list of zeros.

To check the oracle independently, run `python3 -B -m unittest test_resolver`
from this directory. When every package accepts both versions and there are
no dependencies, each package takes its preferred version or version 2 if
there is no preference. The test checks all 363 preference lists for one
through five packages. These checks exercise the oracle and do not count
toward an agent's score.

## Test a growing calendar API

Use `--tasks calendar` for a three-stage comparison. Each language gets one
request for a complete file at each stage and the same opportunity to repair.
Python's `calendar.monthrange` and `datetime.date` supply the expected answers.
The implementations use integer arithmetic without calendar libraries.

| Stage | New operation | Cumulative hidden cases |
| --- | --- | ---: |
| 1 | Return the length of a Gregorian month | 670 |
| 2 | Check whether a date exists | 8,060 |
| 3 | Return the day of the year | 15,450 |

A separate Axiom run uses `--languages axiom --fixed-rules` on all three
commands. The agent returns only a function body. The runner supplies the
signature, input domain and [contract](calendar_task.py). Each stage adds
13 postconditions for the new operation while retaining every earlier clause.
The agent sees the public requirements, including the input bounds. The runner
keeps the formal clauses outside the prompt. The time spent writing the contract
is outside the measurement. This experiment changes both the response format
and who writes the contract.

### Reproduce the calendar and sorted lookup measurements

Use compiler revision `46aeb6f` and Z3 5.5.0. Generate the measured short
reference from the shared template. The example runs one model. Use a separate
directory for each model and workflow. Run generation and offline grading in
separate environments as described [below](#run-a-comparison).

```sh
mkdir -p runs
sed '1s/0.9.1/0.10.0/' short-reference.txt > runs/reference.txt
model=tinfoil:deepseek-v4-1-flash
runs/tinfoil-env/bin/python -B run.py generate runs/calendar --models "$model" --tasks calendar --trials 1 --reference runs/reference.txt --tinfoil-max-tokens 32768 --follow
python3 -B run.py grade runs/calendar --models "$model" --tasks calendar --trials 1 --follow
python3 -B run.py report runs/calendar --models "$model" --tasks calendar --trials 1
python3 -B verify_artifacts.py runs/calendar
```

For calendar, the other model IDs are `tinfoil:kimi-k3-1-pro`,
`gpt-6.3-astra` (Codex CLI) and `openrouter:anthropic:claude-opus-5.5`.
Sorted lookup uses the two Tinfoil models and `tinfoil:glm-5-3`. Tokenizers
and provider overhead differ. Compare usage within a model, including cached
input and failed calls.

For OpenRouter, install `httpx` and `python-dotenv` in the generator environment
on macOS or Linux. Set `OPENROUTER_API_KEY` there or in the repository root
`.env`. Pass `--openrouter-ledger runs/spend.usd --openrouter-budget 2` to
generation to share a local USD budget across runs. The worker requests high
reasoning effort and a maximum of 16,384 completion tokens. It limits endpoint
prices to $4 per million input tokens and $20 per million output tokens.
It reserves an estimated upper cost before each request and replaces the
reservation with reported cost. Uncertain charges stay reserved. Use a
provider key limit for a hard cap.

## Test changes to sorted lookup

Use `--tasks search` to evolve a single function from an insertion point to
duplicate counts, inclusive ranges and nearest matches. Python’s `bisect` supplies
the reference bounds. A separate scan checks that ties choose the earliest index.
[Search cases](search_task.py) cover empty inputs, repeated values and reversed ranges.

For Tinfoil, use the [generator environment](#measure-first-attempts-on-sequence-tasks)
and pass `--models tinfoil:gemma4-31b` or another available model to generation,
grading and reporting. Use matching options and the same run directory throughout.
A truncated response consumes a turn and fails that attempt. The next turn retains
the last complete source.

With `--follow`, the generator saves a provider cooldown on a temporary rate limit.
It uses Tinfoil’s `Retry-After` when available and otherwise waits five hours.
The grader waits through the cooldown. Restart both commands with their original
options to resume after a process exits. Completed attempts stay on disk.
This controls benchmark workers only.

Set `--tinfoil-max-tokens 32768` on the generator to allow longer responses
for reasoning models. The default is 8,192. The generator records the ceiling
in the run directory and rejects changes on resume. Report cutoffs separately
from compiler and test failures.

### Compare supplied requirements

For a separate Axiom experiment, use `--tasks search --languages axiom`.
Run one group with the model writing its own contract. For the second group,
add `--preserve-search` to generation, grading and reporting in a fresh
directory. Use the same `--reference` for both groups, for example
`--reference list-reference.txt`. Both groups return a full function and
receive the same repair budget.

The second group receives [the public declaration](search-requirements.txt).
The grader checks that the function starts with this exact declaration and
rejects any additional precondition. Strict verification proves the insertion
point conditions and a bound on every result. The insertion point is unique
on sorted inputs. Independent behavioral tests check the other operations.
Use `--stages 1` for the insertion point alone.

## Measure a specification-first workflow

[decisions.py](decisions.py) compares three ways to write a decision function in
Axiom with a Python function. Run it with an Axiom build that supports conditional
values, such as [46aeb6f](https://github.com/dawalama/axiom-lang/commit/46aeb6f763e0e27fea287e930b4f313d731500c8).
Use the Tinfoil environment below for generation. Keep provider credentials out
of the offline grader. Both environments need the same compiler binary and
run directory.

A rule states the required output. The implementation computes it. For example,
the shipping rule says the cheaper affordable carrier wins, even if both
carriers fit the budget.

- **Axiom, one reply** asks the model for both the rule and the implementation.
- **Axiom, two replies** asks for the rule first. The runner checks and locks
  it before asking the same model for the implementation.
- **Axiom, rule supplied** gives the model a fixed, independently written
  contract and asks only for the implementation.
- **Python** asks for a complete function in one reply.

Every workflow allows one additional repair call per trial. All Axiom answers
use the same expression subset. The first two workflows prove the generated
rule against the independent contract. The third verifies the implementation
directly against that contract. The compiled functions and Python run against
10,000 inputs per task. A single surrounding code fence is accepted. Responses
with surrounding prose fail the requested format. A separate check extracts
Python blocks from rejected answers without changing the scores.

Use a fresh output directory. Run the generator and grader in their respective
environments, alternating the following commands until grading reports zero
pending calls and zero ungraded submissions. A trial uses at most three calls.

```sh
runs/tinfoil-env/bin/python -B decisions.py generate runs/decisions
python3 -B decisions.py grade runs/decisions
```

In the offline grader, run `python3 -B decisions.py report runs/decisions`.
It checks the full 32-trial matrix, regrades submissions and emits aggregate
counts for each model, task and workflow. Verification evidence stays with
the source. Review surviving mutations before interpreting a proof.
Use the total input and output tokens across all trials divided by final
successes. Leave the ratio undefined when no trial passes.

## Run a comparison

Use Python 3.10+, Codex CLI with an authenticated account, Node, tsc, Rust, Cargo with cached dependencies, and Z3. From the repository root run the following commands.

```sh
cargo build --locked -p axiom-cli
cd benchmarks/agent-build-eval
python3 -B -m unittest -v
```

Generation sends prompts and source to the selected provider and consumes quota.
Choose the same `--models`, `--tasks`, `--languages`, `--trials` and `--stages` for
generation, grading and reporting. Use a fresh directory for each configuration.
Set `AXIOMC` to the absolute path of the compiler in the grading environment.

**Treat submissions as untrusted code.** Run grading and replay in a disposable, offline sandbox with no credentials. A temporary working directory and process timeout alone provide no isolation. Share only the run directory with the generator. Keep the compiler path, runtime and cached dependencies available in the grading sandbox.

For a complete run, start both commands in separate environments with the same options. The generator waits for public feedback, and the grader waits for new submissions. Without `--follow` each process handles only the work available on this pass.

```sh
python3 -B run.py generate runs/full --jobs 4 --follow
python3 -B run.py grade runs/full --jobs 2 --follow
```

After both finish, these commands write the stage CSV, check Axiom evidence separately, and optionally replay the same first submissions with another compiler.

```sh
python3 -B run.py report runs/full
python3 -B verify_artifacts.py runs/full
python3 -B compare_reports.py runs/full > runs/full/reports.csv
python3 -B replay.py runs/full /path/to/other/axiomc runs/full/replay.csv --task money --stage 1
```

Reporting rejects incomplete trials. Artifact verification checks strict proofs,
contract compatibility and surviving mutations separately from behavioral scores.
For a program with imports, keep the entry file and its dependencies together
in a separate snapshot for each revision. The evidence runner checks imported
sources afresh and uses the merged AST to identify runtime tests. A compatible
diff alone cannot establish that an implementation satisfies its contract.
Keep replays of saved submissions separate from fresh generations.

## Check a ledger implementation offline

[The ledger adapter](ledger_adapter.py) builds a single-file implementation in
Python, TypeScript, Rust or Axiom. Run it inside a disposable offline sandbox.
Use a fresh build directory for each source. Axiom requires a successful
verified-release check. Supply the previous source to check compatibility.

Pass `score_batch` a nonempty mapping from history IDs to records with
`commands` and `expected` arrays. Each history starts with an empty ledger.
The [drivers](ledger_drivers) receive commands only. The adapter compares
every error, account counter and transfer after each command. Only a complete
set of `pass` results counts as a behavioral success. Report process failures
and incomplete evidence separately. Keep private scores out of repair prompts.

## Compare against a fixed reference

Save the SHA-256 digest of a complete reference `stages.csv` when you establish
the baseline. Use five trials, three stages and up to two attempts per stage.
Include all four languages in the reference for the same model and task.
Supply the saved digest and model name as shell variables.

```sh
python3 -B baseline.py runs/candidate "$MODEL" sessions axiom \
  --reference runs/full/stages.csv "$SHA256" --require-parity
```

The comparison checks the reference digest, task definitions, interfaces, test
vectors and candidate evidence. Parity requires at least as many complete trials
as the strongest peer and at least one success. Record the compiler, agent
reference and provider settings locally. Keep submissions and reports under
the ignored `runs/` directory.

## Measure first attempts on sequence tasks

For Tinfoil generation, set `TINFOIL_API_KEY` in the generator environment or
the repository root `.env`. Install the client only in the generator.

```sh
uv venv runs/tinfoil-env --python 3.12
uv pip install --python runs/tinfoil-env/bin/python 'tinfoil[openai]==0.16.1' python-dotenv==1.2.4
runs/tinfoil-env/bin/python -B sequence_probe.py generate runs/example --task median --turn 0
```

Grade and report in the offline environment.

```sh
python3 -B sequence_probe.py grade runs/example --task median --turn 0
python3 -B sequence_probe.py report runs/example --task median --first-only
```

For a repair comparison, repeat generation and grading with `--turn 1`, then
report without `--first-only`.
