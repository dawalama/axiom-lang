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
