---
name: axiom-audit
description: Formally model and audit a high-stakes component from an existing TypeScript, Rust, Go, or Python repository using Axiom and Z3 SMT verification to uncover edge-case bugs, arithmetic overflows, authorization bypasses, and spec gaps.
---

# Axiom Audit Skill

Use this workflow to audit a compact, high-stakes component (authorization, billing, rate limiting, policy evaluation, state transitions, path/input validation, scheduling, or parsers) in an existing codebase without rewriting the whole application.

## Prerequisites

- Read `docs/llms.txt` (or `https://dawalama.github.io/axiom-lang/llms.txt`) for Axiom's canonical syntax, builtins, capabilities, and diagnostic codes.
- Ensure `axiomc` and `z3` are available on `PATH` (or built via `cargo build -p axiom-cli`).

## 5-Step Audit Loop

### 1. Select & Scope the Target
- Pick a single cohesive module or set of pure/decision functions (typically 50–300 LOC in the original codebase) where subtle bugs have high impact:
  - Access control / RBAC / permission checks / token & session validation
  - Path/URL/input sanitization or trust-boundary checks
  - Financial math, quotas, rate limits, retry/backoff, or scoring rules
  - State machines, workflow transitions, or idempotency ledgers
- Explicitly write down:
  - Target repo path & pinned git commit (`git rev-parse --short HEAD`)
  - Exact source files and functions being modeled
  - What is **in scope** and what is **out of scope** (e.g., network I/O, regex engines, external DBs)

### 2. Write the Axiom Model & Intended Contracts
- Create a self-contained `.ax` file expressing:
  - **Refinement types** (`where (...)`) and **struct invariants** (`invariant (...)`) for the domain inputs and state.
  - **Intended behavioral contracts** (`requires (...)`, `ensures (...)`) capturing the security/correctness properties the original code *ought* to satisfy.
  - **Faithful logic** mirroring the original implementation first (so Z3 can find where the implementation violates the intended contract!).
- Run strict verification:
  ```bash
  axiomc check <audit.ax> --profile=verified-release --format=json
  ```
- **Every Z3 failure (`AX-PROOF-*`) with a `solver_counterexample` is a concrete candidate bug!**
  - Test the exact counterexample input directly against the original codebase before assuming it's a bug.
  - Separate:
    1. **Reproduced bugs** (original code panics, overflows, bypasses a guard, or returns a wrong result on a valid input).
    2. **Unstated domain assumptions** (original code relies on an implicit precondition; document it and add it to `requires`/`where` only after verifying callers enforce it).

### 3. Audit Specification Adequacy
- Once the verified `.ax` model passes `--profile=verified-release`, run mutation testing to verify your contracts are strong enough to catch real regressions:
  ```bash
  axiomc audit --mutations <audit.ax> --profile=verified-release --format=json
  ```
- Inspect surviving mutants. Ignore mathematically equivalent boundary mutants; tighten `ensures(...)` for real behavioral gaps.

### 4. Differential Verification Against the Original Code
- Compile the verified `.ax` model to a Rust library (`axiomc build <audit.ax> --profile=verified-release --target=rust-lib --out-dir <tmp>`) or run `@test` cases (`axiomc test <audit.ax> --profile=verified-release`).
- Run the **same test vectors** (ordinary cases + boundary inputs + Z3 counterexamples) against both the original implementation and the verified Axiom model.
- Record:
  - Exact upstream commit hash & `axiomc --version`
  - Ordinary cases matched (`N/N`)
  - Edge-case divergences reproduced directly in the original implementation

### 5. Deliver a Grounded Audit Report
Always structure the final report with:
1. **Scope & Provenance:** Target files, commit hash, modeled domain bounds, and what was excluded.
2. **Reproduced Findings:** Exact input, expected behavior (per contract), actual behavior in the original code, and severity/impact.
3. **Semantic Differences / Unstated Assumptions:** Behaviors that are intentional by design in the original code vs. strict Axiom invariants.
4. **Verification Summary:** Z3 proof count, mutation coverage, and differential match count.
5. **Recommended Fixes:** Minimal, concrete patches to the original codebase (or embedding the verified `.ax` core via `rust-lib`/`wasm-pkg`).
