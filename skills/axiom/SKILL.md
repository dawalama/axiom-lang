---
name: axiom
description: Write, verify, audit, and integrate provably correct Axiom (.ax) modules with Z3 SMT proofs, contract diff governance, mutation auditing, and Rust/WASM/CLI scaffolding.
---

# Axiom Skill

Use this skill whenever the user asks to write, modify, verify, scaffold, or integrate an Axiom (`.ax`) module—whether as a standalone CLI, a verified Rust library (`rust-lib`), or a WebAssembly package (`wasm-pkg`).

## 1. Ground Yourself in the Language Reference

Before writing `.ax` code, read the plain-text reference:
- Local repo: `docs/llms.txt`
- Online: `https://dawalama.github.io/axiom-lang/llms.txt`

Verify the toolchain is installed:
```bash
axiomc --version
z3 --version
```
From a trusted Axiom checkout with Rust and Z3 installed, build the CLI:
```bash
cargo build --locked -p axiom-cli
export PATH="$PWD/target/debug:$PATH"
```

## 2. Scaffold a New Project

Choose one template. Run the generated README commands from the new directory.
```bash
axiomc init my-rules --template cli        # standalone native program
axiomc init my-rules --template rust-lib   # verified Rust library + Cargo harness
axiomc init my-rules --template wasm-pkg   # verified WebAssembly package + JS wrapper
```

## 3. Canonical Verification Loop

Every time you create or edit an `.ax` file, run this loop until every step passes cleanly:

1. **Prove contracts under the strict release profile:**
   ```bash
   axiomc check <file.ax> --profile=verified-release --format=json
   ```
   - Inspect any `AX-PROOF-*` diagnostic and its `solver_counterexample`.
   - Fix the implementation—never weaken `ensures(...)`, tighten `requires(...)`, or add `cap` parameters just to make a proof pass.

2. **Check specification compatibility (when modifying an existing file):**
   ```bash
   axiomc diff <base.ax> <file.ax> --format=json
   ```
   - If `spec_approval_required: true`, surface the `axiomc diff` JSON to the user for explicit approval.
   - For a full governance check (proofs + contract diff + caller verification + mutation audit):
     ```bash
     axiomc review <file.ax> --base <base.ax> --format=json
     ```

3. **Audit contract strength with mutation testing:**
   ```bash
   axiomc audit --mutations <file.ax> --profile=verified-release --format=json
   ```
   - Inspect surviving mutants. Ignore mathematically equivalent boundary mutants; tighten `ensures(...)` for real behavioral gaps.

4. **Run `@test` cases (if present):**
   ```bash
   axiomc test <file.ax> --profile=verified-release
   ```

## 4. Build & Integrate with the Host Application

Keep networking, databases, and UI in the host language; keep high-stakes rules, state transitions, and invariants in Axiom:

- **Rust library:** `axiomc build <file.ax> --profile=verified-release --target=rust-lib --out-dir <dir>`
- **WebAssembly package:** `axiomc build <file.ax> --profile=verified-release --target=wasm-pkg --out-dir <dir>`
- **Native binary:** `axiomc build <file.ax> --profile=verified-release --target=native --out-dir <dir>`

## 5. Verification Integrity Rules

- Never report verification as passing if `failed > 0`, `unknown > 0`, or the command exited non-zero.
- Report exact proof counts (`proved`, `failed`, `unknown`), mutation coverage, and any `spec_approval_required` changes in your final summary.
