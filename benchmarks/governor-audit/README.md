# `boinkor-net/governor` Formal Audit (`v0.10.4`, `c14b7ff`)

- **Upstream repository:** `https://github.com/boinkor-net/governor` (commit `c14b7ff`, `v0.10.4`)
- **Axiom port:** `gcra.ax` (**98 Z3 proofs** under `--profile=verified-release`, **0 `unsafe`**)
- **Domain scope (explicit):** `ReplenishNanos` is bounded to `1ns..=1,000s` (`BurstSize 1..=100,000`, `TimestampNanos <= 10^18 ns`). This prevents overflow via *both* explicit input-domain bounds (`ReplenishNanos` / `BurstSize`) and an algorithmic guard (`if (n > g.max_burst) return Err(...)` *before* multiplying `g.t * (n - 1)`). Note that upstream's 1-cell/day example (`86,400s`) lies outside `ReplenishNanos`'s 1,000s bound and is rejected at `@boundary(json)` ingress rather than silently wrapping.
- **Upstream issue:** https://github.com/boinkor-net/governor/issues/306
- **Locally reproduced upstream findings (in `--release` Rust; reported upstream):**
  1. `limiter.check_n(NonZeroU32::new(213_505).unwrap())` on a 1/day, burst=10 limiter returns `Ok(Ok(()))` (rate-limit bypass) because `t * (n - 1)` wraps around `u64::MAX` in `gcra.rs:151`.
  2. `Quota::per_second(NonZeroU32::new(2_000_000_000).unwrap()).replenish_interval()` yields `0ns`.
  3. `Quota::with_period(86400s).allow_burst(300_000).burst_size_replenished_in()` silently truncates `u128 as u64`.

## Reproduce

```bash
./benchmarks/governor-audit/run_audit.sh
```
