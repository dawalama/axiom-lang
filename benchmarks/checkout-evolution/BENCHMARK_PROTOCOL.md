# Symmetrical Sequential Evolution Benchmark Protocol (Tickets 19–24)

## Toolchain and scope

The [Axiom v0.9.0 benchmark](../README.md) checks the committed programs, runs the 72 runtime cases against freshly generated Rust libraries and evaluates the curated mutations. The sequential experiment below also measures agent attempts and retries. Those measurements require running the implementation tasks.

For a sequential experiment, record the output of `axiomc --version`, `z3 --version`, `rustc --version`, `tsc --version` and `node --version`. Keep the toolchains fixed throughout all tickets.

## Four Experimental Arms
1. **Axiom (Full Verification)**: `--profile=verified-release --compat-base <prev>` after every ticket.
2. **Axiom Ablation (`--no-proofs`)**: Types + capabilities + regions only, no SMT contract verification (isolates language ergonomics vs. formal verification).
3. **Rust (`serde` + `serde_json` + unit tests)**: `cargo test --offline` after every ticket.
4. **TypeScript (`tsc --strict` + unit tests)**: `tsc --strict` + `node unit_tests.js` after every ticket.

## Symmetrical Procedure
For each arm, starting from the verified Ticket 18 baseline:
1. Implement **one ticket at a time** (19 -> 20 -> 21 -> 22 -> 23 -> 24).
2. Run the arm's verification/test gate **after every single ticket** (so minimum checks = 6 for every arm).
3. Record exact attempts/retries per ticket, implementation LOC, test LOC, and Z3 proof counts.
4. Never inspect `benchmarks/checkout-evolution/hidden_tests/`.

## Independent Evaluation
After all 4 arms complete Ticket 24:
1. Run the **independent 16-case hidden adversarial suite** (`adversarial_19_24.json`, written before any worker ran) + all 56 prior cases (**72 total hidden cases**).
2. Inject **6 independent regression mutants** (M13–M18, including an **existing-entry Map corruption mutant** testing frame conditions) into all 4 arms and record:
   - Caught statically
   - Caught dynamically by unit tests
   - Escaped entire pipeline
