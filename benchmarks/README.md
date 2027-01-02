# Axiom benchmarks

| Question | Results | Reproduce |
| --- | --- | --- |
| Do agents produce correct code on their first attempt? | [Agent accuracy and tokens](https://dawalama.github.io/axiom-lang/agent-benchmarks.html) | [Agent harness](agent-build-eval/README.md) |
| Which edits break existing rules? | [Checkout and workflow](https://dawalama.github.io/axiom-lang/benchmarks.html) | [Regression checks](#run-the-verification-benchmarks) |
| Does Dispatch schedule the right job? | [Scheduling cases](https://dawalama.github.io/axiom-lang/benchmarks.html#scheduler) | [Scheduler oracle](agent-build-eval/README.md#check-job-scheduling) |
| Where do libraries differ from their models? | [Library audits](https://dawalama.github.io/axiom-lang/audits.html) | [Audit checks](#upstream-behavior) |

## Run the verification benchmarks

The comparison uses Axiom v0.11.0, Z3 5.5.0, Rust 1.94.1, TypeScript 5.9.3 and Node.js 22.20.0. Run these commands from the repository root with Z3, Node.js and `tsc` on `PATH`. The Rust runners use Cargo offline, so fetch the dependencies first.

```bash
cargo build -p axiom-cli
target/debug/axiomc --version
for project in checkout-evolution/rust checkout-evolution/hidden_tests/rust_harness workflow-eval/rust; do
  cargo fetch --locked --manifest-path "benchmarks/$project/Cargo.toml"
done
./benchmarks/scripts/run_axiom_cases.sh
python3 -B benchmarks/checkout-evolution/run_mutants.py --baselines
python3 -B benchmarks/workflow-eval/run_mutants.py
```

### Runtime cases

The shell script builds fresh Rust libraries from Axiom and runs the shared fixtures against those libraries and the handwritten Rust programs. The Python runners compile TypeScript and run the same fixtures in Node.js. All implementations pass 72 checkout cases and 30 workflow cases, including six workflow JSON boundary cases.

### Regression detection

The runners check each unmodified implementation first, then introduce one change at a time in temporary copies. Axiom uses `verified-release`. A failed postcondition or refinement counts as a detection. The same behavioral changes compile under `cargo check` and `tsc --strict`, so the Rust and TypeScript columns count unit test assertions. Build errors, solver failures and unexpected diagnostics stop the comparison.

| Suite | Axiom verification | Rust unit tests | TypeScript unit tests |
| --- | ---: | ---: | ---: |
| [Checkout](checkout-evolution/run_mutants.py) | 18/18 | 18/18 | 17/18 |
| [Workflow](workflow-eval/run_mutants.py) | 6/6 | 6/6 | 6/6 |

The TypeScript tests miss the change that taxes shipping. The [checkout control](checkout-evolution/axiom_ablation/checkout_v24.ax) uses `--no-proofs` for changes 13–18 and catches 0/6. To run just the Axiom checks, omit `--baselines` for checkout and pass `--axiom-only` for workflow.

The [comparison tables](https://dawalama.github.io/axiom-lang/benchmarks.html) count physical lines, including comments, blank lines and contracts. Rust unit tests start at `#[cfg(test)]` in each `src/lib.rs`. The TypeScript projects use `unit_tests.js`. Shared fixtures and generated code are excluded.

The curated edits above are separate from `axiomc audit --mutations`, which generates its own edits. A comparison changed from `>` to `>=` can survive when both branches return the same value at equality.

### Contract compatibility

The sample ledger compares two implementations of transfers and fees. All 20 checks pass for input requirements and guarantees to callers. A successful comparison reports `comparison_complete: true` and `spec_approval_required: false`.

```bash
target/debug/axiomc diff benchmarks/evolution-eval/step8_policy_change.ax \
  benchmarks/evolution-eval/step9_transformative_refactor.ax --format=json
```

### Solver measurements

Run `python3 benchmarks/measure_smt.py --suite --runs 3` to measure verification on checkout, workflow, ledger, Day.js, Governor and SemVer. Each JSON record reports elapsed times, proof obligations, solver queries, SMT-LIB bytes and model requests. Times include compiler startup, the measurement proxy and Z3.

To measure a single input, run `python3 benchmarks/measure_smt.py benchmarks/semver-audit/semver.ax`.

## Upstream behavior

Run `python3 -B benchmarks/check_audit_report.py` after building the compiler. It verifies each positive model under `verified-release`, repeats the proof without expanding helper bodies, checks the expected RDC counterexample and validates the published proof counts. The two proof runs cover the same source. Read the second result under `contract_audit` separately. To compare with the ten pinned libraries, follow the [upstream replay instructions](https://dawalama.github.io/axiom-lang/audits.html#replay).

The date, version and rate-limit audits test edge cases separately from ordinary inputs. The 1,677 comparisons exclude the deliberate disagreements. See [Day.js](dayjs-audit/README.md), [node-semver](semver-audit/README.md) and [Governor](governor-audit/README.md) for scope and commands. The scripts use a Git archive of the exact revision from a local clone under `AXIOM_UPSTREAM_CACHE` (default `/tmp`) or clone into a temporary directory. No existing checkout changes branches.

## Native example smoke tests

| Target | Axiom example | Baselines |
| --- | --- | --- |
| RealWorld ("Conduit") API slice | `examples/02_realworld_articles.ax` | TypeScript/Express, Elixir/Phoenix, Go/Gin, Rust/Axum |
| Mini-Redis RESP parser | `examples/03_resp_parser.ax` | Python, Node.js, Go, Rust |
| Safe math / contract overhead | `examples/01_safe_math.ax` | n/a |

Run `./benchmarks/scripts/run_benchmarks.sh` after building the compiler. It builds the three programs above under `verified-release`, stores each binary and its manifest together under `benchmarks/results/`, and times the executables with Hyperfine or `/usr/bin/time`. Run `target/debug/axiomc test examples/04_median.ax --profile=verified-release` to exercise the median library separately. Set `AXIOMC` and `AXIOM_RESULTS` to select another compiler or output directory.

These small programs exercise startup and a fixed example workload. They provide no HTTP throughput or tail-latency measurements. [Comparison projects](comparisons/README.md) describe external baselines.
