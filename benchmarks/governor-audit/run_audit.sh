#!/usr/bin/env bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
REPOSITORY="boinkor-net/governor"
UPSTREAM_COMMIT="c14b7fff8c0dff52e4e337e683e976c488017051"
source "$ROOT/benchmarks/audit_setup.sh"


echo "=== 1. Verify gcra.ax under --profile=verified-release ==="
"$ROOT/target/debug/axiomc" build "$ROOT/benchmarks/governor-audit/gcra.ax" --profile=verified-release --target=rust-lib --out-dir "$OUT_LIB"

HARNESS="$WORK/harness"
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
    // Check the three observations in the pinned release independently of the Axiom port.
    assert!(limiter.check_n(NonZeroU32::new(11).unwrap()).is_err());
    assert!(matches!(limiter.check_n(NonZeroU32::new(213_505).unwrap()), Ok(Ok(_))));
    let interval = |n| Quota::per_second(NonZeroU32::new(n).unwrap()).replenish_interval();
    assert_eq!(interval(1_000_000_000), Duration::from_nanos(1));
    assert_eq!(interval(2_000_000_000), Duration::ZERO);
    let day = Duration::from_secs(86_400);
    let duration = |burst| Quota::with_period(day).unwrap()
        .allow_burst(NonZeroU32::new(burst).unwrap()).burst_size_replenished_in();
    assert_eq!(duration(10), day * 10);
    let expected = day * 300_000;
    assert_ne!(duration(300_000), expected);
    assert_eq!(duration(300_000).as_nanos(), expected.as_nanos() % (1u128 << 64));
    println!("Confirmed capacity, interval precision and duration findings");
    // Independently check both sides of the Axiom input domain.
    let parse = |t: u64, burst: u64| {
        let data = format!(r#"{{"replenish_1_per_ns":{t},"max_burst":{burst}}}"#);
        gcra::QuotaConfig::parse_json(data.as_bytes())
    };
    let max = parse(1_000_000_000_000, 100_000).unwrap();
    assert!(gcra::test_n_all_and_update(gcra::gcra_new(max), false, 0, 0, 100_001).is_err());
    assert!(parse(0, 10).is_err());
    assert!(parse(86_400_000_000_000, 10).is_err());
    assert!(parse(1, 300_000).is_err());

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
    assert_eq!(total, 112);
    assert_eq!(matched, total);
}
EOF
cargo run --release --manifest-path "$HARNESS/Cargo.toml"
