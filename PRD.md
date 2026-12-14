# Axiom v0.1 - Product Requirements (condensed)

The authoritative long-form PRD lives in the project history; this file records
the v0.1 requirements the implementation is measured against.

## Vision

A programming language optimised for AI code generation, mathematical
correctness and peak hardware efficiency: a probabilistic generator paired
with an unforgiving deterministic verifier.

## Success criteria

1. Zero silent failures - no `null`, no uncaught exceptions, no implicit
   coercions.
2. Capability-based security - I/O, logging and networking only via explicit
   `cap` parameters.
3. Zero-GC resource efficiency - deterministic region/arena memory with O(1)
   bulk deallocation.
4. AI closed-loop self-healing - structured JSON diagnostics with stable codes
   and counterexamples.
5. Real-world benchmark parity - RealWorld API slice, RESP parser, TechEmpower
   JSON, compared against Node/Python/Elixir/Go/Rust baselines.

## Architecture

```text
Axiom source (.ax) or canonical AST (.ax.json)
  -> lexer & strict parser                 (Rust)
  -> type & exhaustiveness checker         (Rust)
  -> capability & region/borrow checker    (Rust)
  -> refinement proof engine (SMT-LIB2 -> Z3 subprocess)
  -> proof ok:  safe-Rust codegen (bumpalo arenas) -> native / wasm32
  -> proof fail: JSON diagnostics with AST node + Z3 counterexample
```

Compiler implementation language: Rust (`axiomc`). Solver: Z3 over
stdin/stdout SMT-LIB2 (no FFI). v0.1 target: `#![forbid(unsafe_code)]` Rust with
`bumpalo` for regions, compiled by `rustc`/`cargo` to native and
`wasm32-unknown-unknown` / `wasm32-wasip1`.

## Language surface (v0.1)

- Primitives: `U8`, `U32`, `U64`, `I64`, `F64`, `Bool`, `Str`, `Bytes`, `Unit`.
- Composite: `struct`, `enum`, `List[T]`, `Option[T]`, `Result[T, E]`.
- Refinement types: `type UserId = U64 where (self > 0);` restricted to
  decidable SMT theories (linear integer arithmetic, booleans, `utf8_len` /
  `len`).
- Regions: `region r` parameters, `own[r] T`, `borrow[r] T`, `region r { ... }`
  blocks; O(1) deallocation at scope exit.
- Capabilities: `DbRead`, `DbWrite`, `NetHttp`, `NetListen`, `FsRead`,
  `FsWrite`, `Clock`, `Random`, `Logger`, passed down from `main`.
- Contracts: `requires(...)` / `ensures(...)` checked statically; `result`
  names the return value.
- Control flow: explicit-typed `let`, `if/else`, `while` with optional
  `decreases(...)`, `for`, exhaustive `match`, `return`.
- `@boundary(json)` on a struct generates a strict `parse_json` that validates
  JSON shape and all refinement predicates at the boundary.

## Non-negotiables

- No `let x = 5` (type inference), no ternary, no `++`, no implicit returns,
  no operator overloading, no inheritance, no exceptions, no GC.
- Every match on an enum/`Result` handles 100% of variants.
- Generated user code contains no `unsafe`, `unwrap()` or `panic!` outside
  audited runtime primitives.

## Acceptance criteria

- `axiomc check` rejects missing types, unhandled `Result` branches, `null`
  usage and unauthorised capability calls.
- `axiomc ast` emits a lossless JSON AST that `axiomc check` accepts back.
- Integer bounds, division-by-zero and string/bytes length refinements are
  proven or rejected with a Z3 counterexample in JSON.
- 100% of error codes have deterministic `AX-*` ids.
- `axiomc build --target=native` produces a standalone binary and
  `--target=wasm` a valid `.wasm` module.
- Fuzzing 1M+ malformed RESP inputs against the Axiom parser yields 0
  panics/crashes (tracked for the benchmark phase).
