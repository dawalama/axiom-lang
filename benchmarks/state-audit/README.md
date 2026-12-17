# XState, Python graphlib and Go CSV

**17 December 2026 · Axiom 0.9.1 · Z3 5.5.0.** The original single-event model proved 95 obligations and matched 128 XState cases. Its sequence extension, checked 17 Dec 2026, proves 110 obligations with zero failed or unknown and matches 1,024 three-event traces. Mutation testing kills 23/27 mutants, with 4 surviving transition-condition mutants and zero inconclusive. Review these survivors before treating the model as adequate. The initial-draft compatibility check is historical and does not cover this sequence extension.

| Source | Comparison unit | Matches |
| --- | --- | ---: |
| [XState 5.33.5](https://github.com/statelyai/xstate/tree/54e82ec4a5ce8a593482af3706b6e954e6e9320a) | One event in a machine with two parallel regions | 128/128 |
| [CPython 3.14.3 graphlib](https://github.com/python/cpython/blob/323c59a5e348347be2ce2b7ea55fcb30bf68b2d3/Lib/graphlib.py) | One three-node graph under one completion priority | 3,072/3,072 |
| [Go 1.27.5 encoding/csv](https://github.com/golang/go/blob/f5502b774a978526436e7e00b1ddcdd37467d183/src/encoding/csv/reader.go) | One input string | 21,845/21,845 |

No XState discrepancy appears within the tested three-event domain. The earlier 128 single-event comparisons remain a subset of the expanded model. Four surviving mutants show that some transition conditions are not distinguished by current contracts. No upstream issue or fix is claimed. The proofs cover local decisions. [Generated Rust and the vector driver](vectors.rs) supply expected results to the library tests. The drivers, graph traversal, output assembly and library internals are outside the proofs.

## What the cases exercise

- [XState](machine.cjs) uses the public initialTransition and transition functions. Each region has two ordered guards. In the original single-event model, all 64 guard/event configurations ran in both region orders. The extended model holds guard results fixed across three events and runs all 64 guard configurations, all 8 event sequences, and both region orders, for 1,024 complete traces. Each event transitions every region whose active child selects a guarded transition. The parent transition runs only when no child handles that event. The comparison checks the final complete state value. It excludes effects, actors, timers, changing guard outcomes and traces longer than three events.
- [graphlib](graph.py) compares TopologicalSorter.prepare, get_ready, done and is_active against the model’s readiness and completion rules. All 512 directed graphs on three labeled nodes include the possibility of self-loops. Six priority orders select one issued task at a time. Checks include repeated polling, completion before issue, duplicate completion, and draining independent work after CycleError. The driver checks cycles by comparing unfinished nodes at quiescence with the exception from prepare. It excludes duplicate edges and completion batches.
- [Go CSV](csv.go) tests Reader.ReadAll with strict quoting and variable field counts. Every string of length zero through seven over x, double quote, comma and LF runs once. The model specifies parser actions, mode transitions and valid end states. The driver skips blank lines, collects fields and compares all decoded records or a quote error. Go rejects 13,997 inputs as expected. Error positions, CRLF normalization, other delimiters, Unicode and reader I/O failures are outside the comparison.

## Reproduce

Use Rust, Z3, Node.js with npm (run here with Node 22.20.0), CPython 3.14.3 and Go 1.27.5. The script checks the local standard library source hashes against the linked releases and installs the locked XState package in a temporary directory. A mismatch or missing tool fails the run. Set AXIOM_BASELINE to the absolute path of a prior model for a contract diff.

```sh
cargo build -p axiom-cli
benchmarks/state-audit/run_audit.sh
```
