# Why first responses fail

The [sequence experiments](SEQUENCE.md) and a new [median filter](results/median.json) provide one first response per model, task and interface. Gemma 4 31B and GPT-OSS 120B each attempt four bounded list tasks. The Axiom loop template and ordinary body are separate requests. The studies use different compiler snapshots and correlate responses from the same models. Treat these as diagnostic counts.

| Interface | Run lengths | Record highs | Next greater | Median filter | Total |
| --- | ---: | ---: | ---: | ---: | ---: |
| Python | 2 | 2 | 2 | 2 | 8/8 |
| TypeScript | 1 | 2 | 2 | 1 | 6/8 |
| Rust | 1 | 1 | 2 | 1 | 5/8 |
| Ordinary Axiom | 0 | 1 | 0 | 1 | 2/8 |
| Axiom template | 0 | 0 | 0 | 0 | 0/8 |

These are original grades before a second model call. A public example caught a verified wrong answer. All five peer failures involved extra closing braces. Private behavior remains unknown when an earlier gate rejects a draft.

## First observed failures

| Gate | Ordinary Axiom | Axiom template |
| --- | ---: | ---: |
| Parsing | 4 | 4 |
| Type checking | 0 | 1 |
| Proof | 2 | 2 |
| Public behavior | 0 | 1 |
| Passed | 2 | 0 |

The counts suggest three distinct causes.

1. **Syntax transfer.** Models carry conventions across languages. Examples include lowercase primitive types, symbolic Boolean operators, expressions using `if`, ternaries and omitted parentheses. The model's training distribution was not measured. The evidence is the code it emitted.
2. **Extra work to establish safety.** The strict Axiom gate requires loop invariants and arithmetic proofs. For example, a count bounded by input length may already equal that length in a state permitted by the invariant. A stronger relationship with the number processed excludes that state. The models also sometimes assume an input bound given in prose that the formal precondition omits. A proof rejection alone cannot establish a runtime bug.
3. **Behavioral gaps.** An empty-input postcondition leaves ordering, ties and selection rules unspecified. In the search task the smallest greater value can differ from the first greater value. A syntactically valid, strictly verified implementation made that mistake. Adding a template also requires the model to coordinate four sections with supplied variables. The observed template results give little reason to make that interface the default.

## What mechanical assistance changes

The [development replay](results/first-attempt.json) uses identical first responses from the three earlier tasks. It checks hashes, applies syntax edits in separate directories and keeps the public signature and clauses fixed. Loop bounds are selected only through proof, compatibility and audit evidence. No model retries or private test results guide selection.

| Cumulative checks | Ordinary | Template | Total passing behavior |
| --- | ---: | ---: | ---: |
| Unedited drafts | 1/6 | 0/6 | 1/12 |
| Syntax fixes | 3/6 | 1/6 | 4/12 |
| Syntax fixes and verified counter bounds | 5/6 | 3/6 | 8/12 |

The remaining outcomes are one unsupported conditional expression, two unproved invariants and one wrong selection rule. The replay is retrospective. This compiler also preserves state across simple skipped loops. The counts do not isolate changes to the compiler across revisions. The ordinary and template arms originally receive different prompts. The table does not estimate a causal effect of model training or of choosing Axiom.

**Fresh check.** The compiler and guide were fixed before the median-filter generation. Each output keeps the endpoints and takes the median of three original neighbors at interior positions. An independent sum-minus-extremes oracle agrees with sorting on 4,051 private cases. Gemma's ordinary Axiom response passes all cases directly. The other three Axiom responses fail parsing, including unsupported conditional expressions. [Applying the same assistance](results/median-assist.json) recovers none. The successful draft has 11 survivors among 23 mutations, including a change to a neighbor index. This result limits the case for adding more narrowly targeted repairs.

**Stronger control.** A [separate author change](first_match.py) extracts a decision helper from the saved Gemma search implementation. Its contracts preserve a prior answer, keep the sentinel when no value qualifies and select a strictly greater candidate otherwise. The caller must also preserve list length. The [valid program](results/first-match.json) passes all 4,051 private cases and kills 10/10 mutations. Planted tie acceptance, replacing the prior answer and omitting an append all fail proof. This protects the helper and output shape. The public contract still does not specify the entire search relation. This control receives no model credit.

## Reproduction

The replay, median task and stronger control use Axiom 0.9.1, SHA-256 `4a62fc3de8083923c1e4ff956c579138223a0b86b8d1f70878d21641440e81c7`, with Z3 5.5.0. See [the original grades](SEQUENCE.md) for earlier binary hashes. Use the [Tinfoil setup](TRANSFER.md#reproduction). Generate the median study with `sequence_probe.py generate runs/median-1 --task median --turn 0`. Grade separately with the same arguments and action `grade`. Report with `sequence_probe.py report runs/median-1 --task median --first-only`. This writes first.json without requiring or claiming a repair history.

Run the following offline with the archived raw responses. The repository contains scores and hashes. Raw provider files stay in ignored runs. Fresh responses will differ and require their own evidence.

```sh
python3 -B first_attempt.py runs runs/replay-first
python3 -B first_attempt.py runs runs/replay-median --median
python3 -B first_match.py runs/replay-first/greater/gemma4-31b/axiom/fixed/solution.ax runs/decision-check
```
