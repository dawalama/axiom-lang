# Axiom v0.9.1

**A programming language designed to minimize the cost of generating, verifying, repairing, and maintaining correct software by autonomous agents.**

When AI agents generate code at scale, **correctness debt** — the growing set of assumptions and behaviors nobody has formally established — becomes the bottleneck. Axiom pairs a **probabilistic generator (an LLM agent)** with an **unforgiving deterministic verifier (compiler + Z3 SMT solver)**, enforceable release profiles, semantic diffs, and protected specifications. Programs compile to `#![forbid(unsafe_code)]` native binaries, Rust library crates, or WebAssembly binaries.

> **Docs, Agent Reference & CI Action:** Live site at **[dawalama.github.io/axiom-lang](https://dawalama.github.io/axiom-lang/)** &bull; plain-text agent reference at **[`docs/llms.txt`](docs/llms.txt)** ([live](https://dawalama.github.io/axiom-lang/llms.txt)) &amp; **[`AGENTS.md`](AGENTS.md)** &bull; codebase audit skill at **[`skills/axiom-audit/SKILL.md`](skills/axiom-audit/SKILL.md)** &bull; reusable GitHub PR gate at **[`.github/actions/axiom-verify`](.github/actions/axiom-verify/action.yml)**.

---

## Core Principles

- **Explicit error & null safety** — no `null`, no unchecked exceptions, no implicit coercions, no variable shadowing, no discarded non-`Unit` expressions. Every `Option` / `Result` / `enum` match is exhaustive; `?` provides one canonical error-propagation operator.
- **Capability-based purity** — a function without `cap` parameters is provably pure and cannot log, read the clock, touch the filesystem, generate randomness, or access the network/database.
- **SMT-verified contracts, refinements, struct invariants & loop invariants** — `where` refinement types, `struct ... invariant (...)`, `requires`/`ensures` contracts (including `is_ok`/`is_err`/`unwrap_ok` and `is_some`/`is_none`/`unwrap_some` payload specs), division-by-zero, index bounds, `while ... invariant(...) decreases(...)` loops, and opt-in `--prove-overflow` are discharged by a persistent Z3 session (`(push 1)`/`(pop 1)`) with `(ite ...)` branch joins.
- **`@boundary(json)` round-trip trust edges** — annotate a struct with `@boundary(json)` and Axiom generates both `<Struct>_parse_json(raw: Bytes) -> Result[Struct, Str]` (validating JSON shape, nested structs, `List[T]`, `Option[T]`, refinements, and struct invariants) and `<Struct>_to_json(val: Struct) -> Str`.
- **Protected specifications & anti-gaming** — `AX-SPEC-001` rejects contradictory/vacuous preconditions, `AX-SPEC-002` warns on trivial/tautological postconditions, `AX-SPEC-003` rejects contradictory/unsatisfiable postconditions, and `axiomc check-compat <old.ax> <new.ax>` uses Z3 to prove that an edit did not tighten `requires`, weaken `ensures`, or escalate `cap` permissions.
- **Agent tools** — `axiomc query <summary|contract|callers|capabilities>` reads the checked program graph and `axiomc patch --node <id> --expr <expr>` targets a node. `axiomc fix` previews mechanical syntax repairs. Run `axiomc check` under `verified-release` after applying edits.
- **Multi-file modules and host libraries** — `import "relative/file.ax";` composes projects. Only `pub fn` declarations export Axiom functions. The Rust library validates nested values and preconditions at entry, with fallible `*_checked` wrappers for guarded functions. The `wasm-pkg` target adds TypeScript declarations to a Rust scaffold. Producing browser bindings requires a separate build step.
- **Verified-release profiles & artifact manifests** — `--profile=verified-release` fails hard if Z3 is missing (`AX-SMT-001`), forbids skipping proofs, mandates overflow (including `I64::MIN / -1`, `I64::MIN % -1`, `-I64::MIN`) & termination verification, supports `--compat-base <old.ax>`, and writes `axiom.manifest.json` with SHA-256 hashes of all sources and compiler/solver versions.
- **Semantic PR diffs & staleness-safe patching** — `axiomc diff <old.ax> <new.ax>` reports added/modified/removed functions, Z3 contract preservation, capability deltas, and spec-approval requirements; `axiomc patch --expected-sha256` prevents stale edits.
- **Machine-readable repair loops** — `axiomc check --format=json` emits stable `AX-*` codes, exact AST node IDs, expected predicates, concrete Z3 counterexamples, and `suggested_fix_kind` hints.
- **Local type inference** — signatures are explicit. A local such as `let n = list_len(xs);` takes its initializer’s type. Annotate ambiguous values such as `let i: U64 = 0;` and `let ys: List[U64] = list_new();`.

---

## Benchmarks

The [agent build pilot](benchmarks/agent-build-eval/RESULTS.md) measures correctness, repairs, time and tokens on two evolving components. Across 20 Codex trials per language, all three stages pass in 6 Axiom 0.9.1 trials, 17 Python trials, 14 TypeScript trials and 20 Rust trials. A separate Grok pilot with an experimental Axiom 0.9.1 build records 6/10 for Axiom, 10/10 for Python, 5/10 for TypeScript and 9/10 for Rust. The report separates compiler replays from model runs.

### Curated regression tests

All three implementations pass 72 checkout cases and 30 workflow cases. We then introduce one regression at a time. The table shows where each implementation catches the changes.

| Axiom v0.9.0 benchmark | Axiom verification | Rust unit tests | TypeScript unit tests |
| --- | ---: | ---: | ---: |
| [Checkout](benchmarks/checkout-evolution/axiom/checkout_v24.ax) | 18/18 | 18/18 | 17/18 |
| [Workflow](benchmarks/workflow-eval/axiom/workflow_v8.ax) | 6/6 | 6/6 | 6/6 |

With proofs disabled, the checkout control passes the same 72 cases and misses all six regressions in its subset. The [sample ledger](benchmarks/README.md#contract-compatibility) shows how to check transfer and fee contracts. The [library audits](benchmarks/README.md#upstream-behavior) compare generated Rust with pinned versions of Day.js, node-semver and Governor on 1,677 ordinary inputs and check edge cases separately.

[Run the benchmarks](benchmarks/README.md) or [try the Rust checkout app](examples/checkout-app/README.md).

---

## Quickstart

Install Git and [Rust 1.85 or later with Cargo](https://rustup.rs/). Install Z3 with `brew install z3` on macOS or `sudo apt update && sudo apt install z3` on Debian or Ubuntu.

```bash
git clone https://github.com/dawalama/axiom-lang.git
cd axiom-lang
cargo build -p axiom-cli
./target/debug/axiomc check examples/01_safe_math.ax --profile=verified-release
```

Expected output for the safe math example

```text
verification: 13 proved, 0 failed, 0 unknown
examples/01_safe_math.ax: ok
```

[Copy a starter prompt](https://dawalama.github.io/axiom-lang/guide.html#agent-prompt) or [browse the examples](https://dawalama.github.io/axiom-lang/guide.html#examples).

---

## CLI

```text
axiomc check <file.ax> [--profile=dev|verified-release] [--compat-base <old.ax>] [--format=json|agent] [--no-proofs] [--strict-termination] [--prove-overflow] [--timeout-ms N]
axiomc check-compat <old.ax> <new.ax> [--format=json] [--timeout-ms N]
axiomc diff <old.ax> <new.ax> [--format=json] [--timeout-ms N]
axiomc query <summary|contract|callers|capabilities> <file.ax> [fn_name]
axiomc patch <file.ax> --node <node_id> --expr <expr> [--expected-sha256 <hex>] [--in-place] [--format=json]
axiomc fix <file.ax> [--in-place] [--format=json]
axiomc ast   <file.ax>
axiomc build <file> [--profile=dev|verified-release] [--compat-base <old.ax>] [--target=native|wasm|rust-lib|wasm-pkg] [--out-dir DIR] [--skip-proofs] [--prove-overflow]
axiomc run   <file>
axiomc test  <file> [--profile=dev|verified-release] [--format=json] [--no-proofs]
axiomc audit --mutations <file.ax> [--profile=dev|verified-release] [--limit N] [--min-coverage=PCT] [--fail-on-survivors] [--format=json]
```

For an agent repair loop, use `axiomc check file.ax --profile=verified-release --format=agent`. Compact JSON keeps the verdict, proof totals and verification manifest, lists public functions lacking postconditions, and shows up to two diagnostics with counts of omissions. Use `--format=json` for full evidence.

All compilation inputs and imports are `.ax` source. Use `axiomc ast` to inspect JSON. Verification and compatibility require Z3. Use `--no-proofs` in dev for explicit type and effect checks only.

The compatibility gate compares parameter and return predicates, including direct struct invariants. A completed `diff` returns 0 for preservation or 1 for a contract change. Check both the exit code and `comparison_complete` before relying on `spec_approval_required`. An incomplete comparison cannot be approved as a contract change.

Mutation coverage counts killed mutants over all attempted mutants. Strict audits and threshold gates fail on any inconclusive result. Coverage thresholds use the unrounded percentage.

Example JSON diagnostic:

```json
{
  "status": "error",
  "diagnostics": [
    {
      "id": "AX-PROOF-004",
      "category": "refinement_violation",
      "severity": "error",
      "location": { "file": "examples/x.ax", "ast_node_id": 12, "line": 3, "column": 43 },
      "message": "Cannot prove refinement predicate `utf8_len(self) >= 1`.",
      "expected_predicate": "utf8_len(self) >= 1",
      "solver_counterexample": { "raw": "Str!val!0", "utf8_len": 0 },
      "suggested_fix_kind": "add_guard_or_narrow_input_type"
    }
  ],
  "verification": { "proved": 0, "failed": 1, "unknown": 0, "solver": "Z3" }
}
```

---

## Language Tour

```axiom
type Title = Str where (utf8_len(self) >= 1 and utf8_len(self) <= 200);
type UserId = U64 where (self > 0);
type Slug = Str where (utf8_len(self) >= 1);

@boundary(json)
struct ArticleInput {
    title: Title,
    body: Str,
    author_id: UserId,
}

fn parse_and_slug(raw: Bytes) -> Result[Slug, Str] {
    let input: ArticleInput = ArticleInput_parse_json(raw)?;
    let suffix: Str = u64_to_str(input.author_id);
    return Ok(str_append(input.title, suffix));
}

fn main(cap log: Logger, cap clk: Clock) -> Unit {
    let now: I64 = clock_now();
    let counts: Map[Str, U64] = map_new();
    counts = map_insert(counts, "ok", 1);
    log(int_to_str(now));
    return ();
}
```

- **Types**: `U8`, `U32`, `U64`, `I64`, `F64`, `Bool`, `Str`, `Bytes`, `Unit`, `List[T]`, `Map[K, V]`, `Option[T]`, `Result[T, E]`, `struct`, `enum`, and refined `type Alias = Base where (predicate);`.
- **Maps & quantifier-free specs**: `map_new()`, `map_insert(m, k, v)`, `map_remove(m, k)`, `map_contains(m, k) -> Bool`, `map_get(m, k) -> Option[V]` (unwrap with `is_some(x)` / `unwrap_some(x)`), and `map_len(m) -> U64`. Express exact Map frame conditions with quantifier-free equality (`updated == map_insert(m, k, v)`) rather than `forall`.
- **Control flow**: `if (cond) { ... } else if (cond) { ... } else { ... }`, `while (cond) invariant (pred) decreases (metric) { ... }`, `for item in (items) { ... }`, `break`/`continue`, exhaustive `match (value) { Pat => { ... } }` (trailing comma optional), `?` error propagation, explicit `return`.
- **Transition tables** use `match (event, state) { (7, 1) => { next = 2; }, _ => {} }`. Use two integer variables, up to 32 distinct literal pairs and a required fallback. See [pair matching](docs/llms.txt).
- **Capabilities**: `Logger` (`log`, `log_warn`), `Clock` (`clock_now`), `FsRead` (`fs_read`), `FsWrite` (`fs_write`), `Random` (`random_u64`), plus capability tokens for `DbRead`, `DbWrite`, `NetHttp`, `NetListen`.
- **Regions**: `region r` parameters, `region r { ... }` blocks, `own[r] T` / `borrow[r] T` with static escape checks on returns and outer-variable assignments (`AX-REGION-002`).

---

## Verification scope

- **Trust boundary** — Verification relies on parsing, typing, effects, SMT translation, Z3, Rust lowering, runtime builtins and the Rust toolchain. The CLI selects inputs and profiles and reports the results. Host guards check input contracts. Differential tests sample agreement between the verifier and generated code.
- **Assertions and extraction** — The verifier proves `assert` before using its condition. Private `@test` functions run assertions at runtime and cannot be called from Axiom code. Extraction requires a proof of `is_ok` or `is_some`. Contracts, type predicates, invariants, and termination metrics must be pure.
- **Floating-point (`F64`)**: `F64` is modeled as an uninterpreted sort in SMT and rejected inside contracts, refinements, and loop invariants (`AX-SMT-004`) because IEEE-754 rounding does not match exact real arithmetic. Use fixed-point integers (e.g., cents, basis points) for formally verified math.
- **Recursion**: Direct and mutual recursion are detected via the call graph and rejected by the SMT verifier (`AX-PROOF-010`).
- **`for` loops**: `for` loops havoc all variables assigned in their body and do not yet accept loop invariants; use `while (...) invariant (...) decreases (...)` when post-loop invariants are required.
- **Regions**: Region scoping and non-escape rules are statically verified (`AX-REGION-002`); runtime Rust codegen currently lowers region-owned values via `.clone()`.
- **Release solver requirement**: `--profile=verified-release` requires Z3 on `PATH` and fails closed (`AX-SMT-001`) without emitting a manifest if Z3 is unavailable.

---

## Software Readiness Matrix

| Status | Categories |
| --- | --- |
| **Supported** | Verified Rust libraries (`--target=rust-lib` with `axiom.manifest.json`), multi-file domain & business logic engines (billing/ledger math, quotas, authz policies, accumulating `while ... invariant(...)` loops), nested `@boundary(json)` validators, pure byte/text parsers, local CLI & file-processing tools (`FsRead`/`FsWrite`/`Clock`/`Random`/`Map`), AI agent verification & semantic-diff workflows. |
| **Unsupported** | Standalone web and database services, browser and desktop interfaces, concurrent processing, and zero-copy pipelines. |

---

## Language and build limits

- User-defined generics, traits, and closures are unsupported.
- The dev profile checks integer overflow at runtime unless `--prove-overflow` is set. The verified release profile requires static overflow proofs.
- `NetHttp`, `NetListen`, `DbRead`, and `DbWrite` have no runtime builtins.
- `--target=wasm` requires the `wasm32-unknown-unknown` Rust target (`rustup target add wasm32-unknown-unknown`).

## Repository Layout

```text
crates/
  axiom-ast/          syntax tree, expression traversal, JSON output, diagnostics
  axiom-parser/       strict canonical-form parser (.ax)
  axiom-types/        name resolution, type checking, typed expression operations
  axiom-effects/      capability purity + region scope & escape checking
  axiom-smt/          SMT-LIB2 lowering, (ite) joins, persistent Z3 session
  axiom-codegen-rust/ transpiler to #![forbid(unsafe_code)] safe Rust
  axiom-cli/          `axiomc` CLI (check, ast, build, run with offline Cargo)
runtime/axiom-rt/     bumpalo arenas, capability tokens, checked math, JSON boundary
examples/             verified, compiled, and runnable Axiom programs
benchmarks/           LLM eval (Axiom vs TS vs Rust) & measurement scripts
docs/                 interactive HTML explainer (docs/index.html)
```

---

## License

Apache-2.0.
