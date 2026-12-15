# Axiom

**A programming language designed to minimize the cost of generating, verifying, repairing, and maintaining correct software by autonomous agents.**

When AI agents generate code at scale, **correctness debt** — the growing set of assumptions and behaviors nobody has formally established — becomes the bottleneck. Axiom pairs a **probabilistic generator (an LLM agent)** with an **unforgiving deterministic verifier (compiler + Z3 SMT solver)**, enforceable release profiles, semantic diffs, and protected specifications. Programs compile to `#![forbid(unsafe_code)]` native binaries, Rust library crates, or WebAssembly + TypeScript packages.

> **Interactive Visual Explainer:** View the live site at **[dawalama.github.io/axiom-lang](https://dawalama.github.io/axiom-lang/)** (source: [`docs/index.html`](docs/index.html)) for an interactive walkthrough of the compiler pipeline, an AI self-healing loop simulator, benchmark results, and the software readiness roadmap.

---

## Core Principles

- **Explicit error & null safety** — no `null`, no unchecked exceptions, no implicit coercions, no variable shadowing, no discarded non-`Unit` expressions. Every `Option` / `Result` / `enum` match is exhaustive; `?` provides one canonical error-propagation operator.
- **Capability-based purity** — a function without `cap` parameters is provably pure and cannot log, read the clock, touch the filesystem, generate randomness, or access the network/database.
- **SMT-verified contracts, refinements, struct invariants & loop invariants** — `where` refinement types, `struct ... invariant (...)`, `requires`/`ensures` contracts (including `is_ok`/`is_err`/`unwrap_ok` and `is_some`/`is_none`/`unwrap_some` payload specs), division-by-zero, index bounds, `while ... invariant(...) decreases(...)` loops, and opt-in `--prove-overflow` are discharged by a persistent Z3 session (`(push 1)`/`(pop 1)`) with `(ite ...)` branch joins.
- **`@boundary(json)` round-trip trust edges** — annotate a struct with `@boundary(json)` and Axiom generates both `<Struct>_parse_json(raw: Bytes) -> Result[Struct, Str]` (validating JSON shape, nested structs, `List[T]`, `Option[T]`, refinements, and struct invariants) and `<Struct>_to_json(val: Struct) -> Str`.
- **Protected specifications & anti-gaming** — `AX-SPEC-001` rejects contradictory/vacuous preconditions, `AX-SPEC-002` warns on trivial/tautological postconditions, and `axiomc check-compat <old.ax> <new.ax>` uses Z3 to prove that an edit did not tighten `requires`, weaken `ensures`, or escalate `cap` permissions.
- **Semantic agent API (read, patch, fix)** — `axiomc query <summary|contract|callers|capabilities>`, `axiomc patch --node <id> --expr <expr>`, and deterministic `axiomc fix` let agents operate on the checked program graph instead of brittle text diffs.
- **Multi-file modules & embeddable library targets** — `import "relative/file.ax";` composes multi-file projects, and `axiomc build --target=rust-lib|wasm-pkg` emits safe Rust crates with runtime host boundary precondition guards (`*_checked` fallible wrappers) and 64-bit `bigint` TypeScript `.d.ts` packages for embedding into web & desktop shells.
- **Verified-release profiles & artifact manifests** — `--profile=verified-release` forbids skipping proofs, mandates overflow & termination verification, supports `--compat-base <old.ax>`, and writes `axiom.manifest.json` with SHA-256 hashes of all sources and compiler/solver versions.
- **Semantic PR diffs & staleness-safe patching** — `axiomc diff <old.ax> <new.ax>` reports added/modified/removed functions, Z3 contract preservation, capability deltas, and spec-approval requirements; `axiomc patch --expected-sha256` prevents stale edits.
- **Machine-readable repair loops** — `axiomc check --format=json` emits stable `AX-*` codes, exact AST node IDs, expected predicates, concrete Z3 counterexamples, and `suggested_fix_kind` hints.
- **One canonical form** — explicit types on bindings, parenthesized conditions, explicit `return`s, no ternary, no `++`, no methods — minimizing LLM generation entropy.

---

## 12-Ticket Checkout Evolution Study (Axiom vs. TypeScript vs. Rust)

Three isolated LLM workers implemented the same 12-ticket **E-Commerce Checkout & Loyalty Cart Engine** ([`benchmarks/checkout-evolution/TICKETS.md`](benchmarks/checkout-evolution/TICKETS.md)) and were graded against an independent **36-case hidden adversarial suite** written before any worker ran:

| Metric (12-Ticket Checkout) | TypeScript (`tsc --strict`) | Rust (pure `std`) | Axiom (`--profile=verified-release`) |
| --- | --- | --- | --- |
| **Lines of code** | 398 LOC | 820 LOC *(586 impl + 234 tests, std-only)* | **273 LOC** *(auto `@boundary(json)` + end-to-end contracts)* |
| **Turns: initial build (Tickets 1–11)** | 1 | 1 | **1** *(175 Z3 proofs, 0 retries)* |
| **Turns: Ticket 12 refactor + VIP** | 1 | 1 | **1** *(24/24 contracts preserved via `diff`)* |
| **Check latency (median, 3 runs)** | 537.3 ms | 49.0 ms *(warm `cargo test`)* | **62.6 ms** *(223 Z3 proofs)* &bull; **23.6 ms** `diff` |
| **Hidden adversarial suite (36 cases)** | 36 / 36 | 36 / 36 | **36 / 36** |
| **Static regression catch (6 mutants)** | **0 / 6** *(relies on unit tests)* | **0 / 6** *(relies on unit tests)* | **6 / 6** *(Z3 counterexamples, 0 tests)* |

Try the runnable Rust host app embedding the verified Axiom `checkout_v18` `rust-lib` crate:

```bash
cargo run --offline --manifest-path examples/checkout-app/Cargo.toml
```

### Sequential Evolution Extension (Tickets 13–18, Rust with `serde_json`)

Extending the same checkout engine through 6 additional tickets ([`TICKETS_13_18.md`](benchmarks/checkout-evolution/TICKETS_13_18.md)) against **56 total hidden adversarial cases** and **12 injected business-logic mutants** (with Rust using idiomatic `serde` + `serde_json`):

| Metric (Tickets 1–18 Combined) | TypeScript (`tsc --strict`) | Rust (`serde` + `serde_json`) | Axiom (`--profile=verified-release`) |
| --- | --- | --- | --- |
| **Implementation + test LOC** | 509 + 329 = **838 LOC** | 289 + 354 = **643 LOC** | **390 LOC** *(332 static Z3 proofs, 0 test LOC)* |
| **Hidden adversarial suite** | 56 / 56 | 56 / 56 | **56 / 56** |
| **Retries on Tickets 13–18** | **0** *(1 batch check)* | **0** *(1 batch check)* | **0** *(6/6 tickets first-shot, 1 check per ticket)* |
| **Mutants caught statically (12)** | 0 / 12 | 0 / 12 | **12 / 12** *(universal Z3 proofs)* |
| **Mutants caught by unit tests (12)** | 11 / 12 *(329 test LOC)* | **12 / 12** *(354 test LOC)* | — *(0 test LOC)* |
| **Mutants escaping entire pipeline** | **1 / 12 escaped** *(`M3_tax_includes_shipping`)* | **0 / 12 escaped** | **0 / 12 escaped** |
| **Contract preservation (`v12 -> v18`)** | — | — | **28 / 28 preserved** (`axiomc diff`) |

---

## Initial 5-Task Smoke Test (Axiom vs. TypeScript vs. Rust)

An initial 5-task smoke test (ledger transfer with conservation of funds, JSON article boundary parsing, pure rate-limit quota, bounds-checked byte tokenization, and invoice discount/tax) in [`benchmarks/llm-eval/`](benchmarks/llm-eval/) — a broader 8-step Software Evolution Benchmark (including Dafny, idiomatic Rust+serde, and TypeScript+Zod) is planned next:

| Metric (5 Tasks) | TypeScript (`tsc --strict`) | Rust (`rustc` std-only) | Axiom (`axiomc + Z3`) |
| --- | --- | --- | --- |
| **Lines of code** | 195 LOC | 427 LOC *(manual JSON parser)* | **174 LOC** *(auto `@boundary(json)` + `?`)* |
| **Check latency (median, 3 runs)** | 467.9 ms | 78.8 ms | **19.6 ms** *(21 Z3 proofs, persistent session)* |
| **Turns to pass checker** | 1 | 1 | **1** *(all 21 proofs on first check)* |
| **Static invariants proved** | Types only | Types + memory safety | **21 Z3 proofs** *(funds, bounds, refinements, purity, termination)* |
| **Adversarial bugs surviving check** | **4 / 14 failed** *(fractional cents/window/subtotal, unsafe int overflow)* | **0 / 12 failed** | **0 logic/bounds/purity bugs** *(overflow runtime-checked)* |

---

## Quickstart

```bash
# Z3 is required for SMT proofs (type/effect checks still run without it).
brew install z3            # macOS
# sudo apt-get install z3  # Debian/Ubuntu

# Run the full test suite (91 tests: 84 unit + 7 integration tests including verified-release evolution, differential runtime, host boundary enforcement, and @test runner)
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
axiomc check <file.ax|file.ax.json> [--profile=dev|verified-release] [--compat-base <old.ax>] [--format=json] [--no-proofs] [--strict-termination] [--prove-overflow] [--timeout-ms N]
axiomc check-compat <old.ax> <new.ax> [--format=json] [--timeout-ms N]
axiomc diff <old.ax> <new.ax> [--format=json] [--timeout-ms N]
axiomc query <summary|contract|callers|capabilities> <file.ax> [fn_name]
axiomc patch <file.ax> --node <node_id> --expr <expr> [--expected-sha256 <hex>] [--in-place] [--format=json]
axiomc fix <file.ax> [--in-place] [--format=json]
axiomc ast   <file.ax|file.ax.json>
axiomc build <file> [--profile=dev|verified-release] [--compat-base <old.ax>] [--target=native|wasm|rust-lib|wasm-pkg] [--out-dir DIR] [--skip-proofs] [--prove-overflow]
axiomc run   <file>
axiomc test  <file> [--profile=dev|verified-release] [--format=json] [--no-proofs]
```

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
- **Control flow**: `if (cond) { ... } else { ... }`, `while (cond) decreases (metric) { ... }`, `for item in (items) { ... }`, exhaustive `match (value) { ... }`, `?` error propagation, explicit `return`.
- **Capabilities**: `Logger` (`log`, `log_warn`), `Clock` (`clock_now`), `FsRead` (`fs_read`), `FsWrite` (`fs_write`), `Random` (`random_u64`), plus capability tokens for `DbRead`, `DbWrite`, `NetHttp`, `NetListen`.
- **Regions**: `region r` parameters, `region r { ... }` blocks, `own[r] T` / `borrow[r] T` with static escape checks on returns and outer-variable assignments (`AX-REGION-002`).

---

## Software Readiness Matrix

| Status | Categories |
| --- | --- |
| **Ready Today** | Verified core libraries (`--target=rust-lib\|wasm-pkg` with `index.d.ts` + `axiom.manifest.json`), multi-file domain & business logic engines (billing/ledger math, quotas, authz policies, accumulating `while ... invariant(...)` loops), nested `@boundary(json)` validators, pure byte/text parsers, local CLI & file-processing tools (`FsRead`/`FsWrite`/`Clock`/`Random`/`Map`), AI agent verification & semantic-diff workflows. |
| **Almost Ready (Next Up)** | Multi-file generic data pipelines (needs user-defined generics, closures, `break`/`continue`), cross-language multi-model evolution benchmarks against Dafny & Verus. |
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

- No user-defined generics, traits, closures, or `break`/`continue` yet.
- Static integer overflow proofs are opt-in via `--prove-overflow`; by default, overflow is checked at runtime.
- Region types are enforced statically (scope + return/assignment escape) and erased to heap `.clone()` in generated Rust.
- `NetHttp`, `NetListen`, `DbRead`, and `DbWrite` capability tokens do not yet have runtime builtins.
- `--target=wasm` requires the `wasm32-unknown-unknown` Rust target (`rustup target add wasm32-unknown-unknown`).

## License

Apache-2.0.
