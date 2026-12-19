# Which language helps an agent deliver correct changes?

**18 December 2026 · Codex and Grok pilots · Axiom 0.9.1 · Z3 5.5.0**

Rust leads the Codex trials. Python leads the Grok trials and uses the fewest output tokens in both pilots. Axiom has the most failed builds and uses the most tokens. The results support continued work on Axiom's verifier and agent interface. They give an agent with no other constraints little reason to choose Axiom today.

See the [experiment log](EXPERIMENTS.md) for controlled comparisons against these frozen results.

## Codex correctness

A trial starts from an empty implementation and adds features twice. Each cell counts trials passing the build and every public and hidden case at **all three stages**, including earlier functionality. A stage allows one repair after a failed build or public example. Hidden failures remain private. Every cell has five trials.

| Model and component | Python | TypeScript | Rust | Axiom |
| --- | ---: | ---: | ---: | ---: |
| GPT-6 Luna, money | 5 | 2 | 5 | 0 |
| GPT-6 Luna, sessions | 2 | 2 | 5 | 0 |
| GPT-6.3 Astra, money | 5 | 5 | 5 | 1 |
| GPT-6.3 Astra, sessions | 5 | 5 | 5 | 5 |
| **All 20 trials per language** | **17** | **14** | **20** | **6** |

Axiom requires a verified-release build before execution. Its failures include genuine source mistakes and code the verifier cannot prove. A failure to build counts against delivery, but tells us nothing definitive about the runtime behavior. All 23 Axiom stages that reach execution after the allowed repairs pass the behavioral suite. That selection effect makes a comparison of only runnable programs misleading.

## What the Codex agents spend

The first two columns count stages out of 30 per row. The remaining columns show rounded means per three-stage trial across all ten trials, including failures. Input includes cached tokens. Output includes any reasoning tokens the CLI counts in output. Seconds include the model and the public checks. Final lines include contracts, blank lines and comments.

| Model | Language | First pass | After repair | Input | Cached | Output | Seconds | Final lines |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Luna | Python | 27 | 27 | 41,014 | 33,037 | 1,065 | 29 | 54 |
| Luna | TypeScript | 21 | 22 | 41,248 | 34,470 | 1,436 | 39 | 88 |
| Luna | Rust | 25 | 30 | 46,826 | 36,877 | 1,430 | 52 | 86 |
| Luna | Axiom | 0 | 1 | 96,878 | 65,382 | 4,754 | 104 | 92 |
| Astra | Python | 30 | 30 | 38,868 | 29,056 | 789 | 25 | 47 |
| Astra | TypeScript | 30 | 30 | 39,049 | 29,069 | 1,217 | 39 | 97 |
| Astra | Rust | 30 | 30 | 39,052 | 29,504 | 1,068 | 45 | 66 |
| Astra | Axiom | 13 | 22 | 77,762 | 47,347 | 8,031 | 195 | 314 |

The [stage data](results/stages.csv) covers 80 trials, 240 scored stages and 294 completed model calls. Codex uses fresh read-only sessions and the same public rules for each language. The CLI adds substantial context to every call. The Axiom prompt also includes the language reference and asks for behavioral contracts. Timing varies with concurrent requests and fresh Cargo builds. Twelve repair submissions use the original prompts after a quota interruption. Totals exclude failed provider calls and idle time. Models sometimes produce identical source across different trials. Five trials on two tasks do not establish a general language ranking or measure voluntary language choice.

## What fails

- **Luna hits syntax before semantics.** All five initial coordinator submissions use a closing angle bracket in a square-bracketed map type. Money attempts also use Rust's `let mut` or an unsupported `implies` operator. Parser diagnostics now give valid Axiom alternatives. The pilot does not measure their effect on future generations.
- **Rust's feedback helps Luna.** The five initially unsuccessful Rust stages all pass after one repair. A TypeScript revision accepts out-of-range weights after passing those cases in the previous stage. Three Python coordinator trials fail new activity transitions. Hidden tests matter even for code that runs.
- **A verified helper can leave the API unspecified.** All seven passing Codex Axiom money stages have no direct postcondition on `calculate`. One passes 443 obligations and still leaves the public output unconstrained by a direct behavioral contract. The mutation audit of that submission has four survivors among 50 attempts, including an edit that rejects exactly 16 weights. The earlier session submission with one survivor permits rejection of valid events in its contract. Axiom check reports now name public functions without `ensures`.
- **Feature changes can invalidate contracts.** The [raw compatibility JSON](results/review.json) has 12 comparisons requiring review, including two rejected drafts. An early session contract preserves the entire map for every numeric event. Adding connect makes that false. The requirements only promise behavior for introduced events. The model needs to scope its contract accordingly. These are experimental submissions with no approved policy changes.

## Controlled compiler replay

The [first money stage](results/list-replay.csv) and [two-way allocation](results/pair-replay.csv) use unchanged first submissions and no further model calls. Each row records the source and compiler hashes. The experimental Axiom 0.9.1 build models empty lists, append and indexed reads and checks conversion of U64 indices to platform-sized indices in generated Rust.

| Money stage | Pilot build | List semantics build | Hidden cases per passing submission |
| --- | ---: | ---: | ---: |
| Basic operations | 0/10 | **5/10** | 2,688 |
| Two-way allocation | 0/10 | **5/10** | 3,200 |

This isolates a compiler limitation without inferring how agents would respond to new feedback. Stage two uses the source histories from the original pilot. These results do not replace the pilot scores. The money policy assigns leftover units in input order. The pinned Dinero.js BigInt implementation prioritizes larger weights. All 598 valid allocation vectors meet their respective rules, with 296 order-dependent differences.

A separate [diagnostic replay](results/compact.csv) compares full and compact JSON on all 107 Codex Axiom submissions. The same compiler produces 148,293 bytes in full mode and 77,252 bytes in agent mode. Exit codes, verification counts, manifests and diagnostic counts agree for every file. The 48% byte reduction measures response size. Its effect on repairs, total tokens and cost remains unmeasured.

## Independent Grok pilot

Grok 4.7 Build Fast at low effort uses a syntax reminder and an experimental Axiom 0.9.1 compiler with list semantics. The [stage data](results/grok-stages.csv) covers 40 trials, 120 stages and 130 completed calls. The trial columns count complete successes out of five. The two stage columns count successes out of 30. Cost columns are means per three-stage trial, including failures.

| Language | Money | Sessions | First pass | After repair | Input | Cached | Output | Seconds | Final lines |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| Python | 5 | 5 | 30 | 30 | 56,350 | 11,904 | 5,805 | 56 | 71 |
| TypeScript | 5 | 0 | 20 | 20 | 56,700 | 13,504 | 7,962 | 67 | 115 |
| Rust | 4 | 5 | 27 | 27 | 56,574 | 14,950 | 7,450 | 69 | 113 |
| Axiom | 2 | 4 | 20 | 25 | 95,448 | 17,446 | 78,117 | 645 | 669 |

Sessions is the more promising Axiom task. Grok uses 28,249 output tokens per Axiom session trial versus 127,985 for money. Python uses 4,909 and 6,702 respectively. The five TypeScript implementations mishandle the same opaque session identifier. One Rust trial fails the inclusive maximum amount boundary at all three stages. These repeated failures across stages are correlated. Axiom recovers five stages through repair. Two first attempts call `str_eq`, an invalid builtin in the supplied reference. Both repairs work. The benchmark keeps the same reference throughout.

The runner resumes after a provider timeout with a 900-second request limit and more concurrent requests. Time and token totals exclude interrupted calls. Grading uses a 60-second limit per compiler command. Three Axiom attempts hit this limit. Concurrent workloads, including verification checks, affect timing. All 130 prompts match their task histories. Reconstructing source and token counts from each response produces the saved artifacts. Independent grading reproduces every outcome, case count and first failure. Scores retain the original timing. Differences in model, provider context, feedback, prompt, compiler and timing prevent attributing the cross-pilot differences to any single change. The Grok compiler SHA-256 is `f91d4b71bb68deb88f4f95b6a3bbbc1e8f2b2a803af9612df756b4060cf91468`.

### Separate verification evidence

[Per-submission evidence](results/verification.csv) covers all 147 Axiom attempts across both pilots. Empty fields mean unavailable or inapplicable. Invalid output, rejected proofs and timeouts never count as verification success. With 120 seconds per command, 26 of 40 Grok attempts pass strict checks, including one session attempt that times out under the grading limit. The two money attempts that time out during grading return verification errors with the longer limit.

Of those 26 strict passes, 14 have clean mutation reports, eight have 14 surviving edits in total and four audits time out. Some survivors are equivalent, including a branch comparing a length with itself where both arms preserve the map. The [Grok compatibility JSON](results/grok-review.json) flags 23 comparisons for human review, including eight rejected drafts. The pilots make no approved specification changes. The separate evidence command exits nonzero for both pilots.

## Can the contract detect a wrong result?

Grok's first money trial passes all 3,955 hidden cases at stage three. Its 1,116-line implementation contains a separate branch for four to sixteen recipients. On a copy, replacing `return built;` with `return empty;` at line 1,098 discards the computed shares. The [probe results](results/contract-probe.json) include both source hashes, the strict verdict, the compatibility diff and the first failing case.

| Check | Deliberately broken copy |
| --- | --- |
| Strict proof | All 10,330 obligations proved |
| Contract diff | Both contracts preserved |
| Public examples | All pass |
| Hidden tests | **195 failures** out of 3,955 |
| Mutation audit | Incomplete after 120 seconds |

The contract constrains the length of a **nonempty** allocation in that branch. It permits an empty answer for a valid request. For example, splitting four units between four equal positive weights needs to produce `[1, 1, 1, 1]`. One public example at this boundary would catch this edit. A reusable contract should require exactly one share per recipient for valid requests, conserve the total and specify rounding. Neither a large proof count nor an unchanged contract establishes those requirements. A separate edit lowering the input limit to three leaves one proof unknown even with a 30-second solver timeout. That edit fails strict verification. Neither edit enters the trial scores.

## What to test next

1. **Measure added protection.** Give every language the same executable properties for valid requests and preservation of unrelated state. Freeze them before generation. Compare Axiom against Rust and Python with these tests at equal time and token budgets. Count real defects that only the proof catches, along with correct submissions blocked by proof failures.
2. **Measure repair cost.** Start with the smaller model and a state machine. Vary one factor per arm, beginning with the short reference and then focused proof diagnostics. Keep the compiler, tasks, model settings and repair budget fixed. Rank by complete trials, regressions, then total tokens and seconds per complete success including failed trials.
3. **Measure voluntary choice separately.** Use fresh components. Rotate the order of the four languages and offer equal access to tool descriptions without naming a favorite. Record first choice, switches, and how often the agent chooses Axiom and passes every stage. Compare that outcome with the strongest forced-language baseline on the same tasks. A higher selection rate alone gives no evidence of added value.

## Reproduction details

See [the runner and scoring rules](README.md). The Codex baseline uses the reference at commit `e7b4977` without a syntax card. It uses the first 3,000 characters of failed compiler output for repairs. The baseline compiler executable has SHA-256 `52319bc71954979e4b26a335d85ae49151594f5549ff74c718807c3fa73ed176`. The last 12 repairs use a build from commit `e7b4977` in a separate directory, SHA-256 `7b3db3f906d1ec0f9bf2131f8fdee0d7ae771876148553522bb8e4c594f13a97`. Both identify as 0.9.1. The compact report measurement uses `49b08117e6721df68174461f6b99a90f29bbaf5412547516b39686d243249398`. The toolchain includes Codex CLI 0.178.0, Python 3.14.3, TypeScript 5.9.3, Node 22.20.0 and Rust 1.94.1. The current runner defaults to the syntax reminder and focused feedback. Fresh model calls are stochastic.
