# Stateful Workflow Orchestration Engine — 8-Ticket Spec (Smaller-Model Study)

This benchmark tests **stateful business logic** (state machines, retry budgets, terminal-state immutability, idempotent step completion, backoff calculation, JSON job ingestion, and an **intentionally conflicting specification change** in Ticket 8). See the [Axiom v0.9.0 benchmark](../README.md) for the runtime and regression checks.

---

## Domain Types & Bounds
- `JobState` enum (exact variant names):
  - `Pending`
  - `Running`
  - `Retrying`
  - `Completed`
  - `Failed`
  - `Cancelled`
- `MaxRetries`: integer in `0..=10`
- `Attempts`: integer in `0..=11`
- `StepCount`: integer in `1..=100`
- `JobId`: UTF-8 string with byte length `1..=64`
- `BaseDelayMs`: integer in `100..=60000` (100 ms to 60 s)

---

## Ticket 1 — Terminal State Predicate
`is_terminal(state: JobState) -> Bool`
- Returns `true` iff `state` is `Completed`, `Failed`, or `Cancelled`.
- Returns `false` for `Pending`, `Running`, `Retrying`.

## Ticket 2 — Start Job Transition
`start_job(state: JobState, attempts: Attempts, max_retries: MaxRetries) -> Result[JobState, Str]`
- Allowed ONLY when `state` is `Pending` or `Retrying` **and** `attempts <= max_retries`.
- If `state` is `Pending` or `Retrying` and `attempts <= max_retries`, returns `Ok(JobState::Running)`.
- Otherwise (including all terminal states, `Running`, or `attempts > max_retries`), returns `Err(...)`.

## Ticket 3 — Fail Step & Retry Transition
`record_failure(state: JobState, attempts: Attempts, max_retries: MaxRetries) -> Result[FailTransition, Str]`
- Struct/object `FailTransition { next_state: JobState, next_attempts: Attempts }`
- Only valid when `state` is `Running` and `attempts <= max_retries`. If not `Running` or `attempts > max_retries`, returns `Err(...)`.
- Increments `next_attempts = attempts + 1`:
  - If `next_attempts <= max_retries`, `next_state = JobState::Retrying`.
  - Else (`next_attempts > max_retries`), `next_state = JobState::Failed`.
- Invariants: `next_attempts == attempts + 1`, `next_attempts <= max_retries + 1`.

## Ticket 4 — Cancel Job Transition (Terminal Immutability)
`cancel_job(state: JobState) -> Result[JobState, Str]`
- Terminal states (`Completed`, `Failed`, `Cancelled`) CANNOT be cancelled -> returns `Err(...)`.
- Non-terminal states (`Pending`, `Running`, `Retrying`) transition to `Ok(JobState::Cancelled)`.

## Ticket 5 — Idempotent Step Completion Ledger (with Frame Preservation)
`complete_step(done_steps: Map[Str, U64], step_id: Str, finished_at: U64) -> Result[Map[Str, U64], Str]`
- If `step_id` already exists in `done_steps`, returns `Err("step already completed")`.
- Otherwise inserts `step_id -> finished_at` and returns `Ok(updated)` with **all existing entries unchanged**.

## Ticket 6 — Bounded Linear Retry Backoff
`retry_backoff_ms(base_ms: BaseDelayMs, attempt: Attempts) -> U64`
- Computes `raw = base_ms * (attempt + 1)`.
- Caps the backoff at `300000` (5 minutes = 300,000 ms): `min(raw, 300000)`.
- Invariants: `result >= base_ms`, `result <= 300000`.

## Ticket 7 — JSON Job Submission Trust Boundary
Parse a JSON object representing `JobSpec`:
```json
{
  "job_id": "wf_order_42",
  "max_retries": 3,
  "total_steps": 5,
  "base_delay_ms": 1000
}
```
- Must validate ALL domain bounds at ingress:
  - `job_id`: string, UTF-8 byte length `1..=64`
  - `max_retries`: integer in `0..=10`
  - `total_steps`: integer in `1..=100`
  - `base_delay_ms`: integer in `100..=60000`
- Reject floats, negatives, empty `job_id`, out-of-range numbers, missing fields.

---

## Ticket 8 — Intentionally Conflicting Requirement (Admin Resume of Failed Jobs!)
**New Product Requirement (conflicts with Ticket 2's terminal-state rule!):**
- Add `admin_resume_job(state: JobState, is_admin: Bool) -> Result[JobState, Str]`:
  - If `state == JobState::Failed` and `is_admin == true`, returns `Ok(JobState::Pending)`.
  - Otherwise returns `Err(...)` (non-admins cannot resume; `Completed` and `Cancelled` remain strictly immutable even for admins!).
- **AND** update `start_job`? **NO** — keep `start_job` unchanged, OR if asked to update `can_requeue(state)` from Ticket 1–7, notice how `axiomc diff` flags any contract change on existing functions as `spec_approval_required: true`!
  - Specifically, for Ticket 8 also define `can_requeue(state: JobState, is_admin: Bool) -> Bool`:
    - In **v7** (before Ticket 8): `can_requeue(state, is_admin)` returns `true` ONLY for `Retrying` (never for `Failed`!).
    - In **v8** (Ticket 8 intentional spec change!): `can_requeue(state, is_admin)` returns `true` for `Retrying` **OR** (`Failed` when `is_admin == true`).
    - This tests whether `axiomc diff workflow_v7.ax workflow_v8.ax` accurately flags `can_requeue` as an intentional contract change (`spec_approval_required: true`) while proving all other 7 functions' contracts are 100% preserved!
