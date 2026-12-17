# Four open-source library audits

Run from the repository root with Rust, Z3, Node.js with npm, and Go 1.23+ on a 64-bit host.

```sh
cargo build -p axiom-cli
benchmarks/shortlist-audit/run_audit.sh
```

The script archives the exact commits below from local clones in `$AXIOM_UPSTREAM_CACHE` (default `/tmp`) or fetches them from GitHub. It installs locked npm dependencies in a temporary directory. Set `AXIOM_BASELINE` to an absolute path to a previous model for a contract diff. A successful replay requires all three known divergences and fails on unexpected outputs. It does not certify the upstream packages.

## Scope and provenance

Axiom 0.9.1, Z3 5.5.0, Go 1.27.5 darwin/arm64 and Node 22.20.0. [The model](shortlist.ax) specifies integer reference behavior. [Rust](vectors.rs) generates examples from the verified implementation. [Node](compare.cjs) and [Go](compare_test.go) compare them with the pinned source. Each row counts one comparison per input with the primary implementation.

| Project and source | Model domain and exclusions | Matches |
| --- | --- | ---: |
| [Dinero.js 76b969e](https://github.com/dinerojs/dinero.js/tree/76b969e519dc44675d4af898d25629995d0b16f2/packages/dinero.js/src/core) · api/allocate.ts safeAllocate and utils/distribute.ts distribute | Two integer weights from 0 to 9 billion, positive sum, 0 to 1 billion cents. A separate 20:19 split covers all nonnegative safe JS integers. No negative money, scaled ratios or multiway splits. | 49/51 number, 51/51 BigInt |
| [cron bc59245](https://github.com/robfig/cron/tree/bc59245fe10efaed9d51b56900192527ed733435) · spec.go Next and parser.go getRange | January 1 midnight UTC, start years 1900–2400, one annual month/day, midnight, through start year + 5 inclusive. Zero means no match. Numeric minute ranges use representable nonnegative Go ints. No DST, weekday logic or general schedule proof. | 600/600 dates, 64/64 range acceptance |
| [backoff ce2ae81](https://github.com/cenkalti/backoff/tree/ce2ae81589e4316be0722e20928b2f9a6d28335a) · exponential.go incrementCurrentInterval and getRandomValueFromInterval, retry.go Retry | Positive base at most MaxInterval, multiplier 2, signed duration ceiling. Jitter uses an even base through 6 × 10¹⁸ ns and an integer offset from 0 through base. Budget check uses nonnegative durations, zero disables the limit. Three live retry cases use wide margins around elapsed time. No proof of random sampling, floating point, wall time or unconditional retry termination. | 14/15 growth, 12/12 jitter, 3/3 budget |
| [node-jsonwebtoken b924272](https://github.com/auth0/node-jsonwebtoken/blob/b924272f29192e12926b5414546f7c5bfcc9579d/verify.js) · verify and lib/timespan.js | Defensive application policy with present integer timestamps, tolerance and numeric age up to 10¹² seconds each. Comparisons use positive timestamps and age, iat ≤ now. Rejecting future issuance is an additional application rule tested only in the model. No signature, missing claims, string durations or general security assessment. | 16/16 routine timestamp decisions |

## Reproduced differences

1. **Conservation, financial impact at extreme amounts.** With 9,007,199,254,740,990 cents and weights 20 and 19, the number calculator returns 4,619,076,540,892,816 and 4,388,122,713,848,175. The sum exceeds the input by one. The second share is 4,388,122,713,848,174 under exact arithmetic.
2. **Recipient rounding, one-cent transfer.** For 999,999,999 cents and weights 8,100,000,000 and 900,000,001, the number calculator returns 899,999,999 and 100,000,000. The smaller exact quotient lies just below 100,000,000. Its floor is 99,999,999. The larger weight receives the leftover cent for 900,000,000.
3. **Duration rounding, negligible practical impact.** At 4,611,686,018,427,387,903 ns with a cap of 9,223,372,036,854,775,807 ns, float64 comparison saturates one nanosecond above exact doubling. The cap holds. For exact doubling compare base with limit minus base using integers. MaxInterval intentionally caps the base interval. Jitter can exceed it. Use finite retry limits when termination is required.

For both money cases, use Dinero’s BigInt calculator throughout or compute the share products and division with exact integers before converting representable results. A safe input alone gives no guarantee for intermediate arithmetic. Both the model boundary and the public allocation API reject two zero weights in separate checks.

## Verification

The verified-release run proves 279 obligations with zero failed or unknown. The contract diff against the initial draft preserves 18/18 contracts and requires no approval. This is a new model without a historical baseline. The mutation audit reports a warning with 47/48 killed and zero inconclusive. At equality in `base >= limit - base`, either branch returns the limit, so the sole surviving change to `>` is equivalent. The cron loop invariant excludes each skipped year and proves termination and earliest selection in the bounded model. Differential tests supply evidence about upstream code. The three numeric discrepancies come from executing boundary vectors.
