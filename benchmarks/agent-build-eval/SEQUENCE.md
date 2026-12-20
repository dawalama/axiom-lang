# Sequence processing and proof assistance

## Fresh generations

Gemma 4 31B and GPT-OSS 120B each completed one history per interface on two tasks through Tinfoil. A history gets a first submission and at most one repair using public feedback. Each cell below counts successes across the two models and two tasks. Passing requires a successful build and every public and private case. Axiom must also pass verified-release, a complete compatibility check without an approval flag and a conclusive mutation audit. Surviving mutants are reported separately. There were 20 first responses and 10 repair responses.

| Interface | First | Within one repair |
| --- | ---: | ---: |
| Python | 4/4 | 4/4 |
| TypeScript | 3/4 | 4/4 |
| Rust | 2/4 | 4/4 |
| Axiom body | 1/4 | 1/4 |
| Axiom loop template | 0/4 | 1/4 |

[Run-length grades](results/sequence.json) and [record-high grades](results/records.json) include token counts, hashes and individual outcomes. Each peer failure was an extra closing brace in a Gemma response. Axiom body passed the record-high task with GPT-OSS on the first response. The template passed that task with Gemma after repair. No accepted submission failed private behavior. The small sample does not support a general language ranking.

A separate Luna session supplied the run-length task given the input type, size and a request for a one-pass neighbor or run algorithm. The output lists lengths of maximal consecutive runs in order. The second task counts strict record highs at each prefix. Its author chose it after observing counter failures, before generating record-high submissions. It probes transfer within the same family of algorithms. It is a targeted test. Each task has two public examples and respectively 4,051 and 4,050 private cases. Inputs include all sequences through length seven over three values, deterministic larger cases, ties and boundary values. An independent implementation checks both oracles in [tests](test_sequence.py).

The [runner](sequence_probe.py) supplies signatures. The loop template additionally supplies iteration, element extraction, the termination metric, an empty-input branch and output initialization. Models fill four named sections for setup, extra invariants, the loop body and finalization. The driver attempts mechanical syntax repair in the template arm only. This comparison measures that bundle. Axiom assumes length at most 16 and guarantees empty output for empty input. Tests bound values to 0 through 65535. Proofs must cover all U64 values, which explains rejection of a GPT-OSS invariant assuming a maximum of 65535.

## Diagnostic replays

Axiom 0.9.1 with Z3 5.5.0 is used throughout. The generation study and first replays use compiler SHA-256 `e32d5aa4c5adc2aa7deb273bd683a507fb18e16bd18df4f1007e5758b467e018`. On the [four saved interval drafts](results/inference-replay.json), the opt-in fixer gets both Gemma programs through parsing. Both still fail proof. Neither GPT-OSS program parses after attempted repair. These scores include the same wrapper normalization as the original interval replay.

The [bound proposal tool](loop_bounds.py) visits while loops with a subtraction metric. If the metric's index and another variable both increment by one, it tries adding a condition that the other variable is at most the current index. It preserves all prior conditions, code and contracts. The proposal is a conjecture. The normal verifier must prove entry and preservation and all other obligations. Candidate selection has no access to private cases. The tool returns the first candidate with complete checks and records mutation survivors. It leaves the submitted file untouched.

- **Development.** Four of the eight saved Axiom run-length drafts pass after an added bound, including both ordinary repairs. One false existing invariant remains unproved and three drafts have syntax failures. [Development replay](results/sequence-bounds.json)
- **Transfer.** The rule was frozen before the second task was generated. It recovers Gemma's first template draft on record highs. Gemma's ordinary draft still lacks a proof that the output remains empty when the input is empty. [Record-high replay](results/records-bounds.json)
- **Verifier change.** When a simple integer comparison is false on entry, the loop executes zero times. Preserving entry values on that path lets the verifier prove the missing empty-output case. Tests also reject false assertions on paths that iterate, break or continue. With this change and the bound proposal, the saved ordinary drafts pass 2/4 on first submissions and 4/4 including repairs. The template passes 2/4 both ways. The [run-length](results/sequence-guard.json) and [record-high](results/records-guard.json) rechecks use compiler SHA-256 `33075076a1e583250577edc1dba7eb98b6bfb6e5bf75e493a328f1331e3f7e76`. Original repair prompts remain frozen. These results cannot predict the outcome of new model calls.

Mutations that reverse comparisons of neighboring values, count ties as records or change initial counts survive. The empty-input contract leaves these behaviors unspecified. The private oracle checks these cases independently. The probes demonstrate that some correct implementations were blocked by proof construction. Stronger behavioral assurance remains an open problem.

## Reproduction

Use the [Tinfoil setup and offline grading precautions](TRANSFER.md#reproduction). Generation consumes quota. Grading and replay execute submitted programs. Keep the grading filesystem free of credentials. Run from this directory with the compiler selected by AXIOMC. Use new output directories and transfer the public acceptance files between environments.

```sh
runs/tinfoil-env/bin/python -B sequence_probe.py generate runs/example --turn 0
python3 -B sequence_probe.py grade runs/example --turn 0
runs/tinfoil-env/bin/python -B sequence_probe.py generate runs/example --turn 1
python3 -B sequence_probe.py grade runs/example --turn 1
python3 -B sequence_probe.py report runs/example
python3 -B sequence_replay.py runs/example runs/example-bounds
python3 -B sequence_recheck.py runs/example runs/example-recheck
```

Add `--records` to each command in a separate directory for the second task. To test the optional bound search during a fresh study, pass `--bounds` to both grade commands and the report command. Generation reads the public verdict. A successful assisted attempt uses no model repair. Use sequence_replay.py with the original binary and sequence_recheck.py for an independently labeled compiler replay. For one file, run `python3 -B loop_bounds.py path/to/input.ax runs/proposals`. Review the audit even when a candidate proves.

## Held-out task · next greater value

This study uses compiler checkpoint `ae61f53`, Axiom 0.9.1, SHA-256 `33075076a1e583250577edc1dba7eb98b6bfb6e5bf75e493a328f1331e3f7e76`, with Z3 5.5.0. The task and oracle were added after the compiler checkpoint. The runner SHA-256 was `d3fd64421254e2b5c09fb5b0cb3c9b325bc08b474f4adc48ace40de4165f0f86` before generation. No compiler, template, guide or repair changes were made in response to this task. All ten submissions and four repairs were generated afresh through Tinfoil.

For each input element, return the first strictly greater value to its right, or zero if there is none. This tests lookup, ordering and ties outside the counting tasks. It shares the bounded list interface and input distribution with the preceding studies. A forward scan and an independent monotone stack agree on all 4,051 private inputs. Grades below count the two models, with one history each. The [attempt records](results/greater.json) preserve prompt and response hashes, proof status where applicable, token counts and grading outcomes.

| Interface | First response | After at most one repair |
| --- | ---: | ---: |
| Python | 2/2 | 2/2 |
| Rust | 2/2 | 2/2 |
| TypeScript | 2/2 | 2/2 |
| Axiom body | 0/2 | 1/2 |
| Axiom loop template | 0/2 | 2/2 |

Gemma corrected a Boolean operator in the ordinary body. GPT-OSS retained an unsupported implication operator in its repair. Both template repairs passed. The optional bound search was enabled and contributed no accepted invariant. The experiment gives no evidence about that rule's effectiveness on other tasks.

Gemma's initial template solution passed strict verification and returned `[3,2,3,0,0]` for `[2,1,2,4,3]`. The expected output is `[4,2,4,0,0]`. It chose the smallest greater value. Public feedback identified the discrepancy and triggered repair. The fixed empty-input contract says nothing about firstness or ties. Changing strict comparison to inclusive comparison survived mutation testing in all three successful Axiom drafts. The sample supports continued testing with explicit behavioral checks. First-response parity remains unproven.

For reproduction, use the generation, grading and report commands above in a new root with `--task greater --bounds` on each command. The two earlier tasks are selectable as `--task runs` and `--task records`. The original `--records` option remains available.
