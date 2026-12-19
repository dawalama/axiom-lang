# Evolution study proposal

The question is whether Axiom lets a model deliver more consecutive changes with fewer undetected regressions at a comparable investment in specifications and tests. A secondary question is whether an expressive construct eliminates a class of errors or just moves the same work into a different file.

## Reference and scope

Pin [node-lru-cache v11.6.0](https://github.com/isaacs/node-lru-cache/tree/d8a9a5bad057ff29b81ee536f97d195cb2cdd301) at commit `d8a9a5bad057ff29b81ee536f97d195cb2cdd301`. Use its synchronous behavior as a black-box reference. The sequence below is a proposed curriculum drawn from the [API](https://github.com/isaacs/node-lru-cache/blob/v11.6.0/README.md) and [change history](https://github.com/isaacs/node-lru-cache/blob/v11.6.0/CHANGELOG.md). It does not reconstruct the upstream release order. Exclude asynchronous fetch, physical timers, object identity, and callbacks that modify the cache.

Use string keys and small integer values with explicit weights. Advance a controlled clock. Record the installed package digest, Node version, clock adapter and cache configuration. Verify exact expiry boundaries and eviction order on the pinned implementation before freezing expectations. Compare operation results and observable side effects. Probe future behavior on separate copies made by replaying a history so observation does not change recency. Test the reference runner with hand-calculated examples and deliberately incorrect implementations before sending a ticket.

## Proposed tickets

| Ticket | Change | Interaction to test |
|---|---|---|
| 1 | Insert and read entries | Missing versus present zero values |
| 2 | Add count-bounded eviction | A read changes the next eviction |
| 3 | Add non-promoting peek and membership queries | Repeated inspection leaves recency intact |
| 4 | Support replacement, delete and clear | Updating an existing key in a full cache |
| 5 | Track per-entry weight and total capacity | A single insertion can evict multiple entries |
| 6 | Add per-entry limits | Oversize replacement of an existing key |
| 7 | Add expiration with a controlled clock | Just before, at and after the lifetime boundary |
| 8 | Allow stale reads and optional retention | Repeated reads and later eviction |
| 9 | Refresh age independently on read and membership | Age changes versus recency changes |
| 10 | Add explicit stale purging | Several nonadjacent expired entries |
| 11 | Add removal notifications with reasons | Replacement, expiration, deletion and eviction order |
| 12 | Refactor storage behind the same API | All preceding traces remain valid |

A ticket describes an observable change. Keep implementation strategy open. Freeze public examples, independent properties and hidden traces for all tickets before the first scored run. Separate additive changes from approved policy changes. Preserve legacy behavior under prior configurations. Reject unapproved changes to existing obligations.

## Procedure

1. Freeze the compiler revision and provider settings. Start with a four-ticket infrastructure pilot on Luna and Opus 5.5 Medium via agy in Axiom, Rust, Python and TypeScript. One history per cell means 32 initial submissions and at most 32 repairs. Check model identity, isolation, completion and metering before scoring. Keep missing usage unknown. Quota or runner failures are incomplete attempts.
2. Start every history from an equivalent empty adapter. Carry the entire previous implementation and public tests forward. Use a fresh model context per ticket with the same public history and a comparable documentation allowance. Use a common patch interface and permit multi-file changes. Keep the upstream implementation, future tickets, hidden cases and grades outside the worker workspace.
3. Give every arm the same public behavioral properties and runnable checks. Use independent fixed Axiom contracts with strict release verification and compatibility checks. Record authoring time, unsupported properties and redundant declarations. Count generated tests, helpers, adapters and required human interventions. Never silently supply a missing data structure to one arm.
4. Allow one repair from public feedback. Carry forward the last public-gate-passing revision, even when hidden tests later find errors. Record a failure when the public gate stays red, retain the previous revision and keep cumulative requirements. Never choose a rollback using hidden outcomes. Grade saved revisions independently on identical deterministic and randomized operation histories.
5. Freeze a development set and a disjoint blind set of histories and feature combinations. Keep the pilot out of confirmation. Use multiple independent full histories before making a claim, starting with three per cell. Report counts per model and language. The unit of replication is the history, not a trace or an assertion.

## Measurement and iteration

Report complete correct histories and correct tickets together with accepted-but-wrong revisions, regressions in earlier behavior, blocked correct solutions, repairs, code churn and specification effort. A blocked build never counts as successful delivery. Only label a false rejection when independent evidence establishes correctness for the disputed behavior. Report time and tokens separately. Keep native tooling and stronger conventional baselines with property tests in scope.

Every three development tickets, or immediately on a recurring failure, reduce the first divergence to a minimal trace. Classify the cause as ambiguous requirements, reference adapter, language representation, verifier, library, guidance or model error. Try the smallest change that addresses the class. Require a positive case and a wrong implementation that still fails. Replay frozen drafts, then rerun fresh matched histories against the unchanged control. Keep tuning out of blind evaluation. Stop after two unsuccessful iterations on one hypothesis and reconsider the cause.

A candidate language feature must remove a repeated decision or make a specific invalid operation rejectable. Compare it with a conventional helper and equal instructions. For example, test whether an explicit read-only operation can prevent a future peek implementation from changing eviction order. A read-only promise alone cannot prove which entry should be evicted. Keep an independent behavioral property for that.

Advance beyond the pilot only if reference runs are deterministic, grades distinguish planted faults and all arms can express the common interface. Expand investment if Axiom matches the leading peer on complete delivery and reduces escaped regressions across fresh histories at acceptable specification effort. A tie with zero escaped bugs is inconclusive. If simpler helpers and property tests deliver the same protection, favor the simpler approach.
