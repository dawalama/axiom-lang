# `npm/node-semver` Formal Audit (`b37b033`)

- **Upstream repository:** `https://github.com/npm/node-semver` (commit `b37b033`)
- **Axiom port:** `semver.ax` (verified under `--profile=verified-release`)
- **Scope (explicit subset):** Core numeric SemVer 2.0.0 precedence (`compare_main`, `compare_pre`, `compare`), total-order lemmas, safe `inc` (all 7 release types), `diff`, comparator/caret/tilde `satisfies`, and `@boundary(json)` ingestion with an optional single numeric prerelease. Excludes multi-part alphanumeric prereleases and build metadata.
- **Upstream issue:** https://github.com/npm/node-semver/issues/977

## Direct library checks

1. Incrementing a major, minor or patch component at `Number.MAX_SAFE_INTEGER` returns a version the library rejects. A second increment on the same mutable `SemVer` object stalls. Passing the invalid string back into the standalone helper returns `null`.
2. Two valid prereleases ending in `9007199254740992` and `9007199254740993` compare equal. [SemVer 2.0.0 §11](https://semver.org/#spec-item-11) requires numeric ordering for these identifiers. The harness constructs the adjacent values using `BigInt`.
3. A caret range at maximum major and a tilde range at maximum minor both produce `validRange === null` and reject their own lower bound. A tilde at maximum major with minor zero works. These are library range semantics outside the SemVer precedence specification.

The generated Rust checks overflow rejection, prerelease ordering and range membership independently. The port bounds version components to safe integers and represents a single numeric prerelease as `U64`. The 1,045 ordinary vectors exclude these boundary checks.

## Reproduce

```bash
./benchmarks/semver-audit/run_audit.sh
```
