#!/usr/bin/env bash
# Exercise the generated libraries without reusing the checkout app snapshot.
set -euo pipefail
cd "$(dirname "$0")/../.."
compiler=target/debug/axiomc
"$compiler" --version
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
checkout=benchmarks/checkout-evolution
workflow=benchmarks/workflow-eval

# Mirror the two relative dependency paths in the checkout harness manifest.
harness="$work/$checkout/hidden_tests/rust_harness"
mkdir -p "$harness"
cp "$checkout/hidden_tests/rust_harness/"Cargo.{toml,lock} "$harness/"
cp -R "$checkout/hidden_tests/rust_harness/src" "$harness/"
ln -s "$PWD/$checkout/rust" "$work/$checkout/rust"
for variant in axiom axiom_ablation; do
  if [[ "$variant" == axiom ]]; then
    flags=(--profile=verified-release --compat-base "$checkout/axiom/checkout_v18.ax")
  else
    flags=(--no-proofs)
  fi
  echo "Checkout ($variant)"
  "$compiler" build "$checkout/$variant/checkout_v24.ax" "${flags[@]}" \
    --target=rust-lib --out-dir "$work/examples/checkout-app/checkout-core"
  # Each variant has the same crate name, so give it a separate build cache.
  cargo run --offline --locked --manifest-path "$harness/Cargo.toml" --target-dir "$work/$variant"
done

"$compiler" build "$workflow/axiom/workflow_v8.ax" --profile=verified-release \
  --target=rust-lib --out-dir "$work/workflow-axiom"
mkdir "$work/workflow-rust"
cp "$workflow/rust/"Cargo.{toml,lock} "$work/workflow-rust/"
cp -R "$workflow/rust/src" "$work/workflow-rust/"
for variant in rust axiom; do
  project="$work/workflow-$variant"
  mkdir "$project/examples"
  cp "$workflow/hidden_tests/"{run_"$variant".rs,cases.rs,adversarial_workflow.json} "$project/examples/"
  cargo run --offline --manifest-path "$project/Cargo.toml" --example "run_$variant"
done
