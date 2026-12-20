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
`verified-release`. A complete trial passes all three stages. Track regressions on
earlier cases separately from lost builds.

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
Keep replays of saved submissions separate from fresh generations.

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
