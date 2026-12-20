# Cache evolution pilot · 19 December 2026

**What transfers?** Both models delivered a working Axiom cache through four successive changes. Opus delivered all four languages on the first response. A fresh Rust control also passed every ticket with Luna. This establishes feasibility on short histories. It provides no evidence of a general Axiom advantage.

The reference is [node-lru-cache 11.6.0](https://github.com/isaacs/node-lru-cache/tree/d8a9a5bad057ff29b81ee536f97d195cb2cdd301). The locked npm digest and published gitHead match the selected revision. The implementation under test is a pure transition function. The tickets add insertion and promotion on read, count-based eviction, non-promoting reads, then replacement, deletion and clear. The pilot covers tickets 1–4 of the [study plan](EVOLUTION_PLAN.md). Expiry, weights and notifications are outside these scores.

## Results

One history per cell. Each fraction counts tickets out of four. First means before repair. Final allows one repair for a rejected public submission. An escape passes the public gate and fails private behavior. Model-reported output tokens include repairs. Provider accounting may differ, so compare within a model. Lines count the final submitted body and helpers, excluding runner declarations, even on failed attempts.

| Model | Language | First | Final | Escapes | Output tokens | Final lines |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Luna | Axiom | 2/4 | 4/4 | 0 | 3,635 | 136 |
| Luna | Python | 2/4 | 3/4 | 0 | 903 | 34 |
| Luna | TypeScript | 0/4 | 0/4 | 4 | 987 | 42 |
| Luna | Rust, original signature | 0/4 | 0/4 | 0 | 1,601 | 42 |
| Luna | Rust, fresh mutable-input control | 4/4 | 4/4 | 0 | 709 | 38 |
| Opus 5.5 Medium | Axiom | 4/4 | 4/4 | 0 | 4,556 | 106 |
| Opus 5.5 Medium | Python | 4/4 | 4/4 | 0 | 1,033 | 39 |
| Opus 5.5 Medium | TypeScript | 4/4 | 4/4 | 0 | 2,441 | 46 |
| Opus 5.5 Medium | Rust | 4/4 | 4/4 | 0 | 1,483 | 50 |

[40 original attempts](results/lru-pilot.csv) · [Frozen manifest](results/lru-manifest.json) · [Rust replay](results/lru-rust-control.csv) · [Fresh Rust history](results/lru-rust-owned.json)

### What the failures mean

- **Rust had a harness disadvantage.** The fixed signature took owned inputs as immutable bindings. Rust permits local rebinding, which Opus used. Luna repeatedly tried to mutate the inputs directly. Changing only the two bindings to mutable made six of its eight frozen drafts pass. A fresh independent run with the revised signature passed all four tickets without repair. Treat the original score as an interface finding. Keep the fresh control separate.
- **Luna Python** omitted the required body section name twice. Ticket two started from the empty adapter. The next submission modified its inputs and the repair fixed that. The original ticket-one score includes a formatting failure.
- **Luna TypeScript** repeatedly mishandled a valid string key in an ordinary object. All observed failures on the development set involved inserting the same special key. This is one persistent defect across four revisions. The public tests never triggered repair. The last revision failed 85 of 192 blind traces.
- **Luna Axiom** first used `let mut`. Ticket two had an eviction branch that skipped insertion if a full map had no oldest list entry. That inconsistency cannot arise from a valid trace. The declared postcondition applies even to inconsistent inputs because the precondition only bounds capacity. Luna repaired the implementation. This is a mismatch between the interface domain and the proof domain. We do not classify it as a demonstrated runtime failure or an unsound verifier.
- **No model broke a previously passing revision on an earlier trace group at a final public gate.** There are too few independent histories and too little regression pressure for a comparative regression claim.

### Verification and the first improvement cycle

The original fixed Axiom clauses cover selected replies, presence after put, unchanged values after get, read-only behavior for peek and has, absence after delete and emptiness after clear. They leave recency, eviction, preservation of unrelated keys and consistency between the map and the order list partially or wholly unchecked. Every successful Axiom submission passed verified-release and compatibility checks. Seven of eight had surviving mutations, 17 of 92 generated mutations across the eight revisions. The counts pool correlated revisions. They are not a probability of correctness.

Both ticket-two contracts admitted a caller-visible boundary error. A mutation delayed eviction until the cache was already oversized. We added one implication in a separate development replay. On insertion of a new key into a full cache with a distinct oldest key, the old key must be absent from the resulting map. This adds no precondition. The original two bodies still proved and both faulty versions failed proof. Luna's list-filter mutations still survive. No specification comparison requested approval.

In a separate fresh comparison, each model started twice from its own accepted ticket-one source. Each got one response with the original contract and one with the extra clause. Both models passed with the clause. Opus passed without it. Luna without it failed the earlier insertion obligation. Cross-checking each draft under both contracts preserves all four verdicts. This shows improved detection on the planted mutation. The fresh responses do not establish that exposing the clause causes better generation.

[Contract replay](results/lru-eviction.csv) · [Four fresh responses and their cross-checks](results/lru-followup.csv)

### Independent overfitting review

Before generation, a separate tool-free `claude-opus-5-5-medium` session received the language reference, prior experiment log and planned study. It received no generated cache sources. It identified three main risks.

1. Compiler fixes evaluated on the failures that motivated them can inflate apparent progress. Use replay for diagnosis and independent histories for confirmation.
2. The pair-match feature, syntax repairs and public activity examples closely track previous session work. Clear conditional guidance already tied pair syntax. There is no evidence that the new syntax generalizes better.
3. Passing without meaningful postconditions can obscure a loss of assurance. Distinguish strict proof, contract scope, mutation survival and behavior.

The reviewer also identified general fixes to option equality and control-flow reasoning with independent negative tests. A targeted repair can be legitimate even if a benchmark first exposed it. Neither model needed pair syntax here. This pilot uses the existing short reference without transition examples and no automatic syntax repair. It still tests a state machine. It cannot determine transfer to unrelated algorithms.

**Next decision.** Tickets 5–12 remain unrun. Before expanding, freeze the corrected Rust interface for both models, measure contract authoring time and introduce changes that can break previously correct behavior. The current histories lack enough regressions to compare prevention rates.

Before adding specialized syntax, compare a reusable verified list operation with ordinary helper functions. Require an independently checked order-preservation property and a wrong-order negative example. Reserve at least one non-state-machine task, such as a byte-record decoder or interval merger, for a separate author to freeze before viewing model drafts. The overfitting review alone cannot measure generalization.

## Reproduction

The pilot uses Axiom 0.9.1, SHA-256 `54f5272d268928fffeeaac1fb81aa8660e4cc0c188df2e522a29bba368e7c09d`, Z3 5.5.0 and the [tool versions in the manifest](results/lru-manifest.json). Regenerating with another binary produces a distinct experiment. From this directory, install the reference once and freeze into a new output directory.

```sh
mkdir -p runs/lru-ref
cp lru/package*.json runs/lru-ref/
npm ci --prefix runs/lru-ref --ignore-scripts --no-audit --no-fund
python3 -B lru_run.py freeze runs/example-lru
python3 -B -m unittest test_lru
```

Run generation and grading separately. Generation uses authenticated Codex and agy and consumes quota. Grading runs generated code and belongs in an offline disposable environment. The runner uses temporary directories and rejects tool calls in recorded responses. It does not provision an OS isolation boundary itself. Model prompts carry only the current requirements, public examples, current sections and public feedback. The driver checks prompt reconstruction and provider records. The Codex stream records the selected model through the invocation, without an independent provider attestation. Opus also reports the model in its init event. Provider sessions and raw artifacts stay under ignored runs/.

```sh
python3 -B lru_run.py generate runs/example-lru --jobs 8
python3 -B lru_run.py grade runs/example-lru --jobs 4
python3 -B lru_report.py runs/example-lru runs/example-lru/report.csv
```

Start the first two commands concurrently. The report requires both models and all four languages. Generation resumes the last public acceptance, including a private failure. A public failure after repair leaves the previous accepted implementation in place. The common patch format has two independently replaceable sections, body and private helpers, assembled into a single compilation unit. It does not measure arbitrary multi-module editing. The runner supplies tests and declarations. Axiom receives a short language guide and hand-written clauses. Their authoring time is unmetered.

The reference uses a controlled millisecond clock, checks the lifetime boundary, and records complete observable state after each operation. Each ticket adds one public trace, 48 development traces and 48 disjoint blind traces of 18 steps each. This gives 384 private traces and 6,912 private transitions at ticket four. The adapters feed each expected prefix state into the pure function and compare the entire output. Exact equality at every step implies the same trajectory from the empty cache. It does not test persistence outside the supplied state. Both private splits stay out of worker prompts. They use different seeds from the same distribution. These are pilot traces, not an independent confirmation set. The positive control passes. Four planted faults fail publicly and one passes publicly but fails privately.

For optional isolated controls use new output paths. Only the commands with `generate` invoke models. The fresh Rust generator and grader run concurrently. The contract follow-up grades after generation.

```sh
python3 -B lru_control.py runs/example-lru runs/rust-replay.csv
python3 -B lru_rust_history.py generate runs/example-lru runs/owned
python3 -B lru_rust_history.py grade runs/example-lru runs/owned
python3 -B lru_rust_history.py report runs/example-lru runs/owned
python3 -B lru_eviction.py runs/example-lru runs/eviction
python3 -B lru_followup.py generate runs/example-lru runs/followup
python3 -B lru_followup.py grade runs/example-lru runs/followup
```

The mutation replay expects the observed eviction expressions. It stops when fresh code uses a different shape. The checked-in results contain hashes and scores, not the private provider logs.
