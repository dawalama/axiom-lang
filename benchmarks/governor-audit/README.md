# `boinkor-net/governor` Formal Audit (`v0.10.4`, `c14b7ff`)

- **Upstream repository:** `https://github.com/boinkor-net/governor` (commit `c14b7ff`, `v0.10.4`)
- **Axiom port:** `gcra.ax` (verified under `--profile=verified-release`, **0 `unsafe`**)
- **Domain scope (explicit):** `ReplenishNanos` is bounded to `1ns..=1,000s` (`BurstSize 1..=100,000`, `TimestampNanos <= 10^18 ns`). This prevents overflow via *both* explicit input-domain bounds (`ReplenishNanos` / `BurstSize`) and an algorithmic guard (`if (n > g.max_burst) return Err(...)` *before* multiplying `g.t * (n - 1)`). Note that upstream's 1-cell/day example (`86,400s`) lies outside `ReplenishNanos`'s 1,000s bound and is rejected at `@boundary(json)` ingress rather than silently wrapping.
- **Upstream issue:** https://github.com/boinkor-net/governor/issues/306

## Direct library checks

1. The pinned release admits the over-capacity batch reported in [#306](https://github.com/boinkor-net/governor/issues/306). A smaller over-capacity control returns the documented capacity error.
2. A half-nanosecond replenishment interval truncates to zero. This precision limit conflicts with the [documented positive interval](https://github.com/boinkor-net/governor/blob/c14b7fff8c0dff52e4e337e683e976c488017051/governor/src/quota.rs#L7-L14).
3. The burst duration calculation returns about 7,473,255,926 seconds for a duration of 25,920,000,000 seconds. The observed nanoseconds equal the low 64 bits of the full duration.

The harness checks the three observations directly against upstream Rust in release mode. It separately checks that Axiom rejects out-of-domain JSON and returns an error for a batch above the maximum accepted burst. The 112 ordinary comparisons cover admission decisions inside the shared domain.

## Reproduce

```bash
./benchmarks/governor-audit/run_audit.sh
```
