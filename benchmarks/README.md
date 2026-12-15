# Axiom v0.9.0 benchmarks

## Run the verification benchmarks

Build the compiler from the repository root with `cargo build -p axiom-cli`. The verification commands require Z3 on `PATH`.

### Runtime cases

```bash
target/debug/axiomc --version
./benchmarks/scripts/run_axiom_cases.sh
```

The runner builds fresh Rust libraries in a temporary directory. Both checkout variants pass the same 72 cases. Workflow passes 24 state and retry cases plus 6 JSON boundary cases. These results measure the checked-in programs with `axiomc 0.9.0`. The runner uses Cargo offline and requires cached dependencies.

### Regression detection

The runners check the unmodified program first, then introduce each change in isolation. A mutation counts as detected when verification reports a failed postcondition or refinement. Solver failures and unexpected diagnostics stop the run.

| Suite | What changes | Detected |
| --- | --- | ---: |
| [Checkout](checkout-evolution/axiom/checkout_v24.ax) | Discount order, tax, refunds, store credit and coupon records | 18/18 |
| [Workflow](workflow-eval/axiom/workflow_v8.ax) | State transitions, retries, authorization and unrelated map entries | 6/6 |
| [Checkout control](checkout-evolution/axiom_ablation/checkout_v24.ax) | Six checkout changes with proofs disabled | 0/6 |

```bash
python3 -B benchmarks/checkout-evolution/run_mutants.py
python3 -B benchmarks/workflow-eval/run_mutants.py --axiom-only
```

The curated edits above are separate from `axiomc audit --mutations`, which generates its own edits. A comparison changed from `>` to `>=` can survive when both branches return the same value at equality.

### Contract compatibility

The ledger suite checks whether the refactored functions accept the same inputs and preserve the guarantees of the fee policy. A successful comparison reports `comparison_complete: true` and `spec_approval_required: false`.

```bash
target/debug/axiomc diff benchmarks/evolution-eval/step8_policy_change.ax \
  benchmarks/evolution-eval/step9_transformative_refactor.ax --format=json
```

### Solver measurements

Run `python3 benchmarks/measure_smt.py --suite --runs 3` to measure verification on checkout, workflow, ledger, Day.js, Governor and SemVer. Each JSON record reports elapsed times, proof obligations, solver queries, SMT-LIB bytes and model requests. Times include compiler startup, the measurement proxy and Z3.

To measure a single input, run `python3 benchmarks/measure_smt.py benchmarks/semver-audit/semver.ax`.

## Upstream behavior

Each audit asserts the reported edge cases against pinned upstream code, tests the generated Rust separately, and compares ordinary inputs shared by both implementations. The 1,677 comparisons exclude the deliberate disagreements. See [Day.js](dayjs-audit/README.md), [node-semver](semver-audit/README.md) and [Governor](governor-audit/README.md) for scope and commands. The scripts use a Git archive of the exact revision from a local clone under `AXIOM_UPSTREAM_CACHE` (default `/tmp`) or clone into a temporary directory. No existing checkout changes branches.

## Native example smoke tests

| Target | Axiom example | Baselines |
| --- | --- | --- |
| RealWorld ("Conduit") API slice | `examples/02_realworld_articles.ax` | TypeScript/Express, Elixir/Phoenix, Go/Gin, Rust/Axum |
| Mini-Redis RESP parser | `examples/03_resp_parser.ax` | Python, Node.js, Go, Rust |
| Safe math / contract overhead | `examples/01_safe_math.ax` | n/a |

Run `./benchmarks/scripts/run_benchmarks.sh` after building the compiler. It checks each example under `verified-release`, stores each binary and its manifest together under `benchmarks/results/`, and times the executables with Hyperfine or `/usr/bin/time`. Set `AXIOMC` and `AXIOM_RESULTS` to select another compiler or output directory.

These small programs exercise startup and a fixed example workload. They provide no HTTP throughput or tail-latency measurements. [Comparison projects](comparisons/README.md) describe external baselines.
