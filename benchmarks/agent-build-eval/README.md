# Agent build pilot

Can a model deliver correct software more reliably in Axiom than in Python, strict TypeScript or Rust? The pilot scores working code against independent behavioral tests, then measures regressions, token use, time and source size. See [the pilot results](RESULTS.md).

The [actual prompts](tasks.py) use two default components, with cache and inventory available separately. [TASK.md](TASK.md) is the original design sketch. The prompts resolve its ambiguous event rules and use native interfaces in every language.

| Stage | Money | Sessions |
| --- | --- | --- |
| 1 | Bounded integer addition, subtraction and multiplication with currency checks | Server lifecycle, failures, recovery and terminal shutdown |
| 2 | Two-recipient weighted allocation | Connect, disconnect, authenticate, reject invalid IDs and duplicates |
| 3 | Up to 16 recipients and fees rounded to nearest even | Independent terminal and preview activities |

The [oracles](cases.py) include public examples plus cumulative hidden cases. Money uses integer arithmetic and exact fractions. The session oracle uses transition tables and enumerates reachable server and session status combinations with up to two stored IDs and additional identifier probes. It checks single transitions from supplied states. It does not execute full event histories against a live RDC deployment. Both tasks are inspired by real projects and have their own requirements.

## Run

Use Python 3.10+, Codex CLI with an authenticated account, Node, tsc, Rust, Cargo with cached dependencies, and Z3. From the repository root run the following commands.

```sh
cargo build --locked -p axiom-cli
cd benchmarks/agent-build-eval
python3 -B -m unittest -v
python3 -B run.py generate runs/example --trials 1 --tasks money --stages 1
```

Generation sends prompts and source to the selected provider and consumes quota. The default matrix has 80 trials, 240 stages and at most 480 model calls. Select a subset with `--models`, `--tasks`, `--languages`, `--trials` or `--stages`. Use `--models ollama:gemma4:latest` for local generation. Use `--models grok-4.7-build-fast` with an authenticated Grok CLI for a single-turn low-effort Grok run. The Grok timeout is 900 seconds. Generation snapshots the Axiom reference in the run directory. Use `--no-syntax-card` to omit the extra syntax reminder. Set `AXIOMC` to the absolute path of a pinned binary for grading and artifact verification. Use a new output path for every configuration or compiler revision.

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
python3 -B compare_reports.py runs/full > reports.csv
python3 -B replay.py runs/full /path/to/other/axiomc replay.csv --task money --stage 1
```

Use the same selection options for reporting. Report exits nonzero for incomplete trials. Verification exits nonzero for rejected submissions, incomplete audits, survivors or contract changes requiring review. The compact report comparison requires a build with `check --format=agent`. The first strict submission in each trial has no earlier baseline and is compared to itself. Subsequent versions use the last strictly checked submission. The JSON evidence stays beside each source file. Timeouts remain incomplete in the cache. Use `verify_artifacts.py runs/full --retry-timeouts` to retry them. Rejected specimens are experimental data and are never installed as implementations.

Run `bash check_dinero.sh` with Git and npm to cross-check valid allocations against [Dinero.js 76b969e](https://github.com/dinerojs/dinero.js/tree/76b969e519dc44675d4af898d25629995d0b16f2). The script uses a local clone in `$AXIOM_UPSTREAM_CACHE/dinero.js` or fetches the pinned source. It checks both the input-order rule in the task and Dinero's descending-weight rule using BigInt.

## Interpretation

Each trial starts fresh. Each stage receives cumulative requirements and the previous source, including an unsuccessful attempt if no repair works. The Axiom arm receives the language reference and a request to write behavioral contracts. Agents get one repair opportunity after compiler errors or public failures. Hidden failures never trigger repairs. Codex workers use ephemeral read-only sessions, no tool calls and a 300-second timeout per request. The runner stores prompts, model events, source, usage and scores under the ignored runs directory.

A stage passes only if it builds and passes every public and hidden case. Axiom requires verified-release, Python runs with the standard library, TypeScript uses strict compilation, and Rust uses a debug build. A successful trial passes all three stages. A regression means a previously passing stage followed by a scored submission failing an earlier hidden case. Losing the build is tracked separately. Formal contract coverage and compatibility are separate from functional scores.

Token counts include failed attempts and the model's surrounding context. Cached input is a subset of input. Seconds sum model request time and public build/test time, excluding hidden grading and queue time. Concurrency, cold builds and provider caching affect timing. Lines and bytes measure source size, including contracts and comments. They do not establish how much code is unnecessary. Neither component measures autonomous tool use, dependency selection or integration work.

## Ideas tested in Axiom

- [Rattle's agent guide](https://github.com/anthropics/rattle/blob/main/skills/rattle/SKILL.md) emphasizes open proof goals and facts a caller may use. The pilot keeps the predicate, location, suggested action and sample values together. The grader keeps the full verdict separate from the feedback. [Rattle's trust model](https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md) covers a different verification boundary. Axiom checks source-level obligations and exercises the compiled Rust with tests. It has no proof that the backend preserves semantics.
- [Verus's vector specification](https://github.com/verus-lang/verus/blob/main/source/vstd/std_specs/vec.rs) connects concrete vector operations to mathematical sequences. Axiom models the length and indexed values of an append using SMT arrays. The replay measures how many previously blocked submissions this enables.
- [Dafny's verification guide](https://dafny.org/dafny/VerificationOptimization/VerificationOptimization) describes measuring individual verification goals. Axiom already issues separate obligations. Compact reports retain the totals while limiting examples. Goal-by-goal resource measurements remain a separate opportunity.

## Compare a change with the original pilot

Use a fresh directory and the same model, task, language, five trials, three stages and two turns. Change one factor at a time. For example, add `--reference short-reference.txt` to generation for the small Axiom reference. Adding `--fixed-interface` with `--languages axiom` supplies the public declaration and leaves contracts and code to the model. Both are experimental. The default generates the whole file.

After grading, collect the independent evidence and compare a complete group. The evidence command exits nonzero when any draft fails or needs review. Inspect those results separately from the delivery comparison.

```sh
python3 -B verify_artifacts.py runs/full
python3 -B baseline.py runs/full gpt-6-luna sessions axiom
```

The comparison checks the hashes of both pilot tables and the current task definitions, interfaces and test vectors. It reads the original group and the candidate's saved grades. It requires strict evidence for passing Axiom code. Keep the grading environment and checks fixed and record compiler and reference hashes. The script cannot infer historical tool settings from a grade. Missing trials, mismatched case totals and extra attempts fail comparison. Fewer complete trials or passing stages, more regressions or more lost builds trigger review. Compare losses with the number of changes after a pass. The signal is descriptive with five trials. Tokens per success include the input and output of unsuccessful trials and are undefined with no successes.

For a compiler change, use `replay.py` with `--all-attempts` to include repairs. A replay measures the same source under a different compiler. A model may make different repairs on a fresh run. Keep the two results separate. See the [experiment log](EXPERIMENTS.md) for decisions and recurring causes.

### Accuracy target

Use `python3 -B baseline.py runs/full gpt-6-luna sessions axiom --require-parity` to require at least as many complete correct trials as the strongest frozen alternative for the same task and model. A complete trial passes every stage. Zero successes cannot establish parity. The comparison selects the alternative with the most complete trials, breaking ties by total tokens and then seconds. It reports costs separately. Higher token consumption or latency alone never fails this check. Existing regression checks against the language's own history remain active. A tie in a five-trial sample does not establish statistical equivalence.

For the public activity experiment, add `--activity-check` to **grade** for all languages. It runs 16 additional examples on stage three after the ordinary examples pass. The activity properties use a fresh key and two independent flags. Failures can use the existing repair turn. No hidden cases or outputs are sent to the model. For the separate Axiom generation experiment add `--optional-contracts` to **generate**. It removes the instruction to invent postconditions while retaining strict verification. Inspect the public contract coverage before interpreting the results. Use distinct output directories for these experiments.

Add `--syntax-fix` to **generate** to try mechanical Axiom edits before grading. The runner saves the original `draft.txt` and the compiler preview in `fix.json`. If parsing still fails, the original draft goes to the grader. The same strict checks and repair budget apply. First-pass counts in this mode include automatic edits.

### Fixed public rules

Use `--fixed-rules` with one of `--tasks sessions`, `--tasks cache` or `--tasks inventory` on generation, grading and reporting. Cache is opt-in and keeps the default matrix unchanged. It adds strict freshness, background refresh and stale fallback after failure across three stages. Each language receives the same public rules. Axiom supplies a function body inside a fixed declaration with cumulative postconditions. The runner snapshots the public rules and checks that the fixed prefix survives edits. The independent oracle stays in `cases.py`.

For example, run generation and grading separately as above, then report and inspect proof evidence.

```sh
python3 -B run.py generate runs/rules --models gpt-6-luna --tasks sessions --fixed-rules --syntax-fix --follow
python3 -B run.py grade runs/rules --models gpt-6-luna --tasks sessions --fixed-rules --activity-check --follow
python3 -B run.py report runs/rules --models gpt-6-luna --tasks sessions --fixed-rules
python3 -B verify_artifacts.py runs/rules
```

Add `--rule-feedback` to the sessions grading command in a separate run to render failed activity postconditions as public transitions. Mixed or unrelated diagnostics retain their ordinary feedback. This option leaves the failing verdict and single repair limit intact.

### Transition syntax comparison

Use `--pair-match` or `--pair-if` on **generate** with `--tasks sessions --fixed-rules` and Axiom. Each adds a stage-three example with unrelated values and asks for one row or branch per accepted pair. The first two prompts are unchanged. The options are mutually exclusive. Use the same reference, activity checks and repair budget in separate directories. The agent instructions in the reference also matter. Use a reference without a pair example to isolate the extra hint.

### Inventory pilot

Use `--tasks inventory --fixed-rules` for the two-order warehouse. Stage one reserves and cancels quantities, stage two adds shipping and receipts, and stage three adds transfers and replacement quantities. The public [contracts](inventory_contract.py) describe the accepted and rejected outcomes separately. The [oracle](cases.py) moves units between four accounts, including unused capacity. The two implementations share no decision code.

The final suite enumerates 145 valid balance triples, six events, four slot values and ten quantities. Three of the 34,800 cases are public. Each call starts from a supplied state. The suite checks atomic rejection, conservation and capacity across the bounded input domain. It does not exercise persistence, concurrency or an external warehouse service.

For a single trial per language, run the following from this directory. Run generation and grading in separate environments as described above.

```sh
python3 -B run.py generate runs/warehouse --models gpt-6-luna --tasks inventory --trials 1 --fixed-rules --syntax-fix --jobs 4 --follow
python3 -B run.py grade runs/warehouse --models gpt-6-luna --tasks inventory --trials 1 --fixed-rules --jobs 3 --follow
python3 -B run.py report runs/warehouse --models gpt-6-luna --tasks inventory --trials 1 --fixed-rules
python3 -B verify_artifacts.py runs/warehouse
```

To test [balance guidance](balance-guidance.txt), generate a separate Axiom run with the same fixed rules and a reference that appends the guidance. Use the saved control reference to avoid other prompt differences. Keep each run in its own directory, with the same model, repair budget and number of trials.

```sh
cat runs/warehouse/reference.txt balance-guidance.txt > runs/warehouse-balance.txt
python3 -B run.py generate runs/warehouse-guided --models gpt-6-luna --tasks inventory --languages axiom --trials 3 --fixed-rules --syntax-fix --reference runs/warehouse-balance.txt --jobs 3 --follow
```

For a separate repair experiment, add `--input-feedback` to **grade** in a fresh Axiom run. It prioritizes public function parameters within the eight solver bindings shown per diagnostic. It changes neither the proof verdict nor the repair budget. Use either this option or `--rule-feedback` to keep the comparison interpretable.

See the [four-ticket LRU pilot](LRU_PILOT.md) for the separate sequential benchmark, Opus review and reproduction commands.

See the [order and algorithm transfer probes](TRANSFER.md) for Tinfoil inference, the two-ticket interval experiment and separate contract controls.

See the [sequence experiments](SEQUENCE.md) for local type inference, structured loops and optional checked counter bounds.

See [first-response analysis](FIRST_ATTEMPT.md) for the failure categories, mechanical repair replay and fresh median filter.
