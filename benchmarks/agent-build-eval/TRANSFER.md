# Order preservation and interval merging

The two probes use Axiom 0.9.1, compiler SHA-256 `a8c1ea14b34839edfa4cda6c671fafb63714082f4fe096425861a5678d1eb2db`, and Z3 5.5.0. The [cache pilot](LRU_PILOT.md) uses a different binary. All submissions are first responses. Diagnostic replays and author controls carry no model credit.

## Can a general list operation replace proof scaffolding?

[Order probe](order_probe.py) uses the body of the Opus cache helper that drops the oldest element. The harness adds an arbitrary index j and asks for the exact length and correspondence between output j and input j + 1. The original loop lacks the facts needed for this proof. Three extra loop invariants suffice. Replacing the loop with `return list_remove_at(order, 0);` proves the same clauses. Removing index 1 instead fails verification.

The generic test proves that positions before the removed index stay put, later items shift left one position and invalid indices leave the list unchanged. The generated native Rust agrees with Python slicing in 9,294 cases over all lists of length 0 through 6 on three symbols, including repeated elements and oversized indices. The annotated loop kills five mutations. The mutation engine generates zero for the single builtin call. The negative examples and separate runtime comparison matter here. The proof depends on the compiler's model of the operation. It does not establish equivalent behavior for arbitrary filtering or for the entire cache. See the [results](results/order-probe.json).

## Do agents transfer to an unrelated algorithm?

A separate tool-free Luna session drafted two tickets and public examples after agy reported insufficient credits. The benchmark author selected the domain and bounds and wrote the adapters and oracle. Ticket one merges overlapping half-open intervals. Ticket two merges touching intervals too. Both discard empty and reversed pairs. The input and output are flat lists of endpoints. Inputs contain at most 12 pairs with endpoints from 0 through 63.

The driver compares exact output with a coverage oracle that tracks when an interval crosses each integer boundary. A separate sort-and-scan implementation agrees on all 5,356 private cases per ticket. Both tickets use the same input set. Each includes exhaustive lists through three pairs over endpoints 0 through 3, seeded permutations and larger boundary cases. Neither model sees private tests. The Axiom interface checks the length bound and empty-input behavior. It leaves endpoint bounds and even length outside the precondition, so strict proofs must handle additional inputs. The other languages face behavioral tests and their ordinary build checks.

| Model | Axiom | Python | TypeScript | Rust |
| --- | ---: | ---: | ---: | ---: |
| [Gemma 4 31B](results/interval-gemma.json) | 0/2 | 2/2 | 0/2 | 2/2 |
| [GPT-OSS 120B](results/interval-oss.json) | 0/2 | 1/2 | 2/2 | 2/2 |

These are raw first-response successes. Each model has one history per language. Only a public pass supplies previous source for ticket two. Both Axiom histories restart empty. This measures entry difficulty and cannot estimate Axiom regression rates. No model repair was allowed. Tinfoil reports the requested model identifier and token counts for all 16 responses. Requests use temperature 0.2 and an 8,192-token output cap.

- **Submission format.** Gemma supplied extra TypeScript closing braces and bare Axiom section markers. GPT-OSS repeated the Python signature once. Correcting just those wrappers on saved responses makes all 12 peer drafts pass. All four Axiom drafts still fail to parse. The replay does not change ticket two's prompt.
- **Syntax.** The models used Rust-style bindings, omitted required annotations and used symbolic Boolean operators. The [automatic fixer](results/interval-fix.json) gets one of four drafts through parsing after wrapper normalization. That draft fails strict loop termination, invariant, arithmetic and extraction checks. Failed parsing also prevents completion of diff and audit. A [fresh first-ticket comparison](results/interval-card.json) with the existing syntax card yields zero successes in two calls.
- **Feasibility.** A [separate author implementation](interval_control.py) visits possible starts in order and retains the greatest valid end at each start. It [passes both tickets](results/interval-control.json) under strict checks and all private tests. Eight of 17 mutations survive on each ticket, including the rule for touching intervals. This is a behavioral positive control with a weak postcondition.
- **Contract scope.** In a [development replay](results/interval-contract.json), specifying a merge helper rejects both planted comparison errors. An unconstrained Boolean at the call site still permits selecting the opposite rule. Giving each ticket a helper with a fixed policy removes that choice. Seven of 17 mutations still survive per ticket, including start selection and final output guards. Two comparisons that replace a maximum with an equal value are equivalent. This probe only protects the local decision. It does not prove the full algorithm or compatibility between different ticket policies.

## Reproduction

Build the CLI and run the following from this directory. Use new output directories. The order and author probes need no provider.

```sh
python3 -B -m unittest test_intervals
python3 -B order_probe.py runs/order
python3 -B interval_control.py runs/control
python3 -B interval_contract.py runs/control runs/contracts
```

For generation, install the [Tinfoil Python SDK](https://github.com/tinfoilsh/tinfoil-python) and dotenv in an isolated environment. Place TINFOIL_API_KEY in the ignored repository-root .env or the inference environment only. The worker reads the value without sourcing the file or exporting it. Generation consumes quota. Run grading and replay on a separate disposable offline filesystem with no credentials or .env accessible. Copy only benchmark inputs, tools and necessary run artifacts. Temporary directories alone do not provide isolation.

```sh
uv venv runs/tinfoil-env --python 3.12
uv pip install --python runs/tinfoil-env/bin/python 'tinfoil[openai]==0.16.1' python-dotenv==1.2.4
runs/tinfoil-env/bin/python -B intervals.py generate runs/sample 1 --model gemma4-31b
```

Run `python3 -B intervals.py grade runs/sample 1` offline. Return the recorded grades to the generator and repeat both commands for ticket 2. The driver uses only public acceptance to select prior code. Run `python3 -B interval_replay.py runs/sample runs/replay` offline for the observed wrapper corrections. Use a new root with `--model gpt-oss-120b` for the other model. The optional first-ticket syntax comparison adds `--languages axiom --card` to both commands in another fresh root. Provider output varies. Keep the saved scores separate from fresh generations.
