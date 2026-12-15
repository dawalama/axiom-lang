# Benchmarks

## Verification cost and regression detection

The [paired sample](verification-sample.jsonl) compares debug builds of `8da286c` and the current compiler on the same six inputs under `verified-release`. Each row reports the median of three checks per compiler, alternating order. Times include compiler startup, the Python measurement proxy and Z3. The host uses macOS, Rust 1.94.1, Python 3.14.3 and Z3 5.5.0.

| Input | 8da286c (s) | Current (s) | Baseline SMT bytes | Current SMT bytes | Obligations proved |
| --- | ---: | ---: | ---: | ---: | ---: |
| [checkout_v24.ax](checkout-evolution/axiom/checkout_v24.ax) | 0.705 | 0.520 | 5,190,020 | 774,071 | 478 → 558 |
| [workflow_v8.ax](workflow-eval/axiom/workflow_v8.ax) | 0.276 | 0.262 | 127,702 | 62,750 | 47 → 67 |
| [step8_policy_change.ax](evolution-eval/step8_policy_change.ax) | 0.261 | 0.253 | 181,144 | 69,977 | 59 → 59 |
| [calendar.ax](dayjs-audit/calendar.ax) | 1.375 | 0.553 | 12,102,742 | 1,697,007 | 490 → 490 |
| [gcra.ax](governor-audit/gcra.ax) | 0.526 | 0.337 | 2,707,837 | 382,131 | 198 → 260 |
| [semver.ax](semver-audit/semver.ax) | 11.573 | 2.727 | 145,121,984 | 17,970,907 | 295 → 713 |
| **Total** | **14.716** | **4.652** | **165,431,429** | **20,956,843** | **1,567 → 2,147** |

The sum of medians drops by 68%. SemVer accounts for most of the difference. Z3 receives 2,368 queries across the six inputs, up from 1,788. Reusing common assumptions reduces the amount of repeated text, and successful proofs need no model requests. Both compilers report zero failed and zero unknown obligations. More obligations reflect additional checks, including variant checks before extraction. Proof counts alone do not measure specification quality.

The checkout and workflow runners detect 18/18 and 6/6 curated regressions respectively with both compilers. The checkout control with proofs disabled detects 0/6. These results cover the Axiom verification step. Historical agent retries and hidden tests belong to their original studies.

### Reproduce the measurements

From the repository root, build the baseline in an isolated directory. The comparison uses the same working-tree inputs for both compilers.

```bash
cargo build -p axiom-cli
baseline="$(mktemp -d)"
git archive 8da286c | tar -x -C "$baseline"
cargo build --manifest-path "$baseline/Cargo.toml" -p axiom-cli
python3 benchmarks/measure_smt.py --suite --runs 3 --baseline "$baseline/target/debug/axiomc"
python3 -B benchmarks/checkout-evolution/run_mutants.py
python3 -B benchmarks/workflow-eval/run_mutants.py --axiom-only
```

For one input, use `python3 benchmarks/measure_smt.py benchmarks/semver-audit/semver.ax`. The JSON includes total solver queries, proved obligations, bytes sent, longest line and model requests.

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
