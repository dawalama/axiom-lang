# `npm/node-semver` Formal Audit (`b37b033`)

- **Upstream repository:** `https://github.com/npm/node-semver` (commit `b37b033`)
- **Axiom port:** `semver.ax` (**305 Z3 proofs** under `--profile=verified-release`)
- **Scope (explicit subset):** Core numeric SemVer 2.0.0 precedence (`compare_main`, `compare_pre`, `compare`), total-order lemmas, safe `inc` (all 7 release types), `diff`, comparator/caret/tilde `satisfies`, and `@boundary(json)` ingestion with an optional single numeric prerelease. Excludes multi-part alphanumeric prereleases and build metadata.
- **Upstream issue:** https://github.com/npm/node-semver/issues/977
- **Locally reproduced upstream findings (reported upstream):**
  1. `semver.inc("9007199254740991.0.0", "major")` overflows `MAX_SAFE_INTEGER`, returning invalid `"9007199254740992.0.0"` (`semver.valid === null`) and sticking on subsequent increments.
  2. `semver.compare("1.0.0-9007199254740992", "1.0.0-9007199254740993") === 0` (`semver.eq === true`) via `f64` coercion.
  3. `semver.satisfies("9007199254740991.0.0", "^9007199254740991.0.0") === false` (`validRange === null`).

## Reproduce

```bash
./benchmarks/semver-audit/run_audit.sh
```
