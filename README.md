# Axiom 0.12.0

Axiom is a programming language for writing verifiable software with AI agents.
You describe what a function must do. The compiler uses [Z3](https://github.com/Z3Prover/z3)
to check whether the code meets those requirements for every allowed input.

[Get started](#try-it) · [Developer guide](https://dawalama.github.io/axiom-lang/guide.html) · [Search the reference](https://dawalama.github.io/axiom-lang/reference.html) · [Reference for agents](docs/llms.txt) · [Examples](#what-can-i-build)

## What does a proof tell me?

Suppose a customer withdraws $30 from a $100 account. The balance should be $70.
A check that the balance never increases would also accept $0. The `ensures` line says exactly how much must remain.

```axiom
fn withdraw(balance: U64, amount: U64) -> U64
    requires (amount <= balance)
    ensures (result == balance - amount)
{
    return balance - amount;
}
```

- **`requires`** tells callers when a withdrawal is allowed. They must show the account has enough funds.
- **`ensures`** tells callers what they get back. The compiler checks that guarantee even for a zero withdrawal or an empty account.

If an agent changes the body to `return 0;`, verification fails. If it changes
the rules themselves, `axiomc diff` can flag the change for review.

## Try it

Install Git, [Rust 1.85 or later](https://rustup.rs/) and Z3. On macOS, run
`brew install z3`. On Debian or Ubuntu, run `sudo apt update && sudo apt install z3`.

```sh
git clone https://github.com/dawalama/axiom-lang.git
cd axiom-lang
cargo build --locked -p axiom-cli
./target/debug/axiomc check examples/discount.ax --profile=verified-release
./target/debug/axiomc test examples/discount.ax --profile=verified-release
```

To start a project, run `./target/debug/axiomc init my-rules --template rust-lib`.
Choose `cli` for a standalone program or `wasm-pkg` for a WebAssembly package.
The generated README lists the verification and build commands.

The [discount example](examples/discount.ax) takes a price in cents and a whole
percentage. For 999 cents at 10% off, the discount rounds down to 99 cents.
The customer pays 900 cents. The check proves the formula over the allowed
range. The test exercises rounding, a zero discount and the upper bounds.

[Review a Dispatch change that passes both checks](https://dawalama.github.io/axiom-lang/#review-demo)
or [embed verified rules in a Rust checkout app](https://dawalama.github.io/axiom-lang/adopt.html).

Verification commands return JSON by default. A successful check reports **14 proved,
0 failed, 0 unknown**. Use `--format=human` for terminal text or `--format=json`
for every diagnostic. If a check fails,
[read the diagnostic](https://dawalama.github.io/axiom-lang/guide.html#diagnostic-examples)
or [try the task with an agent](https://dawalama.github.io/axiom-lang/guide.html#agent-prompt).

For a three-number median, [build a standalone JSON runner](https://dawalama.github.io/axiom-lang/guide.html#runner).
[Explore the interactive graph](https://dawalama.github.io/axiom-lang/median.html) or generate it locally with
`./target/debug/axiomc viz examples/04_median.ax --profile=verified-release --out median.html`.
Open `median.html` and select `median` to inspect its contract and source.
The [visualization guide](https://dawalama.github.io/axiom-lang/guide.html#visualize)
explains how to read the graph and overlay a metrics snapshot.

## Did an edit change the rules?

An agent can change a function and its guarantees together. Review the edit
against a version whose rules you trust. Try the ledger refactor in this repository.

```sh
./target/debug/axiomc review benchmarks/evolution-eval/step9_transformative_refactor.ax \
  --base benchmarks/evolution-eval/step8_policy_change.ax
```

The review checks the implementation, compares contracts, verifies callers
using declared guarantees and tests those guarantees against generated mutations.
The [review guide](https://dawalama.github.io/axiom-lang/guide.html#governance)
explains how to inspect a change and check for ambiguous results.

## What can I build?

Axiom fits rules you can state precisely. Compile them into a Rust library,
a native command-line program or WebAssembly. Keep networking, databases and
user interfaces in the host application.

| Example | What to look for |
| --- | --- |
| [Order lab](examples/flow/README.md#test-a-refund-rule) | Change one comparison and see why preventing overpayment alone can still deny a valid refund. |
| [Axiom Flow](flow/README.md) | Build a workflow on your CSV, review a report and resume a saved run. |
| [Workflow examples](examples/flow/README.md) | Run three workflows locally. [Trace a leaked approval](examples/flow/README.md#catch-a-leaked-approval) from a failed proof to a production action. |
| [Stock catalog](examples/05_stock.ax) | Prove that a lookup returns the exact record you store. |
| [Delivery quotes](examples/selection.ax) | Use the [ranking library](lib/rank.ax) and prove that price takes precedence over reliability among eligible carriers. |
| [Dispatch](examples/dispatch/README.md) | Race two workers and [inspect a late reply](https://dawalama.github.io/axiom-lang/dispatch.html#trace) step by step. |
| [Checkout](examples/checkout-app/README.md) | Call verified pricing and refund rules from Rust. |
| [Job workflow](benchmarks/workflow-eval/axiom/workflow_v8.ax) | Limit retries and prevent duplicate completion. |
| [Protocol parser](examples/03_resp_parser.ax) | Check input bounds before reading bytes. |

A proof is only as useful as the rule you write. Test the compiled code against
independent examples and review the contract with someone who knows the domain.
Axiom does not prove execution time, memory consumption or floating-point rounding.

[Supported features and limits](https://dawalama.github.io/axiom-lang/roadmap.html) · [Reproduce the benchmarks](benchmarks/README.md) · [Check contract strength](https://dawalama.github.io/axiom-lang/guide.html#mutation-audit) · [Library audits](https://dawalama.github.io/axiom-lang/audits.html)

For a change to existing code, [preview a function edit](https://dawalama.github.io/axiom-lang/agents.html#edit). The compiler checks the proposed code against the existing contracts before saving it.

## How do AI agents perform?

The [AI coding benchmarks](https://dawalama.github.io/axiom-lang/agent-benchmarks.html) compare Axiom, Python, Rust and
TypeScript as agents add features to a calendar and a sorted lookup library.
See first-draft accuracy, repair calls and token use by model. A separate
experiment checks whether independently written requirements preserve earlier
behavior. [Run the comparisons](benchmarks/agent-build-eval/README.md).

## Working on Axiom

Start with the [contributor guide](AGENTS.md). The compiler lives in
[`crates/`](crates/) and generated programs use [`axiom-rt`](runtime/axiom-rt/).
Run `./target/debug/axiomc --help` for commands and flags.

[Verification action](.github/actions/axiom-verify/action.yml) · [Axiom skill](skills/axiom/SKILL.md) · [Audit skill](skills/axiom-audit/SKILL.md) · [Apache 2.0 license](LICENSE)
