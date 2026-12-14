# Benchmarks

Three targets from the PRD, measured against public baselines:

| Target | Axiom example | Baselines |
| --- | --- | --- |
| RealWorld ("Conduit") API slice | `examples/02_realworld_articles.ax` | TypeScript/Express, Elixir/Phoenix, Go/Gin, Rust/Axum |
| Mini-Redis RESP parser | `examples/03_resp_parser.ax` | Python, Node.js, Go, Rust |
| Safe math / contract overhead | `examples/01_safe_math.ax` | n/a |

## Running

```bash
cargo build -p axiom-cli
./benchmarks/scripts/run_benchmarks.sh
```

The script builds each example with `axiomc build` and times the native
binaries with `hyperfine` (falling back to `/usr/bin/time`). Results land in
`benchmarks/results/`.

## Metrics tracked

- Throughput and p99 latency (HTTP targets, `wrk`/`k6`).
- RSS at idle and under load (memory footprint).
- Allocations per request (region arena efficiency).
- Fuzz crash rate on malformed inputs (`cargo-fuzz` / AFL).
- AI repair-loop success: how many runtime bugs survive compilation for
  TypeScript vs Axiom given the same 5-iteration feedback loop.

## Notes

The RealWorld and RESP comparisons require the baseline servers and tooling
(`wrk`, `k6`, `hyperfine`) to be installed; the script reports what is missing
instead of failing. Baseline source links live in `benchmarks/comparisons/`.
