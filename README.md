# Axiom v0.10.0

Axiom is a programming language for AI agents. State what a function must return,
then use the compiler and Z3 to check that the implementation satisfies that
contract for every allowed input. Axiom compiles to Rust libraries, native binaries
and WebAssembly.

## Express the intended result

The median of three numbers lies between every pair of inputs, including the
endpoints. For `9, 2, 4`, the intervals are `[2, 9]`, `[2, 4]` and `[4, 9]`.
Only `4` belongs to all three.

```axiom
fn between(x: U64, a: U64, b: U64) -> Bool =
    (a <= x and x <= b) or (b <= x and x <= a);

pub fn median(a: U64, b: U64, c: U64) -> U64
    ensures (between(result, a, b))
    ensures (between(result, b, c))
    ensures (between(result, a, c))
{
    if (between(a, b, c)) { return a; }
    if (between(b, a, c)) { return b; }
    return c;
}
```

A predicate such as `between` defines both executable code and the exact guarantee
available to callers. The [block-bodied example](examples/04_median.ax) spells out
that guarantee and tests ties and the largest `U64`. Check the rule against
independent examples to confirm it expresses the intended behavior.

[Documentation](https://dawalama.github.io/axiom-lang/) · [Agent reference](docs/llms.txt) · [Contributor guide](AGENTS.md) · [Audit skill](skills/axiom-audit/SKILL.md) · [CI action](.github/actions/axiom-verify/action.yml)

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

## Benchmarks

The [agent benchmark](benchmarks/agent-build-eval/README.md) measures first-attempt correctness, repairs and regressions in Axiom, Python, TypeScript and Rust.
The [verification benchmarks](benchmarks/README.md) exercise contract checks and compare compiled behavior with reference implementations.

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
benchmarks/           verification and agent evaluation scripts
docs/                 interactive HTML explainer (docs/index.html)
```

---

## License

Apache-2.0.
