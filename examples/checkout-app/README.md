# Axiom checkout app

The Rust CLI embeds the [checkout library](../../benchmarks/checkout-evolution/axiom/checkout_v24.ax) compiled with Axiom v0.9.0 under `verified-release`. It parses an order, computes its total, applies a gift card and processes a refund.

```bash
cargo run --offline --manifest-path examples/checkout-app/Cargo.toml
```

The host also submits invalid JSON and an out-of-range discount. The JSON parser checks field refinements and the order invariant. The `apply_pct_discount_checked` wrapper returns an error for a percentage above 100.

## Rebuild the embedded library

Run these commands from the repository root. The compatibility check covers the contracts of the ticket 18 baseline.

```bash
cargo run -p axiom-cli -- build \
  benchmarks/checkout-evolution/axiom/checkout_v24.ax \
  --profile=verified-release \
  --compat-base benchmarks/checkout-evolution/axiom/checkout_v18.ax \
  --target=rust-lib \
  --out-dir examples/checkout-app/checkout-core
```

The [manifest](checkout-core/axiom.manifest.json) records the source hashes, compiler and solver versions, and verification results.
