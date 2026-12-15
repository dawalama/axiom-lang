#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
UPSTREAM="/tmp/governor"
UPSTREAM_COMMIT="c14b7ff"
OUT_LIB="/tmp/governor-axiom-lib"
HARNESS="/tmp/governor-diff-harness"

if [ ! -d "$UPSTREAM" ]; then
  git clone --filter=blob:none https://github.com/boinkor-net/governor.git "$UPSTREAM"
fi
git -C "$UPSTREAM" fetch --quiet origin "$UPSTREAM_COMMIT" || true
git -C "$UPSTREAM" checkout --quiet "$UPSTREAM_COMMIT"
ACTUAL_COMMIT="$(git -C "$UPSTREAM" rev-parse --short HEAD)"
if [ "$ACTUAL_COMMIT" != "$UPSTREAM_COMMIT" ]; then
  echo "ERROR: expected upstream commit $UPSTREAM_COMMIT, got $ACTUAL_COMMIT" >&2
  exit 1
fi
echo "Pinned upstream commit: $ACTUAL_COMMIT"
echo "axiomc SHA-256:         $(shasum -a 256 "$ROOT/target/debug/axiomc" | awk '{print $1}')"

echo "=== 1. Verify gcra.ax under --profile=verified-release ==="
"$ROOT/target/debug/axiomc" build "$ROOT/benchmarks/governor-audit/gcra.ax" --profile=verified-release --target=rust-lib --out-dir "$OUT_LIB"

mkdir -p "$HARNESS/src"
cat > "$HARNESS/Cargo.toml" << EOF
[package]
name = "governor-diff-harness"
version = "0.1.0"
edition = "2021"

[dependencies]
governor = { path = "$UPSTREAM/governor", default-features = false, features = ["std"] }
gcra = { path = "$OUT_LIB" }
EOF

cat > "$HARNESS/src/main.rs" << 'EOF'
use core::num::NonZeroU32;
use core::time::Duration;
use governor::{clock::FakeRelativeClock, Quota, RateLimiter};

fn main() {
    let quota = Quota::with_period(Duration::from_secs(86_400)).unwrap().allow_burst(NonZeroU32::new(10).unwrap());
    let limiter = RateLimiter::direct_with_clock(quota, FakeRelativeClock::default());
    println!("Repro 1 check_n(213_505) on burst=10: {:?}", limiter.check_n(NonZeroU32::new(213_505).unwrap()));
    println!("Repro 2 Quota::per_second(2e9): {:?}", Quota::per_second(NonZeroU32::new(2_000_000_000).unwrap()).replenish_interval());
    println!("Repro 3 burst_size_replenished_in(1/day, 300k): {:?}", Quota::with_period(Duration::from_secs(86_400)).unwrap().allow_burst(NonZeroU32::new(300_000).unwrap()).burst_size_replenished_in());

    let (mut total, mut matched) = (0usize, 0usize);
    for &t_ns in &[1_000u64, 10_000, 1_000_000, 20_000_000] {
        for &burst in &[1u32, 3, 5, 10] {
            let gov_clock = FakeRelativeClock::default();
            let gov_lim = RateLimiter::direct_with_clock(Quota::with_period(Duration::from_nanos(t_ns)).unwrap().allow_burst(NonZeroU32::new(burst).unwrap()), gov_clock.clone());
            let ax_g = gcra::gcra_new(gcra::QuotaConfig { replenish_1_per_ns: t_ns, max_burst: burst as u64 });
            let (mut has_tat, mut stored_tat, mut now_ns) = (false, 0u64, 0u64);
            for (idx, &dt) in [0u64, 500, 1_000, 5_000, 15_000, 50_000, 200_000].iter().enumerate() {
                gov_clock.advance(Duration::from_nanos(dt));
                now_ns += dt;
                total += 1;
                if idx % 3 == 0 {
                    let n = ((idx % 4) + 1) as u32;
                    let g = gov_lim.check_n(NonZeroU32::new(n).unwrap());
                    let a = gcra::test_n_all_and_update(ax_g.clone(), has_tat, stored_tat, now_ns, n as u64);
                    match (&g, &a) {
                        (Err(_), Err(_)) | (Ok(Err(_)), Ok(gcra::Decision { allowed: false, .. })) => matched += 1,
                        (Ok(Ok(_)), Ok(d)) if d.allowed => { has_tat = true; stored_tat = d.next_tat; matched += 1; }
                        _ => panic!("mismatch"),
                    }
                } else {
                    let g = gov_lim.check();
                    let a = gcra::test_and_update(ax_g.clone(), has_tat, stored_tat, now_ns);
                    match (&g, &a) {
                        (Err(_), Ok(gcra::Decision { allowed: false, .. })) => matched += 1,
                        (Ok(_), Ok(d)) if d.allowed => { has_tat = true; stored_tat = d.next_tat; matched += 1; }
                        _ => panic!("mismatch"),
                    }
                }
            }
        }
    }
    println!("Differential equivalence: {matched}/{total} matched");
    assert_eq!(matched, total);
}
EOF
cargo run --release --manifest-path "$HARNESS/Cargo.toml"
