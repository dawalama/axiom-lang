# `iamkun/dayjs` Formal Audit (`7e639f3`)

- **Upstream repository:** `https://github.com/iamkun/dayjs` (commit `7e639f3`)
- **Axiom port:** `calendar.ax` (verified under `--profile=verified-release`)
- **Scope:** Core Gregorian calendar arithmetic (`is_leap_year`, `days_in_month`, `CalendarDate` invariant, `start_of_year`/`end_of_year`, `start_of_month`/`end_of_month`, `is_same_year`, `is_same_month`, `is_after_year`, `add_months`, `add_years`, `@boundary(json)`). Excludes locale formatting and timezone plugins.
- **Upstream tracking issue:** https://github.com/iamkun/dayjs/issues/2591 (existing open issue for years `< 100`)
- **Locally reproduced upstream findings:**
  1. `startOf("year")` / `startOf("month")` teleport years `0..99` forward by +1,900 years (`new Date(y, m, d)`), causing `y50.isSame(y50, "year") === false` and `y50.isAfter(y50, "year") === true`.
  2. Year `0000` (a Gregorian leap year) `daysInMonth()` returns `28` instead of `29` (computed for `1900`).
- **Documented semantic difference (by design in Day.js):**
  - Day.js default parsing intentionally normalizes out-of-range dates (e.g., `dayjs("2023-02-29")` → `2023-03-01`) unless strict mode is requested; Axiom's `CalendarDate` struct invariant enforces strict validity by default and rejects invalid dates at `@boundary(json)` ingress.

The harness constructs early years with `Date.setFullYear` in UTC and checks years 100 and 400 as controls. The generated Rust checks year 50 and February of year 0 separately from the 520 ordinary comparisons.

## Reproduce

```bash
./benchmarks/dayjs-audit/run_audit.sh
```
