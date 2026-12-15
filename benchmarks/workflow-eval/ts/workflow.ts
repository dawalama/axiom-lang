export type JobState =
  | "Pending"
  | "Running"
  | "Retrying"
  | "Completed"
  | "Failed"
  | "Cancelled";

export type Result<T> =
  | { ok: true; value: T }
  | { ok: false; error: string };

export interface FailTransition {
  next_state: JobState;
  next_attempts: number;
}

export interface JobSpec {
  job_id: string;
  max_retries: number;
  total_steps: number;
  base_delay_ms: number;
}

const MAX_BACKOFF_MS = 300000;

function isIntInRange(value: unknown, min: number, max: number): value is number {
  return (
    typeof value === "number" &&
    Number.isInteger(value) &&
    value >= min &&
    value <= max
  );
}

function utf8ByteLength(str: string): number {
  let bytes = 0;
  for (let i = 0; i < str.length; i++) {
    const code = str.charCodeAt(i);
    if (code <= 0x7f) {
      bytes += 1;
    } else if (code <= 0x7ff) {
      bytes += 2;
    } else if (code >= 0xd800 && code <= 0xdbff) {
      // Surrogate pair (4 bytes in UTF-8)
      if (i + 1 < str.length) {
        const next = str.charCodeAt(i + 1);
        if (next >= 0xdc00 && next <= 0xdfff) {
          bytes += 4;
          i++;
          continue;
        }
      }
      bytes += 3;
    } else {
      bytes += 3;
    }
  }
  return bytes;
}

function hasOwn(obj: object, key: string): boolean {
  return Object.prototype.hasOwnProperty.call(obj, key);
}

export function is_terminal(state: JobState): boolean {
  return state === "Completed" || state === "Failed" || state === "Cancelled";
}

export function start_job(
  state: JobState,
  attempts: number,
  max_retries: number
): Result<JobState> {
  if (!isIntInRange(attempts, 0, 11)) {
    return { ok: false, error: "attempts out of bounds (0..=11)" };
  }
  if (!isIntInRange(max_retries, 0, 10)) {
    return { ok: false, error: "max_retries out of bounds (0..=10)" };
  }
  if (state !== "Pending" && state !== "Retrying") {
    return { ok: false, error: `cannot start job from state ${state}` };
  }
  if (attempts > max_retries) {
    return { ok: false, error: "attempts exceeds max_retries" };
  }
  return { ok: true, value: "Running" };
}

export function record_failure(
  state: JobState,
  attempts: number,
  max_retries: number
): Result<FailTransition> {
  if (!isIntInRange(attempts, 0, 11)) {
    return { ok: false, error: "attempts out of bounds (0..=11)" };
  }
  if (!isIntInRange(max_retries, 0, 10)) {
    return { ok: false, error: "max_retries out of bounds (0..=10)" };
  }
  if (state !== "Running") {
    return { ok: false, error: `cannot record failure in state ${state}` };
  }
  if (attempts > max_retries) {
    return { ok: false, error: "attempts exceeds max_retries" };
  }
  const next_attempts = attempts + 1;
  const next_state: JobState =
    next_attempts <= max_retries ? "Retrying" : "Failed";
  return {
    ok: true,
    value: {
      next_state,
      next_attempts,
    },
  };
}

export function cancel_job(state: JobState): Result<JobState> {
  if (is_terminal(state)) {
    return { ok: false, error: `cannot cancel terminal state ${state}` };
  }
  return { ok: true, value: "Cancelled" };
}

export function complete_step(
  done_steps: Record<string, number>,
  step_id: string,
  finished_at: number
): Result<Record<string, number>> {
  if (hasOwn(done_steps, step_id)) {
    return { ok: false, error: "step already completed" };
  }
  const updated: Record<string, number> = { ...done_steps };
  updated[step_id] = finished_at;
  return { ok: true, value: updated };
}

export function retry_backoff_ms(base_ms: number, attempt: number): number {
  const raw = base_ms * (attempt + 1);
  return Math.min(raw, MAX_BACKOFF_MS);
}

export function parse_job_spec_json(raw: string): Result<JobSpec> {
  let parsed: unknown;
  try {
    parsed = JSON.parse(raw);
  } catch {
    return { ok: false, error: "invalid JSON" };
  }

  if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
    return { ok: false, error: "job spec must be a JSON object" };
  }

  const record = parsed as Record<string, unknown>;
  const required = ["job_id", "max_retries", "total_steps", "base_delay_ms"];
  for (const key of required) {
    if (!hasOwn(record, key)) {
      return { ok: false, error: `missing required field: ${key}` };
    }
  }

  const job_id = record["job_id"];
  if (typeof job_id !== "string") {
    return { ok: false, error: "job_id must be a string" };
  }
  const jobIdBytes = utf8ByteLength(job_id);
  if (jobIdBytes < 1 || jobIdBytes > 64) {
    return { ok: false, error: "job_id UTF-8 byte length must be in 1..=64" };
  }

  const max_retries = record["max_retries"];
  if (!isIntInRange(max_retries, 0, 10)) {
    return { ok: false, error: "max_retries must be an integer in 0..=10" };
  }

  const total_steps = record["total_steps"];
  if (!isIntInRange(total_steps, 1, 100)) {
    return { ok: false, error: "total_steps must be an integer in 1..=100" };
  }

  const base_delay_ms = record["base_delay_ms"];
  if (!isIntInRange(base_delay_ms, 100, 60000)) {
    return {
      ok: false,
      error: "base_delay_ms must be an integer in 100..=60000",
    };
  }

  return {
    ok: true,
    value: {
      job_id,
      max_retries,
      total_steps,
      base_delay_ms,
    },
  };
}

export function can_requeue(state: JobState, is_admin: boolean): boolean {
  return state === "Retrying" || (state === "Failed" && is_admin === true);
}

export function admin_resume_job(
  state: JobState,
  is_admin: boolean
): Result<JobState> {
  if (state === "Failed" && is_admin === true) {
    return { ok: true, value: "Pending" };
  }
  return {
    ok: false,
    error: "only admin can resume a Failed job",
  };
}
