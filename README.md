# Axiom

**A programming language designed to minimize the cost of generating, verifying, repairing, and maintaining correct software by autonomous agents.**

When AI agents generate code at scale, **correctness debt** — the growing set of assumptions and behaviors nobody has formally established — becomes the bottleneck. Axiom pairs a **probabilistic generator (an LLM agent)** with an **unforgiving deterministic verifier (compiler + Z3 SMT solver)**, enforceable release profiles, semantic diffs, and protected specifications. Programs compile to `#![forbid(unsafe_code)]` native binaries, Rust library crates, or WebAssembly binaries.

> **Docs, Agent Reference & CI Action:** Live site at **[dawalama.github.io/axiom-lang](https://dawalama.github.io/axiom-lang/)** &bull; plain-text agent reference at **[`docs/llms.txt`](docs/llms.txt)** ([live](https://dawalama.github.io/axiom-lang/llms.txt)) &amp; **[`AGENTS.md`](AGENTS.md)** &bull; reusable GitHub PR gate at **[`.github/actions/axiom-verify`](.github/actions/axiom-verify/action.yml)**.

---

## Core Principles

- **Explicit error & null safety** — no `null`, no unchecked exceptions, no implicit coercions, no variable shadowing, no discarded non-`Unit` expressions. Every `Option` / `Result` / `enum` match is exhaustive; `?` provides one canonical error-propagation operator.
- **Capability-based purity** — a function without `cap` parameters is provably pure and cannot log, read the clock, touch the filesystem, generate randomness, or access the network/database.
- **SMT-verified contracts, refinements, struct invariants & loop invariants** — `where` refinement types, `struct ... invariant (...)`, `requires`/`ensures` contracts (including `is_ok`/`is_err`/`unwrap_ok` and `is_some`/`is_none`/`unwrap_some` payload specs), division-by-zero, index bounds, `while ... invariant(...) decreases(...)` loops, and opt-in `--prove-overflow` are discharged by a persistent Z3 session (`(push 1)`/`(pop 1)`) with `(ite ...)` branch joins.
- **`@boundary(json)` round-trip trust edges** — annotate a struct with `@boundary(json)` and Axiom generates both `<Struct>_parse_json(raw: Bytes) -> Result[Struct, Str]` (validating JSON shape, nested structs, `List[T]`, `Option[T]`, refinements, and struct invariants) and `<Struct>_to_json(val: Struct) -> Str`.
- **Protected specifications & anti-gaming** — `AX-SPEC-001` rejects contradictory/vacuous preconditions, `AX-SPEC-002` warns on trivial/tautological postconditions, `AX-SPEC-003` rejects contradictory/unsatisfiable postconditions, and `axiomc check-compat <old.ax> <new.ax>` uses Z3 to prove that an edit did not tighten `requires`, weaken `ensures`, or escalate `cap` permissions.
- **Semantic agent API (read, patch, fix)** — `axiomc query <summary|contract|callers|capabilities>`, `axiomc patch --node <id> --expr <expr>`, and deterministic `axiomc fix` let agents operate on the checked program graph instead of brittle text diffs.
- **Multi-file modules and host libraries** — `import "relative/file.ax";` composes projects. Only `pub fn` declarations export Axiom functions. The Rust library validates nested values and preconditions at entry, with fallible `*_checked` wrappers for guarded functions. The `wasm-pkg` target adds TypeScript declarations to a Rust scaffold. Producing browser bindings requires a separate build step.
- **Verified-release profiles & artifact manifests** — `--profile=verified-release` fails hard if Z3 is missing (`AX-SMT-001`), forbids skipping proofs, mandates overflow (including `I64::MIN / -1`, `I64::MIN % -1`, `-I64::MIN`) & termination verification, supports `--compat-base <old.ax>`, and writes `axiom.manifest.json` with SHA-256 hashes of all sources and compiler/solver versions.
- **Semantic PR diffs & staleness-safe patching** — `axiomc diff <old.ax> <new.ax>` reports added/modified/removed functions, Z3 contract preservation, capability deltas, and spec-approval requirements; `axiomc patch --expected-sha256` prevents stale edits.
- **Machine-readable repair loops** — `axiomc check --format=json` emits stable `AX-*` codes, exact AST node IDs, expected predicates, concrete Z3 counterexamples, and `suggested_fix_kind` hints.
- **One canonical form** — explicit types on bindings, parenthesized conditions, explicit `return`s, no ternary, no `++`, no methods — minimizing LLM generation entropy.

---

## Current verifier measurements

On [six paired checks](benchmarks/README.md), the current compiler sends 21.0 MB to Z3 and proves 2,147 obligations. The same sources at `8da286c` use 165.4 MB for 1,567 obligations. The sum of median check times is 4.65 s versus 14.72 s on one machine, with most of the gain in SemVer. Both versions catch all 24 curated checkout and workflow regressions. [Raw samples](benchmarks/verification-sample.jsonl) include three runs per input and compiler.

## 24-Ticket Symmetrical Checkout Evolution Study (Frozen `v0.6.1`)

Four isolated arms implemented the same 24-ticket **E-Commerce Checkout & Loyalty Cart Engine** ([`BENCHMARK_PROTOCOL.md`](benchmarks/checkout-evolution/BENCHMARK_PROTOCOL.md), [`TICKETS_19_24.md`](benchmarks/checkout-evolution/TICKETS_19_24.md)) — with Tickets 19–24 executed **symmetrically one ticket at a time** against the strictly frozen `v0.6.1` (`322a931`) compiler and graded against **72 independent hidden adversarial cases** and **18 injected mutants** (including Map frame corruption):

| Metric (24-Ticket Checkout Engine) | TypeScript (`tsc --strict`) | Rust (`serde` + `serde_json`) | Axiom Ablation (`--no-proofs`) | Axiom Full (`verified-release`) |
| --- | --- | --- | --- | --- |
| **Implementation + test LOC** | 618 + 520 = **1,138 LOC** | 387 + 554 = **941 LOC** | **497 LOC** *(0 tests)* | **553 LOC** *(478 Z3 proofs, 0 tests)* |
| **Symmetrical T19–24 retries** | **0** *(6/6 checks)* | **0** *(6/6 checks)* | **0** *(6/6 checks)* | **0** *(6/6 checks)* |
| **Hidden adversarial suite** | 72 / 72 | 72 / 72 | 72 / 72 | **72 / 72** |
| **Mutants caught statically (18)** | 0 / 18 | 0 / 18 | 0 / 6 *(T19–24)* | **18 / 18** *(incl. Map frame)* |
| **Mutants caught by unit tests (18)** | 17 / 18 *(520 test LOC)* | **18 / 18** *(554 test LOC)* | — | — *(0 test LOC)* |
| **Mutants escaping entire pipeline** | **1 / 18 escaped** | **0 / 18 escaped** | **6 / 6 escaped** *(T19–24)* | **0 / 18 escaped** |

*(Axiom's `axiomc diff` also proved 40/40 prior contracts preserved across `v18 -> v24`.)*

Try the runnable Rust host app embedding the verified Axiom `checkout_v24` `rust-lib` crate:

```bash
cargo run --offline --manifest-path examples/checkout-app/Cargo.toml
```

### Domain Transfer: Stateful Workflow Orchestration (`flash` Model, Axiom `v0.7`)

Three isolated smaller-model (`flash`) workers implemented an 8-ticket **Stateful Workflow Orchestration Engine** ([`benchmarks/workflow-eval/SPEC.md`](benchmarks/workflow-eval/SPEC.md) — state-machine transitions, retry budgets, idempotent step completion with Map frame preservation, linear backoff caps, JSON boundary validation, and an intentionally conflicting Ticket 8 admin-resume rule) against Axiom `v0.7`, graded against **30 independent hidden cases** and **6 stateful regression mutants** ([`run_mutants.py`](benchmarks/workflow-eval/run_mutants.py)):

| Metric (8-Ticket Workflow Engine · `flash`) | TypeScript (`tsc --strict`) | Rust (`serde_json`) | Axiom (`verified-release`) |
| --- | --- | --- | --- |
| **Implementation + test LOC** | 217 + 184 = **401 LOC** | 150 + 172 = **322 LOC** | **120 LOC** *(47 Z3 proofs, 0 tests)* |
| **`flash` repair cycles** | **0** | **0** | **0** *(v7 & Ticket 8)* |
| **Hidden adversarial suite** | 30 / 30 | 30 / 30 | **30 / 30** |
| **Mutants caught statically (6)** | 0 / 6 | 0 / 6 | **6 / 6** *(incl. Map frame & authz)* |
| **Mutants caught by unit tests (6)** | 6 / 6 *(184 test LOC)* | 6 / 6 *(172 test LOC)* | — *(0 test LOC)* |
| **Mutants escaping entire pipeline** | **0 / 6 escaped** | **0 / 6 escaped** | **0 / 6 escaped** |

*(On Ticket 8's intentional specification conflict, `axiomc diff workflow_v7.ax workflow_v8.ax` flags `can_requeue` with `spec_approval_required: true` and `AX-COMPAT-005` while proving all 7 other functions unchanged and 15/16 prior contracts preserved.)*

### Real-World Open-Source Audits: `day.js`, `node-semver` & `governor`

The scripts check the pinned upstream libraries directly. They also verify bounded Axiom ports and compare generated Rust on 1,677 ordinary cases. Edge cases have separate assertions. Maintainer confirmation remains open.

- [Day.js](benchmarks/dayjs-audit/README.md) matches **520/520** ordinary comparisons. The early-year arithmetic and leap-year observations relate to the pre-existing [#2591](https://github.com/iamkun/dayjs/issues/2591).
- [node-semver](benchmarks/semver-audit/README.md) matches **1,045/1,045** vectors. [#977](https://github.com/npm/node-semver/issues/977) covers invalid increments, numeric prerelease ordering and range boundaries.
- [Governor](benchmarks/governor-audit/README.md) matches **112/112** admission decisions. [#306](https://github.com/boinkor-net/governor/issues/306) covers capacity arithmetic, interval precision and duration truncation. The port rejects inputs outside its bounded domain.

---

## Quickstart

```bash
# Z3 is required for SMT proofs (type/effect checks still run without it).
brew install z3            # macOS
# sudo apt-get install z3  # Debian/Ubuntu

# Run the full test suite
cargo test --workspace

# Build the compiler
cargo build -p axiom-cli

# Verify with machine-readable JSON diagnostics (~18ms)
./target/debug/axiomc check examples/01_safe_math.ax --format=json

# Compile to safe Rust (offline-capable) and execute natively
./target/debug/axiomc run examples/02_realworld_articles.ax
./target/debug/axiomc run examples/03_resp_parser.ax
```

---

## CLI

```text
axiomc check <file.ax> [--profile=dev|verified-release] [--compat-base <old.ax>] [--format=json] [--no-proofs] [--strict-termination] [--prove-overflow] [--timeout-ms N]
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
- **Capabilities**: `Logger` (`log`, `log_warn`), `Clock` (`clock_now`), `FsRead` (`fs_read`), `FsWrite` (`fs_write`), `Random` (`random_u64`), plus capability tokens for `DbRead`, `DbWrite`, `NetHttp`, `NetListen`.
- **Regions**: `region r` parameters, `region r { ... }` blocks, `own[r] T` / `borrow[r] T` with static escape checks on returns and outer-variable assignments (`AX-REGION-002`).

---

## Verification Scope & Known Limitations

- **Trust boundary** — Verification relies on parsing, typing, effects, SMT translation, Z3, Rust lowering, runtime builtins and the Rust toolchain. The CLI selects inputs and profiles and reports the results. Host guards check input contracts. Differential tests sample agreement between the verifier and generated code.
- **Assertions and extraction** — The verifier proves `assert` before using its condition. Private `@test` functions run assertions at runtime and cannot be called from Axiom code. Extraction requires a proof of `is_ok` or `is_some`. Contracts, type predicates, invariants, and termination metrics must be pure.
- **Solver measurements** — Run `python3 benchmarks/measure_smt.py benchmarks/semver-audit/semver.ax` after building the compiler. The report separates proof counts from total solver queries and includes SMT-LIB bytes, elapsed time, and model requests.

- **Floating-point (`F64`)**: `F64` is modeled as an uninterpreted sort in SMT and rejected inside contracts, refinements, and loop invariants (`AX-SMT-004`) because IEEE-754 rounding does not match exact real arithmetic. Use fixed-point integers (e.g., cents, basis points) for formally verified math.
- **Recursion**: Direct and mutual recursion are detected via the call graph and rejected by the SMT verifier (`AX-PROOF-010`) until function-level `decreases` termination clauses are supported.
- **`for` loops**: `for` loops havoc all variables assigned in their body and do not yet accept loop invariants; use `while (...) invariant (...) decreases (...)` when post-loop invariants are required.
- **Regions**: Region scoping and non-escape rules are statically verified (`AX-REGION-002`); runtime Rust codegen currently lowers region-owned values via `.clone()`.
- **Release solver requirement**: `--profile=verified-release` requires Z3 on `PATH` and fails closed (`AX-SMT-001`) without emitting a manifest if Z3 is unavailable.

---

## Software Readiness Matrix

| Status | Categories |
| --- | --- |
| **Ready Today** | Verified Rust libraries (`--target=rust-lib` with `axiom.manifest.json`), multi-file domain & business logic engines (billing/ledger math, quotas, authz policies, accumulating `while ... invariant(...)` loops), nested `@boundary(json)` validators, pure byte/text parsers, local CLI & file-processing tools (`FsRead`/`FsWrite`/`Clock`/`Random`/`Map`), AI agent verification & semantic-diff workflows. |
| **Almost Ready (Next Up)** | Multi-file generic data pipelines (needs user-defined generics and closures), cross-language multi-model evolution benchmarks against Dafny & Verus. |
| **Not Ready Yet** | Full-stack web servers & DB services (`Net*`/`Db*` builtins + async I/O), browser frontend UI apps (JS/DOM interop), native desktop GUI apps (widget/GPU bindings + OS integration), high-throughput zero-copy infra (true bumpalo arena codegen + concurrency), ML/numerical computing. |

---

## Repository Layout

```text
crates/
  axiom-ast/          canonical AST + lossless JSON round-trip + diagnostics
  axiom-parser/       strict canonical-form parser (.ax)
  axiom-types/        name resolution, type & exhaustiveness checking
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

## Current Limitations

- User-defined generics, traits, and closures are unsupported.
- Static integer overflow proofs are opt-in via `--prove-overflow`; by default, overflow is checked at runtime.
- Region types are enforced statically (scope + return/assignment escape) and erased to heap `.clone()` in generated Rust.
- `NetHttp`, `NetListen`, `DbRead`, and `DbWrite` capability tokens do not yet have runtime builtins.
- `--target=wasm` requires the `wasm32-unknown-unknown` Rust target (`rustup target add wasm32-unknown-unknown`).

## License

Apache-2.0.
