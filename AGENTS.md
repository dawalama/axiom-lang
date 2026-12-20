# AGENTS.md — Working with Axiom

This repository contains the **Axiom** compiler (`axiomc`), Z3 SMT verifier, Rust/Wasm code generator, and verification benchmarks.

For the full plain-text language reference (syntax, builtins, capabilities, diagnostics), read [`docs/llms.txt`](docs/llms.txt).

## Verification integrity

Missing information, failed verification, unsupported constructs, and internal compiler errors must never count as successful verification. Propagate failures through diagnostics, exit codes, manifests, and CI. Add regression tests for each corrected failure path.

## Canonical Verification Loop

Whenever you write or modify `.ax` files:

1. **Check & prove** under the strict release profile:
   ```bash
   axiomc check <file.ax> --profile=verified-release --format=json
   ```
2. **Check specification compatibility** against the baseline:
   ```bash
   axiomc diff <base.ax> <file.ax> --format=json
   ```
   - Never tighten `requires(...)`, weaken `ensures(...)`, or add `cap` parameters just to make a proof pass.
   - If `spec_approval_required: true` is intentional (a product/policy change), explicitly surface the `axiomc diff` JSON in your PR/response for human approval.
3. **Audit specification adequacy** with parallel mutation testing:
   ```bash
   axiomc audit --mutations <file.ax> --profile=verified-release --format=json
   ```
   - Inspect any surviving mutants. Ignore mathematically equivalent boundary mutants; tighten `ensures(...)` for real behavioral gaps.
4. **Run tests** (if `@test` functions are present):
   ```bash
   axiomc test <file.ax> --profile=verified-release
   ```

## Compiler Development Commands

```bash
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

- All crates target MSRV **Rust 1.85** (`rust-version = "1.85"` in workspace `Cargo.toml`).
- Keep `README.md`, `benchmarks/README.md` and `docs/` in the present tense. Describe supported behavior and limitations. Keep release history and comparisons with older Axiom revisions out of these pages.
- Name the compiler version used for published benchmark results. Rerun the relevant checks with that build before updating the version label.

## Agent benchmark reviews

Use the [benchmark guide](benchmarks/agent-build-eval/README.md) to measure first-attempt
correctness and regressions. Keep experiment notes, model outputs and development
histories local under `benchmarks/agent-build-eval/runs/learning/`. Commit reusable
tests, examples and current guidance. Keep frozen-source replays separate from fresh
model runs. Every three experiments, or sooner when a failure recurs, review whether
the changes share a cause in the language, compiler, guidance or benchmark.
