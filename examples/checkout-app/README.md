# Axiom Verified Checkout App

A runnable Rust CLI application that embeds a formally verified Axiom business-logic crate (`checkout-core`, built from [`benchmarks/checkout-evolution/axiom/checkout_v12.ax`](../../benchmarks/checkout-evolution/axiom/checkout_v12.ax) under `--profile=verified-release --compat-base checkout_v11.ax`).

## Run It

```bash
# 1. (Optional) Rebuild the verified Axiom rust-lib core + SHA-256 manifest
cargo run -p axiom-cli -- build \
  benchmarks/checkout-evolution/axiom/checkout_v12.ax \
  --profile=verified-release \
  --compat-base benchmarks/checkout-evolution/axiom/checkout_v11.ax \
  --target=rust-lib \
  --out-dir examples/checkout-app/checkout-core

# 2. Run the host Rust app consuming the verified Axiom core
cargo run --offline --manifest-path examples/checkout-app/Cargo.toml
```

## What It Demonstrates

1. **JSON Trust Boundary (`@boundary(json)`)**: Untrusted JSON payloads are validated against every refinement type (`Sku`, `Money`, `Qty`, `Pct`, `TaxBps`) at ingress.
2. **182 Static Z3 Proofs**: Overflow safety, discount ordering, receipt conservation (`total == discounted + shipping + tax`), gift-card conservation (`gift_used + card_charge == total`), loyalty 50% cap, and cumulative refund bounds are proved before compilation.
3. **Host Boundary Guards (`*_checked`)**: Even if the unverified Rust host calls `apply_pct_discount_checked(5000, 150)` with an out-of-range percentage, the generated boundary guard rejects it with `BoundaryErr`.
4. **Artifact Manifest**: Inspect [`checkout-core/axiom.manifest.json`](checkout-core/axiom.manifest.json) for SHA-256 source hashes, compiler/Z3 versions, and discharged proof obligations.
